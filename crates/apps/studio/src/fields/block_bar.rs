//! A list in the form (docs/apps/studio/editor-tags.md, "The form").
//! One head owns the count, Add and the shown element's menu. Two to
//! eight elements use tabs and longer lists use the clipped table.
//! The field grid spends the element inset from the label column.
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, Ui};
use tags::registry::Layout;

use super::table::Opens;
use super::{Cx, DOT, Element, FILTER_AFTER, GAP, Row, command, form, hierarchy, row, titles};
use crate::app::interact::{ClipAction, PasteTo, Payload, Source, Target, doc_drop_check};
use crate::app::tag_structure::{self as structure, Op};
use crate::ui::tags::keys;
use crate::app::{Action, BlockOp, TagAction};
use crate::theme::{self, icon};
use crate::ui::controls::{self, sheet};
use crate::ui::interact::{self as pick, Pick};

/// Width of the element drop-down's list, in points.
const PICKER_WIDTH: f32 = 320.0;
/// Rows the element drop-down shows before it scrolls.
const PICKER_ROWS: usize = 14;

fn ghost_width(ui: &Ui, label: &str) -> f32 {
    theme::action_width(ui, label, theme::ButtonKind::Ghost)
}

/// The hover text of the command just drawn while it is on (an off command
/// shows its `why` itself): the tooltip `tip` makes.
fn explain(ui: &Ui, why: Option<&str>, tip: impl FnOnce() -> String) {
    if why.is_none() && ui.is_item_hovered() {
        ui.set_item_tooltip(tip());
    }
}

/// A labelled element command with a lazy description of what it changes.
fn verb(ui: &Ui, label: &str, id: &str, why: Option<&str>, tip: impl FnOnce() -> String) -> bool {
    let clicked = {
        let _off = theme::off(ui, why);
        controls::ghost(ui, label, id)
    };
    explain(ui, why, tip);
    clicked && why.is_none()
}

fn square(ui: &Ui, text: &str, id: &str, why: Option<&str>, tip: impl FnOnce() -> String) -> bool {
    let clicked = {
        let _off = theme::off(ui, why);
        theme::ButtonKind::Ghost.draw_sized(ui, format!("{text}###{id}"), theme::control_h())
    };
    explain(ui, why, tip);
    clicked && why.is_none()
}

