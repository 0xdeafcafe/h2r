//! A list's bar on the form (docs/apps/studio/editor-tags.md, "The form"): a
//! framed line that folds, `Parts  [0  kit]  1 of 2`, where the button is
//! the element drop-down (a popup of the list's element rows, with a
//! filter past [`FILTER_AFTER`] elements). Open, the bar has its commands
//! under it (**Add**, **Insert**, **Duplicate**, move and clipboard controls),
//! a menu for deletion and byte inspection, and the fields of the
//! element shown, lists and all, so the page reads top to bottom. An empty
//! list is one line with **Add**.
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

/// Width of the element drop-down's list, in points.
const PICKER_WIDTH: f32 = 320.0;
/// Rows the element drop-down shows before it scrolls.
const PICKER_ROWS: usize = 14;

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
            pad: 2.0 * style.frame_padding()[0],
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
        let mut flags = dear_imgui_rs::TreeNodeFlags::FRAMED | dear_imgui_rs::TreeNodeFlags::ALLOW_OVERLAP;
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
        self.dot(r);
        let node = self.bar_node(r, open, n == 0);
        // A tag dragged from the Browser becomes a new element (a
        // palette's entry), when an element has a reference of its kind.
        let doc = self.doc;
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
        let title = ui.calc_text_size(&r.label)[0];
        ui.same_line_with_pos(
            (x0 + DOT + ui.frame_height() + title + 2.0 * GAP).max(crate::fields::label_col(ui)),
        );
        if n == 0 {
            ui.align_text_to_frame_padding();
            ui.text_disabled(form::position(0, 0));
            let b = form::buttons(self.doc, tag, pair, child, 0, r.read_only);
            // Add and Paste sit at the row's right. LANE-B2: `controls::ghost`
            // replaces the small buttons.
            let add = format!("{} Add##add", icon::PLUS);
            let paste = "Paste##paste-empty";
            let (pad, gap) = (ui.clone_style().frame_padding()[0] * 2.0, ui.clone_style().item_spacing()[0]);
            let total = ui.calc_text_size(&add)[0] + ui.calc_text_size("Paste")[0] + 2.0 * pad + gap;
            let room = ui.content_region_avail()[0] - self.tail_width(r);
            if room > total {
                ui.same_line_with_pos(ui.cursor_pos()[0] + room - total);
            } else {
                ui.same_line();
            }
            if command(ui, &add, b.add, "Add a blank element") {
                self.bar_op(r, child, 0, 0, BlockOp::Add);
            }
            ui.same_line();
            if command(
                ui,
                paste,
                b.add,
                "Paste compatible elements into this list",
            ) {
                self.paste(PasteTo::Field {
                    tag,
                    path: r.path.clone(),
                });
            }
        } else {
            // The count, FAINT; open with more than one element, a stepper at
            // the row's right: `<  2 of 5  >`.
            ui.align_text_to_frame_padding();
            ui.text_disabled(if n == 1 { "1 item".to_owned() } else { format!("{n} items") });
            if ui.is_item_hovered()
                && let Some(summary) = &r.summary
            {
                ui.set_item_tooltip(summary);
            }
            if open && n > 1 {
                let style = ui.clone_style();
                let (pad, gap) = (style.frame_padding()[0] * 2.0, style.item_spacing()[0]);
                let position = form::position(n, shown);
                let total = 2.0 * ui.frame_height() + ui.calc_text_size(&position)[0] + pad + 2.0 * gap;
                let room = ui.content_region_avail()[0] - self.tail_width(r);
                if room > total {
                    ui.same_line_with_pos(ui.cursor_pos()[0] + room - total);
                } else {
                    ui.same_line();
                }
                // LANE-B2: ghost `<` `>` buttons from `controls::ghost`.
                let mut to = None;
                {
                    let _off = ui.begin_disabled_with_cond(shown == 0);
                    if ui.button("<##element-prev") {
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
                    if ui.button(">##element-next") {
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
        let Some(_node) = node else {
            return;
        };
        self.bar_commands(r, &list, child, shown);
        self.open_element(r, &list, child, shown);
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

    /// The open bar's commands, wrapping when the inspector is narrow.
    fn bar_commands(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32) {
        let ui = self.ui;
        let n = list.count;
        let b = form::buttons(self.doc, self.tag, r.address, child, shown, r.read_only);
        let ops = [
            (
                format!("{} Add##add", icon::PLUS),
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
                format!("{} Duplicate##dup{shown}", icon::COPY),
                "Copy this element after itself",
                b.duplicate,
                BlockOp::Duplicate(shown),
            ),
        ];
        let mut flow = Flow::new(ui);
        for (label, tip, why, op) in ops {
            flow.place(ui, &label);
            if command(ui, &label, why, tip) {
                self.bar_op(r, child, n, shown, op);
            }
        }
        // Use the same validated operation as dragging an element in the picker.
        let tag = self.tag;
        let element_path = |i| format!("{}[{i}]", r.path);
        let payload = Payload::Element {
            tag,
            path: element_path(shown),
        };
        let writable = r.read_only.or_else(|| self.doc.refusal(tag));
        for (label, to) in [
            ("Move up", shown.checked_sub(1)),
            ("Move down", (shown + 1 < n).then_some(shown + 1)),
        ] {
            flow.place(ui, label);
            let why = writable.or(to.is_none().then_some("Already at this end of the list"));
            if command(ui, label, why, "Move the selected element one position")
                && let Some(to) = to
            {
                let target = Target::Element {
                    tag,
                    path: element_path(to),
                };
                if doc_drop_check(self.doc, &payload, &target).is_ok() {
                    self.st.settings.form.set_element(tag, &r.path, to);
                    self.st.settings_changed = true;
                    self.actions.push(Action::Drop {
                        payload: payload.clone(),
                        target,
                    });
                }
            }
        }
        let clipboard = "Copy / Paste##block-clipboard";
        flow.place(ui, clipboard);
        if command(ui, clipboard, None, "Copy elements or paste into the list") {
            ui.open_popup("##block-clipboard-menu");
        }
        if let Some(_menu) = ui.begin_popup("##block-clipboard-menu") {
            if ui.menu_item("Copy element") {
                self.actions
                    .push(Action::Clipboard(ClipAction::Copy(Source::Element {
                        tag,
                        path: element_path(shown),
                    })));
            }
            if ui.menu_item("Copy block") {
                self.actions
                    .push(Action::Clipboard(ClipAction::Copy(Source::Field {
                        tag,
                        path: r.path.clone(),
                    })));
            }
            if ui.menu_item_enabled_selected_no_shortcut("Paste before", false, b.insert.is_none())
            {
                self.paste(PasteTo::Element {
                    tag,
                    path: element_path(shown),
                });
            }
            if ui.menu_item_enabled_selected_no_shortcut("Paste at end", false, b.add.is_none()) {
                self.paste(PasteTo::Field {
                    tag,
                    path: r.path.clone(),
                });
            }
            if child.fields.iter().any(|field| {
                matches!(
                    field.kind,
                    tags::registry::Kind::Block(_) | tags::registry::Kind::Data
                )
            }) {
                ui.text_disabled("Pasted elements start with empty nested lists and data");
            }
        }
        if self.st.open_alone {
            let alone = format!("Open alone##alone{shown}");
            flow.place(ui, &alone);
            if command(ui, &alone, None, "Show this element as the whole panel") {
                self.actions.push(Action::Navigate(NavAction::Go {
                    tag: self.tag,
                    path: None,
                    element: Some(format!("{}{}[{shown}]", self.prefix, r.field.name)),
                }));
            }
        }
        let more = "More##block-actions";
        flow.place(ui, more);
        if command(ui, more, None, "Inspect bytes or delete elements") {
            ui.open_popup("##block-actions-menu");
        }
        if let Some(_menu) = ui.begin_popup("##block-actions-menu") {
            if ui.menu_item("Show bytes") {
                self.st.bytes = Some(Element {
                    tag,
                    at: list.address + shown * child.size,
                    layout: child.clone(),
                });
                self.st.open_bytes.set(true);
            }
            ui.separator();
            for (label, why, op) in [
                ("Delete element", b.delete, BlockOp::Remove(shown)),
                ("Delete all##clear", b.delete_all, BlockOp::Clear),
            ] {
                if ui.menu_item_enabled_selected_no_shortcut(label, false, why.is_none()) {
                    self.bar_op(r, child, n, shown, op);
                }
            }
        }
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
