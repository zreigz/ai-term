use crate::{config::Config, theme};
use eframe::egui::{self, Button, Color32, Frame, Label, RichText, Ui};
use std::ops::Range;

const ERROR: Color32 = Color32::from_rgb(255, 156, 142);

#[derive(Default)]
pub struct Assistant {
    pub prompt: String,
    focus_prompt: bool,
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
    command: Option<ProposedCommand>,
}

struct ProposedCommand {
    text: String,
    block: Range<usize>,
}

impl Turn {
    fn show(&self, ui: &mut Ui) {
        ui.add(Label::new(RichText::new(&self.question).strong()).wrap());
        ui.label(RichText::new(&self.profile).small().color(theme::ACCENT));
        let prose = |ui: &mut Ui, text: &str| {
            let text = text.trim_matches(['\r', '\n']);
            if !text.is_empty() {
                ui.add(Label::new(text).wrap().selectable(true));
            }
        };
        if let Some(command) = &self.command {
            prose(ui, &self.reply[..command.block.start]);
            Frame::new()
                .fill(theme::CHROME)
                .stroke((1., theme::BORDER))
                .corner_radius(5)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new("Proposed command")
                            .small()
                            .color(theme::ACCENT),
                    );
                    ui.add(
                        Label::new(RichText::new(&command.text).monospace())
                            .wrap()
                            .selectable(true),
                    );
                });
            prose(ui, &self.reply[command.block.end..]);
        } else {
            prose(ui, &self.reply);
        }
        if let Some(err) = &self.error {
            ui.colored_label(ERROR, err);
        }
    }
}

pub enum Action {
    Ask,
    Cancel,
    Settings,
    Discuss(usize),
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
        Some(&self.history.last()?.command.as_ref()?.text)
    }

    pub fn terminal_suggestion(&self) -> Option<&str> {
        if self.current.is_some() {
            None
        } else {
            self.latest_command()
        }
    }

    pub fn discuss(&mut self, index: usize) {
        let Some(turn) = self.history.get(index) else {
            return;
        };
        self.prompt = if let Some(command) = &turn.command {
            format!("What does this command do?\n\n{}", command.text)
        } else if let Some(error) = &turn.error {
            format!("What should I try after this error?\n\n{error}")
        } else {
            format!(
                "Can you explain your reply to “{}” in more detail?\n\n{}",
                turn.question, turn.reply
            )
        };
        self.focus_prompt = true;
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
                if std::mem::take(&mut self.focus_prompt) {
                    edit.request_focus();
                }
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
                    Frame::new()
                        .fill(theme::SURFACE)
                        .stroke((1., theme::BORDER))
                        .corner_radius(8)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            turn.show(ui);
                            if index < self.history.len() {
                                ui.horizontal_wrapped(|ui| {
                                    if index + 1 == self.history.len()
                                        && let Some(command) = &turn.command
                                        && let Some(clicked) =
                                            command_buttons(ui, &command.text, bracketed)
                                    {
                                        action = Some(clicked);
                                    }
                                    if ui.add(action_button("Discuss")).clicked() {
                                        action = Some(Action::Discuss(index));
                                    }
                                });
                            }
                        });
                }
                if let Some(notice) = &self.notice {
                    ui.colored_label(ERROR, notice);
                }
            });
        action
    }
}

pub(super) fn command_buttons(ui: &mut Ui, command: &str, bracketed: bool) -> Option<Action> {
    let run = ui.add(action_button("Run").fill(theme::ACCENT_FILL));
    let insert = ui
        .add_enabled(
            !command.contains('\n') || bracketed,
            action_button("Insert"),
        )
        .on_disabled_hover_text("Enable bracketed paste to insert multiple lines for editing");
    if run.clicked_by(egui::PointerButton::Primary) {
        Some(Action::Run)
    } else if insert.clicked_by(egui::PointerButton::Primary) {
        Some(Action::Insert)
    } else {
        None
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
fn first_command(reply: &str) -> Option<ProposedCommand> {
    let mut offset = 0;
    let mut lines = reply.split_inclusive('\n').map(|line| {
        let start = offset;
        offset += line.len();
        (start, line)
    });
    let (start, opening) = lines.find(|(_, line)| line.trim_start().starts_with("```"))?;
    let body_start = start + opening.len();
    let opening = opening.trim_start();
    let fence = &opening[..opening.bytes().take_while(|&b| b == b'`').count()];
    for (pos, line) in lines {
        let marker = line.trim();
        if marker.len() >= fence.len() && marker.bytes().all(|b| b == b'`') {
            let body = reply[body_start..pos].replace("\r\n", "\n");
            let cmd = body.trim_matches('\n');
            return (!cmd.trim().is_empty() && cmd.chars().all(|c| !c.is_control() || c == '\n'))
                .then(|| ProposedCommand {
                    text: cmd.to_owned(),
                    block: start..pos + line.len(),
                });
        }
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
        assert_eq!(assistant.terminal_suggestion(), Some("pwd"));
        assistant.start("second".into(), "codex".into());
        assistant.push_token("partial");
        assert_eq!(assistant.latest_command(), Some("pwd"));
        assert_eq!(assistant.terminal_suggestion(), None);
        assistant.canceling = true;
        assistant.finish(None);
        assert_eq!(assistant.latest_command(), None);
        assistant.start("third".into(), "codex".into());
        assistant.finish(Some("offline".into()));

        assert_eq!(assistant.history.len(), 3);
        assert_eq!(assistant.history[0].question, "first");
        assert_eq!(assistant.history[0].profile, "local");
        assert_eq!(assistant.history[0].command.as_ref().unwrap().text, "pwd");
        assert_eq!(assistant.history[1].reply, "partial");
        assert_eq!(assistant.history[1].error.as_deref(), Some("Canceled"));
        assert_eq!(assistant.history[2].error.as_deref(), Some("offline"));
        assert!(assistant.current.is_none());
    }

    #[test]
    fn extracts_only_the_first_complete_fenced_command() {
        let reply = "First:\r\n```sh\r\nprintf '%s' 'two words'\r\n```\r\nOr:\n```\npwd\n```";
        let command = first_command(reply).unwrap();
        assert_eq!(command.text, "printf '%s' 'two words'");
        assert_eq!(&reply[..command.block.start], "First:\r\n");
        assert_eq!(&reply[command.block.end..], "Or:\n```\npwd\n```");
        assert!(first_command("plain text").is_none());
        assert!(first_command("```bash\npwd").is_none());
        assert!(first_command("```sh\nx\x1b[201~\n```").is_none());
    }
}
