use super::*;
use crate::zello::{Target, Transmission};
use opus::Decoder;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{DuplexStream, duplex};
use tokio_tungstenite::tungstenite::protocol::Role;

// The actual session and a scripted peer share one in-memory transport.
// No DNS, TCP, credentials, sound cards or radio interfaces are involved.
struct Peer {
    socket: WebSocketStream<DuplexStream>,
    commands: mpsc::Sender<Start>,
}

impl Peer {
    async fn receive(&mut self) -> Message {
        self.socket.next().await.unwrap().unwrap()
    }

    async fn command(&mut self, command: &str) -> Value {
        let Message::Text(text) = self.receive().await else {
            panic!("Expected {command} before any more audio")
        };
        let msg: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(msg["command"], command);
        msg
    }

    async fn send(&mut self, msg: Value) {
        self.socket.send(msg.to_string().into()).await.unwrap();
    }

    async fn grant(&mut self, request: &Value, id: u32) {
        self.send(json!({"seq": request["seq"], "success": true, "stream_id": id}))
            .await;
    }

    async fn expect_stop(&mut self, channel: &str, id: u32) {
        let stop = self.command("stop_stream").await;
        assert_eq!(stop["channel"], channel);
        assert_eq!(stop["stream_id"], id);
    }

    fn start(&self, name: &str, frames: Option<usize>) -> Transmission {
        let mut count = 0;
        Target {
            name: name.into(),
            prepared: std::time::Instant::now(),
            commands: Some(self.commands.clone()),
        }
        .start(move |samples| {
            for (i, sample) in samples.iter_mut().enumerate() {
                *sample = 0.4 * (std::f32::consts::TAU * 600.0 * i as f32 / RATE as f32).sin();
            }
            count += 1;
            frames == Some(count)
        })
        .unwrap()
    }

    async fn audio(&mut self, id: u32) -> Vec<u8> {
        let Message::Binary(data) = self.receive().await else {
            panic!("Expected a voice packet")
        };
        assert_eq!(&data[..9], protocol::packet(id, &[]));
        data[9..].to_vec()
    }
}

async fn with_session<F: Future<Output = ()>>(scenario: impl FnOnce(Peer) -> F) {
    let (client, server) = duplex(64 * 1024);
    let client = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
    let socket = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
    let (commands, mut requests) = mpsc::channel(8);
    let login = Login {
        network: "demo".into(),
        username: "central".into(),
        password: "test".into(),
        links: ["A", "B"]
            .map(|name| (name.to_owned(), Arc::new(Mutex::new(Link::Connecting))))
            .into(),
    };
    let server = async {
        let mut peer = Peer { socket, commands };
        let request = peer.command("logon").await;
        assert_eq!(request["username"], "central");
        let channels = request["channels"].as_array().unwrap();
        assert_eq!(channels.len(), 2);
        // Channel events can arrive on either side of the logon response.
        for name in ["A", "B"] {
            assert!(channels.contains(&json!(name)));
            peer.send(json!({"command":"on_channel_status", "channel":name, "status":"online"}))
                .await;
            if name == "A" {
                peer.send(json!({"seq":request["seq"], "success":true}))
                    .await;
            }
        }
        while !login
            .links
            .values()
            .all(|link| matches!(*link.lock(), Link::Online))
        {
            tokio::task::yield_now().await;
        }
        scenario(peer).await;
    };
    timeout(Duration::from_secs(3), async {
        tokio::select! {
            result = serve(client, &login, &mut requests) => panic!("Session ended early: {result:?}"),
            () = server => (),
        }
    })
    .await
    .expect("In-memory Zello session timed out");
}

