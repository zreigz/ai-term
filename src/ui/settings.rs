use crate::config::Config;
use crate::protocol::{AiCommand, Backend, Cli, GenAi, InputMode, Provider, ProviderProfile};
use eframe::egui::{self, Ui};

pub struct Settings {
    pub draft: Config,
    selected: usize,
    pub message: String,
    pub models: Vec<String>,
    pub waiting: bool,
    pub saving: bool,
}

pub enum Action {
    Close,
    Save,
    Diagnostic(AiCommand),
}

impl Settings {
    pub fn new(config: &Config) -> Self {
        Self {
            selected: config
                .profiles
                .iter()
                .position(|p| p.name == config.active)
                .unwrap_or(0),
            draft: config.clone(),
            message: String::new(),
            models: Vec::new(),
            waiting: false,
            saving: false,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, diagnostic_busy: bool) -> Option<Action> {
        let mut action = None;
        let mut open = true;
        let mut window = egui::Window::new("Profile settings")
            .frame(egui::Frame::window(&ctx.global_style()).inner_margin(12))
            .collapsible(false)
            .default_width(590.)
            .min_width(460.)
            .vscroll(true);
        if !self.saving {
            window = window.open(&mut open);
        }
        window.show(ctx, |ui| {
            ui.memory_mut(|m| m.set_modal_layer(ui.layer_id()));
            ui.add_enabled_ui(!self.waiting && !self.saving, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(155.);
                        ui.strong("Profiles");
                        for (i, p) in self.draft.profiles.iter().enumerate() {
                            if ui.selectable_label(i == self.selected, &p.name).clicked() {
                                self.selected = i;
                                self.models.clear();
                                self.message.clear();
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Add").clicked() {
                                let mut n = 1;
                                while self
                                    .draft
                                    .profiles
                                    .iter()
                                    .any(|p| p.name == format!("profile-{n}"))
                                {
                                    n += 1;
                                }
                                self.selected = self.draft.profiles.len();
                                self.draft.profiles.push(ProviderProfile {
                                    name: format!("profile-{n}"),
                                    backend: Backend::GenAi(GenAi::default()),
                                });
                                self.models.clear();
                                self.message.clear();
                            }
                            if ui
                                .add_enabled(
                                    self.draft.profiles.len() > 1,
                                    egui::Button::new("Delete"),
                                )
                                .clicked()
                            {
                                self.draft.profiles.remove(self.selected);
                                self.selected = self.selected.min(self.draft.profiles.len() - 1);
                                self.models.clear();
                                self.message.clear();
                            }
                        });
                        let has_codex = self
                            .draft
                            .profiles
                            .iter()
                            .any(|p| p.name.eq_ignore_ascii_case("codex"));
                        if ui
                            .add_enabled(!has_codex, egui::Button::new("Add Codex"))
                            .clicked()
                        {
                            self.selected = self.draft.profiles.len();
                            self.draft.profiles.push(ProviderProfile {
                                name: "codex".into(),
                                backend: Backend::Cli(Cli {
                                    command: "codex".into(),
                                    args: [
                                        "exec",
                                        "--skip-git-repo-check",
                                        "--ephemeral",
                                        "--color",
                                        "never",
                                        "--sandbox",
                                        "read-only",
                                        "-",
                                    ]
                                    .into_iter()
                                    .map(String::from)
                                    .collect(),
                                    input_mode: InputMode::Stdin,
                                    strip_ansi: true,
                                }),
                            });
                            self.models.clear();
                            self.message.clear();
                        }
                    });
                    ui.add_space(6.);
                    ui.vertical(|ui| {
                        let p = &mut self.draft.profiles[self.selected];
                        field(ui, "Name", &mut p.name);
                        let mut is_cli = matches!(p.backend, Backend::Cli(_));
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut is_cli, false, "GenAI");
                            ui.selectable_value(&mut is_cli, true, "CLI");
                        });
                        if is_cli != matches!(p.backend, Backend::Cli(_)) {
                            p.backend = if is_cli {
                                Backend::Cli(Cli::default())
                            } else {
                                Backend::GenAi(GenAi::default())
                            };
                            self.models.clear();
                        }
                        match &mut p.backend {
                            Backend::GenAi(g) => {
                                if let Some(cmd) =
                                    genai_form(ui, g, &mut self.models, diagnostic_busy)
                                {
                                    action = Some(Action::Diagnostic(cmd));
                                }
                            }
                            Backend::Cli(c) => cli_form(ui, c),
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!diagnostic_busy, egui::Button::new("Test connection"))
                                .clicked()
                            {
                                action =
                                    Some(Action::Diagnostic(AiCommand::TestConnection(p.clone())));
                            }
                            if ui
                                .button("Save")
                                .on_hover_text("Save all profiles and activate this profile")
                                .clicked()
                            {
                                self.draft.active = p.name.clone();
                                action = Some(Action::Save);
                            }
                        });
                    });
                });
            });
            if self.waiting || self.saving {
                ui.spinner();
            }
            if !self.message.is_empty() {
                ui.add(egui::Label::new(&self.message).wrap());
            }
        });
        if open { action } else { Some(Action::Close) }
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut String) {
    ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
}

