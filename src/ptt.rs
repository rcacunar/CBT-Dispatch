//! Physical, momentary PTT input, independent of egui's widget capture.
//!
//! Call `update` with the same fixed-size button rectangle on every dispatch
//! frame. Call `cancel` when leaving that screen, cutting transmission, or when
//! opening audio fails. A cancelled gesture must be released before trying again.

use egui::{Context, Event, PointerButton, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase};

#[derive(Clone, Copy, Debug)]
enum Press {
    Mouse,
    Touch {
        device: TouchDeviceId,
        id: TouchId,
        pos: Pos2,
        pointer_backed: bool,
    },
}

#[derive(Default)]
pub struct HoldToTalk {
    press: Option<Press>,
    blocked_until_release: bool,
    last_frame: Option<u64>,
}

impl HoldToTalk {
    /// Forget the current press without allowing a held gesture to restart TX.
    pub fn cancel(&mut self) {
        self.press = None;
        self.blocked_until_release = true;
    }

    /// Whether the original mouse button/finger is still held inside `rect`.
    ///
    /// Native touch IDs take precedence over the mouse events emulated by egui's
    /// backend. In particular, a second finger cannot take over an active PTT.
    /// Touch force is deliberately ignored: many panels report `None` or zero
    /// even while firmly held; Start/End/Cancel describe physical contact.
    pub fn update(&mut self, ctx: &Context, rect: Rect, enabled: bool) -> bool {
        let frame = ctx.cumulative_frame_nr();
        let new_frame = self.last_frame != Some(frame);
        self.last_frame = Some(frame);

        ctx.input(|input| {
            let focused = input.focused
                && !input
                    .events
                    .iter()
                    .any(|event| matches!(event, Event::WindowFocused(false)));
            let all_released = !input.pointer.primary_down() && !input.any_touches();

            if !enabled || !focused {
                self.cancel();
                return false;
            }
            if self.blocked_until_release {
                if all_released {
                    self.blocked_until_release = false;
                }
                return false;
            }

            // egui may repeat a layout pass with the same input. Do not replay
            // a Start event, especially after the caller cancelled a failed TX.
            if new_frame {
                let touch_events = input
                    .events
                    .iter()
                    .any(|event| matches!(event, Event::Touch { .. }));
                if touch_events && matches!(self.press, Some(Press::Mouse)) {
                    self.cancel();
                }

                for event in &input.events {
                    if self.blocked_until_release {
                        break;
                    }
                    match *event {
                        Event::Touch {
                            device_id,
                            id,
                            phase,
                            pos,
                            ..
                        } => match self.press {
                            None if phase == TouchPhase::Start => {
                                if rect.contains(pos) {
                                    self.press = Some(Press::Touch {
                                        device: device_id,
                                        id,
                                        pos,
                                        pointer_backed: input.pointer.primary_down(),
                                    });
                                } else {
                                    // An existing finger elsewhere must not hand
                                    // control to a later, unrelated contact.
                                    self.cancel();
                                }
                            }
                            Some(Press::Touch {
                                device,
                                id: owner,
                                pointer_backed,
                                ..
                            }) if device == device_id && owner == id => match phase {
                                TouchPhase::End | TouchPhase::Cancel => self.cancel(),
                                TouchPhase::Move | TouchPhase::Start => {
                                    if rect.contains(pos) {
                                        self.press = Some(Press::Touch {
                                            device,
                                            id,
                                            pos,
                                            pointer_backed,
                                        });
                                    } else {
                                        self.cancel();
                                    }
                                }
                            },
                            _ => {}
                        },
                        Event::PointerButton {
                            button: PointerButton::Primary,
                            pressed: false,
                            ..
                        } if matches!(
                            self.press,
                            Some(Press::Touch {
                                pointer_backed: true,
                                ..
                            })
                        ) =>
                        {
                            self.cancel()
                        }
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            ..
                        } if !touch_events && !matches!(self.press, Some(Press::Touch { .. })) => {
                            if pressed && self.press.is_none() && rect.contains(pos) {
                                self.press = Some(Press::Mouse);
                            } else if !pressed && matches!(self.press, Some(Press::Mouse)) {
                                self.cancel();
                            }
                        }
                        Event::PointerMoved(pos) if matches!(self.press, Some(Press::Mouse)) => {
                            if !rect.contains(pos) {
                                self.cancel();
                            }
                        }
                        Event::PointerGone => self.cancel(),
                        _ => {}
                    }
                }
            }

            let held = match self.press {
                Some(Press::Mouse) => {
                    input.pointer.primary_down()
                        && input
                            .pointer
                            .hover_pos()
                            .is_some_and(|pos| rect.contains(pos))
                }
                Some(Press::Touch {
                    pos,
                    pointer_backed,
                    ..
                }) => {
                    input.any_touches()
                        && (!pointer_backed || input.pointer.primary_down())
                        && rect.contains(pos)
                }
                None => false,
            };
            if self.press.is_some() && !held {
                self.cancel();
            }
            if self.blocked_until_release && all_released {
                self.blocked_until_release = false;
            }
            held
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, RawInput, pos2, vec2};

    fn rect() -> Rect {
        Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, 60.0))
    }

    fn mouse(pressed: bool) -> Event {
        Event::PointerButton {
            pos: rect().center(),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(id),
            phase,
            pos,
            force: None,
        }
    }

    fn frame(
        ctx: &Context,
        hold: &mut HoldToTalk,
        events: Vec<Event>,
        enabled: bool,
        focused: bool,
    ) -> bool {
        let mut held = false;
        let _ = ctx.run_ui(
            RawInput {
                events,
                focused,
                ..Default::default()
            },
            |ui| held = hold.update(ui.ctx(), rect(), enabled),
        );
        held
    }

    #[test]
    fn mouse_remains_held_for_ten_frames_until_release() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
        for _ in 0..10 {
            assert!(frame(&ctx, &mut hold, vec![], true, true));
        }
        assert!(!frame(&ctx, &mut hold, vec![mouse(false)], true, true));
        assert!(!frame(&ctx, &mut hold, vec![], true, true));
    }

    #[test]
    fn mouse_exit_does_not_restart_until_a_new_press() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![Event::PointerMoved(pos2(1.0, 1.0))],
            true,
            true,
        ));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![Event::PointerMoved(rect().center())],
            true,
            true,
        ));
        assert!(!frame(&ctx, &mut hold, vec![mouse(false)], true, true));
        assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
    }

    #[test]
    fn touch_uses_contact_identity_and_ignores_other_fingers() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        let center = rect().center();
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Start, center), mouse(true)],
            true,
            true,
        ));
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(2, TouchPhase::Start, pos2(1.0, 1.0))],
            true,
            true,
        ));
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Move, center + vec2(5.0, 0.0))],
            true,
            true,
        ));
        assert!(frame(&ctx, &mut hold, vec![], true, true));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::End, center), mouse(false)],
            true,
            true,
        ));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![touch(2, TouchPhase::Move, center)],
            true,
            true,
        ));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![touch(2, TouchPhase::End, center)],
            true,
            true,
        ));
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(3, TouchPhase::Start, center)],
            true,
            true,
        ));
    }

    #[test]
    fn touch_exit_and_reentry_require_release() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Start, rect().center())],
            true,
            true,
        ));
        for pos in [pos2(1.0, 1.0), rect().center()] {
            assert!(!frame(
                &ctx,
                &mut hold,
                vec![touch(1, TouchPhase::Move, pos)],
                true,
                true,
            ));
        }
    }

    #[test]
    fn touch_cancel_cannot_be_continued_by_another_finger() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        let center = rect().center();
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Start, center)],
            true,
            true,
        ));
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(2, TouchPhase::Start, center)],
            true,
            true,
        ));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Cancel, center)],
            true,
            true,
        ));
        assert!(!frame(&ctx, &mut hold, vec![], true, true));
    }

    #[test]
    fn focus_loss_release_and_new_press_are_required() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
        assert!(!frame(&ctx, &mut hold, vec![], true, false));
        assert!(!frame(&ctx, &mut hold, vec![], true, true));
        assert!(!frame(&ctx, &mut hold, vec![mouse(false)], true, true));
        assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
    }

    #[test]
    fn disable_or_explicit_cancel_does_not_rekey_a_held_mouse() {
        for explicitly_cancel in [false, true] {
            let ctx = Context::default();
            let mut hold = HoldToTalk::default();
            assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
            if explicitly_cancel {
                hold.cancel();
            } else {
                assert!(!frame(&ctx, &mut hold, vec![], false, true));
            }
            assert!(!frame(&ctx, &mut hold, vec![], true, true));
            assert!(!frame(&ctx, &mut hold, vec![mouse(false)], true, true));
            assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
        }
    }

    #[test]
    fn pointer_gone_stops_even_if_backend_button_remains_down() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        assert!(frame(&ctx, &mut hold, vec![mouse(true)], true, true));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![Event::PointerGone],
            true,
            true
        ));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![Event::PointerMoved(rect().center())],
            true,
            true,
        ));
    }

    #[test]
    fn a_press_outside_the_button_cannot_be_dragged_into_ptt() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![Event::PointerButton {
                pos: pos2(1.0, 1.0),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            true,
            true,
        ));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![Event::PointerMoved(rect().center())],
            true,
            true,
        ));
    }

    #[test]
    fn cancelled_start_is_not_replayed_in_a_second_layout_pass() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        let mut passes = 0;
        let _ = ctx.run_ui(
            RawInput {
                events: vec![mouse(true)],
                focused: true,
                ..Default::default()
            },
            |ui| {
                passes += 1;
                if passes == 1 {
                    assert!(hold.update(ui.ctx(), rect(), true));
                    hold.cancel(); // For example, the COM port could not open.
                    assert!(!hold.update(ui.ctx(), rect(), true));
                    ui.ctx().request_discard("Test repeated PTT layout");
                } else {
                    assert!(!hold.update(ui.ctx(), rect(), true));
                }
            },
        );
        assert_eq!(passes, 2);
        assert!(!frame(&ctx, &mut hold, vec![], true, true));
    }

    #[test]
    fn touch_releases_if_emulated_pointer_pressure_is_lost() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Start, rect().center()), mouse(true)],
            true,
            true,
        ));
        // A backend can deliver pointer release before its native touch End.
        assert!(!frame(&ctx, &mut hold, vec![mouse(false)], true, true));
        assert!(!frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Move, rect().center())],
            true,
            true,
        ));
    }

    #[test]
    fn ending_a_second_touch_does_not_release_the_owner() {
        let ctx = Context::default();
        let mut hold = HoldToTalk::default();
        let center = rect().center();
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(1, TouchPhase::Start, center)],
            true,
            true,
        ));
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(2, TouchPhase::Start, center)],
            true,
            true,
        ));
        assert!(frame(
            &ctx,
            &mut hold,
            vec![touch(2, TouchPhase::End, center)],
            true,
            true,
        ));
        assert!(frame(&ctx, &mut hold, vec![], true, true));
    }
}
