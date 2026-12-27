use crate::{config::Config, ui::theme};
use eframe::egui::{self, Button, Frame, Label, RichText, TextStyle, Ui};
use std::ops::Range;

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
    kind: TurnKind,
    question: String,
    profile: String,
    reply: String,
    error: Option<String>,
    command: Option<ProposedCommand>,
    dismissed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TurnKind {
    #[default]
    Ask,
    Suggest,
}

struct ProposedCommand {
    text: String,
    block: Range<usize>,
    explanation: Option<String>,
}

#[derive(Clone, Copy)]
pub struct TerminalSuggestion<'a> {
    pub index: usize,
    pub kind: TurnKind,
    pub command: &'a str,
    pub explanation: Option<&'a str>,
}

impl Turn {
    fn show(&self, ui: &mut Ui, actions: impl FnOnce(&mut Ui)) {
        let title = match self.kind {
            TurnKind::Ask => &self.question,
            TurnKind::Suggest => "AI suggestion",
        };
        theme::bold_heading(ui, RichText::new(title).size(16.));
        ui.label(
            RichText::new(&self.profile)
                .small()
                .color(theme::TEXT_MUTED),
        );
        if let Some(command) = &self.command {
            prose(ui, &self.reply[..command.block.start]);
            ui.label(
                RichText::new("Proposed command")
                    .small()
                    .color(theme::ACCENT_AI),
            );
            code_block(ui, &command.text);
            actions(ui);
            reply_text(ui, &self.reply[command.block.end..]);
        } else {
            reply_text(ui, &self.reply);
            if let Some(err) = &self.error {
                ui.colored_label(theme::STATUS_ERR, err);
            }
            actions(ui);
        }
    }
}

fn prose(ui: &mut Ui, text: &str) {
    let text = text.trim_matches(['\r', '\n']);
    if !text.is_empty() {
        ui.add(Label::new(text).wrap().selectable(true));
    }
}

fn reply_text(ui: &mut Ui, mut text: &str) {
    while let Some(fence) = first_fence(text) {
        prose(ui, &text[..fence.block.start]);
        code_block(ui, text[fence.body].trim_end_matches(['\r', '\n']));
        text = &text[fence.block.end..];
    }
    prose(ui, text);
}

fn code_block(ui: &mut Ui, code: &str) {
    let mut job = egui::text::LayoutJob::default();
    let font = TextStyle::Monospace.resolve(ui.style());
    for line in code.split_inclusive('\n') {
        let color = match line.trim_start().as_bytes().first() {
            Some(b'+') => theme::STATUS_OK,
            Some(b'-') => theme::STATUS_ERR,
            _ => theme::TEXT_PRIMARY,
        };
        job.append(line, 0., egui::TextFormat::simple(font.clone(), color));
    }
    Frame::new()
        .fill(theme::BG_TERMINAL)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(Label::new(job).wrap().selectable(true));
        });
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Ask,
    Suggest,
    Cancel,
    Settings,
    Discuss(usize),
    Run,
    Insert,
    Dismiss,
}

