//! A sheet of named picture tiles, or the same choices side by side by
//! controller. The inspection well shares the tile's source and tooltip.
use super::button::{self, Button};
use super::card::{Shown, picture};
use super::icon::Icon;
use super::menu::{self, MenuRow};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{across, end_at, fill, label, line, mid, text, touch};
use super::words;
use crate::theme;
use dear_imgui_rs::{Key, MouseButton, Ui};

pub(crate) struct Tile<'a> {
    pub name: &'a str,
    pub art: Option<Shown>,
    pub note: String,
    pub fallback: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Pick(usize, usize),
    Replace,
    Copy(usize),
    Clear,
    Listen,
    Cancel,
}

#[derive(Default)]
pub(crate) struct Hit {
    pub hover: Option<usize>,
    pub action: Option<Action>,
}

pub(crate) struct Board<'a> {
    pub sets: &'a [&'a str],
    pub order: &'a [usize],
    pub set: usize,
    pub unit: usize,
    pub compare: bool,
    pub listening: bool,
    pub stock: usize,
}

fn centred(ui: &Ui, at: [f32; 2], size: [f32; 2], words: &str, colour: [f32; 4]) {
    let shown = words::fit(ui, words, size[0]);
    let x = mid(at[0], size[0], ui.calc_text_size(&shown)[0]);
    text(ui, &theme::paint(), x, at[1], size[1], size[0], colour, &shown);
}

