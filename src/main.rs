mod ai;
mod app;
mod config;
mod protocol;
mod pty;
mod tabs;
mod term;
mod ui;

use eframe::egui;
use tokio::runtime::Builder;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Builder::new_multi_thread().enable_all().build()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!(
                "ai-term v",
                env!("CARGO_PKG_VERSION"),
                " • Rust-Powered AI Terminal"
            ))
            .with_inner_size([1160., 720.])
            .with_min_inner_size([680., 420.]),
        ..Default::default()
    };
    eframe::run_native(
        "ai-term",
        options,
        Box::new(|cc| {
            ui::theme::apply(&cc.egui_ctx);
            Ok(Box::new(app::App::new(
                runtime.handle().clone(),
                cc.egui_ctx.clone(),
            )))
        }),
    )?;
    Ok(())
}
