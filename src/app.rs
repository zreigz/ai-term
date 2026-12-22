use crate::ai;
use crate::config::Config;
use crate::protocol::{AiCommand, AiEvent, AiRequest};
use crate::pty::Session;
use crate::ui::{
    assistant::{self, Assistant},
    settings::{self, Settings},
    terminal::{self, TerminalView},
};
use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Ui};
use tokio::{runtime::Handle, sync::mpsc::UnboundedSender};

pub struct App {
    session: Session,
    terminal: TerminalView,
    status: String,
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
    pub fn new(session: Session, runtime: Handle, ctx: egui::Context) -> Self {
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
            session,
            terminal: TerminalView::default(),
            status: "Starting shell…".into(),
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
                    terminal_context: self.session.terminal.contents_live(),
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
                    let bracketed = self.session.terminal.input_modes().bracketed_paste;
                    if matches!(action, Action::Insert) && !bracketed && command.contains('\n') {
                        return;
                    }
                    let mut bytes = terminal::paste(command, bracketed);
                    if matches!(action, Action::Run) {
                        bytes.push(b'\r');
                    }
                    if self.terminal.send_input(&self.session, bytes).is_err() {
                        self.assistant.notice = Some("Shell is disconnected".into());
                    }
                    self.terminal.focus_next = true;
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
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(status) = self.session.status.try_recv() {
            self.status = status;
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
        egui::Panel::bottom("status")
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.small(&self.status);
                    ui.separator();
                    ui.small(format!(
                        "{}×{} (cols × rows)",
                        self.terminal.size.1, self.terminal.size.0
                    ));
                });
            });
        egui::Panel::right("assistant")
            .resizable(true)
            .default_size(335.)
            .min_size(250.)
            .max_size((ui.available_width() - 200.).max(250.))
            .show(ui, |ui| {
                if modal || self.loading {
                    ui.disable();
                }
                let bracketed = self.session.terminal.input_modes().bracketed_paste;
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
                self.terminal.show(ui, &self.session);
            });
        if let Some(s) = &mut self.settings
            && let Some(action) = s.show(ui.ctx(), self.diagnostic_busy)
        {
            self.settings_action(action);
        }
    }
}
