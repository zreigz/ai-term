mod ai;
mod app;
mod config;
mod protocol;
mod pty;
mod term;
mod ui;

use eframe::egui;
use tokio::runtime::Builder;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Builder::new_multi_thread().enable_all().build()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ai-term")
            .with_inner_size([1160., 720.])
            .with_min_inner_size([680., 420.]),
        ..Default::default()
    };
    eframe::run_native(
        "ai-term",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            let session = pty::start(cc.egui_ctx.clone());
            Ok(Box::new(app::App::new(
                session,
                runtime.handle().clone(),
                cc.egui_ctx.clone(),
            )))
        }),
    )?;
    Ok(())
}
