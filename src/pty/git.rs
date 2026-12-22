use std::{fs, io::ErrorKind, path::Path};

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

    #[test]
    fn resolves_directory_and_worktree_heads_from_nested_directories() {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap();
        let root = std::env::temp_dir().join(format!(
            "ai-term-git-{}-{}",
            std::process::id(),
            timestamp.as_nanos()
        ));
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
