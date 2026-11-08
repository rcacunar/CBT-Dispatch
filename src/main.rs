mod app;
mod audio;
mod layout;
mod model;
mod ptt;
mod storage;

use app::DispatchApp;
use egui::ViewportBuilder;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    if std::env::args().any(|argument| argument == "--reset-roster") {
        match storage::reset_button_roster() {
            Ok(backup) => println!("Configuración creada. Respaldo: {}", backup.display()),
            Err(error) => eprintln!("No se pudo crear la configuración: {error:#}"),
        }
        return Ok(());
    }

    let native_options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("CBT Dispatch")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 600.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "CBT Dispatch",
        native_options,
        Box::new(|cc| Ok(Box::new(DispatchApp::new(cc)))),
    )
}