impl Assistant {
    pub fn start(&mut self, kind: TurnKind, question: String, profile: String) {
        if kind == TurnKind::Ask {
            self.prompt.clear();
        }
        self.notice = None;
        self.current = Some(Turn {
            kind,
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
        let turn = self.history.last().filter(|turn| !turn.dismissed)?;
        Some(&turn.command.as_ref()?.text)
    }

    pub fn is_idle(&self) -> bool {
        self.current.is_none()
    }

    pub fn terminal_suggestion(&self) -> Option<TerminalSuggestion<'_>> {
        let turn = self.history.last()?;
        if !self.is_idle() || turn.dismissed {
            return None;
        }
        let command = turn.command.as_ref()?;
        Some(TerminalSuggestion {
            index: self.history.len() - 1,
            kind: turn.kind,
            command: &command.text,
            explanation: command.explanation.as_deref(),
        })
    }

    pub fn dismiss(&mut self) {
        if let Some(turn) = self.history.last_mut() {
            turn.dismissed = true;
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
        self.focus_composer();
    }

    pub fn focus_composer(&mut self) {
        self.focus_prompt = true;
    }

    fn turn_actions(&self, ui: &mut Ui, index: usize, bracketed: bool) -> Option<Action> {
        let turn = self.history.get(index)?;
        ui.horizontal_wrapped(|ui| {
            let mut action = None;
            if index + 1 == self.history.len()
                && let Some(command) = &turn.command
            {
                if !turn.dismissed {
                    action = command_buttons(ui, &command.text, bracketed);
                }
                if ui.add(action_button("Copy")).clicked() {
                    ui.ctx().copy_text(command.text.clone());
                }
            }
            if ui.add(action_button("Discuss")).clicked() {
                action = Some(Action::Discuss(index));
            }
            action
        })
        .inner
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        config: Option<&mut Config>,
        bracketed: bool,
    ) -> Option<Action> {
        let mut action = None;
        let busy = self.current.is_some();
        let loaded = config.is_some();
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(egui::vec2(3., 16.), egui::Sense::hover());
            ui.painter().rect_filled(mark, 2, theme::ACCENT_AI);
            theme::bold_heading(
                ui,
                RichText::new("AI ASSISTANT")
                    .size(15.)
                    .extra_letter_spacing(1.),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().button_padding = egui::vec2(6., 3.);
                if ui.add_enabled(loaded, settings_button).clicked() {
                    action = Some(Action::Settings);
                }
                if ui.add_enabled(!busy, egui::Button::new("Clear")).clicked() {
                    *self = Self::default();
                }
            });
        });
        if let Some(config) = config {
            ui.scope(|ui| {
                ui.set_max_width(170.);
                ui.spacing_mut().button_padding = egui::vec2(8., 3.);
                let widgets = &mut ui.visuals_mut().widgets;
                for state in [
                    &mut widgets.inactive,
                    &mut widgets.hovered,
                    &mut widgets.active,
                    &mut widgets.open,
                ] {
                    state.corner_radius = theme::BADGE_RADIUS;
                }
                egui::ComboBox::from_id_salt("active-profile")
                    .selected_text(RichText::new(&config.active).size(12.))
                    .width(96.)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for p in &config.profiles {
                            ui.selectable_value(&mut config.active, p.name.clone(), &p.name);
                        }
                    });
            });
        }
        ui.separator();

        egui::Panel::bottom("composer")
            .default_size(88.)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_TERMINAL)
                    .stroke((1., theme::BORDER_SUBTLE))
                    .corner_radius(theme::CARD_RADIUS)
                    .inner_margin(8),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                let edit = egui::ScrollArea::vertical()
                    .id_salt("prompt")
                    .max_height(ui.text_style_height(&egui::TextStyle::Body) * 3. + 8.)
                    .min_scrolled_height(0.)
                    .show(ui, |ui| {
                        let id = ui.make_persistent_id("composer-edit");
                        if ui.is_enabled() && std::mem::take(&mut self.focus_prompt) {
                            ui.memory_mut(|m| m.request_focus(id));
                        }
                        ui.add(
                            egui::TextEdit::multiline(&mut self.prompt)
                                .id(id)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .margin(4)
                                .hint_text("Ask AI about this session (Ctrl+K)..."),
                        )
                    })
                    .inner;
                let submit = ui.is_enabled()
                    && edit.has_focus()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
                ui.horizontal(|ui| {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                        |ui| {
                            let ready = loaded && !busy && !self.prompt.trim().is_empty();
                            let send = action_button("Send").stroke((1., theme::ACCENT_AI));
                            if ui.add_enabled(ready, send).clicked() || (ready && submit) {
                                action = Some(Action::Ask);
                            }
                            if ui
                                .add_enabled(loaded && !busy, action_button("Suggest"))
                                .clicked()
                            {
                                action = Some(Action::Suggest);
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
                        },
                    )
                });
            });

        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.history.is_empty() && !busy {
                    ui.label("Ask for a next step from the live terminal screen.");
                    if ui.add_enabled(loaded, action_button("Suggest")).clicked() {
                        action = Some(Action::Suggest);
                    }
                }
                for (index, turn) in self.history.iter().chain(&self.current).enumerate() {
                    let (fill, border) = match turn.kind {
                        TurnKind::Ask => (theme::BG_CARD, theme::BORDER_SUBTLE),
                        TurnKind::Suggest => (theme::SUGGESTION_FILL, theme::ACCENT_AI),
                    };
                    Frame::new()
                        .fill(fill)
                        .stroke((1., border))
                        .corner_radius(theme::CARD_RADIUS)
                        .inner_margin(12)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            turn.show(ui, |ui| {
                                if let Some(clicked) = self.turn_actions(ui, index, bracketed) {
                                    action = Some(clicked);
                                }
                            });
                        });
                }
                if let Some(notice) = &self.notice {
                    ui.colored_label(theme::STATUS_ERR, notice);
                }
            });
        action
    }
}

