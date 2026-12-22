use std::num::NonZeroU16;
use std::sync::{Arc, Mutex, MutexGuard};
use vt100::Parser;

pub use vt100::Color;

pub const INITIAL_SIZE: (u16, u16) = (24, 80);

pub type CellPos = (u16, u16);

#[derive(Clone, Copy)]
pub struct Selection {
    pub anchor: CellPos,
    pub head: CellPos,
}

impl Selection {
    // Both pointer endpoints include the touched glyph. vt100 takes an exclusive end column.
    fn bounds(self, screen: &vt100::Screen) -> (CellPos, CellPos) {
        let (r1, mut c1) = self.anchor.min(self.head);
        let (r2, c2) = self.anchor.max(self.head);
        if screen
            .cell(r1, c1)
            .is_some_and(|c| c.is_wide_continuation())
        {
            c1 = c1.saturating_sub(1);
        }
        let width = if screen.cell(r2, c2).is_some_and(|c| c.is_wide()) {
            2
        } else {
            1
        };
        (
            (r1, c1),
            (r2, c2.saturating_add(width).min(screen.size().1.get())),
        )
    }
}

#[derive(Clone)]
pub struct Terminal(Arc<Mutex<Parser>>);

pub struct Cell {
    pub row: u16,
    pub col: u16,
    pub text: String,
    pub wide: bool,
    pub fg: Color,
    pub bg: Color,
    pub inverse: bool,
    pub underline: bool,
    pub bold: bool,
    pub dim: bool,
}

pub struct Grid {
    pub cells: Vec<Cell>,
    pub cursor: Option<CellPos>,
    pub selection: Option<(CellPos, CellPos)>,
}

pub struct InputModes {
    pub application_cursor: bool,
    pub bracketed_paste: bool,
    pub alternate_screen: bool,
}

impl Terminal {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Parser::new(
            Parser::DEFAULT_ROWS,
            Parser::DEFAULT_COLS,
            2000,
        ))))
    }

    fn parser(&self) -> MutexGuard<'_, Parser> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn process(&self, bytes: &[u8]) {
        self.parser().process(bytes);
    }

    pub fn resize(&self, rows: NonZeroU16, cols: NonZeroU16) {
        self.parser().set_size(rows, cols);
    }

    pub fn contents_live(&self) -> String {
        let mut parser = self.parser();
        let screen = parser.screen_mut();
        let offset = screen.scrollback();
        screen.set_scrollback(0);
        let contents = screen.contents();
        screen.set_scrollback(offset);
        contents
    }

    pub fn contents_between(&self, selection: Selection) -> String {
        let parser = self.parser();
        let screen = parser.screen();
        let ((r1, c1), (r2, c2)) = selection.bounds(screen);
        screen.contents_between(r1, c1, r2, c2)
    }

    pub fn set_scrollback(&self, offset: usize) {
        self.parser().screen_mut().set_scrollback(offset);
    }

    pub fn scroll_by(&self, rows: isize) -> bool {
        let mut parser = self.parser();
        let screen = parser.screen_mut();
        if screen.alternate_screen() {
            return false;
        }
        let old = screen.scrollback();
        screen.set_scrollback(old.saturating_add_signed(rows));
        screen.scrollback() != old
    }

    pub fn input_modes(&self) -> InputModes {
        let parser = self.parser();
        let screen = parser.screen();
        InputModes {
            application_cursor: screen.application_cursor(),
            bracketed_paste: screen.bracketed_paste(),
            alternate_screen: screen.alternate_screen(),
        }
    }

    pub fn grid(&self, selection: Option<Selection>) -> Grid {
        let parser = self.parser();
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        let mut cells = Vec::new();
        for row in 0..rows.get() {
            for col in 0..cols.get() {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation()
                    || (!cell.has_contents()
                        && cell.bgcolor() == Color::Default
                        && !cell.inverse()
                        && !cell.underline())
                {
                    continue;
                }
                cells.push(Cell {
                    row,
                    col,
                    text: cell.contents().into(),
                    wide: cell.is_wide(),
                    fg: cell.fgcolor(),
                    bg: cell.bgcolor(),
                    inverse: cell.inverse(),
                    underline: cell.underline(),
                    bold: cell.bold(),
                    dim: cell.dim(),
                });
            }
        }
        Grid {
            cells,
            cursor: (screen.scrollback() == 0 && !screen.hide_cursor())
                .then(|| screen.cursor_position()),
            selection: selection.map(|s| s.bounds(screen)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_includes_wide_glyphs_and_joins_wrapped_rows_in_either_direction() {
        let term = Terminal::new();
        term.resize(3.try_into().unwrap(), 4.try_into().unwrap());
        term.process("a界bc\r\nDE".as_bytes());
        for (anchor, head) in [((0, 2), (2, 0)), ((2, 0), (0, 2))] {
            assert_eq!(term.contents_between(Selection { anchor, head }), "界bc\nD");
        }
        for col in [1, 2] {
            let pos = (0, col);
            assert_eq!(
                term.contents_between(Selection {
                    anchor: pos,
                    head: pos
                }),
                "界"
            );
        }
    }

    #[test]
    fn scrollback_is_independent_of_live_context_and_alternate_screen() {
        let term = Terminal::new();
        term.resize(2.try_into().unwrap(), 8.try_into().unwrap());
        term.process(b"one\r\ntwo\r\nthree\r\nfour");
        assert!(term.scroll_by(100));
        assert_eq!(term.contents_live(), "three\nfour");
        assert_eq!(
            term.contents_between(Selection {
                anchor: (0, 0),
                head: (1, 2)
            }),
            "one\ntwo"
        );
        assert!(term.grid(None).cursor.is_none());
        assert!(!term.scroll_by(1));
        term.process(b"\x1b[?1049h");
        assert!(!term.scroll_by(1));
        assert!(term.grid(None).cursor.is_some());
        term.process(b"\x1b[?1049l");
        term.set_scrollback(0);
        assert!(term.grid(None).cursor.is_some());
    }
}
