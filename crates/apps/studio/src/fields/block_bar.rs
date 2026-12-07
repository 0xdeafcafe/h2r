//! A list on the form (docs/apps/studio/editor-tags.md, "The form"): one
//! line that folds, `Parts  2 items  < 1 of 2 >`, where the button is the
//! element drop-down (a popup of the list's element rows, with a filter
//! past [`FILTER_AFTER`] elements). Open, the line has its commands
//! (**Add**, **Insert**, **Duplicate**, **Delete**, **More**) and, under
//! it, the strip of its elements: a chip each, which a click shows, a
//! Shift- or Cmd-click picks into a chunk, a right-click opens the menu
//! of (insert, copy, cut, paste before, after and over, move, delete) and
//! a drag reorders. The element's fields follow inside a thin outline and
//! share the page's scroll. An empty list is one quiet line with **Add**
//! and **Paste**.
//!
//! Which bars are open and the element each shows is [`form::Shown`];
//! which commands are on is [`form::buttons`].
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, StyleColor, TreeNodeToken, Ui};
use tags::registry::Layout;

use super::{Cx, DOT, Element, FILTER_AFTER, GAP, Row, command, form, row};
use crate::app::interact::{ClipAction, PasteTo, Payload, Source, Target, doc_drop_check};
use crate::app::{Action, BlockOp, NavAction, TagAction};
use crate::theme::{self, icon};
use crate::ui::interact::{self as pick, Pick};

/// Width of the element drop-down's list, in points.
const PICKER_WIDTH: f32 = 320.0;
/// Rows the element drop-down shows before it scrolls.
const PICKER_ROWS: usize = 14;
/// Characters of an element's row text a strip chip shows.
const CHIP_CHARS: usize = 22;
/// Space between the strip's chips, in points.
const CHIP_GAP: f32 = 4.0;

/// Lays a run of small buttons out left to right, starting a new line
/// when the next one does not fit.
struct Flow {
    width: f32,
    room: f32,
    gap: f32,
    pad: f32,
    first: bool,
}

impl Flow {
    fn new(ui: &Ui) -> Self {
        let style = ui.clone_style();
        let width = ui.content_region_avail()[0];
        Self {
            width,
            room: width,
            gap: style.item_spacing()[0],
            pad: 2.0 * theme::space().bar_control_pad,
            first: true,
        }
    }

    /// Place the button labelled `label` (its `##id` not counted).
    fn place(&mut self, ui: &Ui, label: &str) {
        let text = label.split("##").next().unwrap_or(label);
        let w = ui.calc_text_size(text)[0] + self.pad;
        if !self.first && w + self.gap <= self.room {
            ui.same_line();
            self.room -= w + self.gap;
        } else {
            self.room = self.width - w;
        }
        self.first = false;
    }
}