fn genai_form(
    ui: &mut Ui,
    g: &mut GenAi,
    models: &mut Vec<String>,
    busy: bool,
) -> Option<AiCommand> {
    let previous = g.provider;
    egui::ComboBox::from_label("Provider")
        .selected_text(format!("{:?}", g.provider))
        .show_ui(ui, |ui| {
            for p in [
                Provider::Ollama,
                Provider::OpenAI,
                Provider::Anthropic,
                Provider::Gemini,
            ] {
                ui.selectable_value(&mut g.provider, p, format!("{p:?}"));
            }
        });
    if previous != g.provider {
        *g = match g.provider {
            Provider::Ollama => GenAi::default(),
            provider => GenAi {
                provider,
                model: String::new(),
                base_url: None,
                is_local: false,
                api_key_env: Some(
                    match provider {
                        Provider::OpenAI => "OPENAI_API_KEY",
                        Provider::Anthropic => "ANTHROPIC_API_KEY",
                        _ => "GEMINI_API_KEY",
                    }
                    .into(),
                ),
            },
        };
        models.clear();
    }
    field(ui, "Model", &mut g.model);
    ui.label("Base URL");
    let url = g.base_url.get_or_insert_with(String::new);
    if ui
        .add(
            egui::TextEdit::singleline(url)
                .hint_text("Provider default")
                .desired_width(f32::INFINITY),
        )
        .changed()
    {
        models.clear();
    }
    if url.is_empty() {
        g.base_url = None;
    }
    let mut refresh = None;
    if g.provider == Provider::Ollama {
        if ui
            .add_enabled(!busy, egui::Button::new("Refresh local models"))
            .clicked()
        {
            refresh = Some(AiCommand::FetchOllamaModels {
                base_url: g
                    .base_url
                    .clone()
                    .unwrap_or_else(|| "http://localhost:11434".into()),
            });
        }
        if !models.is_empty() {
            egui::ComboBox::from_label("Installed")
                .selected_text(&g.model)
                .show_ui(ui, |ui| {
                    for name in models.iter() {
                        ui.selectable_value(&mut g.model, name.clone(), name);
                    }
                });
        }
    }
    let mut env = g.api_key_env.is_some();
    ui.horizontal(|ui| {
        ui.label("Authentication");
        ui.selectable_value(&mut env, false, "None");
        ui.selectable_value(&mut env, true, "Env");
    });
    if env {
        field(
            ui,
            "API key environment variable",
            g.api_key_env.get_or_insert_with(String::new),
        );
    } else {
        g.api_key_env = None;
    }
    ui.checkbox(&mut g.is_local, "Local provider");
    refresh
}

fn cli_form(ui: &mut Ui, cli: &mut Cli) {
    field(ui, "Command", &mut cli.command);
    ui.label("Arguments");
    let mut remove = None;
    for (i, arg) in cli.args.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(arg)
                    .desired_width((ui.available_width() - 35.).max(60.)),
            );
            if ui
                .small_button("−")
                .on_hover_text("Remove argument")
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        cli.args.remove(i);
    }
    if ui.small_button("Add argument").clicked() {
        cli.args.push(String::new());
    }
    ui.horizontal(|ui| {
        ui.label("Input");
        ui.selectable_value(&mut cli.input_mode, InputMode::Stdin, "Stdin");
        ui.selectable_value(&mut cli.input_mode, InputMode::Arg, "Arg");
    });
    ui.checkbox(&mut cli.strip_ansi, "Strip ANSI escapes");
}