#[tokio::test(flavor = "current_thread")]
async fn concurrent_starts_are_matched_by_sequence_and_only_granted_audio_is_sent() {
    with_session(|mut peer| async move {
        let a = peer.start("A", Some(3));
        let b = peer.start("B", None);
        let first = peer.command("start_stream").await;
        let second = peer.command("start_stream").await;
        assert_eq!(first["channel"], "A");
        assert_eq!(second["channel"], "B");
        assert_ne!(first["seq"], second["seq"]);
        peer.send(json!({"seq": second["seq"], "error": "busy"}))
            .await;
        peer.grant(&first, 101).await;

        let mut decoder = Decoder::new(RATE as u32, Channels::Mono).unwrap();
        let mut samples = [0.0; FRAME];
        for _ in 0..3 {
            let opus = peer.audio(101).await;
            assert_eq!(
                decoder.decode_float(&opus, &mut samples, false).unwrap(),
                FRAME
            );
            assert!(samples.iter().any(|sample| sample.abs() > 0.1));
        }
        peer.expect_stop("A", 101).await;
        assert!(matches!(a.state(), TxState::Finished));
        assert!(matches!(b.state(), TxState::Failed(_)));
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn two_granted_channels_each_send_audio_and_release_their_own_ptt() {
    with_session(|mut peer| async move {
        let a = peer.start("A", None);
        let b = peer.start("B", None);
        let first = peer.command("start_stream").await;
        let second = peer.command("start_stream").await;
        peer.grant(&first, 41).await;
        peer.grant(&second, 42).await;

        // A tick may occur between grants. Do not assume a packet order.
        let mut heard = [false; 2];
        while !heard.iter().all(|&sent| sent) {
            let Message::Binary(data) = peer.receive().await else {
                panic!("Both outgoing streams must stay open")
            };
            assert!(data.len() > 9);
            match u32::from_be_bytes(data[1..5].try_into().unwrap()) {
                41 => heard[0] = true,
                42 => heard[1] = true,
                _ => panic!("Unexpected stream id"),
            }
        }
        a.cancel();
        b.cancel();
        let mut stopped = Vec::new();
        while stopped.len() < 2 {
            // Frames already in the pipe when the operator released are valid.
            if let Message::Text(text) = peer.receive().await {
                let msg: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(msg["command"], "stop_stream");
                stopped.push((
                    msg["channel"].as_str().unwrap().to_owned(),
                    msg["stream_id"].as_u64().unwrap(),
                ));
            }
        }
        stopped.sort();
        assert_eq!(stopped, [("A".to_owned(), 41), ("B".to_owned(), 42)]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn late_grant_after_ptt_release_never_sends_audio_or_grants_the_next_press() {
    with_session(|mut peer| async move {
        let old = peer.start("A", None);
        let first = peer.command("start_stream").await;
        old.cancel();
        let new = peer.start("A", Some(1));
        let second = peer.command("start_stream").await;
        peer.grant(&first, 41).await;
        peer.expect_stop("A", 41).await;
        assert!(matches!(old.state(), TxState::Cancelled));
        assert!(matches!(new.state(), TxState::Pending));
        peer.grant(&second, 42).await;
        peer.audio(42).await;
        peer.expect_stop("A", 42).await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn expired_grant_does_not_interrupt_another_channel_on_the_same_account() {
    let (client, server) = duplex(64 * 1024);
    let mut socket = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
    let (commands, mut requests) = mpsc::channel(2);
    let mut peer = Peer {
        socket: WebSocketStream::from_raw_socket(server, Role::Server, None).await,
        commands,
    };
    let mut streams = Streams::default();
    let a = peer.start("A", None);
    let b = peer.start("B", None);
    for _ in 0..2 {
        streams
            .begin(&mut socket, requests.recv().await.unwrap())
            .await
            .unwrap();
        peer.command("start_stream").await;
    }
    streams.reply(&mut socket, 1, Ok(Some(41))).await.unwrap();
    streams.outgoing.get_mut(&2).unwrap().deadline = Instant::now();
    streams.tick(&mut socket).await.unwrap();
    peer.audio(41).await;
    assert!(matches!(b.state(), TxState::Failed(_)));
    streams.reply(&mut socket, 2, Ok(Some(42))).await.unwrap();
    peer.expect_stop("B", 42).await;
    streams.tick(&mut socket).await.unwrap();
    peer.audio(41).await;
    assert!(matches!(a.state(), TxState::Live));
}

#[tokio::test(flavor = "current_thread")]
async fn server_interruption_only_affects_the_matching_outgoing_stream() {
    with_session(|mut peer| async move {
        let tx = peer.start("A", None);
        let start = peer.command("start_stream").await;
        peer.grant(&start, 77).await;
        peer.send(json!({"command":"on_stream_stop", "stream_id":76}))
            .await;
        peer.audio(77).await;
        assert!(matches!(tx.state(), TxState::Live));
        peer.send(json!({"command":"on_stream_stop", "stream_id":77}))
            .await;
        while matches!(tx.state(), TxState::Live) {
            tokio::task::yield_now().await;
        }
        assert!(matches!(tx.state(), TxState::Failed(_)));
    })
    .await;
}
