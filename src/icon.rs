use eframe::egui::IconData;

pub fn load() -> Option<IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/ai-term.png")).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_png_decodes_to_256x256_rgba() {
        let icon = super::load().expect("embedded icon should decode");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
