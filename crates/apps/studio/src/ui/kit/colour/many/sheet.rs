//! The sheet: every colour and picture there is to change, by what it is a
//! part of, each ticked or not: a colour's row has what it was beside what
//! it is to be, and a picture is a card ([`super::cards`]).

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::cards::{PictureGrid, ROW_GAP};
use super::{Faces, Item, Open, Own, Stuff, Told, W, tell, with};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool, tick};
use crate::ui::kit::colour::dropper;
use crate::ui::kit::colour::field::ColourField;
use crate::ui::kit::colour::picker::{self, Of};
use crate::ui::kit::colour::value::{Colour, Kept};
use crate::ui::kit::colour::swatches;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Number, search};
use crate::ui::kit::find::fits;
use crate::ui::kit::form::band_with;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick, flow};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs::{choice, switch, switch_width};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, fill_value, label, line, mid, over, text, tight, touch};

/// A colour's cell: across at the least, and tall.
const COLOUR: [f32; 2] = [196.0, 24.0];
/// What it was, and what it is to be.
const PAIR: [f32; 2] = [20.0, 28.0];
const PAIR_H: f32 = 18.0;
const TEXTURE_SEARCH_W: f32 = 160.0;
const CATEGORY_MENU_W: f32 = 104.0;
const CATEGORIES: [(Option<Stuff>, &str, &str); 7] = [
    (None, "All", "Shows all texture categories"),
    (Some(Stuff::Ground), "Ground", "Shows ground textures. The 1 key does it too"),
    (Some(Stuff::Rock), "Rock", "Shows rock textures. The 2 key does it too"),
    (Some(Stuff::Leaves), "Leaves", "Shows leaves and grass textures. The 3 key does it too"),
    (Some(Stuff::Bark), "Bark", "Shows bark and wood textures. The 4 key does it too"),
    (Some(Stuff::Made), "Built", "Shows buildings and objects"),
    (Some(Stuff::Detail), "Detail", "Shows the fine grain laid over other textures"),
];

thread_local! {
    /// The most recent texture filter, shared by the toolbar and its overflow.
    static CATEGORY: Cell<Option<Stuff>> = const { Cell::new(None) };
}

/// The sheet over the room a screen's pane has. `faces` has the pictures'
/// textures.
pub(crate) fn sheet(ui: &Ui, room: [f32; 2], faces: &mut Faces<'_>) {
    with(ui, |ui, o| {
        o.sheet(ui, room, faces);
        None
    });
}

/// Shows the textures of `stuff` alone, or all again when it does already.
pub(super) fn only(stuff: Stuff) {
    CATEGORY.set((CATEGORY.get() != Some(stuff)).then_some(stuff));
}

/// How different two colours look, in hundredths: the eye takes green for
/// the brightest and blue for the darkest.
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [0, 1, 2].map(|i| a[i] - b[i]);
    100.0 * (0.3 * d[0] * d[0] + 0.59 * d[1] * d[1] + 0.11 * d[2] * d[2]).sqrt()
}

impl Open {
    /// The places of those the search and the colour let through.
    pub(super) fn found(&self) -> Vec<usize> {
        let typed = self.typed.trim();
        let (colour, near) = self.close_to;
        let named = |i: &Item| typed.is_empty() || fits(&i.name, typed).or(fits(&i.group, typed)).or(fits(&i.note, typed)).is_some();
        let near = |i: &Item| near >= 100.0 || apart(i.colour.shown, colour) <= near;
        let category = CATEGORY.get();
        let in_sheet = |i: &Item| !self.textures || (i.picture && category.is_none_or(|c| i.stuff == c));
        self.items.iter().enumerate().filter(|(_, i)| in_sheet(i) && named(i) && near(i)).map(|(n, _)| n).collect()
    }

