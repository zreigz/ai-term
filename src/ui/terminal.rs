use crate::protocol::PtyInput;
use crate::pty::Session;
use crate::term::{Color, INITIAL_SIZE, InputModes, Selection};
use crate::ui::{assistant, theme};
use eframe::egui::{
    self, Align2, Color32, Event, Key, PointerButton, Rect, Response, Sense, TextStyle, Ui, Vec2,
};
use std::num::NonZeroU16;

pub struct TerminalView {
    pub size: (u16, u16),
    pub focus_next: bool,
    selection: Option<Selection>,
    wheel_remainder: f32,
    alternate_screen: bool,
}

impl Default for TerminalView {
    fn default() -> Self {
        Self {
            size: INITIAL_SIZE,
            focus_next: true,
            selection: None,
            wheel_remainder: 0.,
            alternate_screen: false,
        }
    }
}

impl TerminalView {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        session: &Session,
        suggestion: Option<assistant::TerminalSuggestion<'_>>,
        error_offer: bool,
    ) -> Option<assistant::Action> {
        let font = TextStyle::Monospace.resolve(ui.style());
        let cell = ui.fonts_mut(|f| egui::vec2(f.glyph_width(&font, 'M'), f.row_height(&font)));
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;
        ui.shrink_clip_rect(rect);
        let dimension = |points: f32, unit: f32| {
            NonZeroU16::new((points / unit) as u16).unwrap_or(NonZeroU16::MIN)
        };
        let rows = dimension(rect.height(), cell.y);
        let cols = dimension(rect.width(), cell.x);
        // Float above the final input row without resizing the PTY or its scrollback.
        let last_row = rect.top() + f32::from(rows.get() - 1) * cell.y;
        let header =
            (ui.text_style_height(&TextStyle::Button) + 4.).max(ui.spacing().interact_size.y);
        let anchored = |width: f32, height, bottom| {
            Align2::RIGHT_BOTTOM.align_size_within_rect(
                egui::vec2(rect.width().min(width), height),
                rect.with_max_y(bottom),
            )
        };
        let strip = suggestion.map(|s| {
            let mut height =
                header + cell.y + ui.text_style_height(&TextStyle::Small) + 2. * (4. + 8. + 1.);
            if s.kind == assistant::TurnKind::Suggest && s.explanation.is_some() {
                height += ui.text_style_height(&TextStyle::Body) + 4.;
            }
            anchored(rect.width(), height, last_row)
        });
        if self.size != (rows.get(), cols.get()) {
            self.size = (rows.get(), cols.get());
            self.selection = None;
            self.wheel_remainder = 0.;
            session.terminal.resize(rows, cols);
            let _ = session.input.try_send(PtyInput::Resize {
                rows: rows.get(),
                cols: cols.get(),
            });
            ui.ctx().request_repaint(); // The status bar was laid out before the grid.
        }
        let modes = session.terminal.input_modes();
        let offer = (error_offer && !modes.alternate_screen).then(|| {
            anchored(
                312.,
                header + 18.,
                strip.map_or(last_row, |card| card.top() - 4.),
            )
        });
        if self.alternate_screen != modes.alternate_screen {
            self.alternate_screen = modes.alternate_screen;
            self.selection = None;
            self.wheel_remainder = 0.;
        }
        if ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()) {
            self.handle_pointer(ui, &response, cell, session);
            let middle_click_pasted = ui.input_mut(|input| {
                consume_middle_click_paste(
                    &mut input.events,
                    rect,
                    strip,
                    offer,
                    modes.bracketed_paste,
                    |bytes| {
                        let _ = self.send_input(session, bytes);
                    },
                )
            });
            if self.focus_next
                || middle_click_pasted
                || response.clicked()
                || response.drag_started_by(PointerButton::Primary)
            {
                response.request_focus();
                self.focus_next = false;
            }
            if response.has_focus() {
                self.handle_keyboard(ui, &response, session, &modes);
            }
        }
        let grid = session.terminal.grid(self.selection);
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
            let (mut fg, mut bg) = (
                resolve(fg, theme::TEXT_PRIMARY),
                resolve(c.bg, theme::BG_TERMINAL),
            );
            if c.inverse {
                std::mem::swap(&mut fg, &mut bg);
            }
            if c.dim {
                fg = fg.gamma_multiply(0.65);
            }
            if bg != theme::BG_TERMINAL {
                painter.rect_filled(r, 0, bg);
            }
            if !c.text.is_empty() {
                painter.text(at, Align2::LEFT_TOP, c.text, font.clone(), fg);
            }
            if c.underline {
                painter.line_segment([r.left_bottom(), r.right_bottom()], (1.0, fg));
            }
        }
        if let Some(((r1, c1), (r2, c2))) = grid.selection {
            let highlight = ui.visuals().selection.bg_fill;
            for row in r1..=r2 {
                let left = if row == r1 { c1 } else { 0 };
                let right = if row == r2 { c2 } else { cols.get() };
                painter.rect_filled(
                    Rect::from_min_max(pos(row, left), pos(row + 1, right)),
                    0,
                    highlight,
                );
            }
        }
        if let Some((r, c)) = grid.cursor {
            let cursor = Rect::from_min_size(pos(r, c.min(cols.get() - 1)), cell);
            let color = if response.has_focus() {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            };
            painter.rect_stroke(cursor, 0, (1.0, color), egui::StrokeKind::Inside);
        }
        let command_action = suggestion
            .zip(strip)
            .and_then(|(s, area)| suggestion_strip(ui, area, s, modes.bracketed_paste));
        let offer_action = offer.and_then(|area| {
            overlay_frame(ui, area, "error-text-offer", |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let suggest = ui.button("Suggest");
                    ui.add(egui::Label::new("Screen contains error text").truncate());
                    suggest.clicked().then_some(assistant::Action::Suggest)
                })
                .inner
            })
        });
        command_action.or(offer_action)
    }

    fn handle_pointer(&mut self, ui: &Ui, response: &Response, cell: Vec2, session: &Session) {
        let (rows, cols) = self.size;
        let at = |pos: egui::Pos2| {
            let delta = pos - response.rect.min;
            (
                ((delta.y / cell.y) as u16).min(rows - 1),
                ((delta.x / cell.x) as u16).min(cols - 1),
            )
        };
        let primary = PointerButton::Primary;
        if response.clicked_by(primary) {
            self.selection = None;
        } else if response.drag_started_by(primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let anchor = at(origin);
            self.selection = Some(Selection {
                anchor,
                head: anchor,
            });
        }
        if (response.dragged_by(primary) || response.drag_stopped_by(primary))
            && let (Some(s), Some(pos)) = (&mut self.selection, response.interact_pointer_pos())
        {
            s.head = at(pos);
        }
        if response.drag_stopped_by(primary)
            && let Some(selection) = self.selection
        {
            let text = session.terminal.contents_between(selection);
            if !text.is_empty() {
                ui.ctx().output_mut(|o| {
                    o.commands
                        .push(egui::OutputCommand::TextSelectionSettled(text))
                });
            }
        }
        if response.hovered() && !self.alternate_screen {
            self.wheel_remainder += ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|event| {
                        let Event::MouseWheel { unit, delta, .. } = event else {
                            return None;
                        };
                        Some(match unit {
                            egui::MouseWheelUnit::Point => delta.y / cell.y,
                            egui::MouseWheelUnit::Line => delta.y,
                            egui::MouseWheelUnit::Page => delta.y * f32::from(rows),
                        })
                    })
                    .sum::<f32>()
            });
            let lines = self.wheel_remainder.trunc();
            self.wheel_remainder -= lines;
            if lines != 0. && session.terminal.scroll_by(lines as isize) {
                self.selection = None;
            }
        }
    }

    pub fn send_input(
        &mut self,
        session: &Session,
        bytes: Vec<u8>,
    ) -> Result<(), crossbeam_channel::TrySendError<PtyInput>> {
        session.terminal.set_scrollback(0);
        self.selection = None;
        self.wheel_remainder = 0.;
        session.input.try_send(PtyInput::Bytes(bytes))
    }

    fn handle_keyboard(
        &mut self,
        ui: &Ui,
        response: &Response,
        session: &Session,
        modes: &InputModes,
    ) {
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
        let mut copied = None;
        let mut request_paste = false;
        ui.input_mut(|input| {
            let has_paste = input.events.iter().any(|e| matches!(e, Event::Paste(_)));
            input.events.retain(|event| {
                match encode(event, modes, self.selection.is_some()) {
                    Some(Input::Bytes(bytes)) => {
                        let _ = self.send_input(session, bytes);
                    }
                    Some(Input::Copy) => {
                        copied = self.selection.map(|s| session.terminal.contents_between(s));
                    }
                    Some(Input::Paste) => request_paste = !has_paste,
                    Some(Input::ScrollPages(pages)) => {
                        if session.terminal.scroll_by(pages * self.size.0 as isize) {
                            self.selection = None;
                        }
                    }
                    None => return true,
                }
                false
            });
        });
        if let Some(text) = copied {
            ui.ctx().copy_text(text);
        }
        if request_paste {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
    }
}

