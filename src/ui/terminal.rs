use crate::protocol::PtyInput;
use crate::pty::Session;
use crate::term::{Color, INITIAL_SIZE};
use eframe::egui::{self, Align2, Color32, Event, FontId, Key, Rect, Sense, Ui, Vec2};
use std::num::NonZeroU16;

pub const BACKGROUND: Color32 = Color32::from_rgb(15, 18, 22);
const FOREGROUND: Color32 = Color32::from_rgb(219, 224, 229);

pub struct TerminalView {
    pub size: (u16, u16),
    pub focus_next: bool,
    pub bracketed_paste: bool,
}

impl Default for TerminalView {
    fn default() -> Self {
        Self {
            size: INITIAL_SIZE,
            focus_next: true,
            bracketed_paste: false,
        }
    }
}

impl TerminalView {
    pub fn show(&mut self, ui: &mut Ui, session: &Session) {
        let font = FontId::monospace(15.0);
        let cell = ui.fonts_mut(|f| egui::vec2(f.glyph_width(&font, 'M'), f.row_height(&font)));
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click());
        let rect = response.rect;
        let dimension = |points: f32, unit: f32| {
            NonZeroU16::new((points / unit) as u16).unwrap_or(NonZeroU16::MIN)
        };
        let rows = dimension(rect.height(), cell.y);
        let cols = dimension(rect.width(), cell.x);
        if self.size != (rows.get(), cols.get()) {
            self.size = (rows.get(), cols.get());
            session.terminal.resize(rows, cols);
            let _ = session.input.try_send(PtyInput::Resize {
                rows: rows.get(),
                cols: cols.get(),
            });
        }
        let grid = session.terminal.grid();
        self.bracketed_paste = grid.bracketed_paste;
        let origin = rect.min;
        let pos = |row: u16, col: u16| origin + cell * Vec2::new(f32::from(col), f32::from(row));
        for c in grid.cells {
            let at = pos(c.row, c.col);
            let r = Rect::from_min_size(
                at,
                egui::vec2(if c.wide { 2. * cell.x } else { cell.x }, cell.y),
            );
            let fg = match c.fg {
                Color::Idx(i @ 0..8) if c.bold => Color::Idx(i + 8),
                color => color,
            };
            let (mut fg, mut bg) = (resolve(fg, FOREGROUND), resolve(c.bg, BACKGROUND));
            if c.inverse {
                std::mem::swap(&mut fg, &mut bg);
            }
            if c.dim {
                fg = fg.gamma_multiply(0.65);
            }
            if bg != BACKGROUND {
                painter.rect_filled(r, 0, bg);
            }
            if !c.text.is_empty() {
                painter.text(at, Align2::LEFT_TOP, c.text, font.clone(), fg);
            }
            if c.underline {
                painter.line_segment([r.left_bottom(), r.right_bottom()], (1.0, fg));
            }
        }
        if ui.is_enabled() && (self.focus_next || response.clicked()) {
            response.request_focus();
            self.focus_next = false;
        }
        if let Some((r, c)) = grid.cursor {
            let cursor = Rect::from_min_size(pos(r, c.min(cols.get() - 1)), cell);
            let color = if response.has_focus() {
                FOREGROUND
            } else {
                Color32::DARK_GRAY
            };
            painter.rect_stroke(cursor, 0, (1.0, color), egui::StrokeKind::Inside);
        }
        if response.has_focus() && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()) {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
            ui.input_mut(|input| {
                input.events.retain(|event| {
                    if let Some(bytes) =
                        encode(event, grid.application_cursor, grid.bracketed_paste)
                    {
                        let _ = session.input.try_send(PtyInput::Bytes(bytes));
                        false
                    } else {
                        true
                    }
                });
            });
        }
    }
}

pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

fn encode(event: &Event, application_cursor: bool, bracketed: bool) -> Option<Vec<u8>> {
    let seq = match event {
        Event::Text(s) | Event::Ime(egui::ImeEvent::Commit(s)) => return Some(s.as_bytes().into()),
        Event::Paste(s) => return Some(paste(s, bracketed)),
        Event::Copy if !cfg!(target_os = "macos") => "\x03",
        Event::Cut if !cfg!(target_os = "macos") => "\x18",
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            if modifiers.ctrl && !modifiers.alt && !modifiers.shift {
                let name = key.name().as_bytes();
                if let [b'A'..=b'Z'] = name {
                    return Some(vec![name[0] - b'A' + 1]);
                }
            }
            match key {
                Key::Enter => "\r",
                Key::Backspace => "\x7f",
                Key::Tab => "\t",
                Key::Escape => "\x1b",
                Key::ArrowUp if application_cursor => "\x1bOA",
                Key::ArrowUp => "\x1b[A",
                Key::ArrowDown if application_cursor => "\x1bOB",
                Key::ArrowDown => "\x1b[B",
                Key::ArrowRight if application_cursor => "\x1bOC",
                Key::ArrowRight => "\x1b[C",
                Key::ArrowLeft if application_cursor => "\x1bOD",
                Key::ArrowLeft => "\x1b[D",
                Key::Home => "\x1b[H",
                Key::End => "\x1b[F",
                Key::Delete => "\x1b[3~",
                Key::PageUp => "\x1b[5~",
                Key::PageDown => "\x1b[6~",
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(seq.as_bytes().into())
}

fn resolve(color: Color, default: Color32) -> Color32 {
    const ANSI: [[u8; 3]; 16] = [
        [0, 0, 0],
        [205, 60, 65],
        [92, 175, 96],
        [202, 166, 64],
        [80, 125, 198],
        [174, 101, 178],
        [65, 170, 174],
        [200, 200, 200],
        [115, 115, 115],
        [255, 98, 105],
        [138, 224, 145],
        [255, 214, 99],
        [128, 165, 245],
        [230, 154, 228],
        [114, 219, 218],
        [255, 255, 255],
    ];
    let rgb = match color {
        Color::Default => return default,
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Idx(i @ 0..16) => ANSI[i as usize],
        Color::Idx(i @ 16..232) => {
            let i = i - 16;
            let level = |c| if c == 0 { 0 } else { 55 + c * 40 };
            [level(i / 36), level(i / 6 % 6), level(i % 6)]
        }
        Color::Idx(i) => [8 + (i - 232) * 10; 3],
    };
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}
