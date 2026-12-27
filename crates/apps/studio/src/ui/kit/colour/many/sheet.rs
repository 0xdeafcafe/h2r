//! The sheet: every colour and picture there is to change, by what it is a
//! part of, each ticked or not, with what it was beside what it is to be.

use dear_imgui_rs::{MouseButton, TextureId, Ui};

use super::{Faces, Item, Open, Own, Told, W, tell, with};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, tick};
use crate::ui::kit::colour::field::ColourField;
use crate::ui::kit::colour::picker::{self, Of};
use crate::ui::kit::colour::value::{Colour, Kept};
use crate::ui::kit::colour::swatches;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Number, search};
use crate::ui::kit::find::fits;
use crate::ui::kit::form::band_with;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs::{switch, switch_width};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, line, mid, over, scroll, text, tight, touch};

/// A colour's cell and a picture's: across at the least, and tall.
const COLOUR: [f32; 2] = [196.0, 24.0];
const PICTURE: [f32; 2] = [236.0, 48.0];
/// What it was, and what it is to be: a colour's two, and a picture's.
const PAIR: [f32; 2] = [20.0, 24.0];
const PAIR_H: f32 = 18.0;
const FACE: f32 = 40.0;
const SEARCH_W: f32 = 180.0;

/// The sheet over the room a screen's pane has. `faces` has the pictures'
/// textures.
pub(crate) fn sheet(ui: &Ui, room: [f32; 2], faces: &mut Faces<'_>) {
    with(ui, |ui, o| {
        o.sheet(ui, room, faces);
        None
    });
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
        self.items.iter().enumerate().filter(|(_, i)| named(i) && near(i)).map(|(n, _)| n).collect()
    }

    pub(super) fn sheet(&mut self, ui: &Ui, [w, h]: [f32; 2], faces: &mut Faces<'_>) {
        let floats = w <= W;
        if floats {
            let tip = Tip::new("Find", "Shows the ones whose name or part has these words");
            search(ui, "colour-many-find", tip, "Find", &mut self.typed, w);
        } else {
            self.finder(ui, w);
        }
        let used = if floats { 0.0 } else { size::PANE_TOOLS };
        let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
        scroll(ui, "##colour-many-rows", [w, (h - used).max(1.0)], || self.groups(ui, faces));
    }

    /// Whose, how near to which colour, and by name.
    fn finder(&mut self, ui: &Ui, w: f32) {
        bar::pane_tools(ui, w, SEARCH_W, |end| match end {
            bar::End::Left => {
                if self.scopes.len() > 1 {
                    self.scopes(ui);
                    bar::gap(ui);
                }
                bar::word(ui, "Close to");
                let tip = Tip::new("Close to", "Shows only the colours near this one. Its picker has the eyedropper");
                ColourField::new("colour-many-close", tip, size::FIELD * 1.6, Kept::Screen).show(ui, &mut self.close_to.0);
                bar::next(ui);
                let tip = Tip::new("How near", "How far from it a colour can be. 100 shows them all");
                Number::new("colour-many-near", tip, 72.0).ends([0.0, 100.0]).step(0.5, 0).unit("%").show(ui, &mut self.close_to.1);
            }
            bar::End::Right => {
                let tip = Tip::new("Search colours", "Shows the ones whose name, part or tag has these words");
                search(ui, "colour-many-find", tip, "Search colours", &mut self.typed, SEARCH_W);
            }
        });
    }

    fn scopes(&mut self, ui: &Ui) {
        let words: Vec<(&str, &str)> = self.scopes.iter().map(|s| (s.words, s.off.as_deref().unwrap_or(s.does))).collect();
        let off = self.changed().then_some("Keep the changes, or put them back, first");
        let _off = theme::off(ui, off);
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
            said(ui, if self.items.is_empty() { "Nothing here has a colour" } else { "No colour here is like that" });
        }
        let mut names: Vec<String> = Vec::new();
        for n in &found {
            if !names.contains(&self.items[*n].group) {
                names.push(self.items[*n].group.clone());
            }
        }
        for (g, name) in names.iter().enumerate() {
            let here: Vec<usize> = found.iter().copied().filter(|n| self.items[*n].group == *name).collect();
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
                ui.same_line_with_spacing(0.0, space::ICON);
                if Button::new(&format!("{id}-none"), "None", "Ticks none of these").tone(Tone::Link).show(ui) {
                    all = Some(false);
                }
            });
            if let Some(on) = all {
                for n in &here {
                    self.on[*n] = on && self.items[*n].off.is_none();
                }
            }
            if flipped {
                self.folded.retain(|f| f != name);
                if !open {
                    self.folded.push(name.clone());
                }
            }
            if open {
                self.cells(ui, &here, faces);
            }
        }
        if let Some(words) = &self.waits {
            said(ui, words);
        }
    }

    /// `here` in as many columns as there is room for.
    fn cells(&mut self, ui: &Ui, here: &[usize], faces: &mut Faces<'_>) {
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0].max(1.0);
        let pictures = here.first().is_some_and(|n| self.items[*n].picture);
        let [least, tall] = if pictures { PICTURE } else { COLOUR };
        let across = ((room / least).floor() as usize).max(1);
        let wide = (room / across as f32).floor();
        for (i, n) in here.iter().enumerate() {
            let at = [x + (i % across) as f32 * wide, y + space::ICON + (i / across) as f32 * tall];
            ui.set_cursor_screen_pos(at);
            // Off the screen it takes its room and no more.
            if ui.is_rect_visible_min_max(at, [at[0] + wide, at[1] + tall]) {
                self.cell(ui, *n, at, [wide, tall], faces);
            }
        }
        end_at(ui, [x, y + 2.0 * space::ICON + here.len().div_ceil(across) as f32 * tall]);
    }

    fn cell(&mut self, ui: &Ui, n: usize, [x, y]: [f32; 2], [w, h]: [f32; 2], faces: &mut Faces<'_>) {
        let item = self.items[n].clone();
        let dl = theme::paint();
        let (was, now) = (self.was(n), self.to_be(n, &self.last.0));
        if self.picked == Some(n) {
            fill(&dl, [x, y], [x + w, y + h], t::SELECTED);
        }
        ui.set_cursor_screen_pos([x + space::EDGE, mid(y, h, size::BUTTON)]);
        let tip = Tip::new(&item.name, "Whether it changes with the others");
        tight(ui, || tick(ui, &format!("colour-many-{n}"), &tip, &mut self.on[n], item.off.as_deref()));
        let left = x + space::EDGE + size::CHECK + space::EDGE;
        let words = if item.picture { item.note.clone() } else { format!("{} to {}. {}", was.words(), now.words(), item.note) };
        let ([a, b], high) = if item.picture { ([FACE; 2], FACE) } else { (PAIR, PAIR_H) };
        let top = mid(y, h, high);
        let [before, after] = if item.picture { faces(&item.key) } else { [None; 2] };
        ui.set_cursor_screen_pos([left, top]);
        let on = tight(ui, || touch(ui, &format!("##colour-many-was-{n}"), [a, high], &Tip::new("Before", "What it was. Drag it on to a colour to give it that").note(&words).picture(before)));
        chip(ui, &on, was, before);
        swatches::carry(ui, &on, was);
        ui.set_cursor_screen_pos([left + a, top]);
        let does = if item.picture { "What it is to be. Drag it on to a colour to give it that" } else { "What it is to be. Press to pick it alone, or drag it on to a colour" };
        let to = tight(ui, || touch(ui, &format!("##colour-many-now-{n}"), [b, high], &Tip::new("Now", does).note(&words).picture(after)));
        chip(ui, &to, now, after);
        line(&dl, on.min, to.max, t::FIELD_LINE);
        swatches::carry(ui, &to, now);
        let mut alone = to.clicked;

        let name_x = left + a + b + space::EDGE;
        let own = self.own[n] != Own::With;
        let mark_w = if own { size::FIELD } else { 0.0 };
        let name_w = (x + w - name_x - mark_w).max(1.0);
        ui.set_cursor_screen_pos([name_x, y]);
        let does = if item.picture { "Press to see where it is in the level" } else { "Press twice to pick this colour alone" };
        let tip = Tip::new(&item.name, item.off.as_deref().unwrap_or(does)).note(&words);
        let on = tight(ui, || touch(ui, &format!("##colour-many-name-{n}"), [name_w, h], &tip));
        let ink = match (self.picked == Some(n), self.on[n] || own) {
            (true, _) => t::ON_SELECTED,
            (_, true) => t::TEXT,
            _ => t::DIM,
        };
        if item.picture {
            let half = (h * 0.5).floor();
            text(ui, &dl, name_x, y + space::ICON, half - space::ICON, name_w, ink, &item.name);
            text(ui, &dl, name_x, y + half, half - space::ICON, name_w, if ink == t::ON_SELECTED { t::ON_SELECTED_NOTE } else { t::DIM }, &item.note);
        } else {
            text(ui, &dl, name_x, y, h, name_w, ink, &item.name);
        }
        on.ring(ui, &dl, self.picked == Some(n));
        if on.clicked {
            self.picked = Some(n);
            tell(Told::Flash(item.key.clone()));
        }
        alone |= on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        if own {
            ui.set_cursor_screen_pos([x + w - mark_w, mid(y, h, size::FIELD)]);
            let tip = Tip::new("On its own", "It does not go with the others. Press to have it go with them again");
            let mark = tight(ui, || touch(ui, &format!("##colour-many-own-{n}"), [size::FIELD; 2], &tip));
            let at = [mid(mark.min[0], size::FIELD, size::MARKER), mid(mark.min[1], size::FIELD, size::MARKER)];
            fill(&dl, at, [at[0] + size::MARKER, at[1] + size::MARKER], t::GOLD);
            mark.ring(ui, &dl, false);
            if mark.clicked {
                self.own[n] = Own::With;
            }
        }
        if !item.picture && item.off.is_none() {
            self.alone(ui, n, &item, &to, now, alone);
            let takes = |c: &Carried| matches!(c.what, Cargo::Colour(_)).then(|| Ok(format!("Give {} this colour", item.name)));
            if let Some(Carried { what: Cargo::Colour(c), .. }) = drag::land(ui, [x, y], [x + w, y + h], takes) {
                self.own[n] = Own::Colour(Colour { alpha: item.colour.alpha, strength: c.strength.min(item.most.max(1.0)), ..c });
            }
        }
        self.menu(ui, n, &item, now, &[&on, &to]);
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

    fn menu(&mut self, ui: &Ui, n: usize, item: &Item, now: Colour, parts: &[&Touch]) {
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
    let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    text(ui, &theme::paint(), x + space::EDGE, y + space::ICON, size::ROW, room, t::DIM, words);
    end_at(ui, [x, y + size::ROW + 2.0 * space::ICON]);
}

/// A colour in its half of the pair, or the picture.
fn chip(ui: &Ui, on: &Touch, c: Colour, picture: Option<TextureId>) {
    let dl = theme::paint();
    match picture {
        Some(picture) => {
            fill(&dl, on.min, on.max, t::WELL);
            icon::part(ui, picture, on.min, on.max, [0.0; 2], [1.0; 2]);
        }
        None => fill(&dl, on.min, on.max, c.ink()),
    }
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
}