    pub(super) fn sheet(&mut self, ui: &Ui, [w, h]: [f32; 2], faces: &mut Faces<'_>) {
        let mut dock = Dock::new(ui, Area::here(ui, [w, h]));
        let floats = !self.textures && w <= W;
        let head = if floats { size::SEARCH } else { size::PANE_TOOLS };
        dock.top(head, |area| {
            if self.textures {
                self.texture_finder(ui, area.width());
            } else if floats {
                let tip = Tip::new("Search colours", "Shows the ones whose name or part has these words");
                search(ui, "colour-many-find", tip, "Search colours", &mut self.typed, area.width());
            } else {
                self.finder(ui, area.width());
            }
        });
        dock.rest().scroll(ui, "##colour-many-rows", |body| body.put(|_| self.groups(ui, faces)));
    }

    /// Whose, how near to which colour, and by name.
    fn finder(&mut self, ui: &Ui, w: f32) {
        bar::pane_bar(ui, "colour-many-tools", w, size::SHELF_SEARCH, |end, _| match end {
            bar::End::Left => {
                if self.scopes.len() > 1 {
                    self.scopes(ui);
                    bar::gap(ui);
                }
                self.near_tools(ui);
                bar::gap(ui);
                let does = "Takes a colour from anything in the window, the level's picture included";
                if Tool::new("colour-many-dropper", Icon::Dropper, "Eyedropper", does).off(dropper::why_not()).show(ui) {
                    dropper::start();
                }
            }
            bar::End::Right => {
                let hint = "Search colours";
                let tip = Tip::new(hint, "Shows the ones whose name, part or tag has these words");
                search(ui, "colour-many-find", tip, hint, &mut self.typed, size::SHELF_SEARCH);
            }
        });
    }

    fn texture_finder(&mut self, ui: &Ui, w: f32) {
        let search_w = TEXTURE_SEARCH_W.min(w * 0.6).max(1.0);
        bar::pane_bar(ui, "colour-many-texture-tools", w, search_w, |end, room| match end {
            bar::End::Left => {
                let all = format!("All {}", self.items.iter().filter(|i| i.picture).count());
                let mut names = CATEGORIES.map(|(_, name, _)| name);
                names[0] = &all;
                let mut words = CATEGORIES.map(|(_, name, does)| (name, does));
                words[0].0 = &all;
                let tips = CATEGORIES.map(|(_, _, does)| does);
                let active = CATEGORIES.iter().position(|(stuff, ..)| *stuff == CATEGORY.get()).unwrap_or(0);
                let [x, y] = ui.cursor_screen_pos();
                let segments = switch_width(ui, &words);
                let category_room = (room - size::TOOL).max(size::TOOL);
                let width = if segments <= category_room { segments } else { CATEGORY_MENU_W.min(category_room) };
                if let Some(n) = choice(ui, "Category", &names, &tips, "colour-many-category", active, width) {
                    CATEGORY.set(CATEGORIES[n].0);
                }
                end_at(ui, [x + width, y]);
                bar::gap(ui);
                for (id, name, on) in [("all", "Tick all", true), ("none", "None", false)] {
                    let does = if on { "Ticks every matching picture" } else { "Unticks every matching picture" };
                    if Button::new(&format!("colour-many-{id}"), name, does).tone(Tone::Link).show(ui) {
                        self.tick_all(on);
                    }
                    bar::next(ui);
                }
                bar::gap(ui);
                self.near_tools(ui);
            }
            bar::End::Right => {
                let tip = Tip::new("Search textures", "Shows the pictures whose name, part or tag has these words");
                search(ui, "colour-many-find", tip, "Search textures", &mut self.typed, search_w);
            }
        });
    }

    fn near_tools(&mut self, ui: &Ui) {
        bar::word(ui, "Close to");
        let tip = Tip::new("Close to", "Shows only the colours near this one. Its picker has the eyedropper");
        ColourField::new("colour-many-close", tip, if self.textures { 32.0 } else { 56.0 }, Kept::Screen).show(ui, &mut self.close_to.0);
        bar::next(ui);
        let tip = Tip::new("How near", "How far from it a colour can be. 100 shows them all");
        Number::new("colour-many-near", tip, if self.textures { 72.0 } else { 84.0 }).ends([0.0, 100.0]).step(0.5, 0).unit("%").show(ui, &mut self.close_to.1);
    }

