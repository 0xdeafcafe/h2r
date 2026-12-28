//! A list in the form (docs/apps/studio/component-kit.md, "Lists of
//! entries"). The title and side use the form's selection and undo path.
//! Only a table or comparison needs a whole set of disambiguated titles.
use std::cell::RefCell;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton};
use scenario_edit::Role;
use serde_json::Value;
use tags::registry::{Kind, Layout};

use super::{Cx, Element, Place, Row, form, row, table, titles};
use crate::app::interact::{ClipAction, PasteTo, Payload, Source, Target, doc_drop_check};
use crate::app::shell::Dest;
use crate::app::tag_structure::{self as structure, Op};
#[cfg(feature = "native")]
use crate::app::ToolKind;
use crate::app::{Action, BlockOp, NavAction, TagAction};
use crate::ui::interact as pick;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Change, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::list::{BlockList, Entry, ListHit, Title};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick, column};
use crate::ui::kit::touch::Touch;
use crate::ui::tags::keys;

thread_local! {
    /// Set once when a row drag begins, including picks off screen.
    static CARRIED: RefCell<Option<(String, map::TagId, String, Vec<u32>)>> = const { RefCell::new(None) };
}

/// A list being drawn: its row, its elements and the one shown.
#[derive(Clone, Copy)]
pub(super) struct Bar<'a> {
    /// The address and layout of the element the list is a field of.
    at: u32,
    layout: &'a Arc<Layout>,
    pub r: &'a Row<'a>,
    pub list: &'a row::List,
    pub child: &'a Arc<Layout>,
    pub shown: u32,
    b: form::Buttons,
}

