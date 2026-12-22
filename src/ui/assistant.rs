use crate::{config::Config, protocol::Backend};
use eframe::egui::{self, Color32, RichText, Ui};

#[derive(Default)]
pub struct Assistant {
    pub prompt: String,
    pub question: String,
    pub source: String,
    pub reply: String,
    pub error: Option<String>,
    pub busy: bool,
    pub canceling: bool,
    pub command: Option<String>,
}

pub enum Action {
    Ask,
    Cancel,
    Settings,
    Run,
    Insert,
}

impl Assistant {
    pub fn show(&mut self, ui: &mut Ui, config: &mut Config, bracketed: bool) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.heading("Assistant");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if settings_button(ui).clicked() {
                    action = Some(Action::Settings);
                }
            });
        });
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("active-profile")
                .selected_text(&config.active)
                .width((ui.available_width() - 75.).clamp(110., 220.))
                .show_ui(ui, |ui| {
                    for p in &config.profiles {
                        ui.selectable_value(&mut config.active, p.name.clone(), &p.name);
                    }
                });
            let profile = config.profiles.iter().find(|p| p.name == config.active)?;
            let (badge, color) = match &profile.backend {
                Backend::Cli(_) => ("CLI", Color32::from_rgb(203, 160, 255)),
                Backend::GenAi(p) if p.is_local => ("Local", Color32::from_rgb(129, 219, 164)),
                Backend::GenAi(_) => ("Cloud", Color32::from_rgb(255, 180, 103)),
            };
            egui::Frame::new()
                .fill(color.gamma_multiply(0.16))
                .inner_margin(egui::Margin::symmetric(8, 3))
                .corner_radius(8)
                .show(ui, |ui| {
                    ui.label(RichText::new(badge).color(color).small().strong())
                });
            Some(())
        });
        ui.separator();

        egui::Panel::bottom("composer")
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(5.);
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut self.prompt)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Ask about the terminal…"),
                );
                let submit = edit.has_focus()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
                ui.horizontal(|ui| {
                    let ready = !self.busy && !self.prompt.trim().is_empty();
                    if (ready && submit)
                        || ui.add_enabled(ready, egui::Button::new("Send")).clicked()
                    {
                        action = Some(Action::Ask);
                    }
                    if self.busy {
                        ui.spinner();
                        if ui
                            .add_enabled(!self.canceling, egui::Button::new("Cancel"))
                            .clicked()
                        {
                            action = Some(Action::Cancel);
                        }
                    }
                });
            });

        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            if !self.question.is_empty() {
                ui.label(RichText::new(&self.question).strong());
                ui.small(&self.source);
                ui.add_space(6.);
            }
            if !self.reply.is_empty() { ui.add(egui::Label::new(&self.reply).wrap().selectable(true)); }
            if let Some(err) = &self.error {
                ui.colored_label(Color32::from_rgb(255, 156, 142), err);
            }
            if let Some(command) = &self.command {
                ui.separator();
                ui.label("Proposed command");
                ui.monospace(command);
                ui.horizontal(|ui| {
                    if ui.button("Run").clicked_by(egui::PointerButton::Primary) { action = Some(Action::Run); }
                    if ui.add_enabled(!command.contains('\n') || bracketed, egui::Button::new("Insert"))
                        .on_disabled_hover_text("This shell needs bracketed paste to insert multiple lines for editing")
                        .clicked_by(egui::PointerButton::Primary) { action = Some(Action::Insert); }
                });
            }
        });
        action
    }
}

// Paint the gear so its appearance is independent of installed symbol fonts.
fn settings_button(ui: &mut Ui) -> egui::Response {
    let response = ui.add(egui::Button::new("").min_size(egui::vec2(26., 20.)));
    let center = response.rect.center();
    let stroke = ui.style().interact(&response).fg_stroke;
    let outline = (0..32)
        .map(|i| {
            let radius = if matches!(i % 4, 1 | 2) { 7.5 } else { 5.5 };
            center + egui::Vec2::angled(std::f32::consts::TAU * i as f32 / 32.) * radius
        })
        .collect();
    ui.painter().add(egui::Shape::closed_line(outline, stroke));
    ui.painter().circle_stroke(center, 2.4, stroke);
    response.on_hover_text("Profile settings")
}

// Offer only a complete fenced block. Preserve shell quoting, indentation and line breaks.
pub fn first_command(reply: &str) -> Option<String> {
    let mut lines = reply.lines();
    let opening = lines
        .find(|line| line.trim_start().starts_with("```"))?
        .trim_start();
    let fence = &opening[..opening.bytes().take_while(|&b| b == b'`').count()];
    let mut body = Vec::new();
    for line in lines {
        let marker = line.trim();
        if marker.len() >= fence.len() && marker.bytes().all(|b| b == b'`') {
            let cmd = body.join("\n");
            let cmd = cmd.trim_matches('\n');
            return (!cmd.trim().is_empty() && cmd.chars().all(|c| !c.is_control() || c == '\n'))
                .then(|| cmd.to_owned());
        }
        body.push(line);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extracts_only_the_first_complete_fenced_command() {
        let reply = "First:\n```sh\nprintf '%s' 'two words'\n```\nOr:\n```\npwd\n```";
        assert_eq!(
            first_command(reply).as_deref(),
            Some("printf '%s' 'two words'")
        );
        assert_eq!(first_command("plain text"), None);
        assert_eq!(first_command("```bash\npwd"), None);
        assert_eq!(first_command("```sh\nx\x1b[201~\n```"), None);
    }
}
