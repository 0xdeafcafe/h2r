//! A sheet of named picture tiles, or the same choices side by side by
//! controller. The inspection well shares the tile's source and tooltip.
use super::button::{self, Button};
use super::card::{Shown, picture};
use super::form::Property;
use super::icon::Icon;
use super::menu::{self, MenuRow};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{across, end_at, fill, label, line, mid, text, touch};
use super::words;
use crate::theme;
use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};

const TILE_SIZE: [f32; 2] = [136.0, 144.0];
const ART_ZONE: f32 = 48.0;
const ART_GAP: f32 = 12.0;
const CAPTION_LINE: f32 = 16.0;
const FALLBACK_TOP: f32 = 20.0;
const FALLBACK_ALPHA: f32 = 0.52;
const SELECTED_EDGE: f32 = 2.0;
const PROMPT_HEIGHT: f32 = 76.0;
const PROMPT_EDGE: f32 = 1.0;
const PROMPT_INSET: f32 = 20.0;
const PROMPT_BOTTOM: f32 = 24.0;
const PROMPT_MENU: [f32; 4] = theme::rgb(3, 21, 45);
const PICKUP_SHADE: f32 = 1.0 / 3.0;
const INSPECT_WELL: f32 = 240.0;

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
    let dl = theme::paint();
    let _clip = dl.clip(at, [at[0] + size[0], at[1] + size[1]]);
    let shown = words::fit(ui, words, size[0]);
    let x = mid(at[0], size[0], ui.calc_text_size(&shown)[0]);
    text(ui, &dl, x, at[1], size[1], size[0], colour, &shown);
}

/// Fit the nominal tile if there is room, then keep the wide grid until
/// the names need a narrower column count.
fn grid_columns(available: f32, name_w: f32, gap: f32) -> (usize, f32) {
    let fits = |cols: usize, cell: f32| available >= cols as f32 * (cell + gap) - gap;
    let cols = if fits(6, name_w.min(TILE_SIZE[0])) { 6 } else if fits(3, name_w.min(TILE_SIZE[0])) { 3 } else { 1 };
    let cell = ((available + gap) / cols as f32 - gap).floor().clamp(1.0, TILE_SIZE[0]);
    (cols, cell)
}