impl Board<'_> {
    fn sources(&self, ui: &Ui, hit: &mut Hit) {
        for (i, name) in self.sets.iter().enumerate() {
            if i != self.set
                && MenuRow::new(&format!("controls-source-{i}"), name)
                    .does("Copies this control's picture without changing its binding")
                    .show(ui)
            {
                hit.action = Some(Action::Copy(i));
            }
        }
    }

    fn tile(&self, ui: &Ui, at: [f32; 2], [w, h]: [f32; 2], cell: [usize; 2], tile: &Tile<'_>, hit: &mut Hit) {
        let [set, unit] = cell;
        let picked = self.set == set && self.unit == unit;
        let id = format!("controls-tile-{set}-{unit}");
        let name = format!("{} · {}", self.sets[set], tile.name);
        let does = if set < self.stock {
            "Use New set to make an editable copy"
        } else if set != self.set {
            "Pick this column before dropping a picture here"
        } else {
            "Pick this control, or drop a picture here to replace it"
        };
        let tip = Tip::new(&name, does).note(&tile.note).key(if set < self.stock { Bound::Own("N") } else { Bound::Focused("Return") });
        ui.set_cursor_screen_pos(at);
        let on = touch(ui, &label("", &id), [w, h], &tip);
        let dl = theme::paint();
        let rest = if picked { t::SELECTED_CARD } else { theme::FLAT_BUTTON };
        fill(&dl, on.min, on.max, on.ease(rest, t::FIELD_HOVER, t::BUTTON_PRESS));
        if picked {
            line(&dl, on.min, on.max, t::LINK);
        }
        let gap = space::icon();
        let caption = ui.text_line_height() + gap;
        let image_h = if self.compare { h } else { (h - caption * 2.0).max(1.0) };
        if let Some((texture, pixels)) = tile.art {
            picture::fitted(
                ui,
                texture,
                pixels.map(|n| n as f32),
                [[at[0] + gap, at[1]], [(w - 2.0 * gap).max(1.0), image_h]],
                if self.compare { 1.0 } else { 2.0 },
                if tile.fallback { theme::faded(theme::IMAGE, 0.45) } else { theme::IMAGE },
            );
        } else if self.compare {
            centred(ui, at, [w, h], "Disc", t::DIM);
        }
        if !self.compare {
            let below = if tile.art.is_some() { at[1] + image_h } else { mid(at[1], h, caption) };
            centred(ui, [at[0], below], [w, caption], tile.name, t::TEXT);
            if tile.fallback {
                centred(ui, [at[0], below + caption], [w, caption], "Xbox", t::DIM);
            }
        }
        on.ring(ui, &dl, picked);
        if on.hovered && set == self.set {
            hit.hover = Some(unit);
        }
        if self.listening {
            return;
        }
        let asked = on.asks_menu(ui);
        if on.clicked || asked || on.focused && !picked {
            hit.action = Some(Action::Pick(set, unit));
        }
        if set < self.stock {
            return;
        }
        if picked && (on.key(ui, Key::Enter) || on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) {
            hit.action = Some(Action::Replace);
        }
        if let Some(_popup) = menu::context_at(ui, &id, on.rect(), asked) {
            menu::sub(ui, "controls-from", "Copy from another set", "Choose the set to copy this picture from", None, || {
                self.sources(ui, hit)
            });
            if MenuRow::new("controls-clear", "Restore Xbox")
                .does("Uses the Xbox picture for this control")
                .off(tile.fallback.then_some("This control already uses the Xbox picture"))
                .show(ui)
            {
                hit.action = Some(Action::Clear);
            }
        }
    }

    /// The table and the grid walk in visual order, independent of the
    /// order the font stores its code points in.
    fn moved(&self, columns: usize, dx: isize, dy: isize) -> Action {
                            let i = self.order.iter().position(|u| *u == unit).unwrap_or(0);
        let dest = |n: usize, d: isize, end: usize| n.saturating_add_signed(d).min(end - 1);
        let (set, row) = if self.compare {
            (dest(self.set, dx, self.sets.len()), dest(i, dy, self.order.len()))
        } else {
            let col = dest(i % columns, dx, columns);
            let row = dest(i / columns, dy, self.order.len().div_ceil(columns));
            (self.set, (row * columns + col).min(self.order.len() - 1))
        };
        Action::Pick(set, self.order[row])
    }

    /// One strip stays in reach when the comparison table scrolls.
    pub(crate) fn draw(&self, ui: &Ui, room: [f32; 2], keys: bool, tiles: &[Tile<'_>], prompts: &[Prompt<'_>]) -> Hit {
        let mut hit = Hit::default();
        let [x, y] = ui.cursor_screen_pos();
        let edge = space::edge().min(room[1] * 0.06);
        let gap = space::icon();
        let row_h = size::row() + 2.0;
        let strip = (room[1] * 0.15).clamp(row_h * 2.0, row_h * 3.5);
        let height = (room[1] - strip - 3.0 * edge).max(1.0);
        let width = (room[0] - 4.0 * edge).max(1.0);
        ui.set_cursor_screen_pos([x + 2.0 * edge, y + edge]);
        across(ui, if self.compare { "##controls-table" } else { "##controls-grid" }, [width, height], || {
            let [a, b] = ui.cursor_screen_pos();
            let available = ui.content_region_avail()[0].max(1.0);
            let name_w = tiles.iter().map(|t| ui.calc_text_size(t.name)[0]).fold(0.0, f32::max) + 2.0 * gap;
            let cols = if self.compare {
                self.sets.len()
            } else if available >= name_w * 6.0 {
                6
            } else {
                3
            };
            let rows = if self.compare { self.order.len() } else { self.order.len().div_ceil(cols) };
            let (pitch, tall) = if self.compare {
                (((available - name_w) / cols as f32).floor().max(size::FORM_LABEL_MIN), row_h)
            } else {
                (
                    (available / cols as f32).floor().max(1.0),
                    (height / rows as f32).floor().clamp(ui.text_line_height() * 3.0 + 2.0 * gap, row_h * 6.7),
                )
            };
            let top = if self.compare { b + tall } else { b + ((height - rows as f32 * tall) * 0.5).max(0.0).floor() };
            let left = if self.compare { a + name_w } else { a };
            if self.compare {
                for (col, name) in self.sets.iter().enumerate() {
                    let x = left + pitch * col as f32;
                    centred(ui, [x, b], [pitch, tall], name, if col == self.set { t::LINK } else { t::LABEL });
                }
            }
            for (i, &unit) in self.order.iter().enumerate() {
                let row = if self.compare { i } else { i / cols };
                let y = top + row as f32 * tall;
                if self.compare {
                    text(ui, &theme::paint(), a, y, tall, name_w - gap, t::LABEL, tiles[unit].name);
                }
                for col in 0..if self.compare { cols } else { 1 } {
                    let set = if self.compare { col } else { self.set };
                    let pos = if self.compare { col } else { i % cols };
                    let pad = if self.compare { 0.0 } else { gap * 0.5 };
                    let at = [left + pos as f32 * pitch + pad, y + pad];
                    let tile = &tiles[col * self.order.len() + unit];
                    self.tile(ui, at, [(pitch - 2.0 * pad).max(1.0), tall - 2.0 * pad], [set, unit], tile, &mut hit);
                }
            }
            if keys && !self.listening {
                for (key, dx, dy) in [(Key::LeftArrow, -1, 0), (Key::RightArrow, 1, 0), (Key::UpArrow, 0, -1), (Key::DownArrow, 0, 1)]
                {
                    if ui.is_key_pressed(key) {
                        let moved = self.moved(cols, dx, dy);
                        if let Action::Pick(set, unit) = moved {
                            let i = self.order.iter().position(|u| *u == unit).unwrap_or(0);
                            let row = if self.compare { i + 1 } else { i / cols };
                            let col = if self.compare { set } else { i % cols };
                            let start = [(left - a) + col as f32 * pitch, row as f32 * tall];
                            if start[0] < ui.scroll_x() || start[0] + pitch > ui.scroll_x() + available {
                                ui.set_scroll_x((start[0] - (available - pitch) * 0.5).max(0.0));
                            }
                            if start[1] < ui.scroll_y() || start[1] + tall > ui.scroll_y() + height {
                                ui.set_scroll_y((start[1] - (height - tall) * 0.5).max(0.0));
                            }
                        }
                        hit.action = Some(moved);
                    }
                }
                if self.set >= self.stock && ui.is_key_pressed_with_repeat(Key::Enter, false) {
                    hit.action = Some(Action::Replace);
                }
            }
        });
        draw_prompts(ui, [x + 2.0 * edge, y + height + 2.0 * edge], [width, strip], prompts);
        end_at(ui, [x, y + room[1]]);
        hit
    }

    pub(crate) fn inspect(&self, ui: &Ui, room: [f32; 2], tile: &Tile<'_>, physical: &str) -> Hit {
        let mut hit = Hit::default();
        let [x, y] = ui.cursor_screen_pos();
        let width = room[0];
        let edge = space::edge();
        let gap = space::icon();
        let h = size::button();
        let tall = (room[1] - 5.0 * h - 4.0 * edge).clamp(3.0 * h, 12.0 * h);
        let locked = (self.set < self.stock).then_some("Use New set to make an editable copy");
        let tip =
            Tip::new(tile.name, locked.unwrap_or("Choose a picture or drop one here")).note(&tile.note).key(Bound::Focused("Return"));
        let off = locked.or(self.listening.then_some("Stop listening before changing the picture"));
        let on = {
            let _off = super::touch::disabled::off(ui, off);
            touch(ui, &label("", "controls-button-picture"), [width, tall], &tip)
        };
        let dl = theme::paint();
        let face = on.ease(t::DOCUMENT, t::FIELD_HOVER, t::BUTTON_PRESS);
        fill(&dl, on.min, on.max, face);
        if let Some((id, pixels)) = tile.art {
            let [pw, ph] = pixels.map(|n| n as f32);
            let scale = ((width - 4.0 * edge) / pw).min((tall - 4.0 * edge) / ph).min(10.0).max(0.01);
            let (w, h) = (pw * scale, ph * scale);
            let left = mid(x, width, w);
            let top = mid(y, tall, h);
            let step = space::word().max(1.0);
            for row in 0..(h / step).ceil() as usize {
                for col in 0..(w / step).ceil() as usize {
                    let a = [left + col as f32 * step, top + row as f32 * step];
                    let b = [(a[0] + step).min(left + w), (a[1] + step).min(top + h)];
                    fill(&dl, a, b, if (row + col) % 2 == 0 { t::PANE } else { t::WINDOW });
                }
            }
            super::easel::square(ui, true, || {
                picture::part(ui, id, [[left, top], [left + w, top + h]], [[0.0; 2], [1.0; 2]], theme::IMAGE);
            });
            line(&dl, [left, top], [left + w, top + h], t::FIELD_LINE);
        } else {
            centred(ui, [x, y], [width, tall], "Open a disc to see the Xbox picture", t::DIM);
        }
        on.ring(ui, &dl, false);
        if on.hovered {
            hit.hover = Some(self.unit);
        }
        if locked.is_none() && on.clicked {
            hit.action = Some(Action::Replace);
        }
        let replace = Button::new("controls-replace", "Replace…", "Choose a picture for this control")
            .icon(Icon::FolderOpen)
            .key(Bound::Own("Return"))
            .off(off);
        let copy =
            Button::new("controls-copy", "Copy from another set…", "Choose the set whose picture to use").icon(Icon::Copy).off(off);
        let wide = replace.natural(ui) + edge + copy.natural(ui) <= width - 2.0 * edge;
        ui.set_cursor_screen_pos([x + edge, y + tall + gap]);
        if replace.show(ui) {
            hit.action = Some(Action::Replace);
        }
        if wide {
            ui.same_line_with_spacing(0.0, edge);
        } else {
            ui.set_cursor_screen_pos([x + edge, y + tall + 2.0 * gap + h]);
        }
        let open = copy.show(ui);
        button::fly_out(ui, "controls-copy", open, || self.sources(ui, &mut hit));
        let y = y + tall + gap + edge + h + if wide { 0.0 } else { gap + h };
        let how = format!("Press a different control to replace {physical}. Escape stops listening.");
        let (words, key) = if self.listening {
            ("Listening…", Bound::Own("Escape"))
        } else if physical != tile.name {
            (physical, Bound::Own("P"))
        } else {
            ("Press a button", Bound::Own("P"))
        };
        let listen = Button::new("controls-listen", words, &how).icon(Icon::Controller).key(key).off(locked);
        let label_w = ui.calc_text_size("Pressed by")[0];
        let start = mid(x, width, label_w + edge + listen.natural(ui)).max(x + edge);
        text(ui, &dl, start, y, h, label_w, t::LABEL, "Pressed by");
        ui.set_cursor_screen_pos([start + label_w + edge, y]);
        if listen.show(ui) {
            hit.action = Some(if self.listening { Action::Cancel } else { Action::Listen });
        }
        hit
    }
}

