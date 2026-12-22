use std::num::NonZeroU16;
use std::sync::{Arc, Mutex, MutexGuard};
use vt100::Parser;

pub use vt100::Color;

pub const INITIAL_SIZE: (u16, u16) = (24, 80);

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
    pub cursor: Option<(u16, u16)>,
    pub application_cursor: bool,
    pub bracketed_paste: bool,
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

    pub fn contents(&self) -> String {
        self.parser().screen().contents()
    }

    pub fn grid(&self) -> Grid {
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
            cursor: (!screen.hide_cursor()).then(|| screen.cursor_position()),
            application_cursor: screen.application_cursor(),
            bracketed_paste: screen.bracketed_paste(),
        }
    }
}
