//! A list on the form (docs/apps/studio/editor-tags.md, "The form"): a
//! header line, banded, that folds, `Parts  17 elements · 0–16 of 32`
//! (`app::tag_structure::count_words`), where the button is the element
//! drop-down (a popup of the list's element titles, with a filter past
//! [`FILTER_AFTER`] elements). The line has one menu, an ellipsis button
//! while it is hovered (Add, Insert, Duplicate, Delete, Paste and the
//! rest). Open, a list opens by its count ([`Opens`]): one element shows
//! its fields; two to eight show the strip of chips, on the line itself
//! when they all fit, else under it, which a click shows, a Shift- or
//! Cmd-click picks into a chunk, a right-click opens the menu of (insert,
//! copy, cut, paste before, after and over, move, delete, compare) and a
//! drag reorders; more show the element table (`fields::table`). The
//! element's fields follow, indented beside a rail, and share the page's
//! scroll, or the comparison of two elements (`fields::compare`). Over
//! them, a line naming the element they change and every element it is
//! inside, then a toolbar that needs no hover: where the change goes,
//! **Add**, **Insert**, **Duplicate**, **Delete**, ↑ ↓ and **Move to** an
//! index, each off with its reason. Every one runs as one list command
//! (`app::tag_structure`). An empty list is one quiet line, "No elements",
//! with **Add** and **Paste**.
//!
//! Which bars are open and the element each shows is [`form::Shown`];
//! which commands are on is [`form::buttons`].
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, TreeNodeToken, Ui};
use tags::registry::Layout;

use super::table::Opens;
use super::{Cx, DOT, Element, FILTER_AFTER, GAP, Row, command, form, hierarchy, row, titles};
use crate::app::interact::{ClipAction, PasteTo, Payload, Source, Target, doc_drop_check};
use crate::app::tag_structure::{self as structure, Op};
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

/// A command button whose reason is a sentence of its own: off with `why` as
/// its tooltip, else on with the tooltip `tip` makes (only while hovered).
/// Whether it was pressed while on.
fn verb(ui: &Ui, label: &str, why: Option<&str>, tip: impl FnOnce() -> String) -> bool {
    let clicked = {
        let _off = ui.begin_disabled_with_cond(why.is_some());
        let (text, id) = label.split_once("##").unwrap_or((label, label));
        crate::ui::controls::ghost(ui, text, id)
    };
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        match why {
            Some(why) => ui.set_item_tooltip(why),
            None => ui.set_item_tooltip(tip()),
        }
    }
    clicked && why.is_none()
}