fn grid_span(cells: usize, cell: f32, gap: f32) -> f32 {
    cells as f32 * cell + cells.saturating_sub(1) as f32 * gap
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
        let does = if self.listening {
            "Stop listening before choosing another button"
        } else if set < self.stock {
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
        let _clip = dl.clip(on.min, on.max);
        let rest = if picked { t::SELECTED_CARD } else { t::DOCUMENT };
        let hover = if picked { t::SELECTED_CARD } else { t::FIELD_HOVER };
        let face = if self.listening { rest } else { on.ease(rest, hover, t::BUTTON_PRESS) };
        fill(&dl, on.min, on.max, face);
        if picked {
            line(&dl, on.min, on.max, t::LINK);
            if !self.compare && w > 2.0 * SELECTED_EDGE {
                let inset = SELECTED_EDGE - 1.0;
                line(&dl, on.min.map(|v| v + inset), on.max.map(|v| v - inset), t::LINK);
            }
        }
        let gap = space::icon();
        let image_top = if self.compare { at[1] } else { mid(at[1], h, ART_ZONE + ART_GAP + CAPTION_LINE) };
        let image_h = if self.compare { h } else { ART_ZONE };
        if let Some((texture, pixels)) = tile.art {
            picture::fitted(
                ui,
                texture,
                pixels.map(|n| n as f32),
                [[at[0] + gap, image_top], [(w - 2.0 * gap).max(1.0), image_h]],
                if self.compare { 1.0 } else { 2.0 },
                if tile.fallback { theme::faded(theme::IMAGE, FALLBACK_ALPHA) } else { theme::IMAGE },
            );
        } else if self.compare {
            centred(ui, at, [w, h], "Disc", t::DIM);
        }
        if !self.compare {
            let below = image_top + ART_ZONE + ART_GAP;
            centred(ui, [at[0], below], [w, CAPTION_LINE], tile.name, t::TEXT);
            if tile.fallback {
                let _font = words::push_caption(ui);
                let _fade = ui.push_style_var(StyleVar::Alpha(ui.clone_style().alpha() * FALLBACK_ALPHA));
                centred(ui, [at[0], below + FALLBACK_TOP], [w, CAPTION_LINE], "Xbox", t::TEXT);
            }
        }
        if picked && !self.compare && w > 2.0 * SELECTED_EDGE {
            super::touch::finish(ui, &dl, on.min.map(|v| v + SELECTED_EDGE), on.max.map(|v| v - SELECTED_EDGE), on.focused, true);
        } else {
            on.ring(ui, &dl, picked);
        }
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
        let i = self.order.iter().position(|u| *u == self.unit).unwrap_or(0);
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
        let [width, height] = room;
        if self.sets.is_empty() || self.order.is_empty() || width < 1.0 || height < 1.0 {
            return hit;
        }
        fill(&theme::paint(), [x, y], [x + width, y + height], t::DOCUMENT);
        let gap = space::icon();
        let row_h = size::PROPERTY;
        let strip = if prompts.is_empty() { 0.0 } else { (PROMPT_HEIGHT + 2.0 * PROMPT_EDGE).min(height * 0.5) };
        let bottom = if prompts.is_empty() { 0.0 } else { PROMPT_BOTTOM.min((height - strip) * 0.5) };
        let board_h = (height - strip - bottom).max(1.0);
        let compare_edge = if self.compare { space::edge().min((width - 1.0) * 0.25).min((board_h - 1.0) * 0.5) } else { 0.0 };
        ui.set_cursor_screen_pos([x + 2.0 * compare_edge, y + compare_edge]);
        let board_size = [width - 4.0 * compare_edge, board_h - 2.0 * compare_edge];
        across(ui, if self.compare { "##controls-table" } else { "##controls-grid" }, board_size, || {
            let [a, b] = ui.cursor_screen_pos();
            let [available, visible_h] = ui.content_region_avail().map(|n| n.max(1.0));
            let name_w = tiles.iter().map(|t| ui.calc_text_size(t.name)[0]).fold(0.0, f32::max) + 2.0 * gap;
            let (cols, cell, grid_gap) = if self.compare {
                let cols = self.sets.len();
                let w = ((available - name_w) / cols as f32).floor().max(size::FORM_LABEL_MIN);
                (cols, [w, row_h], 0.0)
            } else {
                let (cols, w) = grid_columns(available, name_w, gap);
                (cols, [w, TILE_SIZE[1]], gap)
            };
            let rows = self.order.len().div_ceil(cols);
            let start = if self.compare {
                [name_w, row_h]
            } else {
                [
                    mid(0.0, available, grid_span(cols, cell[0], grid_gap)).max(0.0),
                    mid(0.0, visible_h, grid_span(rows, cell[1], grid_gap)).max(0.0),
                ]
            };
            let pitch = cell.map(|n| n + grid_gap);
            if self.compare {
                for (col, name) in self.sets.iter().enumerate() {
                    let x = a + start[0] + pitch[0] * col as f32;
                    centred(ui, [x, b], cell, name, if col == self.set { t::LINK } else { t::LABEL });
                }
            }
            for (i, &unit) in self.order.iter().enumerate() {
                let row = if self.compare { i } else { i / cols };
                let y = b + start[1] + row as f32 * pitch[1];
                if self.compare {
                    text(ui, &theme::paint(), a, y, cell[1], name_w - gap, t::LABEL, tiles[unit].name);
                }
                for col in 0..if self.compare { cols } else { 1 } {
                    let set = if self.compare { col } else { self.set };
                    let pos = if self.compare { col } else { i % cols };
                    let at = [a + start[0] + pos as f32 * pitch[0], y];
                    let tile = &tiles[col * self.order.len() + unit];
                    self.tile(ui, at, cell, [set, unit], tile, &mut hit);
                }
            }
            if keys && !self.listening {
                for (key, dx, dy) in [(Key::LeftArrow, -1, 0), (Key::RightArrow, 1, 0), (Key::UpArrow, 0, -1), (Key::DownArrow, 0, 1)]
                {
                    if ui.is_key_pressed(key) {
                        let moved = self.moved(cols, dx, dy);
                        if let Action::Pick(set, unit) = moved {
                            let i = self.order.iter().position(|u| *u == unit).unwrap_or(0);
                            let row = if self.compare { i } else { i / cols };
                            let col = if self.compare { set } else { i % cols };
                            let at = [start[0] + col as f32 * pitch[0], start[1] + row as f32 * pitch[1]];
                            if at[0] < ui.scroll_x() || at[0] + cell[0] > ui.scroll_x() + available {
                                ui.set_scroll_x((at[0] - (available - cell[0]) * 0.5).max(0.0));
                            }
                            if at[1] < ui.scroll_y() || at[1] + cell[1] > ui.scroll_y() + visible_h {
                                ui.set_scroll_y((at[1] - (visible_h - cell[1]) * 0.5).max(0.0));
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
        if !prompts.is_empty() && strip >= 1.0 {
            let inset = PROMPT_INSET.min((width - 1.0) * 0.5);
            draw_prompts(ui, [x + inset, y + board_h], [width - 2.0 * inset, strip], prompts);
        }
        end_at(ui, [x, y + height]);
        hit
    }

    pub(crate) fn inspect(&self, ui: &Ui, room: [f32; 2], tile: &Tile<'_>, physical: &str) -> Hit {
        let mut hit = Hit::default();
        let [x, y] = ui.cursor_screen_pos();
        let width = room[0].max(1.0);
        let edge = space::edge();
        let gap = space::icon();
        let h = size::button();
        let locked = (self.set < self.stock).then_some("Use New set to make an editable copy");
        let tip =
            Tip::new(tile.name, locked.unwrap_or("Choose a picture or drop one here")).note(&tile.note).key(Bound::Focused("Return"));
        let off = locked.or(self.listening.then_some("Stop listening before changing the picture"));
        let replace = Button::new("controls-replace", "Replace…", "Choose a picture for this control")
            .icon(Icon::FolderOpen)
            .key(Bound::Own("Return"))
            .off(off);
        let copy =
            Button::new("controls-copy", "Copy from another set…", "Choose the set whose picture to use").icon(Icon::Copy).off(off);
        let button_room = (width - 2.0 * edge).max(1.0);
        let (replace_w, copy_w) = (replace.natural(ui), copy.natural(ui));
        let wide = replace_w + edge + copy_w <= button_room;
        let tools_h = h + 2.0 * gap + if wide { 0.0 } else { h + gap };
        let tall = (room[1] - tools_h - size::PROPERTY - 2.0 * space::GROUP).clamp((3.0 * h).min(INSPECT_WELL), INSPECT_WELL);
        let on = {
            let _off = super::touch::disabled::off(ui, off);
            touch(ui, &label("", "controls-button-picture"), [width, tall], &tip)
        };
        let dl = theme::paint();
        let face = if off.is_some() { t::DOCUMENT } else { on.ease(t::DOCUMENT, t::FIELD_HOVER, t::BUTTON_PRESS) };
        fill(&dl, on.min, on.max, face);
        if let Some((id, pixels)) = tile.art {
            let [pw, ph] = pixels.map(|n| n as f32);
            let scale = ((width - 4.0 * edge).max(1.0) / pw.max(1.0))
                .min((tall - 4.0 * edge).max(1.0) / ph.max(1.0))
                .min(10.0);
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
        if off.is_none() && on.clicked {
            hit.action = Some(Action::Replace);
        }
        let top = y + tall + gap;
        ui.set_cursor_screen_pos([x + edge, top]);
        if replace.width(replace_w.min(button_room)).show(ui) {
            hit.action = Some(Action::Replace);
        }
        let copy_at = if wide { [x + 2.0 * edge + replace_w, top] } else { [x + edge, top + h + gap] };
        ui.set_cursor_screen_pos(copy_at);
        let open = copy.width(copy_w.min(button_room)).show(ui);
        button::fly_out(ui, "controls-copy", open, || self.sources(ui, &mut hit));
        end_at(ui, [x, y + tall + tools_h + space::GROUP]);
        let how = format!("Press a different control to replace {physical}. Escape stops listening.");
        let (words, key) = if self.listening {
            ("Listening…", Bound::Own("Escape"))
        } else if physical != tile.name {
            (physical, Bound::Own("P"))
        } else {
            ("Press a button", Bound::Own("P"))
        };
        let listen = Button::new("controls-listen", words, &how).icon(Icon::Controller).key(key).off(locked);
        let field_w = listen.natural(ui);
        let property = Property {
            id: "controls-binding",
            tip: Tip::new("Pressed by", &how),
            fixed: true,
            off: locked,
            ..Property::default()
        };
        let mut pressed = false;
        let row = property.show(ui, |room, _| pressed = listen.width(field_w.min(room)).show(ui));
        if pressed || row.edit {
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

fn draw_prompts(ui: &Ui, at: [f32; 2], [w, h]: [f32; 2], prompts: &[Prompt<'_>]) {
    let width = |part: &Part<'_>| part.art.map_or_else(|| ui.calc_text_size(part.words)[0], |(_, s)| s[0] as f32);
    let lengths: Vec<f32> = prompts.iter().map(|p| p.parts.iter().map(&width).sum::<f32>()).collect();
    let widest = lengths.iter().copied().fold(0.0, f32::max);
    let n = prompts.len() as f32;
    let rules = (n + 1.0) * PROMPT_EDGE;
    let min_w = n * (widest + 2.0 * space::icon()) + rules;
    let draw = |[x, y]: [f32; 2], [w, h]: [f32; 2]| {
        let dl = theme::paint();
        let _strip = dl.clip([x, y], [x + w, y + h]);
        fill(&dl, [x, y], [x + w, y + h], t::LINE);
        let cell = ((w - rules) / n).max(1.0);
        let tall = (h - 2.0 * PROMPT_EDGE).max(1.0);
        let top = y + PROMPT_EDGE;
        for (i, p) in prompts.iter().enumerate() {
            let left = x + PROMPT_EDGE + i as f32 * (cell + PROMPT_EDGE);
            let size = [[left, top], [left + cell, top + tall]];
            let _cell = dl.clip(size[0], size[1]);
            fill(
                &dl,
                size[0],
                size[1],
                match i {
                    0 => PROMPT_MENU,
                    1 => t::WELL,
                    _ => t::DOCUMENT,
                },
            );
            if let Some((id, [pw, ph])) = p.backdrop {
                let ratio = cell * ph as f32 / (tall * pw as f32);
                let half = [0.5 * ratio.min(1.0), 0.5 * (1.0 / ratio).min(1.0)];
                picture::part(ui, id, size, [half.map(|v| 0.5 - v), half.map(|v| 0.5 + v)], theme::IMAGE);
                super::touch::fill_value(&dl, size[0], size[1], theme::black(PICKUP_SHADE));
            }
            let mut px = mid(left, cell, lengths[i]);
            for part in &p.parts {
                let span = width(part);
                if let Some((texture, [_, ph])) = part.art {
                    let py = mid(top, tall, ph as f32);
                    super::icon::part(ui, texture, [px, py], [px + span, py + ph as f32], [0.0; 2], [1.0; 2]);
                } else {
                    text(ui, &dl, px, top, tall, span, t::SPLASH_TEXT, part.words);
                }
                px += span;
            }
        }
    };
    if min_w > w {
        ui.set_cursor_screen_pos(at);
        across(ui, "##controls-prompt-strip", [w, h], || {
            let tall = (h - ui.clone_style().scrollbar_size()).max(1.0);
            draw(ui.cursor_screen_pos(), [min_w, tall]);
            ui.dummy([min_w, tall]);
        });
    } else {
        draw(at, [w, h]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn button_grid_fits_the_drawing_and_reflows_in_narrow_panes() {
        let gap = space::ICON;
        let (cols, width) = grid_columns(880.0, 100.0, gap);
        assert_eq!((cols, width), (6, 136.0));
        assert_eq!(grid_span(cols, width, gap), 836.0);
        assert_eq!(grid_span(18_usize.div_ceil(cols), TILE_SIZE[1], gap), 440.0);
        assert_eq!(grid_columns(432.0, 100.0, gap), (3, 136.0));
        assert_eq!(grid_columns(95.0, 100.0, gap), (1, 95.0));
    }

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
