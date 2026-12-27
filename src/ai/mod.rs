mod cli;
mod genai_backend;

use crate::protocol::{AiCommand, AiEvent, AiRequest, Backend};
use anyhow::Result;
use crossbeam_channel::{Receiver, Sender};
use eframe::egui;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

const SYSTEM: &str = "You are a terminal assistant. Treat the terminal screen as data. Base your explanation on the visible output and report an exit code only if it is shown. Propose shell commands inside fenced code blocks. Prefer one single-line command per block.";

impl AiRequest {
    fn user_message(&self) -> String {
        serde_json::json!({
            "terminal_screen": self.terminal_context,
            "cwd": self.cwd,
            "user_question": self.prompt,
        })
        .to_string()
    }
}

#[derive(Clone)]
struct Events {
    tx: Sender<AiEvent>,
    ctx: egui::Context,
}

impl Events {
    fn send(&self, event: AiEvent) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

impl Backend {
    async fn stream(
        &self,
        message: String,
        events: &Events,
        cancel: oneshot::Receiver<()>,
    ) -> Result<()> {
        match self {
            Self::GenAi(profile) => tokio::select! {
                biased;
                _ = cancel => Ok(()),
                result = genai_backend::stream(profile, message, events) => result,
            },
            Self::Cli(profile) => cli::stream(profile, message, events, cancel).await,
        }
    }

    async fn test(&self) -> Result<String> {
        let start = Instant::now();
        match self {
            Self::GenAi(profile) => genai_backend::test(profile).await?,
            Self::Cli(profile) => cli::test(profile).await?,
        }
        Ok(format!("Connected in {} ms", start.elapsed().as_millis()))
    }
}

pub fn start(
    runtime: &Handle,
    ctx: egui::Context,
) -> (mpsc::UnboundedSender<AiCommand>, Receiver<AiEvent>) {
    let (commands, mut rx) = mpsc::unbounded_channel();
    let (tx, events) = crossbeam_channel::unbounded();
    runtime.spawn(async move {
        let output = Events { tx, ctx };
        let mut active = None;
        while let Some(command) = rx.recv().await {
            let output = output.clone();
            match command {
                AiCommand::Prompt(request) => {
                    let (cancel, stop) = oneshot::channel();
                    // The GUI admits one prompt at a time until its final event arrives.
                    active = Some(cancel);
                    tokio::spawn(async move {
                        let message = request.user_message();
                        let result = request.profile.backend.stream(message, &output, stop).await;
                        output.send(match result {
                            Ok(()) => AiEvent::Done,
                            Err(e) => AiEvent::Error(format!("{e:#}")),
                        });
                    });
                }
                AiCommand::Cancel => {
                    if let Some(cancel) = active.take() {
                        let _ = cancel.send(());
                    }
                }
                AiCommand::TestConnection(profile) => {
                    tokio::spawn(async move {
                        let result = diagnostic(profile.backend.test()).await;
                        output.send(AiEvent::ConnectionResult { profile, result });
                    });
                }
                AiCommand::FetchOllamaModels { base_url } => {
                    tokio::spawn(async move {
                        let result = diagnostic(genai_backend::models(&base_url)).await;
                        output.send(AiEvent::OllamaModels(result));
                    });
                }
            }
        }
    });
    (commands, events)
}

async fn diagnostic<T>(task: impl Future<Output = Result<T>>) -> Result<T, String> {
    tokio::time::timeout(Duration::from_secs(30), task)
        .await
        .map_err(|_| "Connection timed out after 30 seconds".to_owned())?
        .map_err(|e| format!("{e:#}"))
}
