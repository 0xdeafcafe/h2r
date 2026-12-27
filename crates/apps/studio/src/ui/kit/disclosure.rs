//! Folds, nested tree nodes and pop-up lists with their own contents.

use std::cell::Cell;

use dear_imgui_rs::{
    ComboBoxOptions, ComboBoxPreviewMode, ComboBoxToken, MouseCursor, StyleColor, TreeNodeFlags,
    TreeNodeToken, Ui,
};

use super::icon::{self, Icon};
use super::tips::{self, Tip};
use super::tokens::{DIM, FIELD, FIELD_HOVER, TEXT, size, space};
use super::touch::{finish, row_press_box};
use crate::theme::{
    self, Around, CAPTION_SIZE, CONTROL_R, FAINT, FIELD_TRAIL_SPACE, FLAT_BUTTON, Face,
    POPUP_PADDING, ROW_R, chevron_on, Chevron, eased_face, fit, hidden, ink, motion, on_select,
    paint, push_bold, push_medium, row_h, text_top, thousands,
};

thread_local! {
    /// The screen x the next [`tree_node`] labels are cut at
    /// ([`tree_label_clip`]).
    static TREE_CLIP: Cell<Option<f32>> = const { Cell::new(None) };
    /// The ink of the next [`tree_node`] labels ([`tree_label_ink`]).
    static TREE_INK: Cell<Option<[f32; 4]>> = const { Cell::new(None) };
}

/// Restores the tree label clip on drop ([`tree_label_clip`]).
struct TreeClip(Option<f32>);

impl Drop for TreeClip {
    fn drop(&mut self) {
        TREE_CLIP.with(|c| c.set(self.0));
    }
}

/// Cut the labels of the [`tree_node`]s drawn while the guard lives at
/// screen x `right` (a column to their right).
pub fn tree_label_clip(ui: &Ui, right: f32) -> impl Drop {
    let _ = ui;
    TreeClip(TREE_CLIP.with(|c| c.replace(Some(right))))
}

/// Restores the tree label ink on drop ([`tree_label_ink`]).
struct TreeInk(Option<[f32; 4]>);

impl Drop for TreeInk {
    fn drop(&mut self) {
        TREE_INK.with(|c| c.set(self.0));
    }
}

/// Draw the [`tree_node`] labels drawn while the guard lives in `colour`
/// (a form's list and fold labels read [`DIM`]).
pub fn tree_label_ink(colour: [f32; 4]) -> impl Drop {
    TreeInk(TREE_INK.with(|c| c.replace(Some(colour))))
}

/// `flags` on a tree node builder (the builder takes them one by one).
fn with_tree_flags<'a, T: AsRef<str>, L: AsRef<str>>(
    node: dear_imgui_rs::TreeNode<'a, T, L>,
    flags: TreeNodeFlags,
) -> dear_imgui_rs::TreeNode<'a, T, L> {
    let has = |f| flags.contains(f);
    node.selected(has(TreeNodeFlags::SELECTED))
        .framed(has(TreeNodeFlags::FRAMED))
        .allow_item_overlap(has(TreeNodeFlags::ALLOW_OVERLAP))
        .no_tree_push_on_open(has(TreeNodeFlags::NO_TREE_PUSH_ON_OPEN))
        .no_auto_open_on_log(has(TreeNodeFlags::NO_AUTO_OPEN_ON_LOG))
        .default_open(has(TreeNodeFlags::DEFAULT_OPEN))
        .open_on_double_click(has(TreeNodeFlags::OPEN_ON_DOUBLE_CLICK))
        .open_on_arrow(has(TreeNodeFlags::OPEN_ON_ARROW))
        .leaf(has(TreeNodeFlags::LEAF))
        .bullet(has(TreeNodeFlags::BULLET))
        .span_full_width(has(TreeNodeFlags::SPAN_FULL_WIDTH))
        .nav_left_jumps_back_here(has(TreeNodeFlags::NAV_LEFT_JUMPS_BACK_HERE))
        .frame_padding(true)
        .span_avail_width(true)
}

/// Folding is not editing: a fold or tree node inside a `begin_disabled`
/// block (a read-only form) still opens and closes. Clears the disabled
/// item flag for the one item submitted while it lives.
struct Foldable;

impl Foldable {
    fn push() -> Self {
        // SAFETY: on the UI thread's context; popped on drop in the same frame.
        unsafe { dear_imgui_rs::sys::igPushItemFlag(dear_imgui_rs::sys::ImGuiItemFlags_Disabled, false) };
        Foldable
    }
}