    fn scopes(&mut self, ui: &Ui) {
        let words: Vec<(&str, &str)> = self.scopes.iter().map(|s| (s.words, s.off.as_deref().unwrap_or(s.does))).collect();
        let off = self.changed().then_some("Keep the changes, or put them back, first");
        let _off = crate::ui::kit::touch::disabled::off(ui, off);
        let [x, y] = ui.cursor_screen_pos();
        let picked = switch(ui, "colour-many-scope", &words, self.scope);
        end_at(ui, [x + switch_width(ui, &words), y]);
        let Some(n) = picked.filter(|n| *n != self.scope) else { return };
        if self.scopes[n].off.is_none() {
            tell(Told::Scope(n));
        }
    }

    fn groups(&mut self, ui: &Ui, faces: &mut Faces<'_>) {
        let found = self.found();
        if found.is_empty() && self.waits.is_none() {
            said(ui, if self.textures { "No matching textures" } else if self.items.is_empty() { "Nothing here has a colour" } else { "No colour here is like that" });
        }
        let groups = self.grouped(found);
        if self.textures {
            self.texture_groups(ui, &groups, faces);
        } else {
            self.colour_groups(ui, &groups, faces);
        }
        if let Some(words) = &self.waits {
            said(ui, words);
        }
    }

    /// `found` by their groups, as the sheet has them.
    fn grouped(&self, found: Vec<usize>) -> Vec<(String, Vec<usize>)> {
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for n in found {
            let name = &self.items[n].group;
            if let Some((_, here)) = groups.iter_mut().find(|(group, _)| group.as_str() == name.as_str()) {
                here.push(n);
            } else {
                groups.push((name.clone(), vec![n]));
            }
        }
        groups
    }

    /// The cards that show, one after the other as they lie.
    pub(super) fn in_order(&self) -> Vec<usize> {
        let groups = self.grouped(self.found());
        groups.into_iter().filter(|(name, _)| !self.folded.contains(name)).flat_map(|(_, here)| here).collect()
    }

    fn colour_groups(&mut self, ui: &Ui, groups: &[(String, Vec<usize>)], faces: &mut Faces<'_>) {
        for (g, (name, here)) in groups.iter().enumerate() {
            let ticked = here.iter().filter(|n| self.on[**n]).count();
            let mut open = !self.folded.contains(name);
            let words = if name.is_empty() { "Colours" } else { name };
            let note = format!("{ticked} of {} ticked", here.len());
            let mut all = None;
            const TOOLS: f32 = 72.0;
            let id = format!("colour-many-group-{g}");
            let flipped = band_with(ui, &id, words, &note, &mut open, TOOLS, || {
                if Button::new(&format!("{id}-all"), "All", "Ticks every one of these").tone(Tone::Link).show(ui) {
                    all = Some(true);
                }
                ui.same_line_with_spacing(0.0, space::icon());
                if Button::new(&format!("{id}-none"), "None", "Ticks none of these").tone(Tone::Link).show(ui) {
                    all = Some(false);
                }
            });
            if let Some(on) = all {
                for n in here {
                    self.on[*n] = on && self.items[*n].off.is_none();
                }
            }
            if flipped {
                self.folded.retain(|f| f != name);
                if !open {
                    self.folded.push(name.clone());
                }
            }
            if open && self.items[here[0]].picture {
                self.cards(ui, here, faces);
            } else if open {
                self.cells(ui, here);
            }
        }
    }

