use crate::ai;
use crate::config::Config;
use crate::protocol::{AiCommand, AiEvent, AiRequest, Backend};
use crate::pty;
use crate::tabs::Tabs;
use crate::theme;
use crate::ui::{
    assistant::{self, Assistant},
    settings::{self, Settings},
    terminal,
};
use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Align, Button, Frame, Label, Layout, Margin, RichText, Ui};
use tokio::{runtime::Handle, sync::mpsc::UnboundedSender};

pub struct App {
    tabs: Tabs,
    ai: UnboundedSender<AiCommand>,
    events: Receiver<AiEvent>,
    assistant: Assistant,
    config: Config,
    loading: bool,
    saves: Sender<Config>,
    configs: Receiver<Result<Config, String>>,
    settings: Option<Settings>,
    diagnostic_busy: bool,
}

impl App {
    pub fn new(runtime: Handle, ctx: egui::Context) -> Self {
        let tabs = Tabs::new(pty::start(ctx.clone()));
        let (ai, events) = ai::start(&runtime, ctx.clone());
        let (saves, requests) = crossbeam_channel::unbounded::<Config>();
        let (results, configs) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            let publish = |result: anyhow::Result<Config>| {
                let _ = results.send(result.map_err(|e| format!("{e:#}")));
                ctx.request_repaint();
            };
            publish(Config::load());
            for draft in requests {
                publish(draft.save().map(|()| draft));
            }
        });
        Self {
            tabs,
            ai,
            events,
            assistant: Assistant::default(),
            config: Config::default(),
            loading: true,
            saves,
            configs,
            settings: None,
            diagnostic_busy: false,
        }
    }

    fn send_chat(&mut self, command: AiCommand) {
        if self.ai.send(command).is_err() {
            self.assistant.finish(Some("AI worker stopped".into()));
        }
    }

    fn assistant_action(&mut self, action: assistant::Action) {
        use assistant::Action;
        match action {
            Action::Settings => self.settings = Some(Settings::new(&self.config)),
            Action::Discuss(index) => self.assistant.discuss(index),
            Action::Ask => {
                let Some(profile) = self
                    .config
                    .profiles
                    .iter()
                    .find(|p| p.name == self.config.active)
                else {
                    return;
                };
                let request = AiRequest {
                    profile: profile.clone(),
                    prompt: self.assistant.prompt.trim().into(),
                    terminal_context: self.tabs.active().session.terminal.contents_live(),
                    // No shell integration reports whether the user has changed directory.
                    cwd: None,
                };
                self.assistant
                    .start(request.prompt.clone(), profile.name.clone());
                self.send_chat(AiCommand::Prompt(request));
            }
            Action::Cancel => {
                self.assistant.canceling = true;
                self.send_chat(AiCommand::Cancel);
            }
            Action::Run | Action::Insert => {
                if let Some(command) = self.assistant.latest_command() {
                    let tab = self.tabs.active_mut();
                    let bracketed = tab.session.terminal.input_modes().bracketed_paste;
                    if matches!(action, Action::Insert) && !bracketed && command.contains('\n') {
                        return;
                    }
                    let mut bytes = terminal::paste(command, bracketed);
                    if matches!(action, Action::Run) {
                        bytes.push(b'\r');
                    }
                    if tab.terminal.send_input(&tab.session, bytes).is_err() {
                        self.assistant.notice = Some("Shell is disconnected".into());
                    }
                    tab.terminal.focus_next = true;
                }
            }
        }
    }

    fn settings_action(&mut self, action: settings::Action) {
        use settings::Action;
        match action {
            Action::Close => self.settings = None,
            Action::Save => {
                if let Some(s) = &mut self.settings {
                    if self.saves.try_send(s.draft.clone()).is_ok() {
                        s.saving = true;
                        s.message = "Saving…".into();
                    } else {
                        s.message = "Config writer stopped".into();
                    }
                }
            }
            Action::Diagnostic(cmd) => {
                self.diagnostic_busy = self.ai.send(cmd).is_ok();
                if let Some(s) = &mut self.settings {
                    s.waiting = self.diagnostic_busy;
                    s.message = if s.waiting {
                        "Connecting…"
                    } else {
                        "AI worker stopped"
                    }
                    .into();
                }
            }
        }
    }

    fn handle_event(&mut self, event: AiEvent) {
        match event {
            AiEvent::Token(text) => self.assistant.push_token(&text),
            AiEvent::Done => self.assistant.finish(None),
            AiEvent::Error(error) => self.assistant.finish(Some(error)),
            AiEvent::ConnectionResult(result) => self.diagnostic_result(result),
            AiEvent::OllamaModels(result) => {
                let message = result.map(|names| {
                    let count = names.len();
                    if let Some(s) = self.settings.as_mut().filter(|s| s.waiting) {
                        s.models = names;
                    }
                    format!("{count} installed models")
                });
                self.diagnostic_result(message);
            }
        }
    }

    fn diagnostic_result(&mut self, result: Result<String, String>) {
        self.diagnostic_busy = false;
        if let Some(s) = self.settings.as_mut().filter(|s| s.waiting) {
            s.waiting = false;
            s.message = result.unwrap_or_else(|e| e);
        }
    }

    fn tab_strip(&mut self, ui: &mut Ui) {
        let mut select = None;
        let mut close = None;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            for (index, tab) in self.tabs.entries.iter().enumerate() {
                let active = index == self.tabs.active_index;
                let label = tab.label();
                let fill = if active {
                    theme::ACCENT_FILL
                } else {
                    theme::SURFACE
                };
                let ink = if active { theme::TEXT } else { theme::MUTED };
                let buttons = ui.push_id(tab.id, |ui| {
                    Frame::new()
                        .fill(fill)
                        .corner_radius(6)
                        .inner_margin(Margin::symmetric(5, 2))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.;
                            let name = Button::new(RichText::new(&label).color(ink))
                                .selected(active)
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .frame_when_inactive(false);
                            if ui.add(name).clicked() {
                                select = Some(index);
                            }
                            let cross = Button::new(RichText::new("×").color(ink))
                                .frame_when_inactive(false);
                            if ui
                                .add(cross)
                                .on_hover_text(format!("Close {label}"))
                                .clicked()
                            {
                                close = Some(index);
                            }
                        });
                });
                if active && tab.terminal.focus_next {
                    buttons.response.scroll_to_me(None);
                }
            }
            if ui
                .add(Button::new(RichText::new("+").size(17.)).min_size(egui::vec2(26., 26.)))
                .on_hover_text("New shell tab (Ctrl+Shift+T)")
                .clicked()
            {
                self.tabs.open(pty::start(ui.ctx().clone()));
            }
        });
        if let Some(index) = select {
            self.tabs.select(index);
            ui.ctx().request_repaint();
        }
        if let Some(index) = close {
            self.tabs.close(index, || pty::start(ui.ctx().clone()));
            ui.ctx().request_repaint();
        }
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !self.loading
                && let Some(profile) = self
                    .config
                    .profiles
                    .iter()
                    .find(|p| p.name == self.config.active)
            {
                let (kind, detail) = match &profile.backend {
                    Backend::Cli(cli) => ("CLI", &cli.command),
                    Backend::GenAi(g) if g.is_local => ("Local", &g.model),
                    Backend::GenAi(g) => ("Cloud", &g.model),
                };
                let badge = format!("{kind} · {detail}");
                let max_width = ui.available_width() / 3.;
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke((1., theme::BORDER))
                    .corner_radius(12)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.set_max_width(max_width);
                        ui.add(
                            Label::new(RichText::new(&badge).strong().color(theme::ACCENT))
                                .truncate(),
                        )
                        .on_hover_text(&badge);
                    });
            }
            if self.settings.is_some() {
                ui.disable();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                self.tab_strip(ui)
            });
        });
    }

    fn status_bar(&self, ui: &mut Ui) {
        let tab = self.tabs.active();
        let (rows, cols) = tab.terminal.size;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{cols}×{rows}"))
                    .small()
                    .family(egui::FontFamily::Monospace)
                    .color(theme::MUTED),
            )
            .on_hover_text("Columns × rows");
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let status =
                    ui.add(Label::new(RichText::new(&tab.session.status).small()).truncate());
                if let Some(pid) = tab.session.shell_pid {
                    status.on_hover_text(format!("Shell PID {pid}"));
                }
                if let Some(tty) = &tab.session.tty_name {
                    ui.separator();
                    ui.add(
                        Label::new(
                            RichText::new(tty.to_string_lossy())
                                .small()
                                .color(theme::MUTED),
                        )
                        .truncate(),
                    );
                }
            });
        });
    }
}

