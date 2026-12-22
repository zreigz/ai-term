use super::{Events, SYSTEM};
use crate::protocol::{AiEvent, Cli, InputMode};
use anyhow::{Context, Result, ensure};
use std::io::{self, Write};
use std::process::Stdio;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::oneshot;

fn inputs(profile: &Cli, message: &str) -> (Vec<String>, Option<String>) {
    let payload = format!("{SYSTEM}\n\n{message}\n");
    let mut argv = profile.args.clone();
    match profile.input_mode {
        InputMode::Stdin => (argv, Some(payload)),
        InputMode::Arg => {
            argv.push(payload);
            (argv, None)
        }
    }
}

pub(super) async fn test(profile: &Cli) -> Result<()> {
    let status = Command::new(&profile.command)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await
        .with_context(|| format!("Start {}", profile.command))?;
    ensure!(status.success(), "--version returned {status}");
    Ok(())
}

pub(super) async fn stream(
    profile: &Cli,
    message: String,
    events: &Events,
    cancel: oneshot::Receiver<()>,
) -> Result<()> {
    let (args, input) = inputs(profile, &message);
    let mut child = Command::new(&profile.command)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("Start {}", profile.command))?;
    let mut stdin = child.stdin.take().context("Missing CLI stdin")?;
    let stdout = child.stdout.take().context("Missing CLI stdout")?;
    let stderr = child.stderr.take().context("Missing CLI stderr")?;

    // Write and drain both pipes concurrently. A CLI may produce output before consuming stdin.
    let write = async move {
        if let Some(payload) = input {
            stdin.write_all(payload.as_bytes()).await?;
        }
        drop(stdin);
        Ok::<_, io::Error>(())
    };
    tokio::select! {
        biased;
        _ = cancel => { child.kill().await?; }
        result = async {
            let ((), (), errors, status) = tokio::try_join!(
                write, read_stdout(stdout, profile.strip_ansi, events), stderr_tail(stderr), child.wait()
            )?;
            ensure!(status.success(), "CLI returned {status}: {}", String::from_utf8_lossy(&errors).trim());
            Ok(())
        } => return result,
    }
    Ok(())
}

async fn stderr_tail(mut reader: impl AsyncRead + Unpin) -> io::Result<Vec<u8>> {
    let mut tail = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            return Ok(tail);
        }
        tail.extend_from_slice(&buf[..n]);
        tail.drain(..tail.len().saturating_sub(4096));
    }
}

// Pipe reads may split a UTF-8 character, even when no escape sequences are present.
struct Tokens<'a> {
    events: &'a Events,
    pending: Vec<u8>,
}

impl Write for Tokens<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        let mut ready = self.pending.len();
        if let Some(last) = self.pending.utf8_chunks().last()
            && let Err(e) = std::str::from_utf8(last.invalid())
            && e.error_len().is_none()
        {
            ready -= last.invalid().len();
        }
        if ready > 0 {
            self.events.send(AiEvent::Token(
                String::from_utf8_lossy(&self.pending[..ready]).into_owned(),
            ));
            self.pending.drain(..ready);
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

async fn read_stdout(
    mut reader: impl AsyncRead + Unpin,
    strip: bool,
    events: &Events,
) -> io::Result<()> {
    let mut tokens = Tokens {
        events,
        pending: Vec::new(),
    };
    let mut sink: Box<dyn Write + Send + '_> = if strip {
        Box::new(strip_ansi_escapes::Writer::new(&mut tokens))
    } else {
        Box::new(&mut tokens)
    };
    let mut buf = [0; 4096];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        sink.write_all(&buf[..n])?;
        sink.flush()?;
    }
    drop(sink);
    if !tokens.pending.is_empty() {
        events.send(AiEvent::Token("�".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{AiRequest, Backend, ProviderProfile};
    #[test]
    fn cli_argv_and_stdin_payload() {
        let mut cli = Cli {
            command: "helper".into(),
            args: vec!["--name".into(), "two words".into()],
            ..Default::default()
        };
        let request = AiRequest {
            profile: ProviderProfile {
                name: "test".into(),
                backend: Backend::Cli(cli.clone()),
            },
            terminal_context: "exit 127".into(),
            prompt: "explain this".into(),
            cwd: None,
        };
        let message = request.user_message();
        let (argv, stdin) = inputs(&cli, &message);
        assert_eq!(argv, cli.args);
        let payload = stdin.unwrap();
        assert!(payload.contains("exit 127") && payload.contains("explain this"));
        cli.input_mode = InputMode::Arg;
        let (argv, stdin) = inputs(&cli, &message);
        assert_eq!(&argv[..2], &cli.args);
        assert_eq!(&argv[2..], &[payload]);
        assert!(stdin.is_none());
    }
}
