//! A tag form's sections and rows (docs/apps/studio/component-kit.md,
//! "Tag forms"): a section's header and its rail, a row's name, the one
//! value column, what the value was, and the menus of both. The parts are
//! the kit's; what a value's field does is in the files beside this one.
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, WindowHoveredFlags};
use tags::registry::{Field, Kind, Layout};

use super::cursor::Place;
use super::{Compare, Cx, EMPTY_FOLD, Element, Row, RowAt, Selected, empty_list, form, level, picker, row, view_as};
use crate::app::frame::plural;
use crate::app::interact::{ClipAction, PasteTo, Source};
use crate::app::level_values::Reach;
use crate::app::string_ids::Ask;
use crate::app::{Action, TagAction, tag_api};
use crate::play::tag_sync::Effect;
use crate::theme;
use crate::ui::kit::form::sheet;
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::interact as pick;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Change;
use crate::ui::kit::form::{Head, Property, RowHit, top_rail};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick, column, column_wide};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row as list_row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{finish, row_drawn, row_light};
use crate::ui::tags::keys;

const ROW_MENU: &str = "##row-menu";

/// Why the row is read-only, else what the field is for.
pub(super) fn does<'t>(r: &'t Row) -> &'t str {
    r.read_only.or(r.field.doc.as_deref().filter(|s| !s.is_empty())).unwrap_or(r.type_words)
}

/// What a row says of itself under the pointer.
pub(super) fn tip<'t>(r: &'t Row, facts: &'t str) -> Tip<'t> {
    Tip::new(&r.label, does(r)).note(facts)
}

/// Whether a row of the menu copies and resets as a single value.
fn plain(r: &Row) -> bool {
    !matches!(r.field.kind, Kind::Block(_) | Kind::Data)
}