impl<'a> Cx<'a, '_> {
    /// The bar's framed line: the list's name, folding on a click. Other
    /// items may be drawn over it.
    fn bar_node(&mut self, r: &Row, open: bool, empty: bool) -> Option<TreeNodeToken<'a>> {
        let ui = self.ui;
        let _fill = ui.push_style_color(
            StyleColor::Header,
            if self.is_selected(r) {
                theme::ACTIVE_CONTROL
            } else {
                theme::FLAT_BUTTON
            },
        );
        let mut flags = dear_imgui_rs::TreeNodeFlags::ALLOW_OVERLAP;
        if empty {
            flags |= dear_imgui_rs::TreeNodeFlags::LEAF;
        }
        ui.set_next_item_open(open);
        crate::theme::tree_node(ui, &format!("blk{:x}", r.address), &r.label, flags)
    }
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
        let shown = self
            .st
            .settings
            .form
            .element(tag, &r.path)
            .min(n.saturating_sub(1));
        let open = n > 0 && self.st.settings.form.is_open(tag, &r.path);
        let x0 = ui.cursor_pos()[0];
        let top = ui.cursor_screen_pos();
        let right = top[0] + ui.content_region_avail()[0];
        let group = ui.begin_group();
        self.dot(r);
        let count = if n == 0 { "empty".to_owned() } else if n == 1 { "1 item".into() } else { format!("{n} items") };
        let count_width = ui.calc_text_size(&count)[0];
        let count_x = (x0 + DOT + ui.frame_height() + ui.calc_text_size(&r.label)[0] + GAP)
            .max(crate::fields::label_col(ui))
            .min(x0 + right - top[0] - count_width - GAP);
        let node = {
            let _clip = theme::tree_label_clip(ui, top[0] + count_x - x0 - GAP);
            self.bar_node(r, open, n == 0)
        };
        // A tag dragged from the Browser becomes a new element (a
        // palette's entry), when an element has a reference of its kind.
        let doc = self.doc;
        if self.form {
            self.actions.extend(crate::ui::interact::drop_target(
                ui,
                |p| {
                    matches!(p, crate::app::interact::Payload::Tag(_)).then(|| {
                        crate::app::interact::Target::List {
                            tag,
                            path: r.path.clone(),
                        }
                    })
                },
                |p, t| crate::app::interact::doc_drop_check(doc, p, t),
            ));
        }
        self.hover(at, layout, r);
        // An empty list's line does not fold: nothing is under it.
        let node = if n == 0 {
            drop(node);
            None
        } else {
            node
        };
        if n > 0 && node.is_some() != open {
            self.st.settings.form.set_open(tag, &r.path, !open);
            self.st.settings_changed = true;
        }
        ui.same_line_with_pos(count_x.max(x0));
        ui.align_text_to_frame_padding();
        ui.text_disabled(&count);
        if n == 0 {
            let b = form::buttons(self.doc, tag, pair, child, 0, r.read_only);
            let pad = 2.0 * theme::space().bar_control_pad;
            let gap = ui.clone_style().item_spacing()[0];
            let mut total = ui.calc_text_size("Add")[0] + pad + gap;
            if self.form {
                total += ui.calc_text_size("Paste")[0] + pad + gap;
            }
            if ui.item_rect_max()[0] + total <= right {
                ui.same_line();
            }
            if command(ui, "Add##add", b.add, "Add a blank element") {
                self.bar_op(r, child, 0, 0, BlockOp::Add);
            }
            if self.form {
                ui.same_line();
            }
            if self.form && command(ui, "Paste##paste-empty", b.add, "Paste compatible elements into this list") {
                self.paste(PasteTo::Field {
                    tag,
                    path: r.path.clone(),
                });
            }
        } else {
            // The current element follows the count: `<  2 of 5  >`.
            if ui.is_item_hovered()
                && let Some(summary) = &r.summary
            {
                ui.set_item_tooltip(summary);
            }
            if open && n > 1 {
                let style = ui.clone_style();
                let (pad, gap) = (style.frame_padding()[0] * 2.0, style.item_spacing()[0]);
                let position = form::position(n, shown);
                let total = 2.0 * (ui.calc_text_size("<")[0] + 16.0) + ui.calc_text_size(&position)[0] + pad + 2.0 * gap;
                let stepper_left = right - self.tail_width(r) - total;
                if ui.item_rect_max()[0] + gap <= stepper_left {
                    ui.same_line();
                }
                let mut to = None;
                {
                    let _off = ui.begin_disabled_with_cond(shown == 0);
                    if crate::ui::controls::ghost(ui, "<", "element-prev") {
                        to = Some(shown - 1);
                    }
                }
                ui.same_line();
                if let Some(i) = self.element_picker(r, &list, child, shown) {
                    to = Some(i);
                }
                ui.same_line();
                {
                    let _off = ui.begin_disabled_with_cond(shown + 1 >= n);
                    if crate::ui::controls::ghost(ui, ">", "element-next") {
                        to = Some(shown + 1);
                    }
                }
                if let Some(i) = to {
                    self.st.settings.form.set_element(tag, &r.path, i);
                    self.st.settings.form.set_open(tag, &r.path, true);
                    self.st.settings_changed = true;
                }
            }
        }
        self.scene_button(at, r, shown);
        self.tail(r);
        let opened = node.is_some();
        if let Some(_node) = node {
            self.bar_commands(r, &list, child, shown);
            if self.form {
                self.element_strip(r, &list, child, shown);
            }
            self.open_element(r, &list, child, shown);
        }
        drop(group);
        // An open list's element sits in a thin outline; a folded or an
        // empty one is its line alone.
        if opened {
            ui.get_window_draw_list()
                .add_rect(top, [right, ui.item_rect_max()[1]], theme::RULE)
                .build();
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
        let text_of = |i: u32| {
            let title = row::element_title(doc, tag, list.address + i * child.size, child);
            row::element_text(i, title.as_deref())
        };
        // The button reads `2 of 5`; the element's own row text is its tooltip.
        if ui.button(format!("{}##element", form::position(list.count, shown))) {
            ui.open_popup("##elements");
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip(format!("{}: click to pick another", text_of(shown)));
        }
        let mut picked = None;
        // A row dragged onto another takes its place.
        let mut moved: Option<(Action, u32)> = None;
        if let Some(_popup) = ui.begin_popup("##elements") {
            let hits: Vec<u32> = if list.count > FILTER_AFTER {
                let filter = self.st.filters.entry((tag, pair)).or_default();
                ui.set_next_item_width(PICKER_WIDTH);
                ui.input_text("##element-filter", filter)
                    .hint(format!("{} Filter {} by title", icon::SEARCH, r.label))
                    .build();
                let filter = filter.clone();
                row::matching(doc, tag, list, child, &filter)
            } else {
                (0..list.count).collect()
            };
            let height = ui.text_line_height_with_spacing();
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
                        if ui
                            .selectable_config(format!("{}##el{i}", text_of(i)))
                            .selected(i == shown)
                            .build()
                        {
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

    /// The open list's commands on its line (a new line when the panel is
    /// narrow): **Add**, **Insert**, **Duplicate**, **Delete** for the
    /// element shown, and **More**, the element's whole menu
    /// ([`Cx::element_menu`]).
    fn bar_commands(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32) {
        let ui = self.ui;
        let n = list.count;
        let b = form::buttons(self.doc, self.tag, r.address, child, shown, r.read_only);
        let ops = [
            (
                "Add##add".to_owned(),
                "Add a blank element at the end",
                b.add,
                BlockOp::Add,
            ),
            (
                "Insert##insert".to_owned(),
                "Put a blank element before this one",
                b.insert,
                BlockOp::Insert(shown),
            ),
            (
                format!("Duplicate##dup{shown}"),
                "Copy this element after itself",
                b.duplicate,
                BlockOp::Duplicate(shown),
            ),
            (
                format!("Delete##delete{shown}"),
                "Remove this element",
                b.delete,
                BlockOp::Remove(shown),
            ),
        ];
        let more = "More##block-actions";
        let mut flow = Flow::new(ui);
        let remaining = ui.cursor_screen_pos()[0] + flow.width - ui.item_rect_max()[0];
        let primary_width: f32 = ["Add", "Insert", "Duplicate", "Delete", "More"].iter()
            .map(|label| ui.calc_text_size(*label)[0] + flow.pad + flow.gap)
            .sum();
        if remaining >= primary_width {
            flow.first = false;
            flow.room = remaining;
        }
        for (label, tip, why, op) in ops {
            flow.place(ui, &label);
            if command(ui, &label, why, tip) {
                self.bar_op(r, child, n, shown, op);
            }
        }
        flow.place(ui, more);
        let tip = if self.form {
            "Insert, move, copy, cut, paste and delete elements; show bytes"
        } else {
            "Show this element's bytes"
        };
        if command(ui, more, None, tip) {
            ui.open_popup("##block-actions-menu");
        }
        if let Some(_menu) = ui.begin_popup("##block-actions-menu") {
            if self.form {
                self.element_menu(r, list, child, shown);
            } else if ui.menu_item("Show bytes") {
                self.show_bytes(list, child, shown);
            }
        }
    }

    /// The strip of the open list's elements, one chip each (`0  kit`),
    /// as many as fit on a line about the element shown. A click shows the
    /// element; Shift- and Cmd/Ctrl-click pick a chunk for its copy, cut
    /// and delete; a right-click opens the element's menu
    /// ([`Cx::element_menu`]); a chip dragged onto another takes its place.
    fn element_strip(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32) {
        let ui = self.ui;
        let (doc, tag) = (self.doc, self.tag);
        let n = list.count;
        let picked = pick::picked_elements(tag, &r.path);
        let text_of = |i: u32| {
            let title = row::element_title(doc, tag, list.address + i * child.size, child);
            row::element_text(i, title.as_deref())
        };
        let chip_text = |i: u32| {
            let text = text_of(i);
            if text.chars().count() > CHIP_CHARS {
                format!("{}{}", text.chars().take(CHIP_CHARS).collect::<String>(), theme::ELLIPSIS)
            } else {
                text
            }
        };
        let chip_width = |text: &str| theme::caption_width(ui, text) + 2.0 * theme::BADGE_PAD;
        // The room the chips have, less the count of those that do not fit.
        let room = ui.content_region_avail()[0] - ui.calc_text_size("+0000")[0] - CHIP_GAP;
        let right = ui.cursor_screen_pos()[0] + room;
        // The chips that fit from the first element; past them, the strip
        // starts so that the element shown is about its middle.
        let mut fit = 0u32;
        let mut used = 0.0;
        while fit < n {
            used += chip_width(&chip_text(fit)) + CHIP_GAP;
            if used > room {
                break;
            }
            fit += 1;
        }
        let start = if shown < fit.max(1) { 0 } else { shown - fit / 2 };
        if start > 0 {
            ui.text_disabled(theme::ELLIPSIS);
            if ui.is_item_hovered() {
                ui.set_item_tooltip(format!("{start} before these: the count's button lists them all"));
            }
        }
        let mut clicked = None;
        // A chip dragged onto another takes its place.
        let mut moved: Option<(Action, u32)> = None;
        let mut i = start;
        while i < n {
            let text = chip_text(i);
            if i > start || start > 0 {
                // Stop before a chip that would cross the right edge.
                if ui.item_rect_max()[0] + CHIP_GAP + chip_width(&text) > right {
                    break;
                }
                ui.same_line_with_spacing(0.0, CHIP_GAP);
            }
            let on = i == shown || picked.contains(&i);
            if theme::filter_chip(ui, None, &text, &format!("strip{i}"), on) {
                clicked = Some(i);
            }
            if ui.is_item_hovered() {
                ui.set_item_tooltip(format!(
                    "{}\nClick to show it. Shift-click or Cmd-click picks a chunk. Right-click for its \
                     commands. Drag it onto another to move it.",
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
            if let Some(_menu) = ui.begin_popup_context_item() {
                self.element_menu(r, list, child, i);
            }
            i += 1;
        }
        if i < n {
            ui.same_line_with_spacing(0.0, CHIP_GAP);
            ui.text_disabled(format!("+{}", n - i));
            if ui.is_item_hovered() {
                ui.set_item_tooltip(format!("{} after these: the count's button lists them all", n - i));
            }
        }
        if let Some(i) = clicked {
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

    /// The menu of element `i` of an open list: a chip's right-click and
    /// the line's **More**. Insert before and after, Duplicate; Copy, Cut
    /// and Delete of the element, or of the picked chunk when it is one of
    /// it; Paste before, after and over; the four moves; then the list's
    /// own commands and the element's bytes.
    fn element_menu(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, i: u32) {
        let ui = self.ui;
        let tag = self.tag;
        let n = list.count;
        let b = form::buttons(self.doc, tag, r.address, child, i, r.read_only);
        let writable = r.read_only.or_else(|| self.doc.refusal(tag)).is_none();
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
        let item = |label: &str, on: bool| ui.menu_item_enabled_selected_no_shortcut(label, false, on);

        if item("Insert before", b.insert.is_none()) {
            self.bar_op(r, child, n, i, BlockOp::Insert(i));
        }
        if item("Insert after", b.insert.is_none()) {
            self.bar_op(r, child, n, i, BlockOp::Insert(i + 1));
        }
        if item("Duplicate", b.duplicate.is_none()) {
            self.bar_op(r, child, n, i, BlockOp::Duplicate(i));
        }
        ui.separator();
        if item(&format!("Copy {words}"), true) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(source())));
        }
        if item(&format!("Cut {words}"), b.delete.is_none()) {
            self.actions.push(Action::Clipboard(ClipAction::Cut(source())));
            pick::clear_elements();
        }
        // What the clipboard holds for this list: elements of its layout,
        // from this tag or another.
        let held = pick::elements_clip().filter(|c| c.layout == child.name && c.size == child.size);
        if item("Paste before", b.insert.is_none()) {
            self.paste(PasteTo::Element { tag, path: element(i) });
        }
        if item("Paste after", b.insert.is_none()) {
            self.paste(PasteTo::Element { tag, path: element(i + 1) });
        }
        let over = held.as_ref().is_none_or(|c| i as usize + c.count <= n as usize);
        if item("Paste over", writable && over) {
            self.paste(PasteTo::Over { tag, path: element(i) });
        }
        match &held {
            Some(c) => ui.text_disabled(format!(
                "The clipboard holds {} element{} of this list",
                c.count,
                if c.count == 1 { "" } else { "s" }
            )),
            None => ui.text_disabled("Copy elements of this list, here or in another tag, to paste"),
        }
        ui.separator();
        for (label, to) in [
            ("Move up", i.checked_sub(1)),
            ("Move down", (i + 1 < n).then_some(i + 1)),
            ("Move to first", (i > 0).then_some(0)),
            ("Move to last", (i + 1 < n).then_some(n - 1)),
        ] {
            if item(label, writable && to.is_some())
                && let Some(to) = to
            {
                self.move_to(r, i, to);
            }
        }
        ui.separator();
        if item(&format!("Delete {words}"), b.delete.is_none()) {
            if many {
                self.actions.push(Action::Clipboard(ClipAction::Delete(source())));
                pick::clear_elements();
            } else {
                self.bar_op(r, child, n, i, BlockOp::Remove(i));
            }
        }
        ui.separator();
        if item("Copy list", true) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Field {
                tag,
                path: r.path.clone(),
            })));
        }
        if item("Paste at end", b.add.is_none()) {
            self.paste(PasteTo::Field { tag, path: r.path.clone() });
        }
        if item("Delete all##clear", b.delete_all.is_none()) {
            self.bar_op(r, child, n, i, BlockOp::Clear);
        }
        if child.fields.iter().any(|field| {
            matches!(
                field.kind,
                tags::registry::Kind::Block(_) | tags::registry::Kind::Data
            )
        }) {
            ui.text_disabled("Pasted elements start with empty nested lists and data");
        }
        ui.separator();
        if item("Show bytes", true) {
            self.show_bytes(list, child, i);
        }
        if self.st.open_alone && item("Open alone", true) {
            self.actions.push(Action::Navigate(NavAction::Go {
                tag,
                path: None,
                element: Some(format!("{}{}[{i}]", self.prefix, r.field.name)),
            }));
        }
    }

    /// Element `from` of the list in row `r` takes slot `to`, and stays
    /// the element shown: the drop a drag on the strip makes.
    fn move_to(&mut self, r: &Row, from: u32, to: u32) {
        let tag = self.tag;
        let payload = Payload::Element { tag, path: format!("{}[{from}]", r.path) };
        let target = Target::Element { tag, path: format!("{}[{to}]", r.path) };
        if doc_drop_check(self.doc, &payload, &target).is_ok() {
            pick::clear_elements();
            self.st.settings.form.set_element(tag, &r.path, to);
            self.st.settings_changed = true;
            self.actions.push(Action::Drop { payload, target });
        }
    }

    /// Show element `i`'s bytes in the Bytes lens.
    fn show_bytes(&mut self, list: &row::List, child: &Arc<Layout>, i: u32) {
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
    fn bar_op(&mut self, r: &Row, child: &Arc<Layout>, n: u32, shown: u32, op: BlockOp) {
        // The picked chunk's indices are the list's before the command.
        pick::clear_elements();
        self.st
            .settings
            .form
            .after(self.tag, &r.path, &op, n, shown);
        self.st.settings_changed = true;
        self.actions.push(Action::Tag(TagAction::Block {
            tag: self.tag,
            pair: r.address,
            layout: child.clone(),
            op,
        }));
    }
}