impl Cx<'_, '_> {
    /// The bar of the list in row `r`, whose elements are laid out by
    /// `child`; open, its commands and the fields of the element shown.
    pub(super) fn block_bar(
        &mut self,
        at: u32,
        layout: &Arc<Layout>,
        r: &Row,
        child: &Arc<Layout>,
    ) {
        let ui = self.ui;
        let pair = r.address;
        let tag = self.tag;
        let Some(list) = r.list else {
            ui.text_disabled(format!(
                "{}: its elements are outside the tag's address space",
                r.label
            ));
            return;
        };
        let n = list.count;
        // A focused field inside the list opens its bar on its element.
        if self.st.has_field_focus(tag) && self.st.focus_blocks.contains(&pair) {
            let to = self.st.index.get(&(tag, pair)).copied().unwrap_or(0);
            let moved = self.st.settings.form.set_element(tag, &r.path, to);
            let opened = self.st.settings.form.set_open(tag, &r.path, true);
            self.st.settings_changed |= moved || opened;
        }
        // A list this view has not set yet opens as its kind was last left.
        let remembered = self.remembered_open(r);
        self.st.settings_changed |= self.st.settings.form.decide(tag, &r.path, remembered);
        let mut shown = self
            .st
            .settings
            .form
            .element(tag, &r.path)
            .min(n.saturating_sub(1));
        let open = n > 0 && self.st.settings.form.is_open(tag, &r.path);
        let element = self.form && self.st.cursor.element(pair);
        let head_key = self.form && self.st.cursor.field(pair);
        let key = self.st.cursor.key.filter(|_| element || head_key);
        if element && Opens::of(n) == Opens::Chips {
            let to = match key {
                Some("left") => shown.saturating_sub(1),
                Some("right") => (shown + 1).min(n - 1),
                _ => shown,
            };
            self.st.settings_changed |= self.st.settings.form.set_element(tag, &r.path, to);
            shown = to;
        }
        let top = ui.cursor_screen_pos();
        let [x, y] = top;
        let grid = self.grid(sheet::S);
        let right = x + grid.avail;
        let group = ui.begin_group();
        let h = theme::control_h();
        let head = h.max(30.0);
        let centre = |height: f32| y + ((head - height) * 0.5).round();
        let dots = right - sheet::MENU;
        let add = dots - GAP - ghost_width(ui, "+ Add");
        let b = form::buttons(self.doc, tag, pair, child, shown, r.read_only);
        let mut count = structure::count_words(n, list.capacity);
        if self.st.settings.compare != super::Compare::Off {
            let disc = self.st.settings.compare == super::Compare::Disc;
            let old = row::baseline(self.doc, tag, at, r.field, disc).unwrap_or_else(|| "–".into());
            count.push_str(&format!("  ·  was {old}"));
        }
        let count_w = theme::caption_width(ui, &count);
        let limit = add - GAP - count_w;
        let stacked = limit < x + 72.0;
        let count_x = if stacked { x + DOT } else { (x + grid.control_x).min(limit) };
        let end = if stacked { add } else { count_x };
        if self.form {
            hierarchy::row_backdrop(ui, self.is_selected(r));
        } else {
            hierarchy::header_band(ui, top, right, self.is_selected(r));
        }
        sheet::bar(ui, row::mark(r), top, head);
        let toggled = theme::press_box(ui, &r.label, [(add - GAP - x).max(1.0), head]).0
            || (head_key && (key == Some("edit")
                || (open && key == Some("left")) || (!open && matches!(key, Some("right" | "tab_edit")))));
        let context = ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
            && ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Right)
            && ui.is_mouse_hovering_rect(top, [right, y + head + if stacked { h } else { 0.0 }]);
        if ui.is_item_clicked() {
            self.click(at, layout, r);
        }
        if self.form && r.read_only.is_none() {
            let picked = pick::picked_elements(tag, &r.path);
            let mut chunk: Vec<_> = picked.into_iter().filter(|&i| i < n).collect();
            if chunk.len() < 2 || !chunk.contains(&shown) {
                chunk = vec![shown];
            }
            match key {
                Some("add") if b.add.is_none() => self.bar_op(r, child, n, shown, BlockOp::Add),
                Some("duplicate") if n > 0 && chunk.len() > 1 => {
                    self.actions.push(Action::Clipboard(ClipAction::Duplicate(Source::Elements {
                        tag, path: r.path.clone(), indices: chunk,
                    })));
                    pick::clear_elements();
                }
                Some("duplicate") if n > 0 && b.duplicate.is_none() => {
                    self.bar_op(r, child, n, shown, BlockOp::Duplicate(shown));
                }
                Some("remove") if n > 0 && b.delete.is_none() => {
                    if chunk.len() == 1 {
                        self.bar_op(r, child, n, shown, BlockOp::Remove(shown));
                    } else {
                        self.actions.push(Action::Clipboard(ClipAction::Delete(Source::Elements {
                            tag, path: r.path.clone(), indices: chunk,
                        })));
                        pick::clear_elements();
                    }
                }
                Some("move_up" | "move_down") if n > 1 => {
                    let first = chunk.iter().copied().min().unwrap_or(shown);
                    let to = if key == Some("move_up") { first.checked_sub(1) } else { first.checked_add(1) };
                    if let Some(to) = to.filter(|&i| i <= n - chunk.len() as u32) {
                        self.move_chunk(r, &list, child, &chunk, shown, to);
                    }
                }
                _ => {}
            }
        }
        if n > 0 && toggled {
            self.st.settings.form.set_open(tag, &r.path, !open);
            self.remember_open(r, !open);
            self.st.settings_changed = true;
        }
        let open = open ^ (n > 0 && toggled);
        if n > 0 {
            let dir = if open { theme::Chevron::Down } else { theme::Chevron::Right };
            theme::chevron_on(&theme::paint(), [x + DOT, y + head * 0.5], dir, 6.0, theme::DIM);
        }
        {
            let _title = theme::push_title_at(ui, theme::PANE_TITLE_SIZE);
            let left = x + 2.0 * DOT;
            let title = controls::fit_text(ui, &r.label, (end - GAP - left).max(1.0));
            if ui.is_item_hovered() && title != r.label {
                ui.set_item_tooltip(&r.label);
            }
            theme::paint().add_text([left, centre(ui.text_line_height())], theme::TEXT, &title);
        }
        if self.form {
            let doc = self.doc;
            self.actions.extend(pick::drop_target(
                ui,
                |p| matches!(p, Payload::Tag(_)).then(|| Target::List { tag, path: r.path.clone() }),
                |p, t| doc_drop_check(doc, p, t),
            ));
        }
        let bottom = if stacked { y + head + h } else { y + head };
        {
            let _caption = theme::push_caption(ui);
            let cy = if stacked { y + head } else { centre(ui.text_line_height()) };
            let full = n >= list.capacity && b.add.is_some() && r.read_only.is_none();
            // A disabled Add explains the allocation or map restriction on hover.
            let ink = if full { theme::WARN } else { theme::FAINT };
            theme::paint().add_text([count_x, cy], ink, &count);
        }
        ui.set_cursor_screen_pos([add, centre(h)]);
        if command(ui, "+ Add##block-add", b.add, &keys::tip("Add a blank element at the end", "add")) {
            self.bar_op(r, child, n, shown, BlockOp::Add);
        }
        ui.set_cursor_screen_pos([dots, centre(sheet::MENU)]);
        let menu = "##block-actions-menu";
        let hot = self.is_selected(r) || ui.is_popup_open(menu);
        if theme::row_dots(ui, "…###block-more", "List actions", sheet::MENU, hot) || context || (head_key && key == Some("menu")) {
            self.select(at, layout, r);
            controls::open_popup_below(ui, menu);
        }
        if let Some(_menu) = controls::begin_popup_below(ui, menu) {
            self.list_menu(r, &list, child, shown, b);
        }
        theme::paint().add_line([x, bottom - 0.5], [right, bottom - 0.5], theme::RULE).build();
        ui.set_cursor_screen_pos([x, bottom]);
        ui.dummy([0.0, 0.0]);
        self.ops_right = right;
        self.scene_button(at, r, shown);
        self.tail(r);