impl Drop for Foldable {
    fn drop(&mut self) {
        // SAFETY: pairs with the push in `Foldable::push`.
        unsafe { dear_imgui_rs::sys::igPopItemFlag() };
    }
}

/// A tree node, `control_h` high: a stroked chevron in a 16 pt gutter (down when
/// open, none for a leaf), the label at gutter + 4, a hover fill over the
/// width, the selection fill when `flags` has SELECTED. The token pops
/// the node's tree level, as Dear ImGui's does.
pub fn tree_node<'ui>(ui: &'ui Ui, id: &str, label: &str, flags: TreeNodeFlags) -> Option<TreeNodeToken<'ui>> {
    tree_node_with_glyph(ui, id, label, flags, None)
}

/// A typed node keeps its coloured glyph inside the same hit target as its
/// chevron and neutral text.
pub(crate) fn tree_node_with_glyph<'ui>(
    ui: &'ui Ui, id: &str, label: &str, flags: TreeNodeFlags, glyph: Option<(&str, [f32; 4])>,
) -> Option<TreeNodeToken<'ui>> {
    let x = ui.cursor_screen_pos()[0];
    let right = x + ui.content_region_avail()[0];
    // The stock arrow and label draw in the text colour: hidden here. The
    // fills are painted below, eased.
    let look = Around::default()
        .colour(StyleColor::Text, FLAT_BUTTON)
        .colour(StyleColor::Header, FLAT_BUTTON)
        .colour(StyleColor::HeaderHovered, FLAT_BUTTON)
        .colour(StyleColor::HeaderActive, FLAT_BUTTON);
    let node = {
        let _fold = Foldable::push();
        with_tree_flags(ui.tree_node_config(id).label(label), flags).push()
    };
    drop(look);
    let [x0, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let cy = (y0 + y1) * 0.5;
    let dl = paint();
    // The hover holds over the item spacing under the row too, so it does
    // not drop out as the pointer crosses to the next row.
    let gap = theme::space().item_spacing[1];
    let hovered = ui.is_item_hovered() || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x0, y1], [x1, y1 + gap]));
    let (h, p) = motion::item_states(hovered, ui.is_item_active());
    if let (Some(fill), _) = eased_face(Face::Bare, flags.contains(TreeNodeFlags::SELECTED), h, p) {
        dl.add_rect([x0, y0], [x1, y1], ink(fill)).rounding(ROW_R).filled(true).build();
    }
    let sel = flags.contains(TreeNodeFlags::SELECTED);
    if !flags.intersects(TreeNodeFlags::LEAF | TreeNodeFlags::BULLET) {
        let dir = if node.is_some() { Chevron::Down } else { Chevron::Right };
        chevron_on(&dl, [x + space::EDGE, cy], dir, 6.0, on_select(sel, DIM));
    }
    let right = TREE_CLIP.with(Cell::get).unwrap_or(right).min(right);
    let top = text_top(ui, y0, y1 - y0);
    let mut left = x + size::ARROW;
    if let Some((shape, colour)) = glyph {
        dl.add_text([left, top], ink(on_select(sel, colour)), shape);
        left += ui.calc_text_size(shape)[0] + space::ICON;
    }
    let text = fit(ui, label, (right - left - space::FIELD).max(0.0));
    // The probe measures what the row shows, not the whole name.
    #[cfg(feature = "native")]
    if text != label {
        crate::probe::shown_last_item(&text);
    }
    dl.add_text([left, top], ink(on_select(sel, TREE_INK.with(Cell::get).unwrap_or(TEXT))), text);
    let folds = !flags.intersects(TreeNodeFlags::LEAF | TreeNodeFlags::BULLET);
    tips::last(ui, &Tip::new(label, if folds { "Folds and opens what is in it" } else { "Picks it" }));
    finish(ui, &dl, [x0, y0], [x1, y1], theme::keyboard_focus(ui), sel);
    node
}

/// A row of a flat (virtual) tree list, drawn by [`tree_row`].
#[derive(Clone, Copy, Debug, Default)]
pub struct TreeRow<'a> {
    /// Its depth: 16 pt of indent a level.
    pub depth: usize,
    /// A folder's open state (a chevron); `None` for a leaf.
    pub open: Option<bool>,
    pub selected: bool,
    /// A leaf’s glyph and its type colour.
    pub icon: Option<(&'a str, [f32; 4])>,
    pub label: &'a str,
    /// A faint caption after the label (a type word).
    pub note: Option<&'a str>,
    /// Faint text at the right (a count).
    pub trailing: Option<&'a str>,
}