/// A value as a fact: a tag by its own name, a number without the noise of
/// a single.
fn fact(v: &Value) -> String {
    match v {
        Value::Number(n) if n.is_f64() => {
            let text = format!("{:.4}", n.as_f64().unwrap_or(0.0));
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
        Value::Null => String::new(),
        other => {
            let words = titles::value_words(other);
            words.rsplit('\\').next().unwrap_or_default().to_owned()
        }
    }
}

/// The first fact that distinguishes a row, skipping its name.
fn facts(name: &str, cells: impl Iterator<Item = Value>) -> String {
    let told = |w: &String| !w.is_empty() && !name.starts_with(w.as_str());
    cells.map(|v| fact(&v)).find(told).unwrap_or_default()
}

impl Cx<'_, '_> {
    /// The list in row `r`, whose elements are laid out by `child`; open,
    /// its rows and the fields of the element shown.
    pub(super) fn block_bar(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, child: &Arc<Layout>) {
        let ui = self.ui;
        let (doc, tag, pair) = (self.doc, self.tag, r.address);
        let Some(list) = r.list else {
            form::note_line(ui, &format!("{}: its entries are outside the tag's address space", r.label));
            return;
        };
        let n = list.count;
        // A focused field inside the list opens it on its element.
        if self.st.has_field_focus(tag) && self.st.focus_blocks.contains(&pair) {
            let to = self.st.index.get(&(tag, pair)).copied().unwrap_or(0);
            let moved = self.st.settings.form.set_element(tag, &r.path, to);
            let opened = self.st.settings.form.set_open(tag, &r.path, true);
            self.st.settings_changed |= moved || opened;
        }
        // A list this view has not set yet opens as its kind was last left.
        let remembered = self.remembered_open(r);
        self.st.settings_changed |= self.st.settings.form.decide(tag, &r.path, remembered);
        let mut shown = self.st.settings.form.element(tag, &r.path).min(n.saturating_sub(1));
        let was = n > 0 && self.st.settings.form.is_open(tag, &r.path);
        let mut open = was;
        let element = self.form && self.st.cursor.element(pair);
        let head = self.form && self.st.cursor.field(pair);
        let key = self.st.cursor.key.filter(|_| element || head);
        if element && [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
            .into_iter().any(|button| ui.is_mouse_clicked(button))
        {
            self.st.cursor.editing = false;
        }
        if head && n > 0 {
            match key {
                Some("play") => open = !open,
                Some("left") => open = false,
                Some("edit" | "list_open" | "right" | "tab_edit" | "list_tab") => open = true,
                _ => {}
            }
        }
        if element && n > 0 {
            let to = match key {
                Some("left") => shown.saturating_sub(1),
                Some("right") => (shown + 1).min(n - 1),
                _ => shown,
            };
            if to != shown {
                self.show_element(r, to);
                pick::set_elements(tag, &r.path, vec![to]);
                shown = to;
            }
        }
        let b = form::buttons(doc, tag, pair, child, shown, r.read_only);
        let bar = Bar { at, layout, r, list: &list, child, shown, b };
        if self.form {
            if n > 0 && matches!(key, Some("list_table" | "list_sort")) {
                self.table_view(r, key == Some("list_sort"));
                open = true;
            }
            self.list_keys(&bar, key);
        }

        // Choices such as a seat's role make better short facts than a
        // string of switches. This order needs only the definition.
        let mut columns = table::choosable(child);
        columns.retain(|f| !f.reserved);
        let seat = (r.field.name == "seats").then(|| {
            let field = |name| columns.iter().copied().find(|f| f.name == name);
            (field("flags"), field("ai_seat_role"), field("boarding_target_seat"))
        });
        let seat_role = |i: u32| {
            let (flags, ai_role, _) = seat?;
            let at = list.address + i * child.size;
            let flags = flags.map_or(Value::Null, |f| titles::cell(doc, tag, at, f));
            let has = |name| flags.as_array().is_some_and(|bits| bits.iter().any(|bit| bit.as_str() == Some(name)));
            let role = if has("driver") {
                Some("Driver".to_owned())
            } else if has("gunner") {
                Some("Gunner".to_owned())
            } else {
                ai_role.and_then(|f| {
                    let role = titles::cell(doc, tag, at, f);
                    role.as_str().filter(|name| *name != "none").map(row::words)
                })
            };
            Some((role, has("boarding_seat"), has("third_person_camera"), has("allows_weapons")))
        };
        columns.sort_by_key(|f| match f.kind {
            Kind::Enum { .. } => 0,
            Kind::Flags { .. } => 1,
            _ => 2,
        });
        let entry = |i: usize| {
            let i = i as u32;
            let at = list.address + i * child.size;
            let name = row::element_title(doc, tag, at, child).unwrap_or_default();
            if let Some(summary) = super::data::resource_fact(doc, tag, &r.field.name, at, child.size) {
                return if name.is_empty() {
                    Entry { name: summary, facts: String::new() }
                } else {
                    Entry { name, facts: summary }
                };
            }
            if let Some((role, boarding, third_person, weapons)) = seat_role(i) {
                let mut facts = if boarding {
                    let target = seat.and_then(|(_, _, field)| field)
                        .and_then(|f| titles::cell(doc, tag, at, f).as_u64())
                        .filter(|&target| target < u64::from(n) && target != u64::from(i));
                    let role = target.and_then(|target| seat_role(target as u32)).and_then(|(role, ..)| role);
                    role.map_or_else(|| "Boarding".to_owned(), |role| format!("Boarding, {}", role.to_lowercase()))
                } else {
                    role.unwrap_or_default()
                };
                for (on, detail) in [(third_person, "third person"), (weapons, "allows weapons")] {
                    if on {
                        if !facts.is_empty() {
                            facts.push_str(", ");
                        }
                        facts.push_str(detail);
                    }
                }
                return Entry { name, facts };
            }
            let cells = columns.iter().map(|f| {
                let value = titles::cell(doc, tag, at, f);
                match (&f.kind, &value) {
                    (Kind::Enum { .. }, Value::String(word)) if word == "none" => Value::Null,
                    (Kind::Enum { .. }, Value::String(word)) => Value::String(row::words(word)),
                    (Kind::Flags { .. }, Value::Array(bits)) => bits.first().and_then(Value::as_str)
                        .map_or(Value::Null, |bit| Value::String(row::words(bit))),
                    _ => value,
                }
            });
            Entry { facts: facts(&name, cells), name }
        };
        let change = self.change(r);
        let mut note = r.script_list.as_ref().map_or_else(
            || crate::ui::kit::words::thousands(n as usize),
            |script| script.count.clone(),
        );
        if change != Change::None {
            let disc = !r.edited || self.st.settings.compare == super::Compare::Disc;
            let was = row::baseline(doc, tag, at, r.field, disc).filter(|w| *w != format!("{n} elements"));
            note = match was {
                Some(was) => format!("{note}, was {was}"),
                None => format!("{note}, changed"),
            };
        }
        let id = format!("list-{:x}-{pair:x}", tag.0);
        let mut picked = self.st.picked.remove(&(tag, pair)).unwrap_or_default();
        // A restored document takes focus during the first frames. Opening
        // a popup before then would close it as soon as the tab gets focus.
        let request = &mut self.st.settings.form.picker;
        let mut search = None;
        if self.form && was && request.as_ref().is_some_and(|p| p.tag == tag && p.path == r.path) {
            if ui.frame_count() <= 3 {
                crate::perf::keep_drawing("restore list picker");
            } else if let Some(p) = request.take() {
                pick::set_elements(tag, &r.path, p.picked);
                search = p.search;
                self.st.settings_changed = true;
            }
        }
        let mut elements = pick::picked_elements(tag, &r.path);
        if head && n > 0 && elements.is_empty() && self.st.cursor.moved {
            elements.push(shown);
            pick::set_elements(tag, &r.path, elements.clone());
        }
        picked.follow(shown as usize, elements.iter().filter(|i| **i < n).map(|i| *i as usize));
        let clip = pick::elements_clip();
        let paste_off = match &clip {
            None => Some("Copy entries first"),
            Some(c) if c.layout != child.name || c.size != child.size => Some("The copied entries are another block's"),
            Some(_) => None,
        };
        let top = Area::here(ui, [ui.content_region_avail()[0], size::BLOCK]).corners().0[1];
        let by_keys = self.st.cursor.by_keys;
        let menu_key = key == Some("menu");
        // Take the mode once. A menu in either view can change it during
        // this frame, but only one view may draw or handle the keys.
        let table = n > 0 && self.form && self.st.settings.form.table(tag, &r.path).table;
        if table && element && !self.st.block_keys && !ui.io().want_text_input()
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
            && !ui.is_any_item_active() && !ui.io().key_ctrl() && !ui.io().key_super() && !ui.io().key_alt()
            && ui.is_key_pressed_with_repeat(Key::Insert, false) && b.add.is_none()
        {
            let slot = shown + u32::from(!ui.io().key_shift());
            self.bar_op(r, child, n, shown, BlockOp::Insert(slot));
        }
        let form = self.form;
        let keyed = self.st.block_keys || (form && !head);
        let nested = self.depth > 0 || r.path.contains('[');
        let editor = if self.st.browsing {
            None
        } else if r.script_list.is_some() {
            Some((Icon::Script, "Open Scripts", Action::Go(crate::app::shell::Dest::Key("scripts".into()))))
        } else {
            doc.tag(tag).and_then(|tag| {
                let (icon, title) = match (&tag.group.0, r.field.name.as_str()) {
                    (b"jmad", "data_resources") => (Icon::Film, "Open Animation"),
                    (b"bitm", "images") => (Icon::Picture, "Open Picture"),
                    _ => return None,
                };
                let asset = format!("tag:{}:{}", super::group_text(tag.group), tag.name);
                Some((icon, title, Action::OpenAsset { asset, map: None }))
            })
        };
        let carry = |i: usize| {
            let mut chunk = pick::picked_elements(tag, &r.path);
            if !chunk.contains(&(i as u32)) {
                chunk = vec![i as u32];
            }
            CARRIED.set(Some((id.clone(), tag, r.path.clone(), chunk)));
        };
        let hit = {
            let cell = RefCell::new(&mut *self);
            let open_editor = || {
                if let Some((_, _, action)) = &editor {
                    cell.borrow_mut().actions.push(action.clone());
                }
            };
            let editor_id = format!("{id}-editor");
            let on_head = |on: &Touch| cell.borrow_mut().list_head(&bar, &id, on, head && menu_key);
            let more = |i: usize, from: usize| cell.borrow_mut().list_menu(&bar, i as u32, from as u32);
            let row_command = || {
                let key = keys::pressed(ui);
                let mut cx = cell.borrow_mut();
                match key {
                    Some("cut") if b.delete.is_none() && n > 0 => {
                        let mut chunk = pick::picked_elements(tag, &r.path);
                        if chunk.is_empty() {
                            chunk.push(shown);
                        }
                        let source = cx.chunk_source(r, chunk);
                        cx.clipboard(ClipAction::Cut(source));
                        pick::clear_elements();
                    }
                    Some("list_table" | "list_sort") => cx.table_view(r, key == Some("list_sort")),
                    Some("list_copy" | "list_paste" | "list_over" | "list_clear" | "list_alone" | "list_bytes"
                        | "move_up" | "move_down" | "add") => cx.list_keys(&bar, key),
                    _ => return false,
                }
                true
            };
            let title = Title {
                entry_id: &format!("entry-{pair:x}-{shown}"),
                open_picker: head && matches!(key, Some("edit" | "list_open")),
                search,
                row_command: form.then_some(&row_command),
                editor: editor.as_ref().map(|(icon, title, _)| (
                    Tool::new(&editor_id, *icon, title, "Opens the editor for this data"),
                    &open_editor as &dyn Fn(),
                )),
                open_menu: head && menu_key,
                nested,
                table,
            };
            let parts = BlockList {
                rev: doc.rev(),
                paste_off,
                grow_off: b.add,
                off: r.read_only,
                note: &note,
                here: [head && by_keys, element && by_keys],
                keyed,
                form_keys: form,
                head: Some(&on_head),
                carry: form.then_some(&carry),
                menu: Some(&more),
                ..BlockList::new(&id, r.script_list.as_ref().map_or(r.label.as_str(), |script| script.title), n as usize, &entry)
            };
            parts.title(ui, &mut picked, &mut open, title, || cell.borrow_mut().list_body(&bar, top, key, table))
        };
        if let Some(hit) = hit {
            let all: Vec<u32> = picked.all.iter().map(|i| *i as u32).collect();
            self.list_hit(&bar, hit, picked.on as u32, all);
        }
        self.st.picked.insert((tag, pair), picked);
        if n > 0 && open != was {
            self.st.settings.form.set_open(tag, &r.path, open);
            self.remember_open(r, open);
            self.st.settings_changed = true;
        }
    }

    /// The page's own keys on the list's header or its rows.
    fn list_keys(&mut self, bar: &Bar<'_>, key: Option<&'static str>) {
        let Bar { r, list, child, shown, b, .. } = *bar;
        let n = list.count;
        let tag = self.tag;
        match key {
            Some("list_copy") if n > 0 => self.clipboard(ClipAction::Copy(Source::Field { tag, path: r.path.clone() })),
            Some("list_alone") if n > 0 && self.st.open_alone => self.open_alone(format!("{}[{shown}]", r.path)),
            Some("list_bytes") if n > 0 => self.show_bytes(list, child, shown),
            _ => {}
        }
        if r.read_only.is_some() || key.is_none() {
            return;
        }
        let mut chunk: Vec<u32> = pick::picked_elements(self.tag, &r.path).into_iter().filter(|&i| i < n).collect();
        if chunk.is_empty() {
            chunk.push(shown);
        }
        match key {
            Some("add") if b.add.is_none() => self.bar_op(r, child, n, shown, BlockOp::Add),
            Some("duplicate") if n > 0 && (chunk.len() > 1 || b.duplicate.is_none()) => self.duplicate(bar, chunk),
            Some("remove") if n > 0 && b.delete.is_none() => self.delete(bar, chunk),
            Some("list_paste") if b.add.is_none() => self.paste(PasteTo::Field { tag, path: r.path.clone() }),
            Some("list_over") if n > 0 => self.paste(PasteTo::Over { tag, path: format!("{}[{shown}]", r.path) }),
            Some("list_clear") if n > 0 && b.delete_all.is_none() => self.bar_op(r, child, n, shown, BlockOp::Clear),
            Some("move_up" | "move_down") if n > 1 => {
                let first = chunk.iter().copied().min().unwrap_or(shown);
                let to = if key == Some("move_up") { first.checked_sub(1) } else { first.checked_add(1) };
                if let Some(to) = to.filter(|&i| i <= n - chunk.len() as u32) {
                    self.move_chunk(r, list, child, &chunk, shown, to);
                }
            }
            _ => {}
        }
    }

    /// With the header the last item: a press selects the list, its menu
    /// has what is done to the whole of it, and a tag dropped on it adds an
    /// entry.
    fn list_head(&mut self, bar: &Bar<'_>, id: &str, on: &Touch, menu_key: bool) {
        let ui = self.ui;
        let (doc, tag, r) = (self.doc, self.tag, bar.r);
        if on.clicked || (on.hovered && (ui.is_mouse_clicked(MouseButton::Left) || ui.is_mouse_clicked(MouseButton::Right))) || menu_key {
            self.select(bar.at, bar.layout, r);
            pick::clear_rows();
            if bar.list.count > 0 && pick::picked_elements(tag, &r.path).is_empty() {
                pick::set_elements(tag, &r.path, vec![bar.shown]);
            }
        }
        if self.form && drag::carrying() && ui.is_window_hovered_with_flags(
            dear_imgui_rs::WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM
                | dear_imgui_rs::WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_POPUP,
        ) {
            let target = Target::List { tag, path: r.path.clone() };
            let landed = drag::land(ui, on.min, on.max, |c| {
                if let Some(payload) = tag_of(c) {
                    return Some(doc_drop_check(doc, &payload, &target));
                }
                let Cargo::Entry { of, .. } = &c.what else { return None };
                if of == id { return None; }
                CARRIED.with_borrow(|held| {
                    let (_, from, path, _) = held.as_ref().filter(|(list, ..)| list == of)?;
                    let source = structure::list(doc, *from, path).ok()?;
                    Some(if source.child.name != bar.child.name || source.child.size != bar.child.size {
                        Err("These entries belong to another kind of list".to_owned())
                    } else if let Some(why) = bar.b.add {
                        Err(why.to_owned())
                    } else {
                        Ok(format!("Copy into {}", r.label))
                    })
                })
            });
            if let Some(Carried { what: Cargo::Entry { .. }, .. }) = &landed
                && let Some((_, from, path, indices)) = CARRIED.take()
            {
                self.clipboard(ClipAction::CopyInto { from, path, indices, tag, list: r.path.clone(), at: None });
            }
            if let Some(payload) = landed.as_ref().and_then(tag_of) {
                self.actions.push(Action::Drop { payload, target });
            }
        }
    }

    /// The table has a row cursor of its own. Otherwise the title goes
    /// straight to the first field in the form's keyboard order.
    fn list_body(&mut self, bar: &Bar<'_>, top: f32, key: Option<&'static str>, table: bool) {
        let Bar { r, list, child, shown, .. } = *bar;
        let (tag, pair, n) = (self.tag, r.address, list.count);
        if key == Some("list_tab") {
            self.st.cursor.tab_into_list();
        }
        if table && self.st.cursor.visit(Place::Element(pair)) {
            if self.st.cursor.moved {
                pick::pick_field(tag, &r.path, true);
                pick::clear_rows();
                pick::set_elements(tag, &r.path, vec![shown]);
                self.jump_y = Some(top);
            }
            if key == Some("edit") {
                self.st.cursor.edit_by_keys();
            }
            if self.st.cursor.marked {
                let name = row::element_title(self.doc, tag, list.address + shown * child.size, child);
                self.st.help_line = format!("{} · {}", r.label, row::element_text(shown, name.as_deref()));
            }
        }
        self.depth += 1;
        // BlockList indents the body by the actual width of the draggable
        // list. Give that column its own label gutter, including nested rows.
        let previous = self.entry_x;
        let here = Area::here(self.ui, self.ui.content_region_avail()).corners().0[0];
        if self.depth == 1 && here - self.body_x >= size::LIST_SIDE_MIN {
            self.entry_x = Some(here);
        }
        let view = self.st.settings.form.table(tag, &r.path);
        if table && let Some(i) = self.element_table(bar) {
            self.show_element(r, i);
        }
        let other = view.compare.filter(|&o| o < n && o != shown);
        let comparing = self.form && other.is_some_and(|o| self.compare_in_place(r, list, child, shown, o));
        if !comparing {
            self.open_element(r, list, child, shown);
        }
        self.entry_x = previous;
        self.depth -= 1;
    }

    fn show_element(&mut self, r: &Row, i: u32) {
        self.st.settings_changed |= self.st.settings.form.set_element(self.tag, &r.path, i);
    }

    /// What was asked of the list with `all` picked and `on` shown.
    fn list_hit(&mut self, bar: &Bar<'_>, hit: ListHit, on: u32, all: Vec<u32>) {
        let Bar { r, list, child, .. } = *bar;
        let (tag, n) = (self.tag, list.count);
        let element = |k: usize| PasteTo::Element { tag, path: format!("{}[{k}]", r.path) };
        match hit {
            ListHit::Picked => {
                self.show_element(r, on);
                pick::clear_rows();
                pick::set_elements(tag, &r.path, all);
                if self.form {
                    self.select(bar.at, bar.layout, r);
                }
                // Edit commands act on the picked entries, including a single entry.
                pick::pick_field(tag, &r.path, true);
            }
            ListHit::Add => self.bar_op(r, child, n, on, BlockOp::Add),
            ListHit::Insert(k) => self.bar_op(r, child, n, on, BlockOp::Insert(k as u32)),
            ListHit::Copy => self.clipboard(ClipAction::Copy(self.chunk_source(r, all))),
            ListHit::Paste(_) if n == 0 => self.paste(PasteTo::Field { tag, path: r.path.clone() }),
            ListHit::Paste(k) => self.paste(element(k)),
            ListHit::Duplicate => self.duplicate(bar, all),
            ListHit::Delete => self.delete(bar, all),
            ListHit::Move(slot, true) => {
                self.clipboard(ClipAction::CopyInto {
                    from: tag, path: r.path.clone(), indices: all, tag, list: r.path.clone(), at: Some(slot as u32),
                });
            }
            ListHit::Move(slot, false) => {
                let before = all.iter().filter(|i| (**i as usize) < slot).count();
                self.move_chunk(r, list, child, &all, on, (slot - before) as u32);
            }
        }
    }

    fn clipboard(&mut self, action: ClipAction) {
        self.actions.push(Action::Clipboard(action));
    }

    /// The elements `chunk` of the list in row `r`, to copy or take away.
    fn chunk_source(&self, r: &Row, chunk: Vec<u32>) -> Source {
        if let [one] = chunk[..] {
            return Source::Element { tag: self.tag, path: format!("{}[{one}]", r.path) };
        }
        Source::Elements { tag: self.tag, path: r.path.clone(), indices: chunk }
    }

    /// Copies of the elements `chunk` after the last of them.
    fn duplicate(&mut self, bar: &Bar<'_>, chunk: Vec<u32>) {
        let Bar { r, list, child, .. } = *bar;
        if let [one] = chunk[..] {
            return self.bar_op(r, child, list.count, one, BlockOp::Duplicate(one));
        }
        self.clipboard(ClipAction::Duplicate(self.chunk_source(r, chunk)));
        pick::clear_elements();
    }

    fn delete(&mut self, bar: &Bar<'_>, chunk: Vec<u32>) {
        let Bar { r, list, child, shown, .. } = *bar;
        if let [one] = chunk[..] {
            return self.bar_op(r, child, list.count, shown, BlockOp::Remove(one));
        }
        self.clipboard(ClipAction::Delete(self.chunk_source(r, chunk)));
        pick::clear_elements();
    }

    /// Whether lists of `r`'s kind were last left open
    /// ([`super::Settings::open_lists`]).
    fn remembered_open(&self, r: &Row) -> bool {
        self.doc
            .tag(self.tag)
            .is_some_and(|t| self.st.settings.open_lists.contains(&super::list_key(t.group, &r.path)))
    }

    /// Keep that lists of `r`'s kind were left `open`, for the next tag of
    /// the kind a tab shows.
    fn remember_open(&mut self, r: &Row, open: bool) {
        let Some(group) = self.doc.tag(self.tag).map(|t| t.group) else {
            return;
        };
        let key = super::list_key(group, &r.path);
        if open {
            self.st.settings.open_lists.insert(key);
        } else {
            self.st.settings.open_lists.remove(&key);
        }
    }

    /// What is done to the whole list.
    fn list_menu(&mut self, bar: &Bar<'_>, i: u32, from: u32) {
        let ui = self.ui;
        let Bar { r, list, child, shown, b, .. } = *bar;
        let empty = (list.count == 0).then_some("The block has no entries");
        let clip = pick::elements_clip().filter(|c| c.layout == child.name && c.size == child.size);
        let paste = b.add.or(clip.is_none().then_some("Copy entries of this block first"));
        if MenuRow::new("list-paste", "Paste at the end").does("Puts the copied entries after the last one").icon(Icon::Paste).key(keys::bound("list_paste")).off(paste).show(ui) {
            self.paste(PasteTo::Field { tag: self.tag, path: r.path.clone() });
        }
        if MenuRow::new("list-copy", "Copy all").does("Copies every entry").icon(Icon::Copy).key(keys::bound("list_copy")).off(empty).show(ui) {
            self.clipboard(ClipAction::Copy(Source::Field { tag: self.tag, path: r.path.clone() }));
        }
        if MenuRow::new("list-clear", "Delete all").does("Takes every entry away").icon(Icon::Close).key(keys::bound("list_clear")).danger().off(b.delete_all.or(empty)).show(ui) {
            self.bar_op(r, child, list.count, shown, BlockOp::Clear);
        }
        menu::rule(ui);
        if list.count > 0 {
            self.element_menu(bar, i, from);
        }
    }

    fn table_view(&mut self, r: &Row, sort: bool) {
        let mut view = self.st.settings.form.table(self.tag, &r.path);
        view.table = sort || !view.table;
        if sort {
            view.sort = Some(table::Sort { by: table::SortBy::Title, descending: false });
        }
        self.st.settings.form.set_open(self.tag, &r.path, true);
        self.st.settings.form.set_table(self.tag, &r.path, view);
        self.st.settings_changed = true;
    }

    /// The ways to look at the list or at entry `i` of it.
    fn view_rows(&mut self, bar: &Bar<'_>, i: u32) {
        let ui = self.ui;
        let Bar { r, list, child, .. } = *bar;
        let empty = (list.count == 0).then_some("The block has no entries");
        if self.form {
            let view = self.st.settings.form.table(self.tag, &r.path);
            let row = MenuRow::new("list-table", "Show as a table").does("Shows the entries' fields as columns, to sort, filter and type over");
            if row.key(keys::bound("list_table")).mark(view.table).off(empty).show(ui) {
                self.table_view(r, false);
            }
            let sort = MenuRow::new("list-sort", "Sort by name").does("Shows the table in name order and keeps the entry numbers");
            if sort.key(keys::bound("list_sort")).off(empty).show(ui) {
                self.table_view(r, true);
            }
        }
        let alone = empty.or((!self.st.open_alone).then_some("Open the block on its tag's page first"));
        if MenuRow::new("list-alone", "Open alone").does("Shows only this entry on the page").icon(Icon::FolderOpen).key(keys::bound("list_alone")).off(alone).show(ui) {
            self.open_alone(format!("{}[{i}]", r.path));
        }
        if MenuRow::new("list-bytes", "Show in Bytes").does("Shows the entry in the Bytes tab").icon(Icon::Console).key(keys::bound("list_bytes")).off(empty).show(ui) {
            self.show_bytes(list, child, i);
        }
    }

    /// What is done to entry `i`, or to the picked ones, that the list's
    /// own commands do not do.
    pub(super) fn element_menu(&mut self, bar: &Bar<'_>, i: u32, from: u32) {
        let ui = self.ui;
        let Bar { r, list, child, shown, b, .. } = *bar;
        let (tag, n) = (self.tag, list.count);
        let picked: Vec<u32> = pick::picked_elements(tag, &r.path).into_iter().filter(|&k| k < n).collect();
        let chunk = if picked.len() > 1 && picked.contains(&i) { picked } else { vec![i] };
        let held = pick::elements_clip().filter(|c| c.layout == child.name && c.size == child.size);
        if MenuRow::new("entry-cut", "Cut").does("Copies the picked entries and takes them away").icon(Icon::Remove).key(keys::bound("cut")).off(b.delete).show(ui) {
            self.clipboard(ClipAction::Cut(self.chunk_source(r, chunk.clone())));
            pick::clear_elements();
        }
        let locked = r.read_only.or_else(|| self.doc.refusal(tag));
        let fits = held.as_ref().is_some_and(|c| i as usize + c.count <= n as usize);
        let over = locked.or(match held {
            None => Some("Copy entries of this block first"),
            Some(_) => (!fits).then_some("More entries are copied than follow this one"),
        });
        if MenuRow::new("entry-over", "Paste over").does("Replaces these entries, including their nested lists and data").icon(Icon::Paste).key(keys::bound("list_over")).off(over).show(ui) {
            self.paste(PasteTo::Over { tag, path: format!("{}[{i}]", r.path) });
        }
        let first = chunk.iter().copied().min().unwrap_or(i);
        let last = n.saturating_sub(chunk.len() as u32);
        for (id, name, key, to) in [
            ("entry-up", "Move up", "move_up", first.checked_sub(1)),
            ("entry-down", "Move down", "move_down", (first < last).then_some(first + 1)),
        ] {
            let why = locked.or(to.is_none().then_some("The entries are at the end of the list"));
            if MenuRow::new(id, name).does("Moves the picked entries together").key(keys::bound(key)).off(why).show(ui)
                && let Some(to) = to
            {
                self.move_chunk(r, list, child, &chunk, shown, to);
            }
        }
        self.move_row(r, list, child, shown, &chunk);
        if self.form {
            // The index fields that follow the entry.
            let refs = structure::index_refs(self.doc, tag, &r.path);
            if let Some(more) = structure::renumber_preview(&refs, &Op::Remove(chunk.clone()), n) {
                menu::group(ui, &format!("Taking it away: {more}"));
            }
        }
        menu::rule(ui);
        if self.form {
            let why = (i == from || from >= n).then_some("Open this menu on another entry to compare it");
            let words = format!("Compare with {from}");
            if MenuRow::new("entry-compare", &words).does("Shows the two entries side by side").off(why).show(ui) {
                self.compare_with(r, if i == shown { from } else { i });
            }
        }
        self.view_rows(bar, i);
        self.scene_row(bar, i);
    }

    fn compare_with(&mut self, r: &Row, other: u32) {
        let mut view = self.st.settings.form.table(self.tag, &r.path);
        view.compare = Some(other);
        self.st.settings.form.set_table(self.tag, &r.path, view);
        self.st.settings_changed = true;
    }

    /// **Move to**: the number (from 0, as the rows are) the entries
    /// `chunk` move to, as one undo step that renumbers the index fields
    /// into the list.
    fn move_row(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32, chunk: &[u32]) {
        let ui = self.ui;
        let (tag, n, moving) = (self.tag, list.count, chunk.len() as u32);
        let fixed = r.read_only.or_else(|| self.doc.refusal(tag)).or((n < 2).then_some("It is the only entry"));
        let mut draft = self.st.settings.form.move_draft(tag, &r.path);
        let last = n.saturating_sub(moving);
        let does = format!("The number to move to, 0 to {last}");
        let words = if moving > 1 { format!("Move {moving} there") } else { "Move there".to_owned() };
        let button = Button::new("entry-move", &words, "Moves the picked entries, as one undo step").beside_field();
        let width = size::MOVE_FIELD + space::MOVE_GAP + button.natural(ui);
        let mut move_to = None;
        column(ui, |menu| {
            menu.inset(Pad { left: size::PANE_TOOLS, ..Pad::default() }, |inner| {
                inner.band(size::MENU_ROW, |row| {
                    let line = row.stick(Stick::Left, [width, size::field()]);
                    let mut controls = Dock::new(ui, line);
                    controls.gap(space::MOVE_GAP);
                    let entered = controls.left(Len::Is(size::MOVE_FIELD), |area| {
                        let tip = Tip::new("Move to", &does).key(Bound::Own("Return"));
                        TextField::new("entry-move-to", tip, "Number", area.width()).off(fixed).show(ui, &mut draft);
                        ui.is_item_deactivated() && ui.is_key_pressed(Key::Enter)
                    }).unwrap_or(false);
                    let to = form::move_index(&draft, n, moving);
                    let why = fixed.or(match &to {
                        Err(_) => Some(does.as_str()),
                        Ok(to) if form::moved_order(n, chunk, *to).into_iter().eq(0..n) => Some("It is there already"),
                        Ok(_) => None,
                    });
                    let clicked = controls.fill(|area| button.width(area.width()).off(why).show(ui)).unwrap_or(false);
                    if (clicked || entered) && why.is_none() {
                        move_to = to.ok();
                    }
                });
            });
        });
        if let Some(to) = move_to {
            self.move_chunk(r, list, child, chunk, shown, to);
            draft.clear();
            ui.close_current_popup();
        }
        self.st.settings.form.set_move_draft(tag, &r.path, draft);
    }

    /// The elements `chunk` of the list in row `r` move together so the
    /// first lands at `to`, as one undo step; the element shown stays
    /// shown, wherever it went. On the form the move renumbers the index
    /// fields into the list ([`structure::Op::Move`]).
    fn move_chunk(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, chunk: &[u32], shown: u32, to: u32) {
        let tag = self.tag;
        let order = form::moved_order(list.count, chunk, to);
        let action = if self.form {
            Some(Action::Structure(structure::Command { tag, path: r.path.clone(), op: Op::Move(order.clone()) }))
        } else {
            form::reorder(self.doc, tag, &r.path, list.address, child, &order).map(Action::Tag)
        };
        let Some(action) = action else {
            return;
        };
        let now = |i: u32| order.iter().position(|&o| o == i).map(|at| at as u32);
        if let Some(at) = now(shown) {
            self.show_element(r, at);
        }
        // The entries that moved stay picked, where they are now.
        if chunk.len() > 1 {
            pick::set_elements(tag, &r.path, chunk.iter().filter_map(|&i| now(i)).collect());
        } else {
            pick::clear_elements();
        }
        self.actions.push(action);
    }

    /// **Open ... in Scene** on a scenario placement list (or palette) of
    /// the scenario's root, selecting element `i`'s placement.
    fn scene_row(&mut self, bar: &Bar<'_>, i: u32) {
        let Bar { at, r, .. } = *bar;
        let Some(scene) = self.scene.filter(|s| s.tag == self.tag && s.address == at) else {
            return;
        };
        let Some(def) = self.doc.scene_block(self.tag, r.address) else {
            return;
        };
        let words = format!("Open {} in Scene", def.label);
        if !MenuRow::new("open-in-scene", &words).does("Selects the entry's placement in the level").icon(Icon::Level).show(self.ui) {
            return;
        }
        let block = scene.block(def.kind);
        let index = if r.field.offset == def.offset {
            let index = i as usize;
            (index < block.len()).then_some(index)
        } else {
            def.role(Role::PaletteIndex).and_then(|field| {
                (0..block.len()).find(|&index| {
                    scene.get(def.kind, index, field.name).ok().and_then(|value| value.as_int()) == Some(i64::from(i))
                })
            })
        };
        #[cfg(feature = "native")]
        self.actions.push(Action::Go(Dest::Tool(ToolKind::Scenario)));
        #[cfg(not(feature = "native"))]
        self.actions.push(Action::Go(Dest::Level));
        self.actions.push(Action::Select(index.map(|index| (def.kind, index))));
    }

    /// **Open alone**: the element at `path` as the whole panel.
    fn open_alone(&mut self, path: String) {
        self.actions.push(Action::Navigate(NavAction::Go { tag: self.tag, path: None, element: Some(path) }));
    }

    /// Show element `i`'s bytes in the Bytes tab.
    fn show_bytes(&mut self, list: &row::List, child: &Arc<Layout>, i: u32) {
        self.st.bytes = Some(Element { tag: self.tag, at: list.address + i * child.size, layout: child.clone() });
        self.st.open_bytes.set(true);
    }

    fn paste(&mut self, to: PasteTo) {
        let system = pick::system_text(self.ui);
        self.clipboard(ClipAction::Paste { to, system });
    }

    /// Run a block command on a list that has `n` elements and shows
    /// `shown`: the element shown follows it ([`form::Shown::after`]).
    /// The Tags tool's form runs it as a list command ([`structure`]: a
    /// deep copy, index fields renumbered), which can refuse it; the
    /// inspector as a block command.
    fn bar_op(&mut self, r: &Row, child: &Arc<Layout>, n: u32, shown: u32, op: BlockOp) {
        if self.form
            && let Ok(list) = structure::list(self.doc, self.tag, &r.path)
            && let Some(why) = structure::refusal(self.doc, self.tag, &list, &Op::Block(op.clone()))
        {
            self.st.problem = Some(format!("{}: {why}", r.label));
            return;
        }
        // The picked chunk's indices are the list's before the command.
        pick::clear_elements();
        self.st.settings.form.after(self.tag, &r.path, &op, n, shown);
        self.st.settings_changed = true;
        let action = if self.form {
            Action::Structure(structure::Command { tag: self.tag, path: r.path.clone(), op: Op::Block(op) })
        } else {
            Action::Tag(TagAction::Block { tag: self.tag, pair: r.address, layout: child.clone(), op })
        };
        self.actions.push(action);
    }
}

/// The tag that is carried, as a drop on a list takes it.
fn tag_of(c: &Carried) -> Option<Payload> {
    match &c.what {
        Cargo::Tag { path, class } => Some(Payload::Tag(format!("tag:{class}:{path}"))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_rows_facts_are_short_and_leave_out_its_name() {
        let cells = [json!("driver"), json!(null), json!(0.6499999761581421), json!("objects\\vehicles\\warthog"), json!(3)];
        assert_eq!(facts("driver", cells.into_iter()), "0.65");
        assert_eq!(facts("", [json!(7)].into_iter()), "7");
        assert_eq!(fact(&json!(2.0)), "2");
    }
}