/// A real line of a game font where one is available. The words are
/// also readable with no disc. Keep glyphs at native size as space narrows.
pub(crate) struct Part<'a> {
    pub art: Option<Shown>,
    pub words: &'a str,
}

pub(crate) struct Prompt<'a> {
    pub parts: Vec<Part<'a>>,
    pub backdrop: Option<Shown>,
}

fn draw_prompts(ui: &Ui, [x, y]: [f32; 2], [w, h]: [f32; 2], prompts: &[Prompt<'_>]) {
    let gap = space::icon();
    let width = |part: &Part<'_>| part.art.map_or_else(|| ui.calc_text_size(part.words)[0], |(_, s)| s[0] as f32);
    let lengths: Vec<f32> = prompts.iter().map(|p| p.parts.iter().map(&width).sum::<f32>() + gap * 2.0).collect();
    let row_width = lengths.iter().sum::<f32>();
    let widest = lengths.iter().copied().fold(0.0, f32::max);
    let n = prompts.len() as f32;
    let draw = |[mut left, y]: [f32; 2], room: [f32; 2]| {
        let dl = theme::paint();
        for (i, p) in prompts.iter().enumerate() {
            let cell = if widest * n <= room[0] { room[0] / n } else { lengths[i] + (room[0] - row_width) / n };
            let size = [[left, y], [left + cell, y + room[1]]];
            fill(
                &dl,
                size[0],
                size[1],
                match i {
                    0 => t::SPACE,
                    1 => t::WELL,
                    _ => t::DOCUMENT,
                },
            );
            if let Some((id, [pw, ph])) = p.backdrop {
                let ratio = cell * ph as f32 / (room[1] * pw as f32);
                let half = [0.5 * ratio.min(1.0), 0.5 * (1.0 / ratio).min(1.0)];
                picture::part(ui, id, size, [half.map(|v| 0.5 - v), half.map(|v| 0.5 + v)], theme::faded(theme::IMAGE, 0.45));
            }
            let mut px = mid(left, cell, lengths[i] - 2.0 * gap);
            for part in &p.parts {
                let span = width(part);
                if let Some((texture, [_, ph])) = part.art {
                    let py = mid(y, room[1], ph as f32);
                    super::icon::part(ui, texture, [px, py], [px + span, py + ph as f32], [0.0; 2], [1.0; 2]);
                } else {
                    text(ui, &dl, px, y, room[1], span, t::SPLASH_TEXT, part.words);
                }
                px += span;
            }
            line(&dl, size[0], size[1], t::LINE);
            left += cell;
        }
    };
    if row_width > w {
        ui.set_cursor_screen_pos([x, y]);
        across(ui, "##controls-prompt-strip", [w, h], || {
            draw(ui.cursor_screen_pos(), [row_width, (h - size::row()).max(size::row())]);
            ui.dummy([row_width, (h - size::row()).max(size::row())]);
        });
    } else {
        draw([x, y], [w, h]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrows_follow_picture_order_and_compare_preserves_the_control() {
        let board = Board {
            sets: &["First", "Second"],
            order: &[0, 1, 14, 15, 2, 3],
            unit: 14,
            set: 0,
            listening: false,
            compare: false,
            stock: 0,
        };
        assert_eq!(board.moved(3, 0, 1), Action::Pick(0, 3));
        assert_eq!(board.moved(3, 1, 0), Action::Pick(0, 14));
        assert_eq!(board.moved(3, -1, 0), Action::Pick(0, 1));
        let table = Board { compare: true, ..board };
        assert_eq!(table.moved(2, 1, 0), Action::Pick(1, 14));
        assert_eq!(table.moved(2, 0, 1), Action::Pick(0, 15));
    }
}