impl Cx<'_, '_> {
    /// One of an element's sections, the `n`th: its own fields, or those of
    /// a struct in it. Going to a field in a folded one opens it before the
    /// field is drawn, a list's inside it too.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn section(&mut self, n: usize, at: u32, layout: &Arc<Layout>, name: &str, named: &[&Row], foot: &[&Row], own: bool) {
        let ui = self.ui;
        let title = if name.is_empty() {
            self.doc.tag(self.tag).map_or_else(|| "Fields".to_owned(), |t| row::kind_name(self.doc, t.group))
        } else {
            row::section_label(self.doc, layout, name)
        };
        let key = (self.tag, at, name.to_owned());
        let target = named.iter().chain(foot).any(|r| {
            self.st.focus_target == Some((self.tag, r.address))
                || (self.st.has_field_focus(self.tag) && self.st.focus_blocks.contains(&r.address))
        });
        let changed = named.iter().chain(foot).filter(|r| r.edited || r.saved_edited).count();
        let mut open = target || self.st.sections.get(&key).copied().unwrap_or(!self.form || !own || name.is_empty());
        let place = Place::Section(at, name.to_owned());
        let here = self.form && self.st.cursor.visit(place.clone());
        let pressed = self.st.cursor.key.filter(|_| here);
        match pressed {
            Some("left") => open = false,
            Some("right") => open = true,
            Some("edit") => open = !open,
            _ => {}
        }
        let was = open;
        let id = format!("section-{at:x}-{name}");
        let count = named.len();
        let lists = named.iter().filter(|r| matches!(r.field.kind, Kind::Block(_))).count();
        let mut note = if open {
            String::new()
        } else if lists == 0 {
            plural(count, "field", "fields")
        } else if lists == count {
            plural(lists, "list", "lists")
        } else {
            format!("{}, {}", plural(count - lists, "field", "fields"), plural(lists, "list", "lists"))
        };
        if changed > 0 {
            if !note.is_empty() {
                note.push_str(", ");
            }
            note.push_str(&format!("{changed} changed"));
        }
        let names: Vec<_> = named.iter().filter(|r| plain(r)).map(|r| r.field.name.clone()).collect();
        let mut clip = pick::fields_clip();
        if let Some(group) = &mut clip {
            group.fields.retain(|f| names.contains(&f.path));
        }
        let paste = self
            .doc
            .refusal(self.tag)
            .or_else(|| clip.as_ref().is_none_or(|g| g.fields.is_empty()).then_some("Copy matching fields first"));
        let can_reset = |r: &Row| r.edited && r.read_only.is_none() && plain(r);
        let reset = (!named.iter().chain(foot).any(|r| can_reset(r))).then_some("The section has no unsaved fields");
        let alone = (!layout.fields.iter().any(|f| f.section != name)).then_some("It is the only section");
        let mut command = None;
        let (reveal, menu_key) = (here && self.st.cursor.moved, pressed == Some("menu"));
        let head = Head {
            id: &id,
            words: &title,
            note: &note,
            ink: (self.depth == 0).then(|| top_rail(n)),
            here: here && self.st.cursor.by_keys,
            tools_w: 0.0,
        };
        head.show(
            ui,
            &mut open,
            |on| {
                if reveal {
                    ui.set_scroll_here_y(0.5);
                }
                if menu_key {
                    menu::open_below(ui, &format!("##{id}-context"), false);
                }
                let Some(_menu) = menu::context(ui, &id, on) else { return };
                for (words, does, icon, why) in [
                    ("Copy section", "Copies its fields", Icon::Copy, names.is_empty().then_some("It has no fields to copy")),
                    ("Paste into section", "Pastes the copied fields that match", Icon::Paste, paste),
                    ("Reset section to saved", "Puts its fields back as they were saved", Icon::Undo, reset),
                    ("Fold all others", "Leaves only this section open", Icon::Closed, alone),
                    ("Show unnamed here", "Shows the fields nothing names", Icon::Show, foot.is_empty().then_some("It has no unnamed fields")),
                ] {
                    if MenuRow::new(words, words).does(does).icon(icon).off(why).show(ui) {
                        command = Some(words);
                    }
                }
            },
            || (),
            || {
                if let Some(text) = form::note(layout, name) {
                    form::note_line(ui, text);
                }
                self.section_rows(at, layout, named, foot);
            },
        );
        if open != was && self.form {
            self.st.cursor.choose(place.clone());
        }
        if self.form && self.st.cursor.here.as_ref() == Some(&place) && self.st.cursor.marked {
            self.st.help_line = format!("{title} · {count} fields · {changed} changed");
        }
        match command {
            Some("Copy section") => self.copy_section(names),
            Some("Paste into section") => {
                if let Some(group) = clip {
                    pick::ask_review(self.tag, self.prefix.trim_end_matches('.').to_owned(), group);
                }
            }
            Some("Reset section to saved") => {
                for r in named.iter().chain(foot).filter(|r| can_reset(r)) {
                    if let Ok(Some(action)) = tag_api::reset(self.doc, self.tag, &r.path) {
                        self.actions.push(Action::Tag(action));
                    }
                }
                self.actions.push(Action::Tag(TagAction::Seal));
            }
            Some("Fold all others") => {
                for other in crate::ui::tags::outline::section_order(&layout.fields, true) {
                    self.st.sections.insert((self.tag, at, other), false);
                }
                open = true;
            }
            Some("Show unnamed here") => {
                open = true;
                self.st.reveal_foot = foot.first().map(|r| (self.tag, r.address));
            }
            _ => {}
        }
        self.st.sections.insert(key, open);
    }

    fn copy_section(&mut self, names: Vec<String>) {
        let element = self.prefix.trim_end_matches('.').to_owned();
        self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Fields { tag: self.tag, element, names })));
    }

    pub(super) fn section_rows(&mut self, at: u32, layout: &Arc<Layout>, named: &[&Row], unnamed: &[&Row]) {
        let empties: Vec<&str> = named.iter().filter(|r| self.form && empty_list(r)).map(|r| r.label.as_str()).collect();
        let key = (self.tag, named.first().map_or(at, |r| r.address));
        let fold = empties.len() >= EMPTY_FOLD;
        let hidden = fold
            && !self.st.show_empty.contains(&key)
            && !named.iter().any(|r| empty_list(r) && self.st.focus_target == Some((self.tag, r.address)));
        for r in named.iter().filter(|r| !(hidden && empty_list(r))) {
            self.draw_row(at, layout, r);
        }
        if fold {
            self.empty_toggle(key, &empties, hidden);
        }
        if !unnamed.is_empty() {
            self.unnamed(at, layout, unnamed, named.is_empty());
        }
    }

    fn grid(&self, line: Area) -> sheet::Grid {
        // A side list and Find leave less space for the label. Spend the
        // difference as an inset so the kit still handles rails and stacking.
        let (edge, label) = match self.entry_x {
            Some(left) => (left, sheet::LEAD + size::DIALOG_LABEL),
            None if self.st.beside_hits => (self.body_x, crate::ui::kit::form::RAIL + size::FIND_LABEL),
            None => (self.body_x, sheet::label_width()),
        };
        let inset = (line.corners().0[0] - edge).max(0.0);
        sheet::Grid::inset(line.width(), inset + sheet::label_width() - label)
    }

    /// The line that shows or hides an element's empty lists (`empties`,
    /// their names).
    fn empty_toggle(&mut self, key: (map::TagId, u32), empties: &[&str], hidden: bool) {
        let ui = self.ui;
        let n = empties.len();
        let words = if hidden { format!("Show empty ({n})") } else { format!("Hide empty ({n})") };
        let mut names = empties.iter().take(16).copied().collect::<Vec<_>>().join(", ");
        if n > 16 {
            names.push_str(&format!(" and {} more", n - 16));
        }
        let does = format!("Lists with no entries: {names}");
        let keyed = self.fold_line(Place::Empties(key.1), !hidden, &does);
        ui.indent_by(sheet::LEAD);
        let pressed = Button::new(&format!("empty-lists-{:x}", key.1), &words, &does).tone(Tone::Link).beside_field().show(ui);
        self.fold_ring(&Place::Empties(key.1));
        if pressed || keyed.is_some_and(|open| open == hidden) {
            if hidden {
                self.st.show_empty.insert(key);
            } else {
                self.st.show_empty.remove(&key);
            }
        }
        ui.unindent_by(sheet::LEAD);
    }

    /// The keys moved the cursor to the line about to be drawn: scroll to
    /// it when it is out of view.
    fn reveal_moved(&mut self) {
        if !std::mem::take(&mut self.st.cursor.moved) {
            return;
        }
        let ui = self.ui;
        let ([_, y], [_, end]) = Area::here(ui, [ui.content_region_avail()[0], size::form_row()]).corners();
        // The header that stays covers the form's first line.
        let top = ui.window_pos()[1] + size::BLOCK;
        if y < top || end > ui.window_pos()[1] + ui.window_size()[1] {
            self.jump_y = Some(y);
        }
    }

    /// A line that folds what is under it is about to be drawn. Whether a
    /// key opened or closed it: Return either way, Right opens, Left closes.
    fn fold_line(&mut self, place: Place, open: bool, does: &str) -> Option<bool> {
        if !self.form || !self.st.cursor.visit(place) {
            return None;
        }
        self.reveal_moved();
        if self.st.cursor.marked {
            self.st.help_line = does.to_owned();
        }
        match self.st.cursor.key {
            Some("edit") => Some(!open),
            Some("right") => Some(true),
            Some("left") => Some(false),
            _ => None,
        }
    }

    /// The ring of a line that folds, which was drawn last.
    fn fold_ring(&self, place: &Place) {
        let cursor = &self.st.cursor;
        if self.form && cursor.by_keys && cursor.here.as_ref() == Some(place) {
            finish(self.ui, &theme::paint(), self.ui.item_rect_min(), self.ui.item_rect_max(), true, false);
        }
    }

    fn draw_row(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        let ui = self.ui;
        let focused = self.st.focus_target == Some((self.tag, r.address));
        let _id = ui.push_id(r.field.offset as usize);
        if self.form {
            let here = self.st.cursor.visit(Place::Field(r.address));
            if focused || (here && self.st.cursor.moved) {
                self.select(at, layout, r);
            }
            if here {
                self.reveal_moved();
            }
        }
        self.st.drawn.push(r.drawn());
        let line = Area::here(ui, [ui.content_region_avail()[0], size::form_row()]);
        let ([x, y], [right, first_bottom]) = line.corners();
        self.st.drawn_y.push(y);
        let list = matches!(r.field.kind, Kind::Block(_));
        let row = ui.get_id("row").raw();
        let mut bottom = first_bottom;
        if list {
            self.field(at, layout, r);
        } else {
            row_light(ui, row, [x, y], right);
            self.value_row(at, layout, r, line);
            bottom = Area::here(ui, ui.content_region_avail()).corners().0[1].max(first_bottom);
            row_drawn(ui, row, [x, y], [right, bottom]);
            // A click reaches the row while another control is held or being
            // typed in: Dear ImGui's plain window hover is off then.
            let over = ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
                && ui.is_mouse_hovering_rect([x, y], [right, bottom]);
            if over && self.form {
                self.st.hover(ui, self.tag, &r.path);
            }
            if over && ui.is_mouse_clicked(MouseButton::Left) {
                if self.form && !self.st.cursor.field(r.address) {
                    self.st.cursor.choose(Place::Field(r.address));
                }
                let io = ui.io();
                if !io.key_shift() && !io.key_ctrl() && !io.key_super() && !self.is_selected(r) {
                    pick::clear_rows();
                    self.note_selected(at, layout, r);
                }
            }
            if over && ui.is_mouse_clicked(MouseButton::Right) {
                self.select(at, layout, r);
                let m = ui.io().mouse_pos();
                crate::ui::kit::popup_anchor::open_popup_from(ui, ROW_MENU, Rect { min: m, max: m });
            }
        }
        if self.form && self.st.cursor.field(r.address) {
            // The outline comes with a key and goes with a click; the help
            // line stays for a row the pointer made current. A list's
            // header draws its own.
            if self.st.cursor.by_keys && !list {
                finish(ui, &theme::paint(), [x, y], [right, bottom], true, false);
            }
            if self.st.cursor.marked {
                self.st.help_line = self.help_body(at, r);
            }
        }
        (self.mark_field)(self.tag, r.address);
        if focused {
            if self.form {
                self.jump_y = Some(y);
            } else {
                ui.set_scroll_here_y(0.5);
            }
            self.st.clear_field_focus();
        }
    }

    /// The element's fields nothing names: one line with what they hold,
    /// folded unless [`row::opens`] says otherwise. A changed or marked one
    /// opens it once, so it can be folded again.
    fn unnamed(&mut self, at: u32, layout: &Arc<Layout>, group: &[&Row], no_names: bool) {
        let ui = self.ui;
        let no_names = no_names && group.iter().any(|r| !row::storage(r));
        if no_names {
            form::note_line(ui, row::NO_NAMES);
        }
        let key = (self.tag, group[0].address);
        let focus = self.st.focus_target.filter(|(tag, _)| *tag == self.tag).map(|(_, a)| a);
        let marked = group.iter().any(|r| r.edited || r.live.is_some());
        // The toggle and an element nothing names open it every frame. A
        // focus ends with the frame that shows its row, so it opens it once
        // (row::opens with the marks left out).
        let forced = self.st.settings.unnamed || no_names;
        let reveal = self.st.reveal_foot.take_if(|k| *k == key).is_some() || group.iter().any(|r| focus == Some(r.address));
        if reveal || (marked && !self.st.auto_opened.contains(&key)) {
            self.st.unnamed_open.insert(key);
        }
        if marked {
            self.st.auto_opened.insert(key);
        } else {
            self.st.auto_opened.remove(&key);
        }
        let open = forced || self.st.unnamed_open.contains(&key);
        let words = foot(group);
        let does = "Fields nothing names yet";
        let place = Place::Unnamed(key.1);
        let keyed = self.fold_line(place.clone(), open, does);
        let hit = list_row::Row::new(&format!("unnamed{at:x}"), &words)
            .tree(0, Some(open))
            .dim(true)
            .does(does)
            .show(ui);
        self.fold_ring(&place);
        let to = hit.fold.or((hit.clicked || hit.opened).then_some(!open)).or(keyed);
        match to {
            Some(true) => {
                self.st.unnamed_open.insert(key);
            }
            Some(false) => {
                self.st.unnamed_open.remove(&key);
            }
            None => {}
        }
        if open {
            for r in group {
                self.draw_row(at, layout, r);
            }
        }
    }

    /// How the row's value stands: the open level's own, changed
    /// everywhere, or the game's.
    pub(super) fn change(&self, r: &Row) -> Change {
        match (self.st.level.own(&r.path), r.edited || r.saved_edited) {
            (Some(_), _) => Change::Level,
            (None, true) => Change::Everywhere,
            (None, false) => Change::None,
        }
    }

    /// Whether what a changed row is set beside, and put back to, is the
    /// disc's value: an unsaved one goes back to Saved unless Compare says
    /// Disc.
    fn beside_disc(&self, r: &Row) -> bool {
        !r.edited || self.st.settings.compare == Compare::Disc
    }

    /// The bytes a changed row is set beside.
    pub(super) fn set_beside(&self, at: u32, r: &Row) -> Option<Vec<u8>> {
        let bytes = if self.beside_disc(r) { row::disc_bytes } else { row::saved_bytes };
        bytes(self.doc, self.tag, at, r.field)
    }

    /// The label and value share one line unless the grid stacks them.
    /// The value column grows with flags, multiline values and notices.
    fn value_row(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, line: Area) {
        let ui = self.ui;
        let grid = self.grid(line);
        let mut place = grid.place();
        if self.st.beside_hits && self.entry_x.is_none() {
            place.w = place.w.min(size::FIND_VALUE);
        }
        let above = if place.under { size::form_row() } else { 0.0 };
        let area = Area::here(ui, [line.width(), above + size::form_row()]);
        let row = RowAt { area, grid, place };
        column(ui, |body| {
            self.label(at, layout, r, row);
            self.row = Some(row);
            let inset = Pad { left: place.x, top: above + size::form_field(), ..Pad::default() };
            body.inset(inset, |value| {
                value.put(|_| self.field(at, layout, r));
            });
            self.row = None;
        });
    }

    /// The name selects the row, carries its value and opens its menu.
    fn label(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, row: RowAt) {
        let ui = self.ui;
        let RowAt { area, grid, place } = row;
        let facts = self.facts(r);
        let change = self.change(r);
        // The value as `tag.set` takes it, so another row can.
        let value = if change != Change::None && plain(r) { tag_api::value(self.doc, self.tag, at, r.field).to_string() } else { String::new() };
        let mut hit = RowHit::default();
        let name = Property { id: &r.path, tip: tip(r, &facts), change, value: &value, selected: self.is_selected(r), off: None, was: "", note: "", fixed: false };
        let on = name.lead(ui, grid.label_w, &mut hit);
        if hit.selected {
            self.click(at, layout, r);
        }
        if hit.edit && self.form {
            self.st.cursor.choose(Place::Field(r.address));
            self.st.cursor.key = Some("edit");
        }
        if self.row_key(r, "menu") || on.key(ui, Key::Menu) {
            self.select(at, layout, r);
            menu::open_below(ui, ROW_MENU, false);
        }
        self.row_menu(at, layout, r);
        if plain(r) && r.read_only.is_none() {
            let (start, end) = area.columns(&[Len::Is(place.x + place.w)], 0.0)[0].corners();
            name.take_value(ui, start, end, &mut hit);
        }
        if let Some(text) = hit.copied {
            self.take_copied(r, &text);
        }
    }

    /// Another row's value, dropped on this one, as one undo step.
    fn take_copied(&mut self, r: &Row, text: &str) {
        let set = serde_json::from_str(text)
            .map_err(|e| e.to_string())
            .and_then(|v| tag_api::set_field(self.doc, self.tag, &r.path, &v));
        match set {
            Ok(action) => {
                self.actions.push(Action::Tag(action));
                self.actions.push(Action::Tag(TagAction::Seal));
            }
            Err(why) => self.st.problem = Some(why),
        }
    }

    /// The width of the row's field ([`Cx::label`]).
    pub(super) fn value_width(&self) -> f32 {
        self.row.map_or_else(|| self.ui.content_region_avail()[0].max(1.0), |row| row.place.w)
    }

    /// After the field: how the running game has it, then what the value
    /// was (a press puts it back), or what its numbers are.
    pub(super) fn tail(&mut self, r: &Row) {
        let ui = self.ui;
        let Some(row) = self.row.take() else { return };
        let ([left, top], [right, base]) = row.area.corners();
        let foot = ui.item_rect_max()[1];
        let cursor = Area::here(ui, ui.content_region_avail()).corners().0[1];
        let bottom = cursor.max(foot + size::form_field()).max(base);
        if crate::paint_probe::active() {
            let [field_left, field_top] = ui.item_rect_min();
            let field_right = ui.item_rect_max()[0];
            crate::paint_probe::form_row(&r.label, [left, top, right, bottom],
                if row.place.under { 0.0 } else { row.grid.label_w },
                [field_left, field_top, field_right, foot]);
        }
        // Keep the measured height of the field. Its old value and status
        // sit alongside the first line even for a tall grid of switches.
        let mut said = true;
        row.area.draw(ui, |_| {
            let value = row.area.stick(Stick::Bottom, [row.area.width(), size::form_row()]);
            let side = value.pad(Pad { left: row.place.x + row.place.w + space::WORD, ..Pad::sides(0.0, size::form_field()) });
            said = self.trail(r, side);
        });
        // Notes and the byte editor inset once from the same left edge.
        column(ui, |below| {
            below.space(bottom - base);
            if said { return }
            below.inset(Pad { left: row.place.x, ..Pad::default() }, |under| {
                under.band(size::form_row(), |area| self.was(r, area, false));
            });
        });
    }

    /// What stands after the field. False when what a changed value was is
    /// not read whole there, and so has to stand under it.
    fn trail(&mut self, r: &Row, side: Area) -> bool {
        if side.is_empty() { return true }
        let ui = self.ui;
        let mut tail = Dock::new(ui, side);
        if let Some(chip) = r.chip {
            let w = feedback::state_width(ui, chip);
            if w <= side.width() {
                let warn = r.effect == Effect::Reload || r.sending == Some(row::Sending::NotSent);
                let tip = match &r.live {
                    Some(live) => Tip::new(chip, &live.text),
                    None => Tip::new(chip, r.effect.sentence()).note(r.why),
                };
                tail.gap(space::WORD).left(Len::Is(w), |_| {
                    feedback::state(ui, &format!("state-{}", r.path), warn.then_some(Level::Warning), &tip);
                });
            }
        }
        let mut said = true;
        tail.fill(|area| said = self.was(r, area, true));
        said
    }

    /// What the value was, which a press puts back, or what its numbers
    /// are. `beside` the field a changed one says nothing, and answers
    /// false, when the words do not fit.
    fn was(&mut self, r: &Row, area: Area, beside: bool) -> bool {
        let ui = self.ui;
        let change = self.change(r);
        let disc = self.beside_disc(r);
        let own = self.st.level.own(&r.path).cloned();
        let was = match (change, &own) {
            (Change::None, _) => String::new(),
            (_, Some(own)) => own.everywhere.clone(),
            _ => row::baseline(self.doc, self.tag, r.address - r.field.offset, r.field, disc).unwrap_or_else(|| "none".into()),
        };
        let mut hit = RowHit::default();
        let fixed = r
            .read_only
            .or(own.as_ref().and_then(|o| o.why.as_deref()))
            .or((!plain(r)).then_some("Its entries are put back one at a time"));
        let words = Property { id: &r.path, tip: Tip::new(&r.label, ""), change, was: &was, note: &numbers_note(r.field), value: "", selected: false, off: fixed, fixed: false };
        if beside && change != Change::None && !words.trail_fits(ui, area.width()) {
            return false;
        }
        words.trail(ui, area.width(), &mut hit);
        if hit.reset && own.is_some() {
            self.st.level.ask(self.tag, &r.path, level::Ask::Clear);
        } else if hit.reset {
            self.reset_row(r, disc);
        }
        true
    }

    /// Put the row's value back to the disc's, else to the saved one.
    pub(super) fn reset_row(&mut self, r: &Row, disc: bool) {
        if r.read_only.is_none() {
            match tag_api::reset_to(self.doc, self.tag, &r.path, disc) {
                Ok(Some(action)) => {
                    self.actions.push(Action::Tag(action));
                    self.actions.push(Action::Tag(TagAction::Seal));
                }
                Ok(None) => {}
                Err(why) => self.st.problem = Some(why),
            }
        }
    }

    /// The small print of a row's tooltip: what it stores, its unit and
    /// range, and when a change is seen in the game. Where its meaning is
    /// from is the definition's own note, for `tag.layout` and not a person.
    pub(super) fn facts(&self, r: &Row) -> String {
        let f = r.field;
        // A field with no words of its own says its type first already.
        let said = f.named && does(r) == r.type_words;
        let mut out = if said { String::new() } else if f.named { r.type_words.to_owned() } else { format!("{} at +{:#x}. Nothing names it yet", r.type_words, f.offset) };
        match crate::app::field_range::words(f) {
            Some(range) => out.push_str(&format!(", {range}")),
            None => {
                if let Some(unit) = r.unit {
                    out.push_str(&format!(", in {unit}"));
                }
            }
        }
        if self.st.link.connected() {
            out.push_str(&format!("\n{} {}", r.effect.sentence(), r.why));
        }
        if said { out.trim_start_matches([',', ' ', '\n']).to_owned() } else { out }
    }

    /// Keep help in one place even for rows taller than the viewport.
    fn help_body(&self, at: u32, r: &Row) -> String {
        let f = r.field;
        let mut parts = Vec::new();
        if let Some(why) = r.read_only {
            parts.push(why.trim_end_matches('.').to_owned());
        }
        if let Some(text) = f.doc.as_deref().filter(|s| !s.is_empty()) {
            parts.push(text.replace(['\n', '\r'], " "));
        }
        parts.push(row::storage_words(&f.kind));
        if let Some(range) = crate::app::field_range::words(f) {
            parts.push(range);
        } else if let Some((lo, hi)) = row::int_range(&f.kind) {
            parts.push(format!("{} to {}", sheet::grouped(lo), sheet::grouped(hi)));
        }
        if let Some(default) = self.numeric_default(f) {
            parts.push(format!("default {default}"));
        }
        for (label, disc) in [("Disc", true), ("Saved", false)] {
            let value = row::baseline(self.doc, self.tag, at, f, disc).unwrap_or_else(|| "–".to_owned());
            parts.push(format!("{label} {value}"));
        }
        parts.join(" · ")
    }

    /// A click on the row's name: Cmd/Ctrl adds or drops the row from
    /// the rows picked for a group copy, Shift picks the rows from the
    /// last one picked; a plain click picks the row alone.
    pub(super) fn click(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        use pick::Pick;
        let io = self.ui.io();
        let how = if io.key_shift() {
            Some(Pick::Range)
        } else if io.key_ctrl() || io.key_super() {
            Some(Pick::Toggle)
        } else {
            None
        };
        let pickable = |f: &Field| !matches!(f.kind, Kind::Block(_));
        match how {
            Some(how) if pickable(r.field) => {
                let order: Vec<String> = layout.fields.iter().filter(|f| pickable(f)).map(|f| f.name.clone()).collect();
                // The row last clicked alone is where a selection starts.
                let seed = self
                    .st
                    .selected
                    .as_ref()
                    .filter(|s| s.tag == self.tag && s.at == at)
                    .and_then(|s| layout.fields.iter().find(|f| at + f.offset == s.address))
                    .filter(|f| pickable(f))
                    .map(|f| f.name.clone());
                pick::pick_row(self.tag, &self.prefix, &r.field.name, how, &order, seed.as_deref());
            }
            Some(_) => {}
            None => pick::clear_rows(),
        }
        if how.is_none() {
            self.select(at, layout, r);
        }
    }

    /// The row's menu: copy its value or its path; copy the picked rows, or
    /// this one, as a group, and paste a group copied before; put it back
    /// to the saved or the disc's value; view a run of numbers another way;
    /// show the field in Bytes.
    fn row_menu(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        let ui = self.ui;
        let Some(_menu) = menu::popup(ui, ROW_MENU) else { return };
        let f = r.field;
        if let Some(keep) = self.st.keep.take_if(|k| k.tag == self.tag && k.address == r.address) {
            let does = format!("The field takes {}. The tag holds it all the same", crate::app::field_range::words(f).unwrap_or_default());
            if MenuRow::new("keep-anyway", &format!("Keep {} anyway", keep.words)).does(&does).icon(Icon::Warning).off(r.read_only).show(ui) {
                if let Some(mut bytes) = self.doc.read(self.tag, r.address, f.kind.width()) {
                    bytes[keep.from..keep.from + keep.number.len()].copy_from_slice(&keep.number);
                    self.write(r.address, bytes, &f.name);
                    self.actions.push(Action::Tag(TagAction::Seal));
                }
                sheet::forget_refusal();
            } else {
                self.st.keep = Some(keep);
            }
            menu::rule(ui);
        }
        match &f.kind {
            Kind::TagRef { .. } | Kind::Datum { .. } => {
                self.reference_menu(r);
                menu::rule(ui);
            }
            Kind::Enum { .. } => {
                let row = MenuRow::new("pick-number", "Enter a number...").does("Sets a value the list has no name for").off(r.read_only);
                if row.show(ui) {
                    self.open_picker(r, picker::What::Number);
                }
                menu::rule(ui);
            }
            Kind::Flags { bytes, .. } => {
                self.flags_menu(r, *bytes);
                menu::rule(ui);
            }
            Kind::StringId if self.form => {
                let held = self.doc.read(self.tag, r.address, 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
                let name = held.and_then(|v| self.doc.string(v)).filter(|name| !name.is_empty()).map(str::to_owned);
                let why = name.is_none().then_some("It has no name");
                let row = MenuRow::new("rename-name", "Rename it everywhere\u{2026}").does("Gives the name another in every field that uses it").icon(Icon::Text);
                if row.off(why).show(ui) {
                    self.actions.extend(name.map(|name| Action::StringIds(Ask::Rename(name))));
                }
                menu::rule(ui);
            }
            _ if super::colour::form(f).is_some() => {
                super::colour::menu_rows(self, r);
                menu::rule(ui);
            }
            _ => {}
        }
        if self.steers(r) {
            if MenuRow::new("steer", "Steer in 3D\u{2026}").does("Places it and turns it over the model").icon(Icon::Steer).off(r.read_only).show(ui) {
                self.ask_steer(r);
            }
            menu::rule(ui);
        }
        if MenuRow::new("copy-value", "Copy value").does("Copies the value as text").icon(Icon::Copy).key(keys::bound("copy")).show(ui) {
            let value = row::value_text(self.doc, self.tag, at, f);
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Text(value))));
        }
        if MenuRow::new("copy-path", "Copy path").does("Copies the field's path in the tag").icon(Icon::Copy).show(ui) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Text(r.path.clone()))));
        }
        let element = self.prefix.trim_end_matches('.').to_owned();
        let names = match pick::picked_rows() {
            Some(p) if p.tag == Some(self.tag) && p.prefix == self.prefix && p.names.contains(&f.name) => p.names,
            _ => vec![f.name.clone()],
        };
        let n = names.len();
        let words = if n == 1 { "Copy field".to_owned() } else { format!("Copy {n} fields") };
        if MenuRow::new("copy-fields", &words).does("Copies the picked fields, to paste into another entry or tag").icon(Icon::Copy).show(ui) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Fields { tag: self.tag, element: element.clone(), names: names.clone() })));
        }
        let shown = super::picture::parts(layout, f, self.prefix.ends_with("]."));
        if shown.len() > 1 {
            let words = format!("Copy the {} numbers of its picture", shown.len());
            if MenuRow::new("copy-picture", &words).does("Copies them as one, to paste into another tag or entry").icon(Icon::Copy).show(ui) {
                self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Fields { tag: self.tag, element: element.clone(), names: shown })));
            }
        }
        if self.form {
            let why = matches!(f.kind, Kind::Block(_)).then_some("Copy its entries from the list's bar");
            if MenuRow::new("copy-to", "Copy to other tags\u{2026}").does("Sets the picked fields in other tags of this class").icon(Icon::Duplicate).off(why).show(ui) {
                self.st.copy_to = Some(super::CopyTo { tag: self.tag, element: element.clone(), names, find: String::new(), to: Default::default() });
            }
        }
        let group = pick::fields_clip();
        let system = pick::system_text(ui);
        let empty = group.is_none() && !pick::value_clip() && system.as_deref().is_none_or(str::is_empty);
        let why = r.read_only.or(empty.then_some("Copy a value, field or section first"));
        if MenuRow::new("paste", "Paste").does("Pastes what was copied").icon(Icon::Paste).key(keys::bound("paste")).off(why).show(ui) {
            if let Some(group) = group {
                pick::ask_review(self.tag, element, group);
            } else {
                self.actions.push(Action::Clipboard(ClipAction::Paste { to: PasteTo::Field { tag: self.tag, path: r.path.clone() }, system }));
            }
        }
        menu::rule(ui);
        for (words, does, key, disc) in [
            ("Reset to saved", "Puts back the value that is saved", "revert", false),
            ("Reset to disc", "Puts back the value the game shipped", "revert_disc", true),
        ] {
            let reset = tag_api::reset_to(self.doc, self.tag, &r.path, disc);
            let why = r.read_only.or(match &reset {
                Ok(Some(_)) => None,
                Ok(None) => Some("It has that value"),
                Err(why) => Some(why.as_str()),
            });
            if MenuRow::new(key, words).does(does).icon(Icon::Undo).key(keys::bound(key)).off(why).show(ui) {
                self.reset_row(r, disc);
            }
        }
        if self.form && plain(r) {
            self.reach_rows(r);
        }
        // A run of numbers' other views, and its math popover.
        if let Kind::Float { count, .. } = f.kind
            && view_as::eligible(count as usize)
        {
            menu::rule(ui);
            menu::group(ui, "View as");
            self.view_as_items(r.address, f, count as usize);
        }
        menu::rule(ui);
        if matches!(f.kind, Kind::Unknown { .. })
            && MenuRow::new("show-as", "Show as...").does("Chooses how the value shows, for this field of every tag of the kind").icon(Icon::Show).show(ui)
        {
            self.open_picker(r, picker::What::ShowAs);
        }
        if self.form
            && let Some(class) = self.doc.tag(self.tag).map(|t| crate::app::kinds::group_id(t.group))
            && MenuRow::new("find-others", "Find who else sets it").does("Lists the field's value in every tag of this class, in every level").icon(Icon::Search).show(ui)
        {
            self.st.find_others = Some(format!("group:{} field:{}", class.trim(), f.name));
        }
        if MenuRow::new("show-bytes", "Show in Bytes").does("Shows the field in the Bytes tab").icon(Icon::Console).show(ui) {
            self.select(at, layout, r);
            self.st.open_bytes.set(true);
        }
    }

    /// Whose the value is, everywhere's or the open level's, to move it
    /// from one to the other.
    fn reach_rows(&mut self, r: &Row) {
        let ui = self.ui;
        if self.st.level.name.is_none() {
            return;
        }
        let own = self.st.level.own(&r.path).cloned();
        let changed = self.change(r) != Change::None;
        let why = r
            .read_only
            .or(own.as_ref().and_then(|o| o.why.as_deref()))
            .or((!changed).then_some("It has the game's own value: change it first"));
        menu::rule(ui);
        menu::group(ui, "The value is for");
        for (id, words, does, to) in [
            ("value-everywhere", "In every map", "Every map that has the tag gets this value", Reach::Everywhere),
            ("value-level", "Everywhere on this map", "The other maps keep the value they have", Reach::Level),
        ] {
            let on = changed && own.is_some() == (to == Reach::Level);
            if MenuRow::new(id, words).does(does).radio(on).off(why).show(ui) && !on {
                self.st.level.ask(self.tag, &r.path, level::Ask::Move(to));
            }
        }
    }

    /// Select the row: the Bytes lens details it and shows its
    /// element's bytes.
    pub(super) fn select(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        if self.form {
            self.st.cursor.choose(Place::Field(r.address));
        }
        self.note_selected(at, layout, r);
    }

    /// The selection alone, the row cursor left as it is.
    fn note_selected(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        // What Cmd+C, Cmd+X, Cmd+V and Cmd+D act on in a field panel.
        pick::pick_field(self.tag, &r.path, matches!(r.field.kind, Kind::Block(_)));
        self.st.selected = Some(Selected {
            tag: self.tag,
            at,
            layout: layout.clone(),
            address: r.address,
            prefix: self.prefix.clone(),
            path: r.path.clone(),
            shape: self.doc.shape_rev(),
            origin: self.doc.element_origin(self.tag, at).ok(),
        });
        self.st.bytes = Some(Element { tag: self.tag, at, layout: layout.clone() });
    }

    pub(super) fn is_selected(&self, r: &Row) -> bool {
        self.st.selected.as_ref().is_some_and(|s| s.tag == self.tag && s.address == r.address)
            || pick::row_picked(self.tag, &self.prefix, &r.field.name)
    }

    /// A line under a row's field, in the value column: why what was typed
    /// was refused, or what is odd about the value.
    pub(super) fn under_note(&self, row: RowAt, text: &str, ink: [f32; 4]) {
        let ui = self.ui;
        column_wide(ui, row.area.width(), |body| {
            let inset = Pad { left: row.place.x, bottom: space::GROUP, ..Pad::default() };
            body.inset(inset, |note| note.put(|width| {
                crate::ui::kit::words::paragraph(ui, text, ink, row.place.w.min(width));
            }));
        });
    }
}

