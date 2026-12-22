use crate::{config::Config, protocol::Backend, theme};
use eframe::egui::{self, Button, Color32, Label, RichText, Ui};

#[derive(Default)]
pub struct Assistant {
    pub prompt: String,
    history: Vec<Turn>,
    current: Option<Turn>,
    pub canceling: bool,
    pub notice: Option<String>,
}

#[derive(Default)]
struct Turn {
    question: String,
    profile: String,
    reply: String,
    error: Option<String>,
    command: Option<String>,
}

impl Turn {
    fn show(&self, ui: &mut Ui) {
        ui.label(RichText::new(&self.question).strong());
        ui.label(RichText::new(&self.profile).small().color(theme::ACCENT));
        if !self.reply.is_empty() {
            ui.add_space(6.);
            ui.add(egui::Label::new(&self.reply).wrap().selectable(true));
        }
        if let Some(err) = &self.error {
            ui.colored_label(Color32::from_rgb(255, 156, 142), err);
        }
        if let Some(command) = &self.command {
            ui.label("Proposed command");
            ui.monospace(command);
        }
    }
}

pub enum Action {
    Ask,
    Cancel,
    Settings,
    Run,
    Insert,
}

impl Assistant {
    pub fn start(&mut self, question: String, profile: String) {
        self.prompt.clear();
        self.notice = None;
        self.current = Some(Turn {
            question,
            profile,
            ..Default::default()
        });
    }

    pub fn push_token(&mut self, text: &str) {
        if let Some(turn) = &mut self.current {
            turn.reply.push_str(text);
        }
    }

    pub fn finish(&mut self, error: Option<String>) {
        if let Some(mut turn) = self.current.take() {
            turn.error = error.or_else(|| self.canceling.then(|| "Canceled".into()));
            if turn.error.is_none() {
                turn.command = first_command(&turn.reply);
            }
            self.history.push(turn);
        }
        self.canceling = false;
    }

    pub fn latest_command(&self) -> Option<&str> {
        self.history.last()?.command.as_deref()
    }

    pub fn show(&mut self, ui: &mut Ui, config: &mut Config, bracketed: bool) -> Option<Action> {
        let mut action = None;
        let busy = self.current.is_some();
        ui.horizontal(|ui| {
            ui.heading(
                RichText::new("AI ASSISTANT")
                    .size(15.)
                    .strong()
                    .extra_letter_spacing(1.),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if settings_button(ui).clicked() {
                    action = Some(Action::Settings);
                }
                if ui.add_enabled(!busy, egui::Button::new("Clear")).clicked() {
                    *self = Self::default();
                }
            });
        });
        ui.add_space(5.);
        egui::ComboBox::from_id_salt("active-profile")
            .selected_text(RichText::new(&config.active).color(theme::ACCENT))
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for p in &config.profiles {
                    ui.selectable_value(&mut config.active, p.name.clone(), &p.name);
                }
            });
        if let Some(profile) = config.profiles.iter().find(|p| p.name == config.active) {
            let detail = match &profile.backend {
                Backend::Cli(cli) => &cli.command,
                Backend::GenAi(g) => &g.model,
            };
            ui.add(
                Label::new(
                    RichText::new(detail)
                        .small()
                        .family(egui::FontFamily::Monospace)
                        .color(theme::MUTED),
                )
                .truncate(),
            );
        }
        ui.separator();

        egui::Panel::bottom("composer")
            .default_size(112.)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::CHROME)
                    .stroke((1., theme::BORDER))
                    .corner_radius(8)
                    .inner_margin(8),
            )
            .show(ui, |ui| {
                let edit = egui::ScrollArea::vertical()
                    .id_salt("prompt")
                    .max_height(ui.text_style_height(&egui::TextStyle::Body) * 3. + 8.)
                    .min_scrolled_height(0.)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.prompt)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .margin(4)
                                .hint_text("Ask AI about this session…"),
                        )
                    })
                    .inner;
                let submit = ui.is_enabled()
                    && edit.has_focus()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ready = !busy && !self.prompt.trim().is_empty();
                        let send = action_button("Send").fill(theme::ACCENT_FILL);
                        if ui.add_enabled(ready, send).clicked() || (ready && submit) {
                            action = Some(Action::Ask);
                        }
                        if busy {
                            ui.spinner();
                            if ui
                                .add_enabled(!self.canceling, action_button("Cancel"))
                                .clicked()
                            {
                                action = Some(Action::Cancel);
                            }
                        }
                    })
                });
            });

        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for (index, turn) in self.history.iter().chain(&self.current).enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    turn.show(ui);
                    if index + 1 == self.history.len()
                        && let Some(command) = &turn.command
                    {
                        ui.horizontal(|ui| {
                            if ui
                                .add(action_button("Run"))
                                .clicked_by(egui::PointerButton::Primary)
                            {
                                action = Some(Action::Run);
                            }
                            let can_insert = !command.contains('\n') || bracketed;
                            if ui
                                .add_enabled(can_insert, action_button("Insert"))
                                .on_disabled_hover_text(
                                    "Enable bracketed paste to insert multiple lines for editing",
                                )
                                .clicked_by(egui::PointerButton::Primary)
                            {
                                action = Some(Action::Insert);
                            }
                        });
                    }
                }
                if let Some(notice) = &self.notice {
                    ui.colored_label(Color32::from_rgb(255, 156, 142), notice);
                }
            });
        action
    }
}

fn action_button(label: &str) -> Button<'_> {
    Button::new(label).min_size(egui::vec2(52., 24.))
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
    fn finished_turns_keep_their_own_answers_and_only_the_latest_offers_actions() {
        let mut assistant = Assistant::default();
        assistant.start("first".into(), "local".into());
        assistant.push_token("```sh\npwd\n```");
        assistant.finish(None);
        assistant.start("second".into(), "codex".into());
        assistant.push_token("partial");
        assert_eq!(assistant.latest_command(), Some("pwd"));
        assistant.canceling = true;
        assistant.finish(None);
        assert_eq!(assistant.latest_command(), None);
        assistant.start("third".into(), "codex".into());
        assistant.finish(Some("offline".into()));

        assert_eq!(assistant.history.len(), 3);
        assert_eq!(assistant.history[0].question, "first");
        assert_eq!(assistant.history[0].profile, "local");
        assert_eq!(assistant.history[0].command.as_deref(), Some("pwd"));
        assert_eq!(assistant.history[1].reply, "partial");
        assert_eq!(assistant.history[1].error.as_deref(), Some("Canceled"));
        assert_eq!(assistant.history[2].error.as_deref(), Some("offline"));
        assert!(assistant.current.is_none());
    }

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