/// A flat tree row, `row_h` high, the full width: a folder's chevron or a
/// leaf's glyph in a 16 pt gutter after the indent, the label, a note
/// after it and a count at the right; hover and selection fills. Whether it was clicked
/// (the caller opens a folder or selects a leaf).
pub fn tree_row(ui: &Ui, id: &str, row: TreeRow<'_>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let (clicked, hovered, held) = row_press_box(ui, &hidden(id), [w, row_h()]);
    let dl = paint();
    let (h, p) = motion::item_states(hovered, held);
    if let (Some(fill), _) = eased_face(Face::Bare, row.selected, h, p) {
        dl.add_rect([x, y], [x + w, y + row_h()], ink(fill)).rounding(ROW_R).filled(true).build();
    }
    let sel = row.selected;
    let ty = text_top(ui, y, row_h());
    let mut right = x + w - space::EDGE;
    if let Some(t) = row.trailing {
        let tw = ui.calc_text_size(t)[0];
        dl.add_text([right - tw, ty], ink(on_select(sel, FAINT)), t);
        right -= tw + space::EDGE;
    }
    let gutter = x + space::EDGE + row.depth as f32 * size::INDENT;
    match (row.open, row.icon) {
        (Some(open), _) => {
            let dir = if open { Chevron::Down } else { Chevron::Right };
            chevron_on(&dl, [gutter + size::ICON * 0.5, y + row_h() * 0.5], dir, 6.0, on_select(sel, DIM));
        }
        (None, Some((glyph, colour))) => {
            let gw = ui.calc_text_size(glyph)[0];
            dl.add_text([gutter + ((size::ICON - gw) * 0.5).round(), ty], ink(on_select(sel, colour)), glyph);
        }
        (None, None) => {}
    }
    let left = gutter + size::ARROW;
    let room = (right - left).max(0.0);
    // The label keeps its words: the note goes first, then the label is
    // cut at its end; what was cut or dropped is the row's tooltip.
    let note_w = row.note.map_or(0.0, |n| theme::caption_width(ui, n) + space::FIELD);
    let (lw, cut) = {
        // A selected row's label is Medium.
        let _medium = row.selected.then(|| push_medium(ui)).flatten();
        let label = fit(ui, row.label, room);
        dl.add_text([left, ty], ink(on_select(sel, TREE_INK.with(Cell::get).unwrap_or(TEXT))), &label);
        (ui.calc_text_size(&label)[0], label != row.label)
    };
    if let Some(note) = row.note.filter(|_| !cut && left + lw + note_w <= right) {
        theme::caption_text(ui, &dl, [left + lw + space::FIELD, y + (row_h() - CAPTION_SIZE) * 0.5 + 1.0], ink(on_select(sel, FAINT)), note);
    }
    let does = if row.open.is_some() { "Folds and opens what is in it" } else { "Picks it" };
    let tip = tips::Tip::new(row.label, does).note(row.note.unwrap_or_default());
    tips::last(ui, &tip);
    clicked
}

/// A list's heading inside a fold (`Bitmaps 6`): caption `DIM`, 20 high,
/// at the x of the glyphs of the [`tree_row`]s under it.
pub fn list_caption(ui: &Ui, text: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    ui.dummy([w, size::ROW]);
    let dl = paint();
    theme::caption_text(ui, &dl, [x + space::EDGE, y + (size::ROW - CAPTION_SIZE) * 0.5], ink(DIM), text);
}

/// A collapsible section: a stroked chevron in a 16 pt gutter and bold
/// text, no fill at rest, the hover fill under the pointer. `label` may
/// carry a `##id`. Returns whether the section is open; `default_open`
/// applies the first time it is seen (`set_next_item_open` before the
/// call overrides it). This is the only caller of `collapsing_header`.
pub fn fold(ui: &Ui, label: impl AsRef<str>, default_open: bool) -> bool {
    fold_with(ui, label.as_ref(), None, default_open)
}

/// [`fold`] with a faint count after the label.
pub fn fold_count(ui: &Ui, label: &str, count: usize, default_open: bool) -> bool {
    fold_with(ui, label, Some(count), default_open)
}

