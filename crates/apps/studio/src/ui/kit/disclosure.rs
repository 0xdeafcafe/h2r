//! Folds and nested tree nodes.

use std::cell::Cell;

use dear_imgui_rs::{
    StyleColor, TreeNodeFlags,
    TreeNodeToken, Ui,
};

use super::icon::{self, Icon};
use super::row::{RowGrid, Rows};
use super::tips::{self, Tip};
use super::tokens::{DIM, TEXT, size, space};
use super::touch::{finish, mid, row_press_box};
use crate::{theme::{self, Around, CAPTION_SIZE, CONTROL_R, FAINT, FLAT_BUTTON, Face, ROW_R, Chevron, eased_face, hidden, ink, motion, on_select, paint}, ui::kit::icon::chevron_on, ui::kit::words::fit, ui::kit::words::push_bold, ui::kit::words::push_medium, ui::kit::tokens::density::row_h, ui::kit::words::text_top, ui::kit::words::thousands};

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
/// open, none for a leaf), an icon square, a label and a hover fill over the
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
    let right = TREE_CLIP.with(Cell::get).unwrap_or(right).min(right);
    // ImGui has already advanced the cursor for the open ancestors.
    // SAFETY: read the live window before this node pushes its own depth.
    let depth = unsafe { (*dear_imgui_rs::sys::igGetCurrentWindow()).DC.TreeDepth as usize };
    let left = x - depth as f32 * size::INDENT;
    let grid = RowGrid::new(ui, left, right - left, depth + 1, Rows::here(ui).unwrap_or_default().action_width());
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
    super::audit::row(ui, id, grid, y0, y1 - y0);
    super::audit::list_row(label, [left, y0, right, y1], grid, !flags.intersects(TreeNodeFlags::LEAF | TreeNodeFlags::BULLET), glyph.is_some());
    let _paint = crate::paint_probe::role("list-row");
    let cy = (y0 + y1) * 0.5;
    let dl = paint();
    // The hover holds over the item spacing under the row too, so it does
    // not drop out as the pointer crosses to the next row.
    let gap = crate::ui::kit::tokens::density::space().item_spacing[1];
    let hovered = ui.is_item_hovered() || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x0, y1], [x1, y1 + gap]));
    let (h, p) = motion::item_states(hovered, ui.is_item_active());
    if let (Some(fill), _) = eased_face(Face::Bare, flags.contains(TreeNodeFlags::SELECTED), h, p) {
        dl.add_rect([x0, y0], [x1, y1], ink(fill)).rounding(ROW_R).filled(true).build();
    }
    let sel = flags.contains(TreeNodeFlags::SELECTED);
    if !flags.intersects(TreeNodeFlags::LEAF | TreeNodeFlags::BULLET) {
        let dir = if node.is_some() { Chevron::Down } else { Chevron::Right };
        chevron_on(&dl, [grid.arrow + size::ICON * 0.5, cy], dir, 6.0, on_select(sel, DIM));
    }
    let top = text_top(ui, y0, y1 - y0);
    if let Some((shape, colour)) = glyph {
        let at = mid(grid.icon, size::ICON, ui.calc_text_size(shape)[0]);
        dl.add_text([at, top], ink(on_select(sel, colour)), shape);
    }
    let text = fit(ui, label, (grid.value - grid.name).max(0.0));
    // The probe measures what the row shows, not the whole name.
    #[cfg(feature = "native")]
    if text != label {
        crate::probe::shown_last_item(&text);
    }
    dl.add_text([grid.name, top], ink(on_select(sel, TREE_INK.with(Cell::get).unwrap_or(TEXT))), text);
    let folds = !flags.intersects(TreeNodeFlags::LEAF | TreeNodeFlags::BULLET);
    tips::last(ui, &Tip::new(label, if folds { "Folds and opens what is in it" } else { "Picks it" }));
    finish(ui, &dl, [x0, y0], [x1, y1], crate::ui::kit::focus::keyboard_focus(ui), sel);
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

