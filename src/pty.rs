use crate::{protocol::PtyInput, term::Terminal};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use eframe::egui;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub struct Session {
    pub input: Sender<PtyInput>,
    pub terminal: Terminal,
    pub shell: PathBuf,
    pub shell_pid: Option<u32>,
    pub tty_name: Option<PathBuf>,
    pub foreground: Option<String>,
    pub status: String,
    events: Receiver<SessionEvent>,
}

pub enum SessionEvent {
    Connected {
        pid: Option<u32>,
        tty: Option<PathBuf>,
    },
    #[cfg(target_os = "linux")]
    Foreground(Option<String>),
    Stopped(String),
}

impl Session {
    pub fn new(shell: PathBuf, input: Sender<PtyInput>, events: Receiver<SessionEvent>) -> Self {
        Self {
            input,
            terminal: Terminal::new(),
            shell,
            shell_pid: None,
            tty_name: None,
            foreground: None,
            status: "Starting shell…".into(),
            events,
        }
    }

    pub fn poll(&mut self) {
        for event in self.events.try_iter() {
            match event {
                SessionEvent::Connected { pid, tty } => {
                    self.shell_pid = pid;
                    self.tty_name = tty;
                    self.status = format!("{} • connected", self.shell.display());
                }
                #[cfg(target_os = "linux")]
                SessionEvent::Foreground(command) => self.foreground = command,
                SessionEvent::Stopped(message) => {
                    self.foreground = None;
                    self.status = message;
                }
            }
        }
    }
}

pub fn start(ctx: egui::Context) -> Session {
    let shell = std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| if cfg!(windows) { "cmd.exe" } else { "bash" }.into());
    let (input, rx) = crossbeam_channel::unbounded();
    let (updates, events) = crossbeam_channel::unbounded();
    let session = Session::new(PathBuf::from(&shell), input, events);
    let parser = session.terminal.clone();
    thread::spawn(move || {
        let notify = |msg| {
            let _ = updates.send(msg);
            ctx.request_repaint();
        };
        if let Err(e) = run(Path::new(&shell), rx, parser, ctx.clone(), &notify) {
            notify(SessionEvent::Stopped(format!("Terminal error: {e:#}")));
        }
    });
    session
}

fn run(
    shell: &Path,
    rx: Receiver<PtyInput>,
    terminal: Terminal,
    ctx: egui::Context,
    notify: &impl Fn(SessionEvent),
) -> Result<()> {
    let pair = native_pty_system().openpty(PtySize::default())?;
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let mut cmd = CommandBuilder::new(shell);
    cmd.env("TERM", "xterm-256color");
    if let Ok(cwd) = std::env::current_dir() {
        cmd.cwd(cwd);
    }
    let mut child = pair.slave.spawn_command(cmd).context("Start shell")?;
    drop(pair.slave);
    let pid = child.process_id();
    #[cfg(unix)]
    let tty = pair.master.tty_name();
    #[cfg(not(unix))]
    let tty = None;
    notify(SessionEvent::Connected { pid, tty });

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

    #[cfg(target_os = "linux")]
    let (mut next_poll, mut foreground) = (std::time::Instant::now(), None);
    let result = loop {
        if let Some(status) = child.try_wait()? {
            notify(SessionEvent::Stopped(format!("Shell exited • {status}")));
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if std::time::Instant::now() >= next_poll {
            let command = pid.and_then(|pid| foreground_command(&*pair.master, pid));
            if command != foreground {
                foreground = command.clone();
                notify(SessionEvent::Foreground(command));
            }
            next_poll = std::time::Instant::now() + Duration::from_millis(400);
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

#[cfg(target_os = "linux")]
fn foreground_command(master: &dyn portable_pty::MasterPty, shell_pid: u32) -> Option<String> {
    let leader = u32::try_from(master.process_group_leader()?).ok()?;
    if leader == shell_pid {
        return None;
    }
    let name = std::fs::read_to_string(format!("/proc/{leader}/comm")).ok()?;
    let name = name.strip_suffix('\n').unwrap_or(&name);
    (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_foreground_job_sets_and_clears_the_pty_title() {
        let (input, rx) = crossbeam_channel::unbounded();
        let (updates, events) = crossbeam_channel::unbounded();
        let worker = thread::spawn(move || {
            run(
                Path::new("/bin/sh"),
                rx,
                Terminal::new(),
                egui::Context::default(),
                &|event| {
                    let _ = updates.send(event);
                },
            )
        });
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            next(),
            SessionEvent::Connected {
                pid: Some(_),
                tty: Some(_)
            }
        ));
        input
            .send(PtyInput::Bytes(b"set -m; /bin/cat\r".to_vec()))
            .unwrap();
        assert!(matches!(next(), SessionEvent::Foreground(Some(name)) if name == "cat"));
        input.send(PtyInput::Bytes(vec![4])).unwrap(); // EOF to cat; the shell takes the tty back.
        assert!(matches!(next(), SessionEvent::Foreground(None)));
        drop(input);
        worker.join().unwrap().unwrap();
    }
}