fn fold_with(ui: &Ui, label: &str, count: Option<usize>, default_open: bool) -> bool {
    let x = ui.cursor_screen_pos()[0];
    let right = x + ui.content_region_avail()[0];
    let count_text = count.map(thousands);
    let count_w = count_text.as_deref().map_or(0.0, |n| ui.calc_text_size(n)[0] + space::FIELD);
    let look = Around::default()
        .colour(StyleColor::Text, FLAT_BUTTON)
        .colour(StyleColor::Header, FLAT_BUTTON)
        .colour(StyleColor::HeaderHovered, FLAT_BUTTON)
        .colour(StyleColor::HeaderActive, FLAT_BUTTON);
    let bold = push_bold(ui);
    let flags = if default_open { TreeNodeFlags::DEFAULT_OPEN } else { TreeNodeFlags::NONE };
    let look = look.one(dear_imgui_rs::sys::ImGuiStyleVar_FrameBorderSize, 0.0);
    let open = {
        let _fold = Foldable::push();
        ui.collapsing_header(label, flags)
    };
    drop(look);
    let [_, y0] = ui.item_rect_min();
    let y1 = ui.item_rect_max()[1];
    let whole = label.split("##").next().unwrap_or(label);
    // A title too long for the row is cut, its count kept, and whole on hover.
    let text = fit(ui, whole, (right - x - size::ARROW - count_w).max(1.0));
    tips::last(ui, &Tip::new(whole, "Folds and opens this part"));
    let ty = text_top(ui, y0, y1 - y0);
    let tw = ui.calc_text_size(&text)[0];
    {
        let dl = paint();
        let (h, p) = motion::item_states(ui.is_item_hovered(), ui.is_item_active());
        if let (Some(fill), _) = eased_face(Face::Bare, false, h, p) {
            let (left, edge) = (ui.item_rect_min()[0], ui.item_rect_max()[0]);
            dl.add_rect([left, y0], [edge, y1], ink(fill)).rounding(CONTROL_R).filled(true).build();
        }
        chevron_on(&dl, [x + space::EDGE, (y0 + y1) * 0.5], if open { Chevron::Down } else { Chevron::Right }, 6.0, DIM);
        dl.add_text([x + size::ARROW, ty], ink(TEXT), &text);
        finish(ui, &dl, ui.item_rect_min(), ui.item_rect_max(), theme::keyboard_focus(ui), false);
    }
    drop(bold);
    if let Some(n) = count_text {
        paint().add_text([x + size::ARROW + tw + space::FIELD, ty], ink(FAINT), n);
    }
    open
}

/// A combo: the lined well, the preview left at x 8, a stroked
/// chevron at the right edge less 12, no arrow square; at least 96 wide.
/// `id` is its `##` id (a label is never drawn after the box: what it
/// filters goes in the preview, `All types`). The list's body is drawn
/// while the token lives.
pub fn combo<'ui>(ui: &'ui Ui, id: &str, preview: &str, width: f32) -> Option<ComboBoxToken<'ui>> {
    combo_face(ui, id, preview, width.max(size::COMBO_MIN))
}

fn combo_face<'ui>(ui: &'ui Ui, id: &str, preview: &str, w: f32) -> Option<ComboBoxToken<'ui>> {
    let [x, y] = ui.cursor_screen_pos();
    let preview = fit(ui, preview, (w - FIELD_TRAIL_SPACE).max(0.0));
    ui.set_next_item_width(w);
    let look = Around::default()
        .colour(StyleColor::FrameBg, FIELD)
        .colour(StyleColor::FrameBgHovered, FIELD_HOVER)
        .colour(StyleColor::FrameBgActive, FIELD)
        .pair(dear_imgui_rs::sys::ImGuiStyleVar_WindowPadding, POPUP_PADDING);
    let dl = paint();
    let options = ComboBoxOptions::new().preview_mode(ComboBoxPreviewMode::PreviewNoArrowButton);
    let token = ui.begin_combo_with_flags(hidden(id), preview, options);
    drop(look);
    // Escape closes the open list: Dear ImGui's own cancel does not reach a
    // popup in Studio (as every anchored menu has found), so the list
    // would stay open and eat the click meant for what lies under it. A
    // text field in the list (its filter) keeps the key for itself.
    if token.is_some() && ui.is_key_pressed(dear_imgui_rs::Key::Escape) && !ui.io().want_text_input() {
        ui.close_current_popup();
    }
    let h = ui.frame_height();
    // The box's own item is the last one only while its list is shut.
    let hovered = token.is_none() && ui.is_item_hovered();
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
    }
    icon::draw_on(ui, &dl, Icon::Down, [x + w - 19.0, y + (h - 14.0) * 0.5], 14.0, 1.0);
    token
}