#[derive(Debug, PartialEq)]
enum TabShortcut {
    Open,
    Close,
    Next,
    Previous,
}

fn take_tab_shortcuts(events: &mut Vec<egui::Event>) -> Vec<TabShortcut> {
    use egui::{Event, Key};
    let mut shortcuts = Vec::new();
    events.retain(|event| {
        let Event::Key {
            key,
            modifiers,
            pressed: true,
            repeat,
            ..
        } = event
        else {
            return true;
        };
        if !modifiers.ctrl || modifiers.alt || modifiers.mac_cmd {
            return true;
        }
        let shortcut = match (key, modifiers.shift) {
            (Key::T, true) => TabShortcut::Open,
            (Key::W, true) => TabShortcut::Close,
            (Key::PageDown, false) => TabShortcut::Next,
            (Key::PageUp, false) => TabShortcut::Previous,
            _ => return true,
        };
        if !repeat {
            shortcuts.push(shortcut);
        }
        false
    });
    shortcuts
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        for tab in &mut self.tabs.entries {
            tab.session.poll();
        }
        while let Ok(result) = self.configs.try_recv() {
            self.loading = false;
            match result {
                Ok(config) => {
                    self.config = config;
                    self.settings = None;
                }
                Err(error) => {
                    if let Some(s) = &mut self.settings {
                        s.saving = false;
                        s.message = error;
                    } else {
                        self.assistant.notice = Some(format!("Config: {error}"));
                    }
                }
            }
        }
        // Keep a fast producer from monopolizing a GUI frame.
        for _ in 0..256 {
            let Ok(event) = self.events.try_recv() else {
                return;
            };
            self.handle_event(event);
        }
        ctx.request_repaint();
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if self.settings.is_none() {
            for shortcut in ui.input_mut(|i| take_tab_shortcuts(&mut i.events)) {
                egui::Popup::close_all(ui.ctx());
                match shortcut {
                    TabShortcut::Open => self.tabs.open(pty::start(ui.ctx().clone())),
                    TabShortcut::Close => self
                        .tabs
                        .close(self.tabs.active_index, || pty::start(ui.ctx().clone())),
                    TabShortcut::Next => self.tabs.next(),
                    TabShortcut::Previous => self.tabs.previous(),
                }
            }
        }
        if self.settings.is_none()
            && !self.loading
            && ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::M)
            })
        {
            let profiles = &self.config.profiles;
            let index = profiles
                .iter()
                .position(|p| p.name == self.config.active)
                .unwrap_or(0);
            self.config.active = profiles[(index + 1) % profiles.len()].name.clone();
        }
        let modal = self.settings.is_some();
        egui::Panel::top("top-bar")
            .exact_size(46.)
            .frame(
                Frame::new()
                    .fill(theme::CHROME)
                    .inner_margin(Margin::symmetric(12, 4)),
            )
            .show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status")
            .exact_size(24.)
            .frame(
                Frame::new()
                    .fill(theme::CHROME)
                    .inner_margin(Margin::symmetric(12, 3)),
            )
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::right("assistant")
            .resizable(true)
            .default_size(335.)
            .min_size(250.)
            .max_size((ui.available_width() - 200.).max(250.))
            .frame(Frame::new().fill(theme::PANEL).inner_margin(12))
            .show(ui, |ui| {
                if modal || self.loading {
                    ui.disable();
                }
                let bracketed = self
                    .tabs
                    .active()
                    .session
                    .terminal
                    .input_modes()
                    .bracketed_paste;
                if let Some(action) = self.assistant.show(ui, &mut self.config, bracketed) {
                    self.assistant_action(action);
                }
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(terminal::BACKGROUND)
                    .inner_margin(8),
            )
            .show(ui, |ui| {
                if self.settings.is_some() {
                    ui.disable();
                }
                let tab = self.tabs.active_mut();
                let suggestion = self
                    .assistant
                    .terminal_suggestion()
                    .filter(|_| self.settings.is_none());
                let action = ui
                    .push_id(tab.id, |ui| tab.terminal.show(ui, &tab.session, suggestion))
                    .inner;
                if let Some(action) = action {
                    self.assistant_action(action);
                }
            });
        if let Some(s) = &mut self.settings
            && let Some(action) = s.show(ui.ctx(), self.diagnostic_busy)
        {
            self.settings_action(action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    #[test]
    fn discuss_only_fills_the_composer_for_the_selected_turn() {
        let (input, shell) = crossbeam_channel::unbounded();
        let (ai, mut chat) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App {
            tabs: Tabs::new(pty::Session::new(
                "bash".into(),
                input,
                crossbeam_channel::never(),
            )),
            ai,
            events: crossbeam_channel::never(),
            assistant: Assistant::default(),
            config: Config::default(),
            loading: false,
            saves: crossbeam_channel::unbounded().0,
            configs: crossbeam_channel::never(),
            settings: None,
            diagnostic_busy: false,
        };
        for reply in ["The directory is empty.", "```sh\npwd\n```"] {
            app.assistant.start("Where am I?".into(), "test".into());
            app.assistant.push_token(reply);
            app.assistant.finish(None);
        }
        for (index, expected) in [(0, "The directory is empty."), (1, "pwd")] {
            app.assistant_action(assistant::Action::Discuss(index));
            assert!(app.assistant.prompt.contains(expected));
            assert!(matches!(
                shell.try_recv(),
                Err(crossbeam_channel::TryRecvError::Empty)
            ));
            assert!(matches!(
                chat.try_recv(),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty)
            ));
            assert_eq!(app.assistant.terminal_suggestion(), Some("pwd"));
        }
    }

    #[test]
    fn tab_shortcuts_are_consumed_in_order_and_leave_shell_keys_alone() {
        let press = |key, modifiers, repeat| Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat,
        };
        let ctrl = Modifiers::CTRL;
        let ctrl_shift = ctrl | Modifiers::SHIFT;
        let shell_keys = [
            press(Key::T, ctrl, false),
            press(Key::W, ctrl, false),
            press(Key::PageDown, Modifiers::NONE, false),
            press(Key::PageUp, Modifiers::SHIFT, false),
        ];
        let mut events = shell_keys.to_vec();
        events.extend([
            press(Key::T, ctrl_shift, false),
            press(Key::PageUp, ctrl, false),
            press(Key::W, ctrl_shift, false),
            press(Key::W, ctrl_shift, true),
            press(Key::PageDown, ctrl, false),
        ]);
        assert_eq!(
            take_tab_shortcuts(&mut events),
            [
                TabShortcut::Open,
                TabShortcut::Previous,
                TabShortcut::Close,
                TabShortcut::Next
            ]
        );
        assert_eq!(events, shell_keys);
    }
}