        if open {
            // Spend the inset once. Deeper cards share the same label
            // and control columns, even when opened from a search hit.
            let inset = if self.scope.is_empty() { sheet::LABEL_GAP } else { 0.0 };
            if inset > 0.0 {
                ui.indent_by(inset);
            }
            let titles = titles::of_list(self.doc, tag, pair, &list, child);
            self.scope.push(hierarchy::step(&r.label, shown, titles::title(&titles, shown)));
            let table = self.form && Opens::of(n) == Opens::Table;
            if self.form && self.st.cursor.visit(super::Place::Element(pair)) {
                if self.st.cursor.moved {
                    pick::pick_field(tag, &r.path, true);
                    self.jump_y = Some(ui.cursor_screen_pos()[1]);
                }
                if matches!(key, Some("edit" | "tab_edit")) {
                    self.st.cursor.editing = table;
                    self.st.cursor.by_pointer = false;
                }
                if self.st.cursor.marked {
                    self.st.help_line = format!("{} · {}", r.label, titles::text(&titles, shown));
                }
            }
            let element_top = ui.cursor_screen_pos();
            if table && let Some(i) = self.element_table(r, &list, child, shown) {
                self.st.settings.form.set_element(tag, &r.path, i);
                self.st.settings_changed = true;
            }
            if self.form && Opens::of(n) == Opens::Chips {
                self.element_strip(r, &list, child, shown);
            } else {
                if n > 1 {
                    self.stepper(r, &list, child, shown);
                }
                self.element_actions(r, &list, child, shown, n > 1);
            }
            if element && !table && self.st.cursor.by_keys {
                super::cursor::ring(ui, element_top, right, ui.cursor_screen_pos()[1] - theme::space().item_spacing[1]);
            }
            self.scope_line(r, shown, n, table);
            let other = self.st.settings.form.table(tag, &r.path).compare.filter(|&o| o < n && o != shown);
            let comparing = self.form
                && other.is_some_and(|o| self.compare_in_place(r, &list, child, shown, o));
            let covered = table && r.read_only.is_none()
                && !self.st.focus_blocks.contains(&pair)
                && !self.st.selected.as_ref().is_some_and(|s| s.tag == tag && s.at == list.address + shown * child.size)
                && super::table::covers_element(self.doc, tag, list.address + shown * child.size, child,
                    &self.st.settings.form.table(tag, &r.path));
            if !comparing && !covered {
                self.open_element(r, &list, child, shown);
            }
            self.scope.pop();
            if inset > 0.0 {
                ui.unindent_by(inset);
            }
        }
        drop(group);
        if open && self.scope.is_empty() {
            let selected = self.st.selected.as_ref().is_some_and(|s| {
                s.tag == tag && hierarchy::holds_selection(&s.prefix, &self.prefix, &r.field.name, shown)
            });
            hierarchy::element_rail(ui, top, ui.item_rect_max()[1], selected);
        }
    }

    fn stepper(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32) {
        let ui = self.ui;
        let mut to = None;
        if square(ui, "<", "element-prev", (shown == 0).then_some("The first element is shown"), || {
            format!("Show element {}", shown.saturating_sub(1))
        }) {
            to = shown.checked_sub(1);
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        if let Some(i) = self.element_picker(r, list, child, shown) {
            to = Some(i);
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        if square(ui, ">", "element-next", (shown + 1 >= list.count).then_some("The last element is shown"), || {
            format!("Show element {}", shown + 1)
        }) {
            to = Some(shown + 1);
        }
        if let Some(i) = to {
            self.st.settings.form.set_element(self.tag, &r.path, i);
            self.st.settings_changed = true;
        }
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

    /// The line over an open list's element's fields, on their inset and a
    /// row gap under what is above it: which element they change, with
    /// every element it is inside, then where a change of the list is
    /// kept (`Parts 0  kit · edits need Export map`), a faint hint, not
    /// content. Under a table it heads the fields as the table names
    /// their element (`Row 7`), in the labels' dim.
    fn scope_line(&mut self, r: &Row, shown: u32, n: u32, table: bool) {
        let ui = self.ui;
        let picked = pick::picked_elements(self.tag, &r.path)
            .into_iter()
            .filter(|&k| k < n)
            .count();
        let words = hierarchy::scope_words(&self.scope, picked);
        let head = if table { format!("Row {shown}") } else { words.clone() };
        let dest = if self.form {
            structure::list(self.doc, self.tag, &r.path)
                .ok()
                .map(|l| structure::destination(self.doc, self.tag, &l, &Op::Block(BlockOp::Add)))
        } else {
            None
        };
        let tail = dest.map(|d| format!("  \u{b7}  {}", d.words()));
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + DOT, y + crate::ui::tags::grid::ROW_GAP]);
        let tail_width = tail.as_deref().map_or(0.0, |t| ui.calc_text_size(t)[0]);
        let available = ui.content_region_avail()[0].max(1.0);
        let room = (available - tail_width).max(40.0).min(available);
        ui.text_colored(if table { theme::DIM } else { theme::FAINT }, crate::ui::controls::fit_text(ui, &head, room));
        if ui.is_item_hovered() {
            let path = format!("{}{}[{shown}]", self.prefix, r.field.name);
            let chunk = if picked > 1 {
                " · Copy, Cut and Delete affect all picked elements"
            } else {
                ""
            };
            ui.set_item_tooltip(format!("{words} · {path} · Fields edit this element only{chunk}"));
        }
        if let (Some(dest), Some(tail)) = (dest, tail) {
            ui.same_line_with_spacing(0.0, 0.0);
            ui.text_colored(theme::FAINT, controls::fit_text(ui, &tail, ui.content_region_avail()[0].max(1.0)));
            if ui.is_item_hovered() {
                ui.set_item_tooltip(match dest {
                    structure::Destination::Package => "A package line keeps this list's changes",
                    structure::Destination::ExportMap => {
                        "Packages keep field values, not a list's new length or order: Save the map or Export map"
                    }
                });
            }
        }
    }

    /// Put whole-list commands near the top, even in a short popup.
    pub(super) fn list_menu(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32, b: form::Buttons) {
        let ui = self.ui;
        let clip = pick::elements_clip().filter(|c| c.layout == child.name && c.size == child.size);
        let paste = b.add.or(clip.is_none().then_some("Copy matching elements first"));
        if theme::MenuEntry::new("Paste elements").why(paste).show(ui) {
            self.paste(PasteTo::Field { tag: self.tag, path: r.path.clone() });
        }
        if theme::MenuEntry::new("Delete all##clear").icon(icon::TRASH).danger().why(b.delete_all).show(ui) {
            self.bar_op(r, child, list.count, shown, BlockOp::Clear);
        }
        let empty = (list.count == 0).then_some("The list is empty");
        if theme::MenuEntry::new("Copy all").icon(icon::COPY).why(empty).show(ui) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Field {
                tag: self.tag, path: r.path.clone(),
            })));
        }
        let alone = empty.or((!self.st.open_alone).then_some("Open the list on the tag page"));
        if theme::MenuEntry::new("Open alone").icon(icon::MAXIMIZE).why(alone).show(ui) {
            self.open_alone(format!("{}[{shown}]", r.path));
        }
        if theme::MenuEntry::new("Show bytes").icon(icon::BINARY).why(empty).show(ui) {
            self.show_bytes(list, child, shown);
        }
    }

    /// Keep both words at the right of the last tab when they fit.
    /// The inspector's sole extra command is a button of its own.
    fn element_actions(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32, beside: bool) {
        let ui = self.ui;
        let (doc, tag, n) = (self.doc, self.tag, list.count);
        let gap = theme::space().item_spacing[0];
        let width = ghost_width(ui, "Duplicate") + gap + ghost_width(ui, "Delete")
            + if self.form && Opens::of(n) != Opens::Table { gap + sheet::MENU } else { 0.0 };
        let left = ui.cursor_screen_pos()[0];
        let right = left + ui.content_region_avail()[0];
        let x = (right - width).max(left);
        if beside && ui.item_rect_max()[0] + gap <= x {
            ui.same_line();
        }
        ui.set_cursor_screen_pos([x, ui.cursor_screen_pos()[1]]);
        let b = form::buttons(doc, tag, r.address, child, shown, r.read_only);
        let sl = self.form.then(|| structure::list(doc, tag, &r.path).ok()).flatten();
        let why = |op: Op, plain: Option<&'static str>| match &sl {
            Some(l) => r.read_only.map(str::to_owned).or_else(|| structure::refusal(doc, tag, l, &op)),
            None => plain.map(str::to_owned),
        };
        let picked: Vec<u32> = pick::picked_elements(tag, &r.path)
            .into_iter()
            .filter(|&k| k < n)
            .collect();
        let many = picked.len() > 1;
        let chunk = if many { picked } else { vec![shown] };

        let copy = if many { Op::Duplicate(chunk.clone()) } else { Op::Block(BlockOp::Duplicate(shown)) };
        let duplicate = why(copy.clone(), b.duplicate);
        if verb(ui, "Duplicate", "block-duplicate", duplicate.as_deref(), || {
            let copies = sl
                .as_ref()
                .and_then(|l| structure::copies_plan(doc, tag, l, &chunk).ok())
                .and_then(|c| c.words())
                .map_or(String::new(), |w| format!(": {w}"));
            let what = match (many, chunk.iter().max()) {
                (true, Some(last)) => format!("Duplicate the {} picked elements to index {}{copies}", chunk.len(), last + 1),
                _ => format!("Duplicate element {shown} to index {}{copies}", shown + 1),
            };
            keys::tip(&self.renumber_tip(r, &copy, n, what), "duplicate")
        }) {
            if many {
                self.actions.push(Action::Clipboard(ClipAction::Duplicate(Source::Elements {
                    tag,
                    path: r.path.clone(),
                    indices: chunk.clone(),
                })));
                pick::clear_elements();
            } else {
                self.bar_op(r, child, n, shown, BlockOp::Duplicate(shown));
            }
        }

        if width <= right - left {
            ui.same_line();
        }
        let gone = if many { Op::Remove(chunk.clone()) } else { Op::Block(BlockOp::Remove(shown)) };
        let delete = if many {
            b.delete.map(str::to_owned)
        } else {
            why(Op::Block(BlockOp::Remove(shown)), b.delete)
        };
        let what = if many { format!("Delete the {} picked elements", chunk.len()) } else { format!("Delete element {shown}") };
        if verb(ui, "Delete", "block-delete", delete.as_deref(), || {
            keys::tip(&self.renumber_tip(r, &gone, n, what.clone()), "remove")
        }) {
            if many {
                self.actions.push(Action::Clipboard(ClipAction::Delete(Source::Elements {
                    tag,
                    path: r.path.clone(),
                    indices: chunk.clone(),
                })));
                pick::clear_elements();
            } else {
                self.bar_op(r, child, n, shown, BlockOp::Remove(shown));
            }
        }

        if self.form && Opens::of(n) != Opens::Table {
            if ui.item_rect_max()[0] + gap + sheet::MENU <= right {
                ui.same_line();
            }
            if theme::row_dots(ui, "##element-more", "Element actions", sheet::MENU, ui.is_popup_open("##element-actions"))
                || (self.st.cursor.element(r.address) && self.st.cursor.key == Some("menu"))
            {
                self.st.cursor.choose(super::Place::Element(r.address));
                controls::open_popup_below(ui, "##element-actions");
            }
            if let Some(_menu) = controls::begin_popup_below(ui, "##element-actions") {
                self.element_menu(r, list, child, shown);
            }
        }
        if !self.form {
            self.ops_right = right;
            self.op_line("Show bytes");
            if controls::ghost(ui, "Show bytes", "block-bytes") {
                self.show_bytes(list, child, shown);
            }
        }
    }

    /// **Move to** in the line's More: the index (from 0, as the tabs are
    /// numbered) the element shown, or the picked chunk, moves to, as one
    /// undo step that renumbers the index fields into the list.
    fn move_box(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32, chunk: &[u32]) {
        let ui = self.ui;
        let (tag, n) = (self.tag, list.count);
        if n < 2 {
            return;
        }
        let many = chunk.len() > 1;
        let moving = chunk.len() as u32;
        ui.separator();
        let what = if many { format!("Move {moving} picked to") } else { format!("Move element {shown} to") };
        ui.align_text_to_frame_padding();
        ui.text_disabled(&what);
        ui.same_line();
        let fixed = r.read_only.or_else(|| self.doc.refusal(tag));
        let mut draft = self.st.settings.form.move_draft(tag, &r.path);
        let width = ui.calc_text_size("00000")[0] + 2.0 * theme::space().bar_control_pad;
        let entered = {
            let _off = theme::off(ui, fixed);
            sheet::entry(ui, "##block-move-to", &mut draft, "", width)
        };
        if ui.is_item_hovered() {
            ui.set_item_tooltip("The new index, counted from 0; Enter moves");
        }
        ui.same_line();
        ui.text_disabled(format!("of 0\u{2013}{}", n - moving));
        let to = form::move_index(&draft, n, moving);
        let order = to.as_ref().map(|&to| form::moved_order(n, chunk, to));
        let why = fixed.or_else(|| match &order {
            Err(_) => Some("Type an index in the range shown"),
            Ok(order) if order.iter().copied().eq(0..n) => Some("Already there"),
            Ok(_) => None,
        });
        ui.same_line();
        let clicked = command(ui, "Move##block-move", why, "Move there, as one undo step");
        if (clicked || entered)
            && why.is_none()
            && let Ok(to) = to
        {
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
            Some(Action::Structure(structure::Command {
                tag,
                path: r.path.clone(),
                op: Op::Move(order.clone()),
            }))
        } else {
            form::reorder(self.doc, tag, &r.path, list.address, child, &order).map(Action::Tag)
        };
        let Some(action) = action else {
            return;
        };
        if let Some(at) = order.iter().position(|&i| i == shown) {
            self.st.settings.form.set_element(tag, &r.path, at as u32);
            self.st.settings_changed = true;
        }
        pick::clear_elements();
        self.actions.push(action);
    }

    /// `tip`, with the index fields `op` would renumber when there are
    /// any (read while the command is hovered).
    fn renumber_tip(&self, r: &Row, op: &Op, n: u32, tip: String) -> String {
        if !self.form {
            return tip;
        }
        let refs = structure::index_refs(self.doc, self.tag, &r.path);
        match structure::renumber_preview(&refs, op, n) {
            Some(more) => format!("{tip} \u{b7} {more}"),
            None => tip,
        }
    }

    /// The element drop-down: a button with the shown element's row text
    /// (`0  kit`) that opens the list's element rows in a popup. The
    /// element picked, if one was.
    fn element_picker(
        &mut self,
        r: &Row,
        list: &row::List,
        child: &Arc<Layout>,
        shown: u32,
    ) -> Option<u32> {
        let ui = self.ui;
        let (doc, tag, pair) = (self.doc, self.tag, r.address);
        let titles = titles::of_list(doc, tag, pair, list, child);
        let text_of = |i: u32| titles::text(&titles, i);
        // The button reads `2 of 5`; the element's own row text is its tooltip.
        if crate::theme::ButtonKind::Ghost.draw(ui, format!("{}##element", form::position(list.count, shown))) {
            crate::ui::controls::open_popup_below(ui, "##elements");
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip(format!("{}: click to pick another", text_of(shown)));
        }
        let mut picked = None;
        // A row dragged onto another takes its place.
        let mut moved: Option<(Action, u32)> = None;
        if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "##elements") {
            let hits: Vec<u32> = if list.count > FILTER_AFTER {
                let filter = self.st.filters.entry((tag, pair)).or_default();
                sheet::search(ui, "##element-filter", &format!("Filter {} by title", r.label), filter, PICKER_WIDTH);
                let filter = filter.clone();
                row::matching(doc, tag, list, child, &filter)
            } else {
                (0..list.count).collect()
            };
            let height = theme::row_h();
            theme::bounded_list(
                ui,
                "##element-list",
                PICKER_WIDTH,
                height,
                hits.len(),
                PICKER_ROWS,
                || {
                    for k in ListClipper::new(hits.len())
                        .items_height(height)
                        .begin(ui)
                        .iter()
                    {
                        let i = hits[k];
                        if controls::list_row(ui, &format!("{}##el{i}", text_of(i)), i == shown) {
                            picked = Some(i);
                        }
                        if !self.form {
                            continue;
                        }
                        let element = |k: u32| format!("{}[{k}]", r.path);
                        crate::ui::interact::drag_source(ui, &text_of(i), || {
                            crate::app::interact::Payload::Element {
                                tag,
                                path: element(i),
                            }
                        });
                        if let Some(action) = crate::ui::interact::drop_target(
                            ui,
                            |p| {
                                matches!(p, crate::app::interact::Payload::Element { .. }).then(
                                    || crate::app::interact::Target::Element {
                                        tag,
                                        path: element(i),
                                    },
                                )
                            },
                            |p, t| crate::app::interact::doc_drop_check(doc, p, t),
                        ) {
                            moved = Some((action, i));
                        }
                    }
                },
            );
            if picked.is_some() {
                ui.close_current_popup();
            }
        }
        // The bar shows the element where it landed.
        if let Some((action, to)) = moved {
            self.st.settings.form.set_element(tag, &r.path, to);
            self.st.settings_changed = true;
            self.actions.push(action);
        }
        picked
    }

    /// Underlined tabs wrap as a group. Even on a narrow panel the
    /// index of every element is reachable without an overflow menu.
    fn element_strip(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32) {
        let ui = self.ui;
        let (doc, tag) = (self.doc, self.tag);
        let n = list.count;
        let picked = pick::picked_elements(tag, &r.path);
        let titles = titles::of_list(doc, tag, r.address, list, child);
        let text_of = |i: u32| titles::text(&titles, i);
        let width = ui.content_region_avail()[0];
        let right = ui.cursor_screen_pos()[0] + width;
        let gap = theme::space().item_spacing[0];
        let actions = ghost_width(ui, "Duplicate") + ghost_width(ui, "Delete") + sheet::MENU + 3.0 * gap;
        let share = (width - actions) / n as f32 - theme::SEGMENT_GAP;
        let tab = share.clamp(64.0, 164.0).min(width);
        let mut clicked = None;
        let mut moved: Option<(Action, u32)> = None;
        for i in 0..n {
            let text = controls::fit_text(ui, &text_of(i), (tab - theme::tab_width(ui, "", None)).max(1.0));
            if i > 0 && ui.item_rect_max()[0] + theme::SEGMENT_GAP + theme::tab_width(ui, &text, None) <= right {
                ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
            }
            let on = i == shown || picked.contains(&i);
            if controls::tab(ui, &text, &format!("strip{i}"), on) {
                clicked = Some(i);
            }
            if ui.is_item_hovered() {
                ui.set_item_tooltip(format!(
                    "{} \u{b7} Click to show, Shift-click for a chunk, right-click for commands, drag to move",
                    text_of(i)
                ));
            }
            let element = |k: u32| format!("{}[{k}]", r.path);
            crate::ui::interact::drag_source(ui, &text, || Payload::Element { tag, path: element(i) });
            if let Some(action) = crate::ui::interact::drop_target(
                ui,
                |p| {
                    matches!(p, Payload::Element { .. })
                        .then(|| Target::Element { tag, path: element(i) })
                },
                |p, t| doc_drop_check(doc, p, t),
            ) {
                moved = Some((action, i));
            }
            if let Some(_menu) = crate::ui::controls::context_menu(ui, &format!("element-{}-{i}", r.path)) {
                self.element_menu(r, list, child, i);
            }
        }
        self.element_actions(r, list, child, shown, true);
        if let Some(i) = clicked {
            self.st.cursor.choose(super::Place::Element(r.address));
            let io = ui.io();
            if io.key_shift() {
                pick::pick_element(tag, &r.path, i, Pick::Range, shown);
            } else if io.key_ctrl() || io.key_super() {
                pick::pick_element(tag, &r.path, i, Pick::Toggle, shown);
            } else {
                pick::clear_elements();
                self.st.settings.form.set_element(tag, &r.path, i);
                self.st.settings_changed = true;
            }
            // What Cmd+C and Cmd+X act on: this list, and its picked chunk.
            pick::pick_field(tag, &r.path, true);
        }
        // The list shows the element where it landed.
        if let Some((action, to)) = moved {
            pick::clear_elements();
            self.st.settings.form.set_element(tag, &r.path, to);
            self.st.settings_changed = true;
            self.actions.push(action);
        }
    }

    /// Only commands for this element or its picked chunk.
    pub(super) fn element_menu(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, i: u32) {
        let ui = self.ui;
        let tag = self.tag;
        let n = list.count;
        let b = form::buttons(self.doc, tag, r.address, child, i, r.read_only);
        let locked = r.read_only.or_else(|| self.doc.refusal(tag));
        let element = |k: u32| format!("{}[{k}]", r.path);
        let picked: Vec<u32> = pick::picked_elements(tag, &r.path)
            .into_iter()
            .filter(|&k| k < n)
            .collect();
        let chunk = if picked.len() > 1 && picked.contains(&i) { picked } else { vec![i] };
        let many = chunk.len() > 1;
        let words = if many { format!("{} elements", chunk.len()) } else { "element".to_owned() };
        let source = || {
            if many {
                Source::Elements { tag, path: r.path.clone(), indices: chunk.clone() }
            } else {
                Source::Element { tag, path: element(i) }
            }
        };
        let (copy_key, cut_key) = (keys::keys("copy"), keys::keys("cut"));
        let item = |label: &str, ic: &str, key: &str, danger: bool, why: Option<&str>| {
            let entry = theme::MenuEntry::new(label).icon(ic).key(key).why(why);
            (if danger { entry.danger() } else { entry }).show(ui)
        };

        if item("Insert before", icon::PLUS, "", false, b.insert) {
            self.bar_op(r, child, n, i, BlockOp::Insert(i));
        }
        if item("Insert after", icon::PLUS, "", false, b.insert) {
            self.bar_op(r, child, n, i, BlockOp::Insert(i + 1));
        }
        ui.separator();
        if item(&format!("Copy {words}"), icon::COPY, &copy_key, false, None) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(source())));
        }
        if item(&format!("Cut {words}"), "", &cut_key, false, b.delete) {
            self.actions.push(Action::Clipboard(ClipAction::Cut(source())));
            pick::clear_elements();
        }
        // What the clipboard holds for this list: elements of its layout,
        // from this tag or another.
        let held = pick::elements_clip().filter(|c| c.layout == child.name && c.size == child.size);
        let missing = held.is_none().then_some("Copy matching elements first");
        if item("Paste before", "", "", false, b.insert.or(missing)) {
            self.paste(PasteTo::Element { tag, path: element(i) });
        }
        if item("Paste after", "", "", false, b.insert.or(missing)) {
            self.paste(PasteTo::Element { tag, path: element(i + 1) });
        }
        let over = held.as_ref().is_none_or(|c| i as usize + c.count <= n as usize);
        if item("Paste over", "", "", false, locked.or(missing).or((!over).then_some("The clipboard holds more elements than follow this one"))) {
            self.paste(PasteTo::Over { tag, path: element(i) });
        }
        ui.separator();
        self.move_entries(r, list, child, i, &chunk);
        ui.separator();
        if child.fields.iter().any(|field| {
            matches!(
                field.kind,
                tags::registry::Kind::Block(_) | tags::registry::Kind::Data
            )
        }) {
            ui.text_disabled("Pasted elements start with empty nested lists and data");
        }
        let shown = self.st.settings.form.element(tag, &r.path).min(n.saturating_sub(1));
        if n < 2 {
            theme::MenuEntry::new("Compare with element").why(Some("The list has one element")).show(ui);
        } else if i != shown {
            self.compare_entry(r, shown, i);
        } else if Opens::of(n) == Opens::Chips {
            for other in (0..n).filter(|&k| k != shown) {
                self.compare_entry(r, other, other);
            }
        } else if let Some(_pick) = controls::menu(ui, "Compare with element", "compare-element", "Pick the other element") {
            let titles = titles::of_list(self.doc, tag, r.address, list, child);
            theme::bounded_list(ui, "##compare-list", PICKER_WIDTH, theme::row_h(), n as usize, PICKER_ROWS, || {
                for k in ListClipper::new(n as usize).items_height(theme::row_h()).begin(ui).iter() {
                    let other = k as u32;
                    let _off = theme::off_if(ui, other == i, "This element is already shown");
                    if controls::list_row(ui, &format!("{}##peer{k}", titles::text(&titles, other)), other == i) {
                        self.compare_with(r, other);
                    }
                }
            });
        }
    }

    /// The menu names the opposite side of the comparison. The view
    /// always keeps the current element on the left.
    fn compare_entry(&mut self, r: &Row, label: u32, other: u32) {
        let text = format!("Compare with element {label}");
        if theme::MenuEntry::new(&text).icon(icon::DIFF).show(self.ui) {
            self.compare_with(r, other);
        }
    }

    fn compare_with(&mut self, r: &Row, other: u32) {
        let mut view = self.st.settings.form.table(self.tag, &r.path);
        view.compare = Some(other);
        self.st.settings.form.set_table(self.tag, &r.path, view);
        self.st.settings_changed = true;
    }

    fn move_entries(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, i: u32, chunk: &[u32]) {
        let first = chunk.iter().copied().min().unwrap_or(i);
        let last = list.count.saturating_sub(chunk.len() as u32);
        let locked = r.read_only.or_else(|| self.doc.refusal(self.tag));
        for (label, to) in [
            ("Move up", first.checked_sub(1)),
            ("Move down", (first < last).then_some(first + 1)),
        ] {
            let why = locked.or(to.is_none().then_some("Already there"));
            let key = keys::keys(if label == "Move up" { "move_up" } else { "move_down" });
            if theme::MenuEntry::new(label).key(&key).why(why).show(self.ui) && let Some(to) = to {
                self.move_chunk(r, list, child, chunk, i, to);
            }
        }
        self.move_box(r, list, child, i, chunk);
    }

    /// Show element `i`'s bytes in the Bytes lens.
    pub(super) fn show_bytes(&mut self, list: &row::List, child: &Arc<Layout>, i: u32) {
        self.st.bytes = Some(Element {
            tag: self.tag,
            at: list.address + i * child.size,
            layout: child.clone(),
        });
        self.st.open_bytes.set(true);
    }

    fn paste(&mut self, to: PasteTo) {
        self.actions.push(Action::Clipboard(ClipAction::Paste {
            to,
            system: crate::ui::interact::system_text(self.ui),
        }));
    }

    /// Run a block command from the bar of a list that has `n` elements
    /// and shows `shown`: the element shown follows it ([`form::Shown::after`]).
    /// The Tags tool's form runs it as a list command ([`structure`]: a
    /// deep copy, index fields renumbered); the inspector as a block command.
    fn bar_op(&mut self, r: &Row, child: &Arc<Layout>, n: u32, shown: u32, op: BlockOp) {
        // The picked chunk's indices are the list's before the command.
        pick::clear_elements();
        self.st
            .settings
            .form
            .after(self.tag, &r.path, &op, n, shown);
        self.st.settings_changed = true;
        let action = if self.form {
            Action::Structure(structure::Command { tag: self.tag, path: r.path.clone(), op: Op::Block(op) })
        } else {
            Action::Tag(TagAction::Block {
                tag: self.tag,
                pair: r.address,
                layout: child.clone(),
                op,
            })
        };
        self.actions.push(action);
    }
}