impl<'a> Cx<'a, '_> {
    /// The bar's header line: the list's name, folding on a click. Other
    /// items may be drawn over it.
    fn bar_node(&mut self, r: &Row, open: bool, empty: bool) -> Option<TreeNodeToken<'a>> {
        let ui = self.ui;
        let mut flags = dear_imgui_rs::TreeNodeFlags::ALLOW_OVERLAP;
        if empty {
            flags |= dear_imgui_rs::TreeNodeFlags::LEAF;
        }
        ui.set_next_item_open(open);
        // Brighter than the field labels around it.
        let _ink = theme::tree_label_ink(if empty { theme::DIM } else { theme::TEXT });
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
        let mut inline_strip = false;
        hierarchy::header_band(ui, top, right, self.is_selected(r));
        self.dot(r);
        // The count, the range and the room: `893 elements · 0–892   of 2,048`.
        let count = match structure::list(self.doc, tag, &r.path) {
            Ok(l) => structure::count_words(n, l.capacity, structure::can_grow(self.doc, tag, &l)),
            Err(_) if n == 0 => "No elements".to_owned(),
            Err(_) => structure::count_words(n, n, true),
        };
        let opens = Opens::of(n);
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
                // A short list's chips follow the stepper on the line; a
                // longer one's go under it. Past [`super::table::CHIPS_UPTO`]
                // the list opens as its table instead.
                if self.form && opens == Opens::Chips {
                    let gap = ui.clone_style().item_spacing()[0];
                    let dots = ui.frame_height() + gap;
                    let room = right - self.tail_width(r) - dots - ui.item_rect_max()[0] - 2.0 * gap;
                    if self.strip_fits(&list, child, room) {
                        ui.same_line();
                        self.element_strip(r, &list, child, shown, self.tail_width(r) + dots);
                        inline_strip = true;
                    }
                }
            }
        }
        self.scene_button(at, r, shown);
        self.tail(r);
        if n > 0 {
            self.bar_menu(r, &list, child, shown, (x0, top, right), open);
        }
        let opened = node.is_some();
        if let Some(_node) = node {
            if self.form && opens == Opens::Chips && !inline_strip {
                self.element_strip(r, &list, child, shown, 0.0);
            }
            let titles = titles::of_list(self.doc, tag, pair, &list, child);
            self.scope.push(hierarchy::step(&r.label, shown, titles::title(&titles, shown)));
            self.scope_line(r, shown, n);
            self.block_toolbar(r, &list, child, shown);
            // 9 elements and up: the table, the element's rows under it.
            if self.form && opens == Opens::Table
                && let Some(i) = self.element_table(r, &list, child, shown)
            {
                self.st.settings.form.set_element(tag, &r.path, i);
                self.st.settings_changed = true;
            }
            // **Compare with** shows the comparison in the element's place.
            let other = self.st.settings.form.table(tag, &r.path).compare.filter(|&o| o < n && o != shown);
            let comparing = self.form
                && other.is_some_and(|o| self.compare_in_place(r, &list, child, shown, o));
            if !comparing {
                self.open_element(r, &list, child, shown);
            }
            self.scope.pop();
        }
        drop(group);
        // An open list's element is bracketed by a rail; a folded or an
        // empty list is its line alone.
        if opened {
            let selected = self.st.selected.as_ref().is_some_and(|s| {
                s.tag == tag && hierarchy::holds_selection(&s.prefix, &self.prefix, &r.field.name, shown)
            });
            hierarchy::element_rail(ui, top, ui.item_rect_max()[1], selected);
        }
    }

    /// The line over an open list's element: which element the fields under
    /// it change, with every element it is inside.
    fn scope_line(&mut self, r: &Row, shown: u32, n: u32) {
        let ui = self.ui;
        let picked = pick::picked_elements(self.tag, &r.path)
            .into_iter()
            .filter(|&k| k < n)
            .count();
        let words = hierarchy::scope_words(&self.scope, picked);
        ui.text_disabled("Editing");
        ui.same_line();
        let room = ui.content_region_avail()[0];
        ui.text(crate::ui::controls::fit_text(ui, &words, room));
        if ui.is_item_hovered() {
            let path = format!("{}{}[{shown}]", self.prefix, r.field.name);
            let chunk = if picked > 1 {
                " · Copy, Cut and Delete affect all picked elements"
            } else {
                ""
            };
            ui.set_item_tooltip(format!("{words} · {path} · Fields edit this element only{chunk}"));
        }
    }

    /// The open list's commands, on their own line under it: where its
    /// changes are kept ([`structure::destination`]), then Add, Insert,
    /// Duplicate and Delete at the element shown, **↑** and **↓**, and
    /// **Move to** the typed index (from 0, as the chips are numbered) for
    /// that element or the picked chunk. Each is one undo step, checked
    /// before it runs ([`structure::refusal`]): an off command says why on
    /// hover, and a full list's Add, Insert and Duplicate say `(full)` in
    /// their label. Delete, Insert and the moves name the index fields
    /// they renumber. What does not fit wraps.
    fn block_toolbar(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32) {
        let ui = self.ui;
        let (doc, tag, n) = (self.doc, self.tag, list.count);
        let b = form::buttons(doc, tag, r.address, child, shown, r.read_only);
        // The Tags tool's form runs list commands with their preflight;
        // the inspector its block commands.
        let sl = if self.form { structure::list(doc, tag, &r.path).ok() } else { None };
        let full = sl.as_ref().is_some_and(|l| structure::is_full(doc, tag, l));
        let picked: Vec<u32> = pick::picked_elements(tag, &r.path)
            .into_iter()
            .filter(|&k| k < n)
            .collect();
        let many = picked.len() > 1;
        let chunk = if many { picked } else { vec![shown] };
        let gap = ui.clone_style().item_spacing()[0];
        let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
        let pad = 2.0 * theme::space().bar_control_pad;
        // Stay on the line when the next `width` points fit.
        let flow = |width: f32| {
            if ui.item_rect_max()[0] + gap + width <= right {
                ui.same_line();
            }
        };
        let button = |text: &str| ui.calc_text_size(text)[0] + pad;
        // Why a command is off: the row's reason, else the command's own.
        let why = |op: Op, plain: Option<&'static str>| -> Option<String> {
            match &sl {
                Some(l) => r.read_only.map(str::to_owned).or_else(|| structure::refusal(doc, tag, l, &op)),
                None => plain.map(str::to_owned),
            }
        };
        let grows = |word: &str| if full { format!("{word} (full)") } else { word.to_owned() };

        if let Some(l) = &sl {
            let dest = structure::destination(doc, tag, l, &Op::Block(BlockOp::Add));
            ui.align_text_to_frame_padding();
            ui.text_disabled(dest.words());
            if ui.is_item_hovered() {
                ui.set_item_tooltip(match dest {
                    structure::Destination::Package => "A package line keeps this list's changes",
                    structure::Destination::ExportMap => {
                        "A package keeps field values, not a list that grew, shrank or moved: \
                         Save the map or Export map keeps it"
                    }
                });
            }
            flow(button(&grows("Add")));
        }
        let add = why(Op::Block(BlockOp::Add), b.add);
        if verb(ui, &format!("{}##block-add", grows("Add")), add.as_deref(), || {
            "Add a blank element at the end".to_owned()
        }) {
            self.bar_op(r, child, n, shown, BlockOp::Add);
        }
        flow(button(&grows("Insert")));
        let insert = why(Op::Block(BlockOp::Insert(shown)), b.insert);
        if verb(ui, &format!("{}##block-insert", grows("Insert")), insert.as_deref(), || {
            self.renumber_tip(
                r,
                &Op::Block(BlockOp::Insert(shown)),
                n,
                format!("Insert a blank element at index {shown}; it and the later ones move up"),
            )
        }) {
            self.bar_op(r, child, n, shown, BlockOp::Insert(shown));
        }
        flow(button(&grows("Duplicate")));
        let duplicate = if many {
            Some("Duplicate copies one element: copy the picked ones and paste them".to_owned())
        } else {
            why(Op::Block(BlockOp::Duplicate(shown)), b.duplicate)
        };
        if verb(ui, &format!("{}##block-duplicate", grows("Duplicate")), duplicate.as_deref(), || {
            let copies = sl
                .as_ref()
                .and_then(|l| structure::copy_plan(doc, tag, l, shown).ok())
                .and_then(|c| c.words())
                .map_or(String::new(), |w| format!(": {w}"));
            self.renumber_tip(
                r,
                &Op::Block(BlockOp::Duplicate(shown)),
                n,
                format!("Copy element {shown} to index {}{copies}", shown + 1),
            )
        }) {
            self.bar_op(r, child, n, shown, BlockOp::Duplicate(shown));
        }
        flow(button("Delete"));
        let delete = if many {
            b.delete.map(str::to_owned)
        } else {
            why(Op::Block(BlockOp::Remove(shown)), b.delete)
        };
        let what = if many { format!("Delete the {} picked elements", chunk.len()) } else { format!("Delete element {shown}") };
        if verb(ui, "Delete##block-delete", delete.as_deref(), || {
            self.renumber_tip(r, &Op::Block(BlockOp::Remove(shown)), n, what.clone())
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
        if n < 2 {
            return;
        }

        // ↑ and ↓: the element shown, or the picked chunk, one place.
        let moving = chunk.len() as u32;
        let first = chunk.iter().copied().min().unwrap_or(shown);
        let fixed = r.read_only.or_else(|| doc.refusal(tag));
        for (arrow, id, to) in [
            ("\u{2191}", "block-up", first.checked_sub(1)),
            ("\u{2193}", "block-down", (first + moving < n).then_some(first + 1)),
        ] {
            flow(button(arrow));
            let off = fixed.or_else(|| to.is_none().then_some("Already there"));
            if verb(ui, &format!("{arrow}##{id}"), off, || {
                let order = form::moved_order(n, &chunk, to.unwrap_or(first));
                self.renumber_tip(r, &Op::Move(order), n, "Move one place, as one undo step".to_owned())
            }) && let Some(to) = to
            {
                self.move_chunk(r, list, child, &chunk, shown, to);
            }
        }

        let what = if many {
            format!("Move {moving} picked to index")
        } else {
            format!("Move element {shown} to index")
        };
        let range = format!("of 0\u{2013}{}", n - moving);
        let box_width = ui.calc_text_size("00000")[0] + pad;
        flow(ui.calc_text_size(&what)[0] + gap + box_width);
        ui.align_text_to_frame_padding();
        ui.text_disabled(&what);
        ui.same_line();
        let mut draft = self.st.settings.form.move_draft(tag, &r.path);
        ui.set_next_item_width(box_width);
        let entered = {
            let _off = ui.begin_disabled_with_cond(r.read_only.or_else(|| self.doc.refusal(tag)).is_some());
            ui.input_text("##block-move-to", &mut draft)
                .enter_returns_true(true)
                .build()
        };
        let to = form::move_index(&draft, n, moving);
        if ui.is_item_hovered() {
            ui.set_item_tooltip("The new index, counted from 0; Enter moves");
        }
        flow(ui.calc_text_size(&range)[0]);
        ui.align_text_to_frame_padding();
        ui.text_disabled(&range);
        let order = to.as_ref().map(|&to| form::moved_order(n, &chunk, to));
        let why = r
            .read_only
            .or_else(|| self.doc.refusal(tag))
            .or_else(|| match &order {
                Err(_) => Some("Type an index in the range shown"),
                Ok(order) if order.iter().copied().eq(0..n) => Some("Already there"),
                Ok(_) => None,
            });
        flow(button("Move"));
        let clicked = command(ui, "Move##block-move", why, "Move there, as one undo step");
        if (clicked || entered)
            && why.is_none()
            && order.is_ok()
            && let Ok(to) = to
        {
            self.move_chunk(r, list, child, &chunk, shown, to);
            draft.clear();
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

    /// The list's one menu, an ellipsis button at the right end of its line
    /// while the line is hovered or the list is open: Add, Insert, Duplicate,
    /// Delete, Paste and the rest of [`Cx::element_menu`], for the element
    /// shown. `line` is the line's start (window x, screen position) and
    /// its right edge.
    fn bar_menu(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32, line: (f32, [f32; 2], f32), open: bool) {
        let ui = self.ui;
        let (x0, top, right) = line;
        let menu = "##block-actions-menu";
        let height = ui.frame_height();
        let hovered = open || ui.is_mouse_hovering_rect(top, [right, top[1] + height]) || ui.is_popup_open(menu);
        if hovered {
            let at = right - height;
            if ui.item_rect_max()[0] + ui.clone_style().item_spacing()[0] <= at {
                ui.same_line_with_pos(x0 + at - top[0]);
            } else {
                ui.same_line();
            }
            if crate::ui::controls::ghost(ui, theme::ELLIPSIS, "block-more") {
                ui.open_popup(menu);
            }
            ui.set_item_tooltip("Add, insert, duplicate, delete, paste and move elements");
        }
        if let Some(_menu) = ui.begin_popup(menu) {
            if self.form {
                self.element_menu(r, list, child, shown);
            } else if ui.menu_item("Show bytes") {
                self.show_bytes(list, child, shown);
            }
        }
    }

    /// Whether every chip of the list's strip fits in `room` points.
    fn strip_fits(&self, list: &row::List, child: &Arc<Layout>, room: f32) -> bool {
        let ui = self.ui;
        let mut used = 0.0;
        for i in 0..list.count {
            let title = row::element_title(self.doc, self.tag, list.address + i * child.size, child);
            let text = row::element_text(i, title.as_deref());
            let text = if text.chars().count() > CHIP_CHARS {
                format!("{}{}", text.chars().take(CHIP_CHARS).collect::<String>(), theme::ELLIPSIS)
            } else {
                text
            };
            used += theme::caption_width(ui, &text) + 2.0 * theme::BADGE_PAD + CHIP_GAP;
            if used > room {
                return false;
            }
        }
        true
    }

    /// The strip of the open list's elements, one chip each (`0  kit`),
    /// as many as fit on a line about the element shown. A click shows the
    /// element; Shift- and Cmd/Ctrl-click pick a chunk for its copy, cut
    /// and delete; a right-click opens the element's menu
    /// ([`Cx::element_menu`]); a chip dragged onto another takes its place.
    /// `reserve` is the room kept at the right of its line, and `0` for a
    /// strip on a line of its own; on the list's line the first chip
    /// follows the count.
    fn element_strip(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32, reserve: f32) {
        let ui = self.ui;
        let (doc, tag) = (self.doc, self.tag);
        let n = list.count;
        let picked = pick::picked_elements(tag, &r.path);
        let titles = titles::of_list(doc, tag, r.address, list, child);
        let text_of = |i: u32| titles::text(&titles, i);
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
        let inline = reserve > 0.0;
        let room = ui.content_region_avail()[0] - reserve - ui.calc_text_size("+0000")[0] - CHIP_GAP;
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
            if i > start || start > 0 || inline {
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
    pub(super) fn element_menu(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, i: u32) {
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

        if item("Add at end", b.add.is_none()) {
            self.bar_op(r, child, n, i, BlockOp::Add);
        }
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
        let shown = self.st.settings.form.element(tag, &r.path).min(n.saturating_sub(1));
        if self.form && i != shown && item(&format!("Compare with element {shown}"), true) {
            let mut view = self.st.settings.form.table(tag, &r.path);
            view.compare = Some(i);
            self.st.settings.form.set_table(tag, &r.path, view);
            self.st.settings_changed = true;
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
