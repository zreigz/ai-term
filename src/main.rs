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

mod theme {
    use eframe::egui::{Color32, Visuals};

    pub const CHROME: Color32 = Color32::from_rgb(11, 16, 28);
    pub const PANEL: Color32 = Color32::from_rgb(17, 24, 39);
    pub const SURFACE: Color32 = Color32::from_rgb(27, 37, 56);
    pub const BORDER: Color32 = Color32::from_rgb(53, 67, 90);
    pub const TEXT: Color32 = Color32::from_rgb(219, 224, 229);
    pub const MUTED: Color32 = Color32::from_rgb(161, 175, 197);
    pub const ACCENT: Color32 = Color32::from_rgb(177, 184, 255);
    pub const ACCENT_FILL: Color32 = Color32::from_rgb(51, 60, 109);

    pub fn visuals() -> Visuals {
        let mut visuals = Visuals::dark();
        visuals.window_fill = PANEL;
        visuals.window_stroke.color = BORDER;
        visuals.panel_fill = CHROME;
        visuals.extreme_bg_color = CHROME;
        visuals.weak_text_color = Some(MUTED);
        visuals.widgets.noninteractive.fg_stroke.color = TEXT;
        visuals.widgets.noninteractive.bg_stroke.color = BORDER;
        visuals.widgets.inactive.weak_bg_fill = SURFACE;
        visuals.widgets.hovered.weak_bg_fill = BORDER;
        visuals.widgets.active.weak_bg_fill = ACCENT_FILL;
        visuals.widgets.open.weak_bg_fill = ACCENT_FILL;
        visuals.selection.bg_fill = ACCENT_FILL;
        visuals.selection.stroke.color = ACCENT;
        visuals
    }
}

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
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx.set_visuals(theme::visuals());
            Ok(Box::new(app::App::new(
                runtime.handle().clone(),
                cc.egui_ctx.clone(),
            )))
        }),
    )?;
    Ok(())
}