    fn texture_groups(&mut self, ui: &Ui, groups: &[(String, Vec<usize>)], faces: &mut Faces<'_>) {
        let [x, y] = ui.cursor_screen_pos();
        let mut grid = PictureGrid::new(ui.content_region_avail()[0]);
        let mut rests = None;
        for (name, here) in groups {
            let open = !self.folded.contains(name);
            let ([left, top], width) = grid.place(here.len(), open);
            let at = [x + left, y + top];
            let overhang = space::ICON.min(grid.inset);
            self.texture_heading(ui, name, here, [at[0] - overhang, at[1]], width + 2.0 * overhang, open);
            if open {
                for (cell, &n) in here.iter().enumerate() {
                    let [dx, dy] = grid.tile(cell);
                    let tile = [at[0] + dx, at[1] + size::BAND + ROW_GAP + dy];
                    let end = [tile[0] + grid.cell, tile[1] + PictureGrid::row_height()];
                    if ui.is_rect_visible_min_max(tile, end) {
                        if self.texture_card(ui, n, tile, grid.cell, faces) {
                            rests = Some(n);
                        }
                    }
                }
            }
        }
        self.light(ui.time(), rests);
        if !groups.is_empty() {
            end_at(ui, [x, y + grid.bottom()]);
        }
    }