fn overlay_frame(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    contents: impl FnOnce(&mut Ui) -> Option<assistant::Action>,
) -> Option<assistant::Action> {
    let mut strip = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .sense(Sense::click_and_drag()),
    );
    strip.shrink_clip_rect(rect);
    egui::Frame::new()
        .fill(theme::SUGGESTION_FILL)
        .stroke((1., theme::ACCENT_AI))
        .corner_radius(theme::CARD_RADIUS)
        .inner_margin(8)
        .show(&mut strip, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
            ui.spacing_mut().button_padding = egui::vec2(6., 2.);
            contents(ui)
        })
        .inner
}

fn suggestion_strip(
    ui: &mut Ui,
    rect: Rect,
    suggestion: assistant::TerminalSuggestion<'_>,
    bracketed: bool,
) -> Option<assistant::Action> {
    let is_suggest = suggestion.kind == assistant::TurnKind::Suggest;
    overlay_frame(ui, rect, "command-suggestion", |ui| {
        let action = ui
            .horizontal(|ui| {
                ui.label(
                    egui::RichText::new(if is_suggest {
                        "AI Suggestion"
                    } else {
                        "Suggestion"
                    })
                    .strong()
                    .color(theme::ACCENT_AI),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if is_suggest {
                        ui.button("Dismiss")
                            .clicked()
                            .then_some(assistant::Action::Dismiss)
                    } else {
                        assistant::command_buttons(ui, suggestion.command, bracketed)
                    }
                })
                .inner
            })
            .inner;
        if is_suggest && let Some(line) = suggestion.explanation {
            ui.add(egui::Label::new(line).truncate());
        }
        ui.add(egui::Label::new(egui::RichText::new(suggestion.command).monospace()).truncate());
        let hint = if is_suggest {
            "Tab Accept & Insert | Ctrl+Enter Run | Alt+A Discuss"
        } else {
            "Copy or Discuss in the assistant"
        };
        ui.add(
            egui::Label::new(egui::RichText::new(hint).small().color(theme::TEXT_MUTED)).truncate(),
        );
        action
    })
}

pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

fn consume_middle_click_paste(
    events: &mut Vec<Event>,
    rect: Rect,
    strip: Option<Rect>,
    offer: Option<Rect>,
    bracketed: bool,
    mut send: impl FnMut(Vec<u8>),
) -> bool {
    let before = events.len();
    events.retain(|event| {
        if let Event::MiddleClickPaste { pos, text } = event
            && rect.contains(*pos)
            && !strip.is_some_and(|strip| strip.contains(*pos))
            && !offer.is_some_and(|offer| offer.contains(*pos))
        {
            send(paste(text, bracketed));
            false
        } else {
            true
        }
    });
    events.len() != before
}

enum Input {
    Bytes(Vec<u8>),
    Copy,
    Paste,
    ScrollPages(isize),
}

fn encode(event: &Event, modes: &InputModes, selected: bool) -> Option<Input> {
    let seq = match event {
        Event::Text(s) | Event::Ime(egui::ImeEvent::Commit(s)) => {
            return Some(Input::Bytes(s.as_bytes().into()));
        }
        Event::Paste(s) => return Some(Input::Bytes(paste(s, modes.bracketed_paste))),
        Event::Copy if selected => return Some(Input::Copy),
        Event::Copy if !cfg!(target_os = "macos") => "\x03",
        Event::Cut if !cfg!(target_os = "macos") => "\x18",
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            let clipboard_shortcut =
                !modifiers.alt && ((modifiers.ctrl && modifiers.shift) || modifiers.mac_cmd);
            match key {
                Key::C if clipboard_shortcut || (selected && modifiers.ctrl && !modifiers.alt) => {
                    return Some(Input::Copy);
                }
                Key::V if clipboard_shortcut => return Some(Input::Paste),
                Key::PageUp if modifiers.shift => return Some(Input::ScrollPages(1)),
                Key::PageDown if modifiers.shift => return Some(Input::ScrollPages(-1)),
                _ => {}
            }
            if modifiers.ctrl && !modifiers.alt && !modifiers.shift {
                let name = key.name().as_bytes();
                if let [b'A'..=b'Z'] = name {
                    return Some(Input::Bytes(vec![name[0] - b'A' + 1]));
                }
            }
            match key {
                Key::Enter => "\r",
                Key::Backspace => "\x7f",
                Key::Tab => "\t",
                Key::Escape => "\x1b",
                Key::ArrowUp if modes.application_cursor => "\x1bOA",
                Key::ArrowUp => "\x1b[A",
                Key::ArrowDown if modes.application_cursor => "\x1bOB",
                Key::ArrowDown => "\x1b[B",
                Key::ArrowRight if modes.application_cursor => "\x1bOC",
                Key::ArrowRight => "\x1b[C",
                Key::ArrowLeft if modes.application_cursor => "\x1bOD",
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
    Some(Input::Bytes(seq.as_bytes().into()))
}

fn resolve(color: Color, default: Color32) -> Color32 {
    const ANSI: [[u8; 3]; 16] = [
        [48, 56, 73],
        [201, 111, 121],
        [124, 167, 130],
        [195, 164, 112],
        [116, 148, 198],
        [166, 133, 195],
        [109, 171, 177],
        [184, 193, 210],
        [103, 116, 139],
        [231, 148, 156],
        [161, 200, 161],
        [226, 195, 146],
        [151, 181, 227],
        [199, 165, 223],
        [145, 202, 207],
        [226, 232, 240],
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    #[test]
    fn middle_click_pastes_like_keyboard_paste_only_inside_terminal() {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(80., 24.));
        let text = "first\nsecond";
        let clipboard = Event::Paste(text.into());
        let middle_click = |pos| Event::MiddleClickPaste {
            pos,
            text: text.into(),
        };
        let outside = middle_click(egui::pos2(90., 12.));
        let strip = Rect::from_min_size(egui::pos2(40., 16.), egui::vec2(40., 8.));
        let over_strip = middle_click(strip.center());
        let offer = Rect::from_min_size(egui::pos2(45., 4.), egui::vec2(35., 8.));
        let over_offer = middle_click(offer.center());
        for bracketed_paste in [false, true] {
            let modes = InputModes {
                application_cursor: false,
                bracketed_paste,
                alternate_screen: false,
            };
            let Some(Input::Bytes(expected)) = encode(&clipboard, &modes, false) else {
                panic!("clipboard paste should produce PTY input");
            };
            let mut events = vec![
                outside.clone(),
                over_strip.clone(),
                over_offer.clone(),
                middle_click(rect.center()),
                clipboard.clone(),
            ];
            let mut sent = Vec::new();
            assert!(consume_middle_click_paste(
                &mut events,
                rect,
                Some(strip),
                Some(offer),
                bracketed_paste,
                |bytes| sent.push(bytes)
            ));
            assert_eq!(sent, [expected]);
            assert_eq!(
                events,
                [
                    outside.clone(),
                    over_strip.clone(),
                    over_offer.clone(),
                    clipboard.clone()
                ]
            );
        }
    }

    #[test]
    fn raw_clipboard_shortcuts_preserve_unselected_ctrl_c() {
        let modes = InputModes {
            application_cursor: false,
            bracketed_paste: true,
            alternate_screen: false,
        };
        let key = |key, modifiers, selected| {
            encode(
                &Event::Key {
                    key,
                    modifiers,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                },
                &modes,
                selected,
            )
        };
        assert!(
            matches!(key(Key::C, Modifiers::CTRL, false), Some(Input::Bytes(bytes)) if bytes == [3])
        );
        assert!(matches!(
            key(Key::C, Modifiers::CTRL, true),
            Some(Input::Copy)
        ));
        assert!(matches!(
            encode(&Event::Copy, &modes, true),
            Some(Input::Copy)
        ));
        for shortcut in [Modifiers::CTRL | Modifiers::SHIFT, Modifiers::MAC_CMD] {
            assert!(matches!(key(Key::C, shortcut, true), Some(Input::Copy)));
            assert!(matches!(key(Key::V, shortcut, false), Some(Input::Paste)));
        }
    }
}
