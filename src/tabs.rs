use crate::{pty::Session, ui::terminal::TerminalView};
use std::{borrow::Cow, path::Path};

pub struct Tab {
    pub id: usize,
    pub session: Session,
    pub terminal: TerminalView,
}

impl Tab {
    pub fn label(&self) -> String {
        let mut label = self
            .session
            .shell
            .file_name()
            .map(|name| name.to_string_lossy())
            .filter(|name| !name.chars().any(char::is_control))
            .map_or_else(|| format!("Shell {}", self.id), |name| name.into_owned());
        let suffix = self
            .session
            .foreground
            .as_deref()
            .map(Cow::Borrowed)
            .or_else(|| self.session.tty_name.as_deref().and_then(tty_label));
        if let Some(suffix) = suffix {
            label.push_str(": ");
            label.push_str(&suffix);
        }
        const LIMIT: usize = 24;
        if label.chars().count() > LIMIT {
            label = label.chars().take(LIMIT - 1).chain(['…']).collect();
        }
        label
    }
}

fn tty_label(tty: &Path) -> Option<Cow<'_, str>> {
    let name = match tty.strip_prefix("/dev") {
        Ok(relative) => relative.as_os_str(),
        Err(_) => tty.file_name()?,
    }
    .to_string_lossy();
    (!name.is_empty() && !name.chars().any(char::is_control)).then_some(name)
}

pub struct Tabs {
    pub entries: Vec<Tab>,
    pub active_index: usize,
    last_number: usize,
}

impl Tabs {
    pub fn new(session: Session) -> Self {
        let mut tabs = Self {
            entries: Vec::new(),
            active_index: 0,
            last_number: 0,
        };
        tabs.open(session);
        tabs
    }

    pub fn active(&self) -> &Tab {
        &self.entries[self.active_index]
    }

    pub fn active_mut(&mut self) -> &mut Tab {
        &mut self.entries[self.active_index]
    }

    pub fn open(&mut self, session: Session) {
        self.last_number += 1;
        self.active_index = self.entries.len();
        self.entries.push(Tab {
            id: self.last_number,
            session,
            terminal: TerminalView::default(),
        });
    }

    pub fn select(&mut self, index: usize) {
        self.active_index = index;
        self.active_mut().terminal.focus_next = true;
    }

    pub fn next(&mut self) {
        self.select((self.active_index + 1) % self.entries.len());
    }

    pub fn previous(&mut self) {
        self.select(
            self.active_index
                .checked_sub(1)
                .unwrap_or(self.entries.len() - 1),
        );
    }

    pub fn close(&mut self, index: usize, replacement: impl FnOnce() -> Session) {
        self.entries.remove(index);
        if self.entries.is_empty() {
            self.open(replacement());
        } else if index < self.active_index {
            self.select(self.active_index - 1);
        } else {
            self.select(self.active_index.min(self.entries.len() - 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::{TryRecvError, unbounded};

    fn session() -> Session {
        Session::new(Default::default(), unbounded().0, unbounded().1)
    }

    #[test]
    fn labels_prefer_the_foreground_command_to_the_idle_tty_name() {
        let mut tabs = Tabs::new(session());
        let tab = tabs.active_mut();
        tab.session.shell = std::path::Path::new("bin").join("bash");
        assert_eq!(tab.label(), "bash");
        tab.session.tty_name = Some("/dev/pts/1".into());
        assert_eq!(tab.label(), "bash: pts/1");
        tab.session.foreground = Some("cargo".into());
        assert_eq!(tab.label(), "bash: cargo");
        tab.session.foreground = Some("界".repeat(25));
        assert_eq!(tab.label(), format!("bash: {}…", "界".repeat(17)));
        tab.session.foreground = None;
        tab.session.tty_name = Some("/dev/ttys001".into());
        assert_eq!(tab.label(), "bash: ttys001");
        tab.session.tty_name = Some("/dev/bad\nname".into());
        assert_eq!(tab.label(), "bash");
    }

    #[test]
    fn unavailable_shell_names_get_increasing_fallback_labels() {
        let mut tabs = Tabs::new(session());
        assert_eq!(tabs.active().label(), "Shell 1");
        tabs.open(session());
        assert_eq!(tabs.active().label(), "Shell 2");
        tabs.close(1, || panic!("the first shell is still open"));
        tabs.open(session());
        assert_eq!(tabs.active().label(), "Shell 3");
    }

    #[test]
    fn closing_a_middle_tab_preserves_the_active_shell_or_selects_its_neighbor() {
        let mut tabs = Tabs::new(session());
        tabs.open(session());
        tabs.open(session());
        tabs.open(session());
        tabs.active().session.terminal.process(b"fourth shell");
        tabs.close(1, || panic!("other tabs are open"));
        assert_eq!(
            tabs.active().session.terminal.contents_live(),
            "fourth shell"
        );
        tabs.select(1);
        tabs.close(1, || panic!("other tabs are open"));
        assert_eq!(tabs.active().label(), "Shell 4");
        tabs.close(1, || panic!("the first shell is still open"));
        assert_eq!(tabs.active().label(), "Shell 1");
    }

    #[test]
    fn closing_the_last_tab_disconnects_it_and_requests_a_replacement() {
        let (input, writer) = unbounded();
        let mut initial = session();
        initial.input = input;
        let mut tabs = Tabs::new(initial);
        tabs.close(0, || {
            assert!(matches!(writer.try_recv(), Err(TryRecvError::Disconnected)));
            session()
        });
        assert_eq!(tabs.entries.len(), 1);
        assert_eq!(tabs.active().label(), "Shell 2");
    }

    #[test]
    fn next_and_previous_wrap() {
        let mut tabs = Tabs::new(session());
        tabs.previous();
        tabs.next();
        assert_eq!(tabs.active().label(), "Shell 1");
        tabs.open(session());
        tabs.open(session());
        tabs.next();
        assert_eq!(tabs.active().label(), "Shell 1");
        tabs.previous();
        assert_eq!(tabs.active().label(), "Shell 3");
        tabs.previous();
        assert_eq!(tabs.active().label(), "Shell 2");
        tabs.next();
        assert_eq!(tabs.active().label(), "Shell 3");
    }
}