    fn texture_heading(&mut self, ui: &Ui, name: &str, here: &[usize], [x, y]: [f32; 2], width: f32, open: bool) {
        let end = [x + width, y + size::BAND];
        let dl = theme::paint();
        let (top, bottom) = t::wash(t::BAND);
        dl.add_rect_down([x, y], end, theme::ink(top), theme::ink(bottom));
        fill(&dl, [x, y], [end[0], y + 1.0], t::BAND_EDGE);
        let ticked = here.iter().filter(|&&n| self.on[n]).count();
        let eligible = here.iter().filter(|&&n| self.items[n].off.is_none()).count();
        let count = format!("{ticked} of {}", here.len());
        let id = format!("colour-many-group-{name}");
        let mut all = eligible > 0 && ticked == eligible;
        ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::BAND, size::button())]);
        let tip = Tip::new(name, "Ticks or unticks the matching pictures in this group").note(&count);
        if tick(ui, &format!("{id}-tick"), &tip, &mut all, (eligible == 0).then_some("None of these pictures can be changed")) {
            for &n in here {
                self.on[n] = all && self.items[n].off.is_none();
            }
        }
        let left = x + size::CHECK + 2.0 * space::ICON;
        let room = (end[0] - left - space::ICON).max(0.0);
        if room == 0.0 {
            return;
        }
        ui.set_cursor_screen_pos([left, y]);
        let tip = Tip::new(name, if open { "Folds this group" } else { "Opens this group" }).note(&count);
        let on = touch(ui, &label(name, &id), [room, size::BAND], &tip);
        let count_w = ui.calc_text_size(&count)[0].ceil();
        let _bold = crate::ui::kit::words::push_bold(ui);
        let name_w = ui.calc_text_size(name)[0].ceil();
        text(ui, &dl, left, y, size::BAND, room, t::TEXT, name);
        drop(_bold);
        if name_w + count_w + space::WORD <= room {
            text(ui, &dl, left + name_w + space::WORD, y, size::BAND, count_w, t::DIM, &count);
        }
        on.ring(ui, &dl, false);
        if (open && (on.clicked || on.key(ui, Key::LeftArrow))) || (!open && (on.clicked || on.key(ui, Key::RightArrow))) {
            if open {
                self.folded.push(name.to_owned());
            } else {
                self.folded.retain(|folded| folded != name);
            }
        }
    }

    /// `here` in as many columns as there is room for.
    fn cells(&mut self, ui: &Ui, here: &[usize]) {
        let room = ui.content_region_avail()[0].max(1.0);
        flow(ui, room, [0.0; 2], &vec![COLOUR; here.len()], |i, tile| {
            // Off the screen it takes its room and no more.
            let (a, b) = tile.corners();
            if ui.is_rect_visible_min_max(a, b) {
                self.cell(ui, here[i], tile);
            }
        });
    }

    fn cell(&mut self, ui: &Ui, n: usize, area: Area) {
        let item = self.items[n].clone();
        let dl = theme::paint();
        let (was, now) = (self.was(n), self.to_be(n, &self.last.0));
        if self.picked == Some(n) {
            area.paint(t::SELECTED);
        }
        let padded = area.pad(Pad { left: space::EDGE, right: space::FIELD, ..Pad::default() });
        let mut row = Dock::new(ui, padded);
        row.gap(space::WORD).left(Len::Is(size::CHECK), |cell| {
            cell.stick(Stick::Centre, [size::CHECK, size::button()]).draw(ui, |_| {
                let tip = Tip::new(&item.name, "Whether it changes with the others");
                tick(ui, &format!("colour-many-{n}"), &tip, &mut self.on[n], item.off.as_deref());
            });
        });
        let words = format!("{} to {}. {}", was.words(), now.words(), item.note);
        let pair = row.gap(space::FIELD).cut(Edge::Left, Len::Is(PAIR[0] + PAIR[1]));
        let pair = pair.stick(Stick::Centre, [pair.width(), PAIR_H]);
        let cells = pair.columns(&PAIR.map(Len::Is), 0.0);
        let before = cells[0].draw(ui, |cell| {
            let tip = Tip::new("Before", "What it was. Drag it on to a colour to give it that").note(&words);
            let on = touch(ui, &format!("##colour-many-was-{n}"), cell.size(), &tip);
            chip(ui, &on, was);
            swatches::carry(ui, &on, was);
            on
        });
        let after = cells[1].draw(ui, |cell| {
            let does = "What it is to be. Press to pick it alone, or drag it on to a colour";
            let tip = Tip::new("Now", does).note(&words);
            let to = touch(ui, &format!("##colour-many-now-{n}"), cell.size(), &tip);
            chip(ui, &to, now);
            swatches::carry(ui, &to, now);
            to
        });
        if let (Some(before), Some(after)) = (&before, &after) {
            line(&dl, before.min, after.max, t::FIELD_LINE);
        }
        let own = self.own[n] != Own::With;
        let mark = own.then(|| row.gap(space::FIELD).cut(Edge::Right, Len::Is(size::field())));
        let name = row.rest().draw(ui, |cell| {
            let tip = Tip::new(&item.name, item.off.as_deref().unwrap_or("Press twice to pick this colour alone")).note(&words);
            let on = touch(ui, &format!("##colour-many-name-{n}"), cell.size(), &tip);
            let ink = match (self.picked == Some(n), self.on[n] || own) {
                (true, _) => t::ON_SELECTED,
                (_, true) => t::TEXT,
                _ => t::DIM,
            };
            let [x, y] = on.min;
            text(ui, &dl, x, y, cell.height(), cell.width(), ink, &item.name);
            on.ring(ui, &dl, self.picked == Some(n));
            if on.clicked {
                self.picked = Some(n);
                tell(Told::Flash(item.key.clone()));
            }
            on
        });
        if let Some(mark) = mark {
            mark.stick(Stick::Centre, [size::field(); 2]).draw(ui, |_| self.own_mark(ui, n));
        }
        if item.off.is_none() {
            if let Some(chip) = &after {
                let alone = chip.clicked || name.as_ref().is_some_and(|on| on.hovered && ui.is_mouse_double_clicked(MouseButton::Left));
                self.alone(ui, n, &item, chip, now, alone);
            }
            let takes = |c: &Carried| matches!(c.what, Cargo::Colour(_)).then(|| Ok(format!("Give {} this colour", item.name)));
            let (a, b) = area.corners();
            if let Some(Carried { what: Cargo::Colour(c), .. }) = drag::land(ui, a, b, takes) {
                self.own[n] = Own::Colour(Colour { alpha: item.colour.alpha, strength: c.strength.min(item.most.max(1.0)), ..c });
            }
        }
        let parts: Vec<_> = name.iter().chain(after.iter()).collect();
        self.menu(ui, n, &item, now, &parts);
    }

    /// The picker on this one colour, beside the sheet.
    fn alone(&mut self, ui: &Ui, n: usize, item: &Item, chip: &Touch, now: Colour, open: bool) {
        let of = Of { id: chip.id, name: &item.name, kept: Kept::Screen, most: item.most, sheer: false, off: None };
        let list = format!("##colour-many-picker-{n}");
        let mut c = now;
        let mut changed = picker::follow(ui, &of, &mut c);
        if open | picker::passes(ui, chip.id) {
            picker::open(ui, &list, &of, chip, now);
        }
        changed |= picker::popup(ui, &list, &of, chip, &mut c);
        if changed && c != now {
            self.own[n] = Own::Colour(c);
        }
    }

    pub(super) fn menu(&mut self, ui: &Ui, n: usize, item: &Item, now: Colour, parts: &[&Touch]) {
        let list = format!("##colour-many-menu-{n}");
        if parts.iter().any(|p| p.asks_menu(ui)) {
            self.picked = Some(n);
            menu::open_here(ui, &list);
        }
        let Some(_list) = menu::here(ui, &list) else { return };
        if MenuRow::new("copy", "Copy as #RRGGBB").icon(Icon::Copy).show(ui) {
            crate::ui::interact::set_system_text(ui, &now.hex());
        }
        if MenuRow::new("only", "Tick only this one").off(item.off.as_deref()).show(ui) {
            self.on.fill(false);
            self.on[n] = true;
        }
        if MenuRow::new("like", "Show those like it").does("Shows only the colours near this one").show(ui) {
            self.close_to = (item.colour.shown, 12.0);
        }
        if !item.picture {
            return;
        }
        menu::rule(ui);
        let none = item.kept.is_none().then_some("It has not been recoloured before");
        if MenuRow::new("again", "Take up its recolour").does("Sets the bars to what it was recoloured with, for the ticked ones").off(none).show(ui)
            && let Some(kept) = &item.kept
        {
            self.take_up(kept.clone());
        }
        if MenuRow::new("disc", "As the disc has it").does("Takes its recolour away").off(none).show(ui) {
            self.own[n] = Own::Disc;
        }
    }
}

