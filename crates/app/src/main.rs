mod app;
mod block_models;
mod mesher;
mod models;
mod palette;
mod renderer;
mod theme;
mod views;

use baritone_orchestrator_core::AppCore;

fn main() -> eframe::Result<()> {
    let core = match AppCore::open() {
        Ok(core) => core,
        Err(err) => {
            eprintln!("[app] não consegui abrir o núcleo do app: {err}");
            std::process::exit(1);
        }
    };

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 640.0])
            .with_title("Baritone Orchestrator")
            .with_decorations(false)
            .with_app_id("dev.baritone.orchestrator"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Baritone Orchestrator",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, core)))),
    )
}
