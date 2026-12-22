use crate::{pty::Session, ui::terminal::TerminalView};

pub struct Tab {
    pub label: String,
    pub session: Session,
    pub terminal: TerminalView,
    pub status: String,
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
            label: format!("Shell {}", self.last_number),
            session,
            terminal: TerminalView::default(),
            status: "Starting shell…".into(),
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
    use crate::term::Terminal;
    use crossbeam_channel::{TryRecvError, unbounded};

    fn session() -> Session {
        Session {
            input: unbounded().0,
            status: unbounded().1,
            terminal: Terminal::new(),
        }
    }

    #[test]
    fn opening_tabs_assigns_increasing_labels_even_after_a_close() {
        let mut tabs = Tabs::new(session());
        assert_eq!(tabs.active().label, "Shell 1");
        tabs.open(session());
        assert_eq!(tabs.active().label, "Shell 2");
        tabs.close(1, || panic!("the first shell is still open"));
        tabs.open(session());
        assert_eq!(tabs.active().label, "Shell 3");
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
        assert_eq!(tabs.active().label, "Shell 4");
        tabs.close(1, || panic!("the first shell is still open"));
        assert_eq!(tabs.active().label, "Shell 1");
    }

    #[test]
    fn closing_the_last_tab_disconnects_it_and_requests_a_replacement() {
        let (input, writer) = unbounded();
        let mut tabs = Tabs::new(Session { input, ..session() });
        tabs.close(0, || {
            assert!(matches!(writer.try_recv(), Err(TryRecvError::Disconnected)));
            session()
        });
        assert_eq!(tabs.entries.len(), 1);
        assert_eq!(tabs.active().label, "Shell 2");
    }

    #[test]
    fn next_and_previous_wrap() {
        let mut tabs = Tabs::new(session());
        tabs.previous();
        tabs.next();
        assert_eq!(tabs.active().label, "Shell 1");
        tabs.open(session());
        tabs.open(session());
        tabs.next();
        assert_eq!(tabs.active().label, "Shell 1");
        tabs.previous();
        assert_eq!(tabs.active().label, "Shell 3");
        tabs.previous();
        assert_eq!(tabs.active().label, "Shell 2");
        tabs.next();
        assert_eq!(tabs.active().label, "Shell 3");
    }
}