pub fn can_insert(command: &str, bracketed: bool) -> bool {
    bracketed || !command.contains('\n')
}

pub(super) fn command_buttons(ui: &mut Ui, command: &str, bracketed: bool) -> Option<Action> {
    let run = ui.add(action_button("Run"));
    let insert = ui
        .add_enabled(can_insert(command, bracketed), action_button("Insert"))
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
    Button::new(label).corner_radius(egui::CornerRadius::same(14))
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

struct Fence {
    block: Range<usize>,
    body: Range<usize>,
    closed: bool,
}

// An open fence can already be typeset while the reply is streaming.
fn first_fence(reply: &str) -> Option<Fence> {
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
            return Some(Fence {
                block: start..pos + line.len(),
                body: body_start..pos,
                closed: true,
            });
        }
    }
    Some(Fence {
        block: start..reply.len(),
        body: body_start..reply.len(),
        closed: false,
    })
}

// Offer only a complete fenced block. Preserve shell quoting, indentation and line breaks.
fn first_command(reply: &str) -> Option<ProposedCommand> {
    let fence = first_fence(reply).filter(|f| f.closed)?;
    let body = reply[fence.body].replace("\r\n", "\n");
    let cmd = body.trim_matches('\n');
    (!cmd.trim().is_empty() && cmd.chars().all(|c| !c.is_control() || c == '\n')).then(|| {
        ProposedCommand {
            text: cmd.to_owned(),
            explanation: first_prose_line(reply).map(str::to_owned),
            block: fence.block,
        }
    })
}

fn first_prose_line(mut reply: &str) -> Option<&str> {
    loop {
        reply = reply.trim_start();
        let line = reply.lines().next()?.trim_end();
        if !line.starts_with("```") {
            return Some(line);
        }
        reply = &reply[first_fence(reply)?.block.end..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_turns_keep_their_own_answers_and_only_the_latest_offers_actions() {
        let mut assistant = Assistant::default();
        assistant.start(TurnKind::Ask, "first".into(), "local".into());
        assistant.push_token("```sh\npwd\n```");
        assistant.finish(None);
        assert_eq!(assistant.terminal_suggestion().unwrap().command, "pwd");
        assistant.start(TurnKind::Ask, "second".into(), "codex".into());
        assistant.push_token("partial");
        assert_eq!(assistant.latest_command(), Some("pwd"));
        assert!(assistant.terminal_suggestion().is_none());
        assistant.canceling = true;
        assistant.finish(None);
        assert_eq!(assistant.latest_command(), None);
        assistant.start(TurnKind::Ask, "third".into(), "codex".into());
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
    fn dismiss_retires_only_the_command_offer_and_keeps_the_turn() {
        let mut assistant = Assistant::default();
        let reply = "```sh\npwd\n```\n\nShow the working directory.\nAnother line.";
        assistant.start(TurnKind::Suggest, "next step".into(), "local".into());
        assistant.push_token(reply);
        assistant.finish(None);
        let card = assistant.terminal_suggestion().unwrap();
        assert_eq!(card.kind, TurnKind::Suggest);
        assert_eq!(card.explanation, Some("Show the working directory."));
        assistant.dismiss();
        assert!(assistant.terminal_suggestion().is_none());
        assert!(assistant.latest_command().is_none());
        assert_eq!(assistant.history.len(), 1);
        assert_eq!(assistant.history[0].reply, reply);
        assistant.discuss(0);
        assert!(assistant.prompt.contains("pwd"));

        assistant.start(TurnKind::Suggest, "next step".into(), "local".into());
        assistant.push_token("List the files.\n```sh\nls\n```");
        assistant.finish(None);
        let card = assistant.terminal_suggestion().unwrap();
        assert_eq!(card.command, "ls");
        assert_eq!(card.explanation, Some("List the files."));
        assert_eq!(assistant.history.len(), 2);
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

    #[test]
    fn a_streaming_fence_is_renderable_before_it_can_be_offered() {
        let reply = "Review\n````diff\n  +added\n-removed\n```\n";
        let fence = first_fence(reply).unwrap();
        assert_eq!(&reply[fence.body], "  +added\n-removed\n```\n");
        assert!(first_command(reply).is_none());
        let closed = format!("{reply}````");
        assert_eq!(
            first_command(&closed).unwrap().text,
            "  +added\n-removed\n```"
        );
    }
}