/// What the numbers of a run are, after the field: `min, max`.
fn numbers_note(f: &Field) -> String {
    let count = match f.kind {
        Kind::Int { count, .. } | Kind::Float { count, .. } if super::colour::form(f).is_none() => count,
        _ => 0,
    };
    if count < 2 {
        return String::new();
    }
    let names: Vec<String> = (0..count as usize).map_while(|i| row::axis(f, i)).map(str::to_lowercase).collect();
    names.join(", ")
}

/// The colour of the axis a number is on, if it is on one.
pub(super) fn axis_ink(axis: Option<&str>) -> Option<[f32; 4]> {
    let n = ["x", "y", "z"].iter().position(|a| axis.is_some_and(|b| b.eq_ignore_ascii_case(a)))?;
    Some(theme::AXES[n])
}

/// A value nothing is written in: its ink.
pub(super) fn ink(unset: bool) -> [f32; 4] {
    if unset { theme::DIM } else { theme::TEXT }
}

/// The name of a run's number under the pointer: `Camera x`.
pub(super) fn part_name(label: &str, axis: Option<&str>) -> String {
    match axis {
        Some(axis) => format!("{label} {axis}"),
        None => label.to_owned(),
    }
}

/// The line over fields nothing names: how many, and the bytes of padding
/// with them, even folded.
fn foot(rows: &[&Row]) -> String {
    let (mut unnamed, mut reserved, mut padding) = (0, 0, 0);
    for r in rows {
        if let Kind::Pad { len } = r.field.kind {
            padding += len;
        } else if row::storage(r) {
            reserved += 1;
        } else {
            unnamed += 1;
        }
    }
    if padding == 0 && reserved == 0 {
        return row::group_label(unnamed);
    }
    let mut parts = Vec::new();
    if unnamed > 0 {
        parts.push(format!("{unnamed} unnamed"));
    }
    if reserved > 0 {
        parts.push(format!("{reserved} reserved"));
    }
    if padding > 0 {
        let unit = if padding == 1 { "byte" } else { "bytes" };
        parts.push(format!("{padding} {unit} of padding"));
    }
    parts.join(" · ")
}
