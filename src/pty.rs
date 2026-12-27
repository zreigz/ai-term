#[cfg(target_os = "linux")]
mod git;

use crate::{protocol::PtyInput, term::Terminal};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use eframe::egui;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;
use tokio::{runtime::Handle, sync::watch};

pub struct Session {
    pub input: Sender<PtyInput>,
    pub terminal: Terminal,
    pub shell: PathBuf,
    pub shell_pid: Option<u32>,
    pub tty_name: Option<PathBuf>,
    pub foreground: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    git_status: Option<watch::Receiver<Option<bool>>>,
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
    #[cfg(target_os = "linux")]
    Location {
        cwd: Option<String>,
        branch: Option<String>,
    },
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
            cwd: None,
            branch: None,
            git_status: None,
            status: "Starting shell…".into(),
            events,
        }
    }

    pub fn git_dirty(&self) -> Option<bool> {
        self.git_status.as_ref().and_then(|status| *status.borrow())
    }

    pub fn poll(&mut self, _runtime: &Handle, _ctx: &egui::Context) {
        for event in self.events.try_iter() {
            match event {
                SessionEvent::Connected { pid, tty } => {
                    self.shell_pid = pid;
                    self.tty_name = tty;
                    self.status = format!("{} • connected", self.shell.display());
                }
                #[cfg(target_os = "linux")]
                SessionEvent::Foreground(command) => self.foreground = command,
                #[cfg(target_os = "linux")]
                SessionEvent::Location { cwd, branch } => {
                    self.git_status = cwd
                        .as_ref()
                        .filter(|_| branch.is_some())
                        .map(|dir| git::watch_dirty(dir.clone(), _runtime, _ctx.clone()));
                    self.cwd = cwd;
                    self.branch = branch;
                }
                SessionEvent::Stopped(message) => {
                    self.foreground = None;
                    self.cwd = None;
                    self.branch = None;
                    self.git_status = None;
                    self.status = message;
                }
            }
        }
    }

    pub fn start_tab(&self, ctx: egui::Context) -> Session {
        #[cfg(target_os = "linux")]
        {
            let (reply, cwd) = crossbeam_channel::bounded(1);
            let _ = self.input.try_send(PtyInput::ObserveCwd(reply));
            // Only the new worker waits. A busy or disconnected source still allows a new shell.
            start_shell(ctx, self.shell.clone(), move || {
                cwd.recv_timeout(Duration::from_millis(400))
                    .ok()
                    .flatten()
                    .map(PathBuf::from)
            })
        }
        #[cfg(not(target_os = "linux"))]
        start(ctx, None)
    }
}

pub fn start(ctx: egui::Context, cwd: Option<PathBuf>) -> Session {
    let shell = std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| if cfg!(windows) { "cmd.exe" } else { "bash" }.into());
    start_shell(ctx, shell.into(), move || cwd)
}

fn start_shell(
    ctx: egui::Context,
    shell: PathBuf,
    cwd: impl FnOnce() -> Option<PathBuf> + Send + 'static,
) -> Session {
    let (input, rx) = crossbeam_channel::unbounded();
    let (updates, events) = crossbeam_channel::unbounded();
    let session = Session::new(shell.clone(), input, events);
    let parser = session.terminal.clone();
    thread::spawn(move || {
        let notify = |msg| {
            let _ = updates.send(msg);
            ctx.request_repaint();
        };
        if let Err(e) = run(&shell, cwd().as_deref(), rx, parser, ctx.clone(), &notify) {
            notify(SessionEvent::Stopped(format!("Terminal error: {e:#}")));
        }
    });
    session
}

