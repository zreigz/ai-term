use crate::ai;
use crate::config::Config;
use crate::protocol::{AiCommand, AiEvent, AiRequest, Backend};
use crate::pty;
use crate::tabs::Tabs;
use crate::ui::{
    assistant::{self, Assistant, TurnKind},
    settings::{self, Settings},
    terminal, theme,
};
use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Align, Button, Frame, Label, Layout, Margin, RichText, Ui};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::{runtime::Handle, sync::mpsc::UnboundedSender};

const SUGGEST_QUESTION: &str = "What is the next useful step based on the live terminal screen? Give a short explanation and one shell command in a fenced code block.";

pub struct App {
    runtime: Handle,
    tabs: Tabs,
    ai: UnboundedSender<AiCommand>,
    events: Receiver<AiEvent>,
    assistant: Assistant,
    request_started: Option<Instant>,
    last_request_duration: Option<Duration>,
    // Shortcuts apply only after the user has seen the card for this tab and turn.
    shown_suggestion: Option<(usize, usize)>,
    config: Config,
    loading: bool,
    saves: Sender<Config>,
    configs: Receiver<Result<Config, String>>,
    settings: Option<Settings>,
    diagnostic_busy: bool,
    connection_checks: HashMap<String, (Backend, String)>,
}

impl App {
    pub fn new(runtime: Handle, ctx: egui::Context) -> Self {
        let tabs = Tabs::new(pty::start(ctx.clone(), None));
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
            runtime,
            tabs,
            ai,
            events,
            assistant: Assistant::default(),
            request_started: None,
            last_request_duration: None,
            shown_suggestion: None,
            config: Config::default(),
            loading: true,
            saves,
            configs,
            settings: None,
            diagnostic_busy: false,
            connection_checks: HashMap::new(),
        }
    }

    fn send_chat(&mut self, command: AiCommand) {
        let started = matches!(command, AiCommand::Prompt(_)).then(Instant::now);
        if self.ai.send(command).is_err() {
            self.finish_request(Some("AI worker stopped".into()));
        } else if let Some(started) = started {
            self.request_started = Some(started);
        }
    }

    fn finish_request(&mut self, error: Option<String>) {
        if let Some(started) = self.request_started.take() {
            self.last_request_duration = Some(started.elapsed());
        }
        self.assistant.finish(error);
    }

    fn can_prompt(&self) -> bool {
        !self.loading && self.settings.is_none() && self.assistant.is_idle()
    }

    fn error_text_offer(&self) -> bool {
        let terminal = &self.tabs.active().session.terminal;
        if !self.can_prompt() || terminal.input_modes().alternate_screen {
            return false;
        }
        let mut screen = terminal.contents_live();
        screen.make_ascii_lowercase();
        screen.contains("error") || screen.contains("failed")
    }

    fn assistant_action(&mut self, action: assistant::Action) {
        use assistant::Action;
        match action {
            Action::Settings => self.settings = Some(Settings::new(&self.config)),
            Action::Discuss(index) => {
                self.tabs.active_mut().terminal.focus_next = false;
                self.assistant.discuss(index);
            }
            Action::Dismiss => self.assistant.dismiss(),
            Action::Ask | Action::Suggest => {
                if !self.can_prompt() {
                    return;
                }
                let (kind, question) = match action {
                    Action::Suggest => (TurnKind::Suggest, SUGGEST_QUESTION),
                    _ => (TurnKind::Ask, self.assistant.prompt.trim()),
                };
                if question.is_empty() {
                    return;
                }
                let Some(profile) = self
                    .config
                    .profiles
                    .iter()
                    .find(|p| p.name == self.config.active)
                else {
                    return;
                };
                let session = &self.tabs.active().session;
                let request = AiRequest {
                    profile: profile.clone(),
                    prompt: question.into(),
                    terminal_context: session.terminal.contents_live(),
                    cwd: session.cwd.clone(),
                };
                self.assistant
                    .start(kind, request.prompt.clone(), profile.name.clone());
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
                    if matches!(action, Action::Insert)
                        && !assistant::can_insert(command, bracketed)
                    {
                        return;
                    }
                    let mut bytes = terminal::paste(command, bracketed);
                    if matches!(action, Action::Run) {
                        bytes.push(b'\r');
                    }
                    if tab.terminal.send_input(&tab.session, bytes).is_err() {
                        self.assistant.notice = Some("Shell is disconnected".into());
                    } else {
                        self.assistant.dismiss();
                    }
                    tab.terminal.focus_next = true;
                }
            }
        }
    }

    fn suggestion_shortcut(&self, events: &mut Vec<egui::Event>) -> Option<assistant::Action> {
        let tab = self.tabs.active();
        let suggestion = self.assistant.terminal_suggestion()?;
        if self.settings.is_some()
            || suggestion.kind != TurnKind::Suggest
            || self.shown_suggestion != Some((tab.id, suggestion.index))
        {
            return None;
        }
        let modes = tab.session.terminal.input_modes();
        let can_accept = !modes.alternate_screen
            && tab.session.foreground.is_none()
            && assistant::can_insert(suggestion.command, modes.bracketed_paste);
        let mut action = None;
        let mut skip_alt_text = false;
        events.retain(|event| {
            // egui-winit can emit the typed character immediately after Alt+A.
            if std::mem::take(&mut skip_alt_text) && matches!(event, egui::Event::Text(_)) {
                return false;
            }
            let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat,
                ..
            } = event
            else {
                return true;
            };
            use egui::{Key, Modifiers};
            let pressed = match key {
                Key::Tab if modifiers.is_none() && can_accept => assistant::Action::Insert,
                Key::Enter
                    if can_accept
                        && !modifiers.mac_cmd
                        && modifiers.matches_exact(Modifiers::CTRL) =>
                {
                    assistant::Action::Run
                }
                Key::A if modifiers.matches_exact(Modifiers::ALT) => {
                    skip_alt_text = true;
                    assistant::Action::Discuss(suggestion.index)
                }
                _ => return true,
            };
            if !repeat && action.is_none() {
                action = Some(pressed);
            }
            false
        });
        action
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
            AiEvent::Done => self.finish_request(None),
            AiEvent::Error(error) => self.finish_request(Some(error)),
            AiEvent::ConnectionResult { profile, result } => {
                let message = result.unwrap_or_else(|e| e);
                self.connection_checks
                    .insert(profile.name, (profile.backend, message.clone()));
                self.finish_diagnostic(message);
            }
            AiEvent::OllamaModels(result) => {
                let message = result.map(|names| {
                    let count = names.len();
                    if let Some(s) = self.settings.as_mut().filter(|s| s.waiting) {
                        s.models = names;
                    }
                    format!("{count} installed models")
                });
                self.finish_diagnostic(message.unwrap_or_else(|e| e));
            }
        }
    }

    fn finish_diagnostic(&mut self, message: String) {
        self.diagnostic_busy = false;
        if let Some(s) = self.settings.as_mut().filter(|s| s.waiting) {
            s.waiting = false;
            s.message = message;
        }
    }

    fn last_connection_check(&self) -> Option<&str> {
        let (tested_backend, message) = self.connection_checks.get(&self.config.active)?;
        // Settings can test an edited draft before it becomes the active configuration.
        self.config
            .profiles
            .iter()
            .any(|p| p.name == self.config.active && &p.backend == tested_backend)
            .then_some(message.as_str())
    }

    fn open_tab(&mut self, ctx: &egui::Context) {
        self.tabs
            .open(self.tabs.active().session.start_tab(ctx.clone()));
    }

    fn tab_strip(&mut self, ui: &mut Ui) {
        let mut select = None;
        let mut close = None;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (index, tab) in self.tabs.entries.iter().enumerate() {
                let active = index == self.tabs.active_index;
                let label = tab.label();
                let fill = if active {
                    theme::BG_CARD
                } else {
                    theme::BG_PANEL
                };
                let ink = if active {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_MUTED
                };
                let buttons = ui.push_id(tab.id, |ui| {
                    Frame::new()
                        .fill(fill)
                        .corner_radius(egui::CornerRadius {
                            nw: 6,
                            ne: 6,
                            ..Default::default()
                        })
                        .inner_margin(Margin::symmetric(2, 0))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 1.;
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
                if active {
                    let rect = buttons.response.rect;
                    ui.painter()
                        .hline(rect.x_range(), rect.bottom() - 1., (2., theme::ACCENT_AI));
                    if tab.terminal.focus_next {
                        buttons.response.scroll_to_me(None);
                    }
                }
            }
            if ui
                .add(Button::new(RichText::new("+").size(16.)).min_size(egui::vec2(24., 24.)))
                .on_hover_text("New shell tab (Ctrl+Shift+T)")
                .clicked()
            {
                self.open_tab(ui.ctx());
            }
        });
        if let Some(index) = select {
            self.tabs.select(index);
            ui.ctx().request_repaint();
        }
        if let Some(index) = close {
            self.tabs
                .close(index, || pty::start(ui.ctx().clone(), None));
            ui.ctx().request_repaint();
        }
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().button_padding = egui::vec2(5., 2.);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !self.loading
                && let Some(profile) = self
                    .config
                    .profiles
                    .iter()
                    .find(|p| p.name == self.config.active)
            {
                let (dot, badge) = match &profile.backend {
                    Backend::Cli(cli) => (theme::STATUS_CLI, format!("CLI: {}", cli.command)),
                    Backend::GenAi(g) => {
                        let (color, kind) = if g.is_local {
                            (theme::STATUS_OK, "Local AI")
                        } else {
                            (theme::STATUS_WARN, "Cloud")
                        };
                        (color, format!("{kind}: {:?} ({})", g.provider, g.model))
                    }
                };
                let max_width = ui.available_width() * 0.40;
                Frame::new()
                    .fill(theme::BG_CARD)
                    .stroke((1., theme::BORDER_SUBTLE))
                    .corner_radius(theme::BADGE_RADIUS)
                    .inner_margin(Margin::symmetric(7, 2))
                    .show(ui, |ui| {
                        ui.set_max_width(max_width);
                        ui.spacing_mut().item_spacing.x = 6.;
                        if let Some(duration) = self.last_request_duration {
                            ui.label(
                                RichText::new(format!(
                                    "Last request: {}",
                                    format_duration(duration)
                                ))
                                .size(12.),
                            );
                        }
                        ui.add(Label::new(RichText::new(&badge).size(12.)).truncate());
                        let (rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(7.), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.5, dot);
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
        let session = &tab.session;
        let (rows, cols) = tab.terminal.size;
        let shell = session.shell.file_name().map(|name| name.to_string_lossy());
        let mut fields = Vec::new();
        match (&session.tty_name, shell) {
            (Some(tty), Some(shell)) => fields.push(format!("PTY: {} ({shell})", tty.display())),
            (Some(tty), None) => fields.push(format!("PTY: {}", tty.display())),
            (None, Some(shell)) => fields.push(shell.into_owned()),
            (None, None) => {}
        }
        fields.push(format!("{cols}×{rows} cells"));
        // Keep startup, exit and PTY errors visible without repeating the connection banner.
        if !session.status.ends_with(" • connected") {
            fields.push(session.status.clone());
        }
        if let Some(duration) = self.last_request_duration {
            fields.push(format!("Last request: {}", format_duration(duration)));
        }
        if let Some(message) = self.last_connection_check() {
            fields.push(format!("Last check: {message}"));
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let status = ui.add(
                Label::new(
                    RichText::new(fields.join("  |  "))
                        .small()
                        .color(theme::TEXT_MUTED),
                )
                .truncate(),
            );
            if let Some(pid) = session.shell_pid {
                status.on_hover_text(format!("Shell PID {pid}"));
            }
        });
    }
}

fn breadcrumb_chips(session: &pty::Session) -> [Option<(String, egui::Color32)>; 3] {
    [
        session.cwd.as_ref().map(|cwd| (cwd.clone(), theme::CWD)),
        session.branch.as_ref().map(|branch| {
            let mark = if session.git_dirty() == Some(true) {
                " [!]"
            } else {
                ""
            };
            (format!("git: {branch}{mark}"), theme::BRANCH)
        }),
        session
            .foreground
            .as_ref()
            .map(|name| (format!("fg: {name}"), theme::FOREGROUND)),
    ]
}

fn breadcrumb(ui: &mut Ui, session: &pty::Session) {
    let chips = breadcrumb_chips(session);
    let count = chips.iter().flatten().count();
    if count == 0 {
        return;
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        for (index, (text, fill)) in chips.into_iter().flatten().enumerate() {
            // Leave room for later chips even if the directory or branch is very long.
            let remaining = count - index - 1;
            let share = ui.available_width() / (remaining + 1) as f32;
            let reserved = remaining as f32 * (share.min(120.) + ui.spacing().item_spacing.x);
            Frame::new()
                .fill(fill)
                .corner_radius(theme::BADGE_RADIUS)
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.set_max_width((ui.available_width() - reserved).max(0.));
                    ui.add(
                        Label::new(
                            RichText::new(text)
                                .monospace()
                                .size(12.)
                                .color(theme::BG_TERMINAL),
                        )
                        .truncate(),
                    );
                });
        }
    });
}

