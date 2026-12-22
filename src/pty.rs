use crate::{protocol::PtyInput, term::Terminal};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use eframe::egui;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{ErrorKind, Read, Write};
use std::thread;
use std::time::Duration;

pub struct Session {
    pub input: Sender<PtyInput>,
    pub status: Receiver<String>,
    pub terminal: Terminal,
}

pub fn start(ctx: egui::Context) -> Session {
    let (input, rx) = crossbeam_channel::unbounded();
    let (status_tx, status) = crossbeam_channel::unbounded();
    let terminal = Terminal::new();
    let parser = terminal.clone();
    thread::spawn(move || {
        let notify = |msg| {
            let _ = status_tx.send(msg);
            ctx.request_repaint();
        };
        if let Err(e) = run(rx, parser, ctx.clone(), &notify) {
            notify(format!("Terminal error: {e:#}"));
        }
    });
    Session {
        input,
        status,
        terminal,
    }
}

fn run(
    rx: Receiver<PtyInput>,
    terminal: Terminal,
    ctx: egui::Context,
    notify: &impl Fn(String),
) -> Result<()> {
    let pair = native_pty_system().openpty(PtySize::default())?;
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let shell = std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "cmd.exe".into()
            } else {
                "bash".into()
            }
        });
    let mut cmd = CommandBuilder::new(&shell);
    cmd.env("TERM", "xterm-256color");
    if let Ok(cwd) = std::env::current_dir() {
        cmd.cwd(cwd);
    }
    let mut child = pair.slave.spawn_command(cmd).context("Start shell")?;
    drop(pair.slave);
    notify(format!("{} • connected", shell.to_string_lossy()));

    thread::spawn(move || {
        let mut buf = [0; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    terminal.process(&buf[..n]);
                    ctx.request_repaint();
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break, // PTYs may report EIO instead of EOF when the slave closes.
            }
        }
    });

    let result = loop {
        if let Some(status) = child.try_wait()? {
            notify(format!("Shell exited • {status}"));
            return Ok(());
        }
        let result = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(PtyInput::Bytes(bytes)) => writer
                .write_all(&bytes)
                .and_then(|_| writer.flush())
                .map_err(Into::into),
            Ok(PtyInput::Resize { rows, cols }) => pair.master.resize(PtySize {
                rows,
                cols,
                ..PtySize::default()
            }),
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
            Err(RecvTimeoutError::Timeout) => continue,
        };
        if result.is_err() {
            break result;
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    result
}