/// A virtual tree keeps the arrow and glyph slots on every row.
/// The caller opens the folder or selects the leaf on a click.
pub fn tree_row(ui: &Ui, id: &str, row: TreeRow<'_>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let (clicked, hovered, held) = super::touch::tight(ui, || row_press_box(ui, &hidden(id), [w, row_h()]));
    let dl = paint();
    let _paint = crate::paint_probe::role("list-row");
    let (h, p) = motion::item_states(hovered, held);
    if let (Some(fill), _) = eased_face(Face::Bare, row.selected, h, p) {
        dl.add_rect([x, y], [x + w, y + row_h()], ink(fill)).rounding(ROW_R).filled(true).build();
    }
    let sel = row.selected;
    let ty = text_top(ui, y, row_h());
    let grid = RowGrid::new(ui, x, w, row.depth + 1, Rows::here(ui).unwrap_or_default().action_width());
    super::audit::row(ui, id, grid, y, row_h());
    super::audit::list_row(row.label, [x, y, x + w, y + row_h()], grid, row.open.is_some(), row.icon.is_some());
    let _clip = dl.clip([x, y], [grid.action, y + row_h()]);
    if let Some(open) = row.open {
        let dir = if open { Chevron::Down } else { Chevron::Right };
        chevron_on(&dl, [grid.arrow + size::ICON * 0.5, y + row_h() * 0.5], dir, 6.0, on_select(sel, DIM));
    }
    if let Some((glyph, colour)) = row.icon {
        let at = mid(grid.icon, size::ICON, ui.calc_text_size(glyph)[0]);
        dl.add_text([at, ty], ink(on_select(sel, colour)), glyph);
    }
    let value = row.trailing.or(row.note).unwrap_or_default();
    let fitted = grid.fit(ui, row.label, value);
    if !fitted.value.is_empty() {
        dl.add_text([fitted.x, ty], ink(on_select(sel, FAINT)), fitted.value);
    }
    let used = {
        let _medium = row.selected.then(|| push_medium(ui)).flatten();
        let label = fit(ui, row.label, fitted.room);
        dl.add_text([grid.name, ty], ink(on_select(sel, TREE_INK.with(Cell::get).unwrap_or(TEXT))), &label);
        ui.calc_text_size(&label)[0]
    };
    if let Some(note) = row.note.filter(|_| row.trailing.is_some()) {
        let at = grid.name + used + space::FIELD;
        if at + crate::ui::kit::words::caption_width(ui, note) <= grid.name + fitted.room {
            crate::ui::kit::words::caption_text(ui, &dl, [at, y + (row_h() - CAPTION_SIZE) * 0.5 + 1.0], ink(on_select(sel, FAINT)), note);
        }
    }
    drop(_clip);
    let does = if row.open.is_some() { "Folds and opens what is in it" } else { "Picks it" };
    let detail = [row.note, row.trailing].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let tip = tips::Tip::new(row.label, does).note(&detail);
    tips::last(ui, &tip);
    clicked
}

/// A list's heading inside a fold (`Bitmaps 6`): caption `DIM`, 20 high,
/// at the x of the glyphs of the [`tree_row`]s under it.
pub fn list_caption(ui: &Ui, text: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    ui.dummy([w, size::row()]);
    let dl = paint();
    let grid = RowGrid::new(ui, x, w, 1, 0.0);
    crate::ui::kit::words::caption_text(ui, &dl, [grid.icon, y + (size::row() - CAPTION_SIZE) * 0.5], ink(DIM), text);
}

/// A collapsible section: a stroked chevron in a 16 pt gutter and bold
/// text, no fill at rest, the hover fill under the pointer. `label` may
/// carry a `##id`. Returns whether the section is open; `default_open`
/// applies the first time it is seen (`set_next_item_open` before the
/// call overrides it). This is the only caller of `collapsing_header`.
pub fn fold(ui: &Ui, label: impl AsRef<str>, default_open: bool) -> bool {
    fold_with(ui, label.as_ref(), None, default_open)
}

/// [`fold`] with a faint count at the value edge.
pub fn fold_count(ui: &Ui, label: &str, count: usize, default_open: bool) -> bool {
    fold_with(ui, label, Some(count), default_open)
}

fn fold_with(ui: &Ui, label: &str, count: Option<usize>, default_open: bool) -> bool {
    let x = ui.cursor_screen_pos()[0];
    let grid = RowGrid::new(ui, x, ui.content_region_avail()[0], 0, Rows::here(ui).unwrap_or_default().action_width());
    let count_text = count.map(thousands).unwrap_or_default();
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
    drop(bold);
    let fitted = grid.fit(ui, whole, &count_text);
    let bold = push_bold(ui);
    let text = fit(ui, whole, fitted.room);
    tips::last(ui, &Tip::new(whole, "Folds and opens this part").note(&count_text));
    let ty = text_top(ui, y0, y1 - y0);
    {
        let dl = paint();
        let (h, p) = motion::item_states(ui.is_item_hovered(), ui.is_item_active());
        if let (Some(fill), _) = eased_face(Face::Bare, false, h, p) {
            let (left, edge) = (ui.item_rect_min()[0], ui.item_rect_max()[0]);
            dl.add_rect([left, y0], [edge, y1], ink(fill)).rounding(CONTROL_R).filled(true).build();
        }
        chevron_on(&dl, [grid.icon + size::ICON * 0.5, (y0 + y1) * 0.5], if open { Chevron::Down } else { Chevron::Right }, 6.0, DIM);
        dl.add_text([grid.name, ty], ink(TEXT), &text);
        finish(ui, &dl, ui.item_rect_min(), ui.item_rect_max(), crate::ui::kit::focus::keyboard_focus(ui), false);
    }
    drop(bold);
    if !fitted.value.is_empty() {
        paint().add_text([fitted.x, ty], ink(FAINT), fitted.value);
    }
    open
}