/// A line of the sheet that is no colour.
fn said(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - 2.0 * space::edge();
    text(ui, &theme::paint(), x + space::edge(), y + space::icon(), size::row(), room, t::DIM, words);
    end_at(ui, [x, y + size::row() + 2.0 * space::icon()]);
}

/// A colour in its half of the pair.
fn chip(ui: &Ui, on: &Touch, c: Colour) {
    let dl = theme::paint();
    fill_value(&dl, on.min, on.max, c.ink());
    if over(ui, on.min, on.max) {
        line(&dl, on.min, on.max, t::TEXT);
    }
    on.ring(ui, &dl, false);
}

#[cfg(test)]
mod tests {
    use super::super::{OPEN, open};
    use super::*;

    #[test]
    fn the_sheet_shows_what_is_like_a_colour_and_what_is_called_so() {
        let item = |name: &str, c: [f32; 3]| Item { key: name.into(), name: name.into(), group: "Sky".into(), colour: Colour::plain(c), most: 1.0, ..Item::default() };
        open("", vec![item("Sun", [1.0, 0.8, 0.5]), item("Haze", [0.5, 0.5, 0.6]), item("Under", [0.1, 0.1, 0.4])]);
        let mut o = OPEN.with(|o| o.borrow_mut().take()).unwrap();
        assert_eq!(o.found(), [0, 1, 2]);
        o.close_to = ([0.5; 3], 10.0);
        assert_eq!(o.found(), [1]);
        o.close_to.1 = 100.0;
        o.typed = "sun".into();
        assert_eq!(o.found(), [0]);
        o.tick_all(false);
        assert_eq!(o.on, [false, true, true], "only those that show");
    }

    #[test]
    fn a_texture_filter_limits_search_and_bulk_ticks_to_its_category() {
        let picture = |name: &str, stuff| Item { name: name.into(), picture: true, stuff, ..Item::default() };
        open("", vec![
            picture("Fine rock", Stuff::Rock),
            picture("Fine ground", Stuff::Ground),
            picture("Grass", Stuff::Ground),
        ]);
        let mut o = OPEN.with(|o| o.borrow_mut().take()).unwrap();
        o.textures = true;
        o.typed = "fine".into();
        let previous = CATEGORY.replace(Some(Stuff::Ground));
        let visible = o.found();
        o.tick_all(true);
        CATEGORY.set(previous);
        assert_eq!(visible, [1]);
        assert_eq!(o.on, [false, true, false]);
    }
}