fn run(
    shell: &Path,
    cwd: Option<&Path>,
    rx: Receiver<PtyInput>,
    terminal: Terminal,
    ctx: egui::Context,
    notify: &impl Fn(SessionEvent),
) -> Result<()> {
    let pair = native_pty_system().openpty(PtySize::default())?;
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let spawn = |cwd: Option<&Path>| {
        let mut cmd = CommandBuilder::new(shell);
        cmd.env("TERM", "xterm-256color");
        if let Some(cwd) = cwd {
            cmd.cwd(cwd);
        }
        pair.slave.spawn_command(cmd)
    };
    let spawn_default = || spawn(std::env::current_dir().ok().as_deref());
    let mut child = match cwd.filter(|dir| dir.is_dir()) {
        Some(dir) => spawn(Some(dir)).or_else(|_| spawn_default()),
        None => spawn_default(),
    }
    .context("Start shell")?;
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
    #[cfg(target_os = "linux")]
    let (mut cwd, mut branch) = (None, None);
    #[cfg(target_os = "linux")]
    let mut refresh_cwd = || {
        let observed = pid.and_then(shell_cwd);
        let observed_branch = observed
            .as_deref()
            .and_then(|dir| git::branch(Path::new(dir)));
        if observed != cwd || observed_branch != branch {
            cwd = observed.clone();
            branch = observed_branch;
            notify(SessionEvent::Location {
                cwd: observed.clone(),
                branch: branch.clone(),
            });
        }
        observed
    };
    let result = loop {
        if let Some(status) = child.try_wait()? {
            notify(SessionEvent::Stopped(format!("Shell exited • {status}")));
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if std::time::Instant::now() >= next_poll {
            refresh_cwd();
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
            #[cfg(target_os = "linux")]
            Ok(PtyInput::ObserveCwd(reply)) => {
                let _ = reply.try_send(refresh_cwd());
                Ok(())
            }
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
fn shell_cwd(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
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
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::time::{Instant, SystemTime};

    fn wait_for(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < deadline, "timed out waiting for the shell");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_for_cwd(session: &mut Session, expected: Option<&Path>, ctx: &egui::Context) {
        wait_for(|| {
            session.poll(&Handle::current(), ctx);
            session.cwd.as_deref().map(Path::new) == expected
        });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn observes_cd_and_refreshes_the_directory_when_opening_a_tab() {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap();
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ai-term-{}-{}",
            std::process::id(),
            timestamp.as_nanos()
        ));
        let subdir = root.join("sub dir");
        std::fs::create_dir(&root).unwrap();
        let git_dir = root.join(".git");
        std::fs::create_dir(&git_dir).unwrap();
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir(&subdir).unwrap();
        std::fs::create_dir(root.join(OsStr::from_bytes(b"bad-\xff"))).unwrap();

        let ctx = egui::Context::default();
        let mut source = start_shell(ctx.clone(), "/bin/sh".into(), {
            let root = root.clone();
            move || Some(root)
        });
        wait_for_cwd(&mut source, Some(&root), &ctx);
        assert_eq!(source.branch.as_deref(), Some("main"));
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
        wait_for(|| {
            source.poll(&Handle::current(), &ctx);
            source.branch.as_deref() == Some("topic")
        });
        source
            .input
            .send(PtyInput::Bytes(b"cd 'sub dir'\r".to_vec()))
            .unwrap();
        wait_for_cwd(&mut source, Some(&subdir), &ctx);

        // The shell has completed cd, but the GUI still has the previous observation.
        source
            .input
            .send(PtyInput::Bytes(b"cd ..\r".to_vec()))
            .unwrap();
        let pid = source.shell_pid.unwrap();
        wait_for(|| shell_cwd(pid).as_deref() == root.to_str());
        let mut tab = source.start_tab(ctx.clone());
        wait_for_cwd(&mut tab, Some(&root), &ctx);
        assert_eq!(tab.branch.as_deref(), Some("topic"));
        tab.input.send(PtyInput::Bytes(b"exit\r".to_vec())).unwrap();
        wait_for(|| {
            tab.poll(&Handle::current(), &ctx);
            tab.status.starts_with("Shell exited")
        });
        assert_eq!(tab.branch, None);

        source
            .input
            .send(PtyInput::Bytes(b"cd bad-*\r".to_vec()))
            .unwrap();
        wait_for_cwd(&mut source, None, &ctx);
        assert_eq!(source.branch, None);
        let mut fallback = source.start_tab(ctx.clone());
        wait_for_cwd(&mut fallback, Some(&std::env::current_dir().unwrap()), &ctx);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_foreground_job_sets_and_clears_the_pty_title() {
        let (input, rx) = crossbeam_channel::unbounded();
        let (updates, events) = crossbeam_channel::unbounded();
        let worker = thread::spawn(move || {
            run(
                Path::new("/bin/sh"),
                None,
                rx,
                Terminal::new(),
                egui::Context::default(),
                &|event| {
                    let _ = updates.send(event);
                },
            )
        });
        let next = || loop {
            let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
            if !matches!(event, SessionEvent::Location { .. }) {
                break event;
            }
        };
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
