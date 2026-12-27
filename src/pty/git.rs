use eframe::egui;
use std::{fs, io::ErrorKind, path::Path, process::Stdio, time::Duration};
use tokio::{io, process::Command, runtime::Handle, sync::watch, time};

pub(super) fn watch_dirty(
    cwd: String,
    runtime: &Handle,
    ctx: egui::Context,
) -> watch::Receiver<Option<bool>> {
    let (observed, result) = watch::channel(None);
    runtime.spawn(async move {
        tokio::select! {
            biased;
            // Moving away, closing the tab or exiting the shell drops the receiver.
            _ = observed.closed() => {}
            () = async {
                loop {
                    let dirty = worktree_dirty(Path::new(&cwd)).await;
                    if dirty != *observed.borrow() {
                        observed.send_replace(dirty);
                        ctx.request_repaint();
                    }
                    time::sleep(Duration::from_secs(2)).await;
                }
            } => {}
        }
    });
    result
}

async fn worktree_dirty(cwd: &Path) -> Option<bool> {
    time::timeout(Duration::from_secs(3), async {
        let mut child = Command::new("git")
            .args([
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--untracked-files=normal",
            ])
            .current_dir(cwd)
            .env_remove("GIT_DIR")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        // Drain even large listings without retaining paths or filling the child's pipe.
        let bytes = io::copy(child.stdout.as_mut()?, &mut io::sink())
            .await
            .ok()?;
        child.wait().await.ok()?.success().then_some(bytes > 0)
    })
    .await
    .ok()
    .flatten()
}

pub(super) fn branch(cwd: &Path) -> Option<String> {
    if !cwd.is_dir() {
        return None;
    }
    for dir in cwd.ancestors() {
        let marker = dir.join(".git");
        match fs::symlink_metadata(&marker) {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return None,
            Ok(_) => {}
        }
        let git_dir = if marker.is_dir() {
            marker
        } else {
            let pointer = read_file(&marker)?;
            let target = strip_line_ending(&pointer).strip_prefix("gitdir: ")?;
            if target.is_empty() {
                return None;
            }
            dir.join(target)
        };
        let head = read_file(&git_dir.join("HEAD"))?;
        return parse_head(&head).map(str::to_owned);
    }
    None
}

fn read_file(path: &Path) -> Option<String> {
    if path.is_file() {
        fs::read_to_string(path).ok()
    } else {
        None
    }
}

fn strip_line_ending(text: &str) -> &str {
    text.strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text)
}

fn parse_head(head: &str) -> Option<&str> {
    let head = strip_line_ending(head);
    if let Some(name) = head.strip_prefix("ref: refs/heads/") {
        if name.ends_with('.')
            || name.contains("..")
            || name.contains("@{")
            || name.contains([' ', '~', '^', ':', '?', '*', '[', '\\'])
            || name.bytes().any(|byte| byte.is_ascii_control())
            || name
                .split('/')
                .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
        {
            return None;
        }
        return Some(name);
    }
    (head.len() == 40 && head.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| &head[..7])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::SystemTime;

    #[test]
    fn parses_branch_refs_and_detached_heads() {
        assert_eq!(parse_head("ref: refs/heads/main\n"), Some("main"));
        assert_eq!(
            parse_head("ref: refs/heads/feature/界面\r\n"),
            Some("feature/界面")
        );
        assert_eq!(
            parse_head("fEDcBa9876543210fedcba9876543210fedcba98"),
            Some("fEDcBa9")
        );
    }

    #[test]
    fn rejects_malformed_heads() {
        for head in [
            "",
            "deadbee",
            "0123456789abcdef0123456789abcdef0123456g",
            "ref: refs/tags/v1",
            "ref: refs/heads/",
            "ref: refs/heads/bad name",
            "ref: refs/heads/bad..name",
            "ref: refs/heads/bad//name",
            "ref: refs/heads/topic/.hidden",
            "ref: refs/heads/main.lock",
            "ref: refs/heads/main\nextra",
            "ref: refs/heads/main\n\n",
        ] {
            assert_eq!(parse_head(head), None, "{head:?}");
        }
    }

    fn temp_dir() -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap();
        let dir = std::env::temp_dir().join(format!(
            "ai-term-git-{}-{}",
            std::process::id(),
            timestamp.as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn porcelain_distinguishes_clean_untracked_staged_and_failed_status() {
        async fn next_status(observed: &mut watch::Receiver<Option<bool>>) -> Option<bool> {
            time::timeout(Duration::from_secs(8), observed.changed())
                .await
                .expect("timed out waiting for git status")
                .unwrap();
            *observed.borrow()
        }

        let root = temp_dir();
        let nested = root.join("subdir");
        fs::create_dir(&nested).unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(&root)
                    .env_clear()
                    .env("PATH", std::env::var_os("PATH").unwrap())
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "--quiet"]);
        git(&["config", "status.showUntrackedFiles", "no"]);
        assert_eq!(worktree_dirty(&nested).await, Some(false));
        let file = root.join("new-file");
        fs::write(&file, "change").unwrap();
        assert_eq!(worktree_dirty(&nested).await, Some(true));
        fs::remove_file(&file).unwrap();
        assert_eq!(worktree_dirty(&nested).await, Some(false));
        fs::write(&file, "to stage").unwrap();
        git(&["add", "--", "new-file"]);
        let mut observed = watch_dirty(
            nested.to_str().unwrap().into(),
            &Handle::current(),
            egui::Context::default(),
        );
        assert_eq!(next_status(&mut observed).await, Some(true));
        fs::write(root.join(".git/index"), "corrupt index").unwrap();
        assert_eq!(next_status(&mut observed).await, None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resolves_directory_and_worktree_heads_from_nested_directories() {
        let root = temp_dir();
        let nested = root.join("worktree/subdir");
        fs::create_dir_all(&nested).unwrap();
        assert_eq!(branch(&nested), None);

        let git_dir = root.join(".git");
        fs::create_dir(&git_dir).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(branch(&nested).as_deref(), Some("main"));

        let marker = root.join("worktree/.git");
        fs::write(&marker, "gitdir: ../.git/worktrees/topic\n").unwrap();
        assert_eq!(branch(&nested), None);
        let worktree_dir = git_dir.join("worktrees/topic");
        fs::create_dir_all(&worktree_dir).unwrap();
        let head = worktree_dir.join("HEAD");
        fs::write(&head, "ref: refs/heads/topic\n").unwrap();
        assert_eq!(branch(&nested).as_deref(), Some("topic"));
        fs::write(&marker, format!("gitdir: {}\n", worktree_dir.display())).unwrap();
        assert_eq!(branch(&nested).as_deref(), Some("topic"));
        fs::write(head, b"ref: refs/heads/bad-\xff\n").unwrap();
        assert_eq!(branch(&nested), None);

        fs::remove_dir_all(root).unwrap();
    }
}