fn format_duration(duration: Duration) -> String {
    if duration.as_secs() == 0 {
        format!("{}ms", duration.as_millis())
    } else {
        format!("{:.1}s", duration.as_secs_f64())
    }
}

#[derive(Debug, PartialEq)]
enum Shortcut {
    Open,
    Close,
    Next,
    Previous,
    FocusComposer,
}

fn take_shortcuts(events: &mut Vec<egui::Event>) -> Vec<Shortcut> {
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
            (Key::K, false) => Shortcut::FocusComposer,
            (Key::T, true) => Shortcut::Open,
            (Key::W, true) => Shortcut::Close,
            (Key::PageDown, false) => Shortcut::Next,
            (Key::PageUp, false) => Shortcut::Previous,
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
            tab.session.poll(&self.runtime, ctx);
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
            for shortcut in ui.input_mut(|i| take_shortcuts(&mut i.events)) {
                egui::Popup::close_all(ui.ctx());
                match shortcut {
                    Shortcut::Open => self.open_tab(ui.ctx()),
                    Shortcut::Close => self.tabs.close(self.tabs.active_index, || {
                        pty::start(ui.ctx().clone(), None)
                    }),
                    Shortcut::Next => self.tabs.next(),
                    Shortcut::Previous => self.tabs.previous(),
                    Shortcut::FocusComposer => {
                        self.tabs.active_mut().terminal.focus_next = false;
                        self.assistant.focus_composer();
                    }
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
        if let Some(action) = ui.input_mut(|input| self.suggestion_shortcut(&mut input.events)) {
            self.assistant_action(action);
        }
        egui::Panel::top("top-bar")
            .resizable(false)
            .exact_size(30.)
            .frame(
                Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(Margin::symmetric(8, 1)),
            )
            .show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status")
            .resizable(false)
            .exact_size(24.)
            .frame(
                Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(Margin::symmetric(12, 3)),
            )
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::right("assistant")
            .resizable(true)
            .default_size(ui.available_width() * 0.35)
            .min_size(250.)
            .max_size((ui.available_width() - 200.).max(250.))
            .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(12))
            .show(ui, |ui| {
                if modal {
                    ui.disable();
                }
                let bracketed = self
                    .tabs
                    .active()
                    .session
                    .terminal
                    .input_modes()
                    .bracketed_paste;
                let config = (!self.loading).then_some(&mut self.config);
                if let Some(action) = self.assistant.show(ui, config, bracketed) {
                    self.assistant_action(action);
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BG_TERMINAL).inner_margin(12))
            .show(ui, |ui| {
                if self.settings.is_some() {
                    ui.disable();
                }
                let error_offer = self.error_text_offer();
                let tab = self.tabs.active_mut();
                let suggestion = self
                    .assistant
                    .terminal_suggestion()
                    .filter(|_| self.settings.is_none());
                breadcrumb(ui, &tab.session);
                // Preserve keyboard focus when the breadcrumb appears or disappears.
                let grid = egui::UiBuilder::new()
                    .scope_id(ui.make_persistent_id(("terminal-grid", tab.id)));
                let action = ui
                    .scope_builder(grid, |ui| {
                        tab.terminal.show(ui, &tab.session, suggestion, error_offer)
                    })
                    .inner;
                self.shown_suggestion = suggestion
                    .filter(|s| s.kind == TurnKind::Suggest)
                    .map(|s| (tab.id, s.index));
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
    use crate::protocol::PtyInput;
    use assistant::Action;
    use egui::{Event, Key, Modifiers};

    fn test_app() -> (
        App,
        Receiver<PtyInput>,
        tokio::sync::mpsc::UnboundedReceiver<AiCommand>,
    ) {
        let (input, shell) = crossbeam_channel::unbounded();
        let (ai, chat) = tokio::sync::mpsc::unbounded_channel();
        static RUNTIME: std::sync::LazyLock<tokio::runtime::Runtime> =
            std::sync::LazyLock::new(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                    .unwrap()
            });
        let app = App {
            runtime: RUNTIME.handle().clone(),
            tabs: Tabs::new(pty::Session::new(
                "bash".into(),
                input,
                crossbeam_channel::never(),
            )),
            ai,
            events: crossbeam_channel::never(),
            assistant: Assistant::default(),
            request_started: None,
            last_request_duration: None,
            shown_suggestion: None,
            config: Config::default(),
            loading: false,
            saves: crossbeam_channel::unbounded().0,
            configs: crossbeam_channel::never(),
            settings: None,
            diagnostic_busy: false,
            connection_checks: HashMap::new(),
        };
        (app, shell, chat)
    }

    #[test]
    fn foreground_chip_uses_the_observed_name_and_disappears_when_idle() {
        let (mut app, _shell, _chat) = test_app();
        let session = &mut app.tabs.active_mut().session;
        assert!(breadcrumb_chips(session)[2].is_none());
        for observed in ["cargo", "sleep"] {
            session.foreground = Some(observed.into());
            assert_eq!(
                breadcrumb_chips(session)[2],
                Some((format!("fg: {observed}"), theme::FOREGROUND))
            );
        }
        session.foreground = None;
        assert!(breadcrumb_chips(session)[2].is_none());
    }

    #[test]
    fn last_check_follows_the_tested_profile_and_ignores_model_lists() {
        let (mut app, _shell, mut chat) = test_app();
        let tested = app.config.profiles[0].clone();
        let mut other = tested.clone();
        other.name = "other".into();
        app.config.profiles.push(other.clone());
        app.handle_event(AiEvent::OllamaModels(Ok(vec!["local-model".into()])));
        assert_eq!(app.last_connection_check(), None);

        app.settings_action(settings::Action::Diagnostic(AiCommand::TestConnection(
            tested.clone(),
        )));
        let AiCommand::TestConnection(profile) = chat.try_recv().unwrap() else {
            panic!("expected a connection test")
        };
        assert_eq!(app.last_connection_check(), None);
        app.config.active = other.name.clone();
        app.handle_event(AiEvent::ConnectionResult {
            profile,
            result: Ok("Connected in 12 ms".into()),
        });
        assert_eq!(app.last_connection_check(), None);
        app.handle_event(AiEvent::ConnectionResult {
            profile: other,
            result: Err("Connection refused".into()),
        });
        app.handle_event(AiEvent::OllamaModels(Err("Model list failed".into())));
        assert_eq!(app.last_connection_check(), Some("Connection refused"));
        app.config.active = tested.name;
        assert_eq!(app.last_connection_check(), Some("Connected in 12 ms"));
        app.config.profiles[0].backend = Backend::Cli(Default::default());
        assert_eq!(app.last_connection_check(), None);
    }

    #[test]
    fn request_duration_uses_milliseconds_or_tenths_of_a_second() {
        assert_eq!(format_duration(Duration::from_millis(12)), "12ms");
        assert_eq!(format_duration(Duration::from_millis(999)), "999ms");
        assert_eq!(format_duration(Duration::from_secs(1)), "1.0s");
        assert_eq!(format_duration(Duration::from_millis(2430)), "2.4s");
    }

    #[test]
    fn request_duration_updates_only_when_a_sent_prompt_finishes() {
        let (mut app, _shell, _chat) = test_app();
        assert_eq!(app.last_request_duration, None);
        app.assistant.prompt = "Where am I?".into();
        app.assistant_action(Action::Ask);
        let started = app.request_started.unwrap();
        app.handle_event(AiEvent::Token("Here".into()));
        assert_eq!(app.last_request_duration, None);
        let minimum = started.elapsed();
        app.handle_event(AiEvent::Done);
        let first = app.last_request_duration.unwrap();
        assert!((minimum..=started.elapsed()).contains(&first));
        assert_eq!(app.request_started, None);

        app.assistant_action(Action::Suggest);
        let started = app.request_started.unwrap();
        app.assistant_action(Action::Cancel);
        assert_eq!(app.request_started, Some(started));
        assert_eq!(app.last_request_duration, Some(first));
        let minimum = started.elapsed();
        app.handle_event(AiEvent::Error("Canceled".into()));
        assert!((minimum..=started.elapsed()).contains(&app.last_request_duration.unwrap()));
        assert_eq!(app.request_started, None);
    }

    #[test]
    fn a_prompt_the_worker_never_received_has_no_duration() {
        let (mut app, _shell, chat) = test_app();
        drop(chat);
        app.assistant_action(Action::Suggest);
        assert!(app.assistant.is_idle());
        assert_eq!(app.request_started, None);
        assert_eq!(app.last_request_duration, None);
    }

    #[test]
    fn suggest_uses_the_active_screen_and_profile_only_on_request() {
        let (mut app, shell, mut chat) = test_app();
        app.tabs.active().session.terminal.process(b"old tab");
        let (input, active_shell) = crossbeam_channel::unbounded();
        app.tabs.open(pty::Session::new(
            "sh".into(),
            input,
            crossbeam_channel::never(),
        ));
        app.tabs.active_mut().session.cwd = Some("/work tree".into());
        let mut profile = app.config.profiles[0].clone();
        profile.name = "selected".into();
        app.config.active = profile.name.clone();
        app.config.profiles.push(profile.clone());
        let terminal = app.tabs.active().session.terminal.clone();
        terminal.resize(2.try_into().unwrap(), 40.try_into().unwrap());
        terminal.process(b"old line\r\nbuild FAILED\r\n$ ");
        terminal.scroll_by(1);
        assert!(app.error_text_offer());
        assert!(chat.try_recv().is_err());
        assert!(app.assistant.prompt.is_empty());

        app.assistant_action(Action::Suggest);
        let AiCommand::Prompt(request) = chat.try_recv().unwrap() else {
            panic!("expected a prompt")
        };
        assert_eq!(request.prompt, SUGGEST_QUESTION);
        assert_eq!(request.profile, profile);
        assert_eq!(request.cwd.as_deref(), Some("/work tree"));
        assert_eq!(request.terminal_context, terminal.contents_live());
        assert!(!request.terminal_context.contains("old"));
        assert!(!app.error_text_offer());
        app.assistant_action(Action::Suggest); // Already streaming.
        app.handle_event(AiEvent::Token(
            "Inspect the directory.\n```sh\npwd\n```".into(),
        ));
        app.handle_event(AiEvent::Done);
        let card = app.assistant.terminal_suggestion().unwrap();
        assert_eq!(card.command, "pwd");
        assert_eq!(card.kind, TurnKind::Suggest);
        assert!(chat.try_recv().is_err());
        app.tabs.select(0);
        app.assistant.prompt = "Where am I?".into();
        app.assistant_action(Action::Ask);
        let AiCommand::Prompt(request) = chat.try_recv().unwrap() else {
            panic!("expected a prompt")
        };
        assert_eq!(request.cwd, None);
        assert!(shell.is_empty() && active_shell.is_empty());
    }

    #[test]
    fn error_offer_scans_only_the_live_main_screen_and_respects_request_availability() {
        let (mut app, shell, mut chat) = test_app();
        let terminal = app.tabs.active().session.terminal.clone();
        terminal.resize(2.try_into().unwrap(), 40.try_into().unwrap());
        terminal.process(b"Error\r\nline two\r\nline three");
        terminal.scroll_by(1);
        assert!(!app.error_text_offer());
        terminal.process(b"\x1b[?1049hError");
        assert!(!app.error_text_offer());
        terminal.process(b"\x1b[?1049l\r\nerror");
        assert!(app.error_text_offer());
        app.loading = true;
        assert!(!app.error_text_offer());
        app.assistant_action(Action::Suggest);
        app.loading = false;
        app.settings = Some(Settings::new(&app.config));
        assert!(!app.error_text_offer());
        app.assistant_action(Action::Suggest);
        assert!(chat.try_recv().is_err());
        assert!(shell.is_empty());
    }

    #[test]
    fn discuss_only_fills_the_composer_for_the_selected_turn() {
        let (mut app, shell, mut chat) = test_app();
        for reply in ["The directory is empty.", "```sh\npwd\n```"] {
            app.assistant
                .start(TurnKind::Ask, "Where am I?".into(), "test".into());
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
            assert_eq!(app.assistant.terminal_suggestion().unwrap().command, "pwd");
        }
    }

    fn press(key: Key, modifiers: Modifiers, repeat: bool) -> Event {
        Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat,
        }
    }

    #[test]
    fn tab_passes_through_until_the_displayed_command_can_be_inserted() {
        let (mut app, shell, _chat) = test_app();
        app.assistant
            .start(TurnKind::Suggest, SUGGEST_QUESTION.into(), "test".into());
        app.assistant.push_token("```sh\npwd\n```");
        app.assistant.finish(None);
        let tab = press(Key::Tab, Modifiers::NONE, false);
        let mut events = vec![tab.clone()];
        assert_eq!(app.suggestion_shortcut(&mut events), None); // Hasn't appeared yet.
        app.shown_suggestion = Some((app.tabs.active().id, 0));
        app.tabs.active_mut().session.foreground = Some("less".into());
        assert_eq!(app.suggestion_shortcut(&mut events), None);
        app.tabs.active_mut().session.foreground = None;
        app.tabs.active().session.terminal.process(b"\x1b[?1049h");
        assert_eq!(app.suggestion_shortcut(&mut events), None);
        app.tabs.active().session.terminal.process(b"\x1b[?1049l");
        app.settings = Some(Settings::new(&app.config));
        assert_eq!(app.suggestion_shortcut(&mut events), None);
        assert_eq!(events, [tab]);
        assert!(shell.is_empty());
        app.settings = None;
        let insert = app.suggestion_shortcut(&mut events).unwrap();
        assert_eq!(insert, Action::Insert);
        app.assistant_action(insert);
        assert!(events.is_empty());
        assert!(matches!(shell.try_recv(), Ok(PtyInput::Bytes(bytes)) if bytes == b"pwd"));
        assert!(app.assistant.terminal_suggestion().is_none());
    }

    #[test]
    fn multiline_insert_waits_for_bracketed_paste_and_keeps_the_offer() {
        let (mut app, shell, _chat) = test_app();
        app.assistant
            .start(TurnKind::Suggest, SUGGEST_QUESTION.into(), "test".into());
        app.assistant.push_token("```sh\npwd\nls\n```");
        app.assistant.finish(None);
        app.shown_suggestion = Some((app.tabs.active().id, 0));
        let tab = press(Key::Tab, Modifiers::NONE, false);
        let mut events = vec![tab.clone()];
        assert_eq!(app.suggestion_shortcut(&mut events), None);
        assert_eq!(events, [tab]);
        app.assistant_action(Action::Insert);
        assert!(shell.is_empty());
        assert!(app.assistant.terminal_suggestion().is_some());

        app.tabs.active().session.terminal.process(b"\x1b[?2004h");
        let insert = app.suggestion_shortcut(&mut events).unwrap();
        app.assistant_action(insert);
        assert!(
            matches!(shell.try_recv(), Ok(PtyInput::Bytes(bytes)) if bytes == b"\x1b[200~pwd\nls\x1b[201~")
        );
        assert!(app.assistant.terminal_suggestion().is_none());
    }

    #[test]
    fn discuss_shortcut_consumes_its_text_and_run_sends_the_offered_command_once() {
        let (mut app, shell, mut chat) = test_app();
        app.assistant
            .start(TurnKind::Suggest, SUGGEST_QUESTION.into(), "test".into());
        app.assistant.push_token("```sh\nls -l\n```");
        app.assistant.finish(None);
        app.shown_suggestion = Some((app.tabs.active().id, 0));
        app.tabs.active_mut().session.foreground = Some("less".into());
        let mut blocked = vec![press(Key::Enter, Modifiers::CTRL, false)];
        assert_eq!(app.suggestion_shortcut(&mut blocked), None);
        assert_eq!(blocked, [press(Key::Enter, Modifiers::CTRL, false)]);
        app.tabs.active_mut().session.foreground = None;
        let mut events = vec![
            press(Key::A, Modifiers::ALT, false),
            Event::Text("a".into()),
        ];
        let discuss = app.suggestion_shortcut(&mut events).unwrap();
        assert_eq!(discuss, Action::Discuss(0));
        app.assistant_action(discuss);
        assert!(events.is_empty());
        assert!(app.assistant.prompt.contains("ls -l"));
        assert!(shell.is_empty() && chat.try_recv().is_err());

        events.push(press(Key::Enter, Modifiers::CTRL, false));
        let run = app.suggestion_shortcut(&mut events).unwrap();
        assert_eq!(run, Action::Run);
        app.assistant_action(run);
        assert!(events.is_empty());
        assert!(matches!(shell.try_recv(), Ok(PtyInput::Bytes(bytes)) if bytes == b"ls -l\r"));
        assert!(app.assistant.terminal_suggestion().is_none());
        app.assistant_action(Action::Run);
        assert!(shell.is_empty() && chat.try_recv().is_err());
    }

    #[test]
    fn shortcuts_are_consumed_in_order_and_leave_shell_keys_alone() {
        let ctrl = Modifiers::CTRL;
        let ctrl_shift = ctrl | Modifiers::SHIFT;
        let shell_keys = [
            press(Key::Tab, Modifiers::NONE, false),
            press(Key::K, ctrl_shift, false),
            press(Key::T, ctrl, false),
            press(Key::W, ctrl, false),
            press(Key::PageDown, Modifiers::NONE, false),
            press(Key::PageUp, Modifiers::SHIFT, false),
        ];
        let mut events = shell_keys.to_vec();
        events.extend([
            press(Key::T, ctrl_shift, false),
            press(Key::K, ctrl, false),
            press(Key::PageUp, ctrl, false),
            press(Key::W, ctrl_shift, false),
            press(Key::W, ctrl_shift, true),
            press(Key::PageDown, ctrl, false),
        ]);
        assert_eq!(
            take_shortcuts(&mut events),
            [
                Shortcut::Open,
                Shortcut::FocusComposer,
                Shortcut::Previous,
                Shortcut::Close,
                Shortcut::Next
            ]
        );
        assert_eq!(events, shell_keys);
    }
}
