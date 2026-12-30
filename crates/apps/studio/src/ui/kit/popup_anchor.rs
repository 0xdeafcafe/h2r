//! A popup a button opens sits beside that button, never over it
//! (docs/apps/studio/design-standards.md, "Popups open beside their
//! button"). Dear ImGui opens a popup at the mouse, which puts it on top
//! of the button it came from. Here the button's rectangle is kept when
//! the popup opens ([`open_popup_below`]) and the popup is placed against
//! it before each Begin ([`begin_popup_below`], [`place_next_popup`]):
//! under it with a gap, left edges level, or right edges level when the
//! button sits in the right half or near the right edge; above it when
//! there is no room below; kept inside the viewport's work area; never
//! narrower than the button. The menu of an item uses the same anchor. A site that
//! places its popup itself begins it with [`begin_placed`]. Escape closes
//! every popup ([`AnchoredPopup`]).
mod paint;

pub(crate) use paint::{accent_edge, paint_edges};

use std::cell::RefCell;

use dear_imgui_rs::{Key, PopupToken, StyleColor, StyleStackToken, StyleVar, Ui, sys};

use super::tokens::density::space;
use crate::theme::{self, Around};

/// The gap between a popup and the item it opens from.
pub const POPUP_GAP: f32 = crate::theme::TIGHT;
/// The margin a popup keeps from the viewport's work area edges.
const EDGE: f32 = crate::theme::TIGHT;

/// A screen rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Rect {
    fn w(&self) -> f32 {
        self.max[0] - self.min[0]
    }
}

/// Where a popup goes: `pos` with `pivot` as Dear ImGui's
/// `SetNextWindowPos` takes them, and the tallest it may be there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub pos: [f32; 2],
    pub pivot: [f32; 2],
    /// The height of the room on the chosen side: the popup scrolls past
    /// it rather than cover its button.
    pub max_h: f32,
}

/// Place a popup of `size` against `anchor` inside `bounds`. Below the
/// anchor `gap` down when it fits, else above when that fits, else on the
/// side with more room, capped to it. Left edges level, or right edges
/// level when the anchor's centre is in the right half of `bounds` or a
/// left-aligned popup would cross its right edge; then x is kept inside
/// `bounds`. The popup is at least as wide as the anchor. Above, the pivot
/// holds its bottom edge at the gap, so a popup that shrinks or grows as
/// it is used stays clear of the anchor. An anchor with no size is the
/// pointer: the popup's corner is at it. One with no width opens to the
/// right unless the popup would cross the edge.
pub fn place(anchor: Rect, size: [f32; 2], bounds: Rect, gap: f32) -> Placement {
    let w = size[0].max(anchor.w());
    let h = size[1].max(0.0);
    let pointer = anchor.min == anchor.max;
    let gap = if pointer { 0.0 } else { gap };
    let mid = (bounds.min[0] + bounds.max[0]) * 0.5;
    let anchor_mid = (anchor.min[0] + anchor.max[0]) * 0.5;
    let right = (anchor_mid > mid && anchor.w() > 0.0) || anchor.min[0] + w > bounds.max[0];
    let x = if right { anchor.max[0] - w } else { anchor.min[0] };
    let x = x.min(bounds.max[0] - w).max(bounds.min[0]);
    let below = bounds.max[1] - (anchor.max[1] + gap);
    let above = (anchor.min[1] - gap) - bounds.min[1];
    let up = h > below && (h <= above || above > below);
    if up {
        Placement { pos: [x, anchor.min[1] - gap], pivot: [0.0, 1.0], max_h: above.max(0.0) }
    } else {
        Placement { pos: [x, anchor.max[1] + gap], pivot: [0.0, 0.0], max_h: below.max(0.0) }
    }
}

/// One popup a button opened: the popup's ID, the button's item ID and
/// its rectangle when it opened the popup.
struct Anchor {
    popup: sys::ImGuiID,
    item: sys::ImGuiID,
    rect: Rect,
}

thread_local! {
    static ANCHORS: RefCell<Vec<Anchor>> = const { RefCell::new(Vec::new()) };
}

/// The last item's screen rectangle: the button that opens a popup, when
/// called right after it.
pub fn last_item_rect(ui: &Ui) -> Rect {
    Rect { min: ui.item_rect_min(), max: ui.item_rect_max() }
}

fn popup_id(ui: &Ui, id: &str) -> sys::ImGuiID {
    ui.get_id(id).raw()
}

/// Put the next popup's top left corner at `at` (screen).
pub fn next_at(at: [f32; 2]) {
    // SAFETY: sets the next window's position on the UI thread's context.
    unsafe {
        sys::igSetNextWindowPos(sys::ImVec2_c { x: at[0], y: at[1] }, sys::ImGuiCond_Always, sys::ImVec2_c { x: 0.0, y: 0.0 });
    }
}

/// Put the next popup's bottom right corner at `at` (screen).
pub fn next_over_right(at: [f32; 2]) {
    // SAFETY: sets the next window's position on the UI thread's context.
    unsafe {
        sys::igSetNextWindowPos(sys::ImVec2_c { x: at[0], y: at[1] }, sys::ImGuiCond_Always, sys::ImVec2_c { x: 1.0, y: 1.0 });
    }
}

/// Put the next popup's top right corner at `at` (screen): for a menu
/// whose trigger ends a row, so the list opens under it instead of over
/// it at the mouse. Dear ImGui keeps the popup inside the display.
pub fn next_popup_under_right(at: [f32; 2]) {
    // SAFETY: sets the next window's position on the UI thread's context.
    unsafe {
        sys::igSetNextWindowPos(
            sys::ImVec2_c { x: at[0], y: at[1] },
            sys::ImGuiCond_Always,
            sys::ImVec2_c { x: 1.0, y: 0.0 },
        );
    }
}

/// Open popup `id` from the last item (its button): the popup opens
/// under that item, not at the mouse, when begun through
/// [`begin_popup_below`] or [`place_next_popup`].
pub fn open_popup_below(ui: &Ui, id: &str) {
    ui.open_popup(id);
    remember(ui, id);
}

/// Open popup `id` from `rect` (screen): for a button drawn on a draw
/// list with a hit test of its own, which leaves no item behind.
pub fn open_popup_from(ui: &Ui, id: &str, rect: Rect) {
    ui.open_popup(id);
    keep(ui, id, 0, rect);
}

/// A popup using the pointer has no saved item anchor.
pub(crate) fn forget(ui: &Ui, id: &str) {
    let popup = popup_id(ui, id);
    ANCHORS.with(|a| a.borrow_mut().retain(|x| x.popup != popup));
}

/// Keep the last item as the anchor of popup `id`, opened some other way
/// while its button is the last item.
pub fn remember(ui: &Ui, id: &str) {
    // SAFETY: reads the last item's ID on the UI thread's context.
    let item = unsafe { sys::igGetItemID() };
    keep(ui, id, item, last_item_rect(ui));
}

fn keep(ui: &Ui, id: &str, item: sys::ImGuiID, rect: Rect) {
    let popup = popup_id(ui, id);
    ANCHORS.with(|a| {
        let mut a = a.borrow_mut();
        a.retain(|x| x.popup != popup);
        a.push(Anchor { popup, item, rect });
    });
}

/// Run `layout`, the items a helper draws after its button only to place
/// the cursor, and leave the button the last item again: so a popup the
/// caller opens on its click opens under the button.
pub fn keep_last_item<R>(layout: impl FnOnce() -> R) -> R {
    // SAFETY: copies the context's last-item record and puts it back, on
    // the UI thread's context.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return layout();
        }
        let saved = (*ctx).LastItemData;
        let out = layout();
        (*ctx).LastItemData = saved;
        out
    }
}

/// Style a popup around Begin. The window takes its inset and colours
/// when it opens, then its controls draw in their usual style.
pub(crate) fn style(_ui: &Ui) -> Around {
    Around::default()
        .colour(StyleColor::PopupBg, theme::POPUP)
        .colour(StyleColor::Border, theme::RULE)
        .pair(sys::ImGuiStyleVar_WindowPadding, space().window_padding)
        .one(sys::ImGuiStyleVar_PopupRounding, theme::CONTAINER_R)
}

/// In a flush strip, restore the standard inset for any popup, menu or
/// tooltip its contents open.
pub(crate) fn padding(ui: &Ui) -> StyleStackToken<'_> {
    ui.push_style_var(StyleVar::WindowPadding(space().window_padding))
}

/// Begin popup `id`, placed against the button that opened it through
/// [`open_popup_below`]. A popup opened at the mouse (a right click)
/// stays there. [`Escape`](AnchoredPopup) closes it.
pub fn begin_popup_below<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    place_next_popup(ui, id);
    begin_placed(ui, id)
}

/// Dear ImGui's own Begin, for a popup its site places itself (a menu's
/// list under its button, a picker at a point). What it returns ends the
/// popup when dropped, and **Escape** closes it, as [`begin_popup_below`]
/// does: every popup of Studio begins with one of the two.
pub fn begin_placed<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    crate::ui::kit::focus::before_popup(ui, id);
    // Each press belongs to the popup that was on top when it began. Its
    // body gets the key first, then the wrapper closes it if it is still up.
    let popup = popup_id(ui, id);
    let escape = ui.is_key_pressed_with_repeat(Key::Escape, false) && !ui.io().want_text_input() && top_popup() == Some(popup);
    Some(AnchoredPopup { ui, popup, escape, _token: ui.begin_popup(id)? })
}

/// A popup begun by [`begin_popup_below`] or [`begin_placed`]: it ends when
/// dropped. **Escape** closes it, at the end of the frame the key was
/// pressed in, after its body drew: the body sees the key first, and a
/// text field in it keeps it. Dear ImGui's own cancel does not close a
/// popup in Studio (measured on master: only a combo's list closed), so
/// every menu used to need an Escape of its own.
pub struct AnchoredPopup<'ui> {
    ui: &'ui Ui,
    popup: sys::ImGuiID,
    escape: bool,
    _token: PopupToken<'ui>,
}

impl Drop for AnchoredPopup<'_> {
    fn drop(&mut self) {
        if self.escape && top_popup() == Some(self.popup) {
            self.ui.close_current_popup();
        }
    }
}

fn top_popup() -> Option<sys::ImGuiID> {
    // SAFETY: reads the context's open-popup stack on the UI thread.
    unsafe {
        let open = &(*sys::igGetCurrentContext()).OpenPopupStack;
        let n = open.Size as usize;
        n.checked_sub(1).map(|i| (*open.Data.add(i)).PopupId)
    }
}

/// Place the next window, popup `id`, against the button that opened it
/// through [`open_popup_below`]: for a site that begins the popup itself.
/// Does nothing for a popup with no anchor kept, and forgets the anchor
/// once the popup is closed. Call right before its Begin.
pub fn place_next_popup(ui: &Ui, id: &str) {
    let popup = popup_id(ui, id);
    if !ui.is_popup_open(id) {
        ANCHORS.with(|a| a.borrow_mut().retain(|x| x.popup != popup));
        return;
    }
    // While the button is still the last item, follow it as it scrolls.
    // SAFETY: reads the last item's ID on the UI thread's context.
    let live = unsafe { sys::igGetItemID() };
    let rect = ANCHORS.with(|a| {
        let mut a = a.borrow_mut();
        let x = a.iter_mut().find(|x| x.popup == popup)?;
        if live != 0 && live == x.item {
            x.rect = last_item_rect(ui);
        }
        Some(x.rect)
    });
    if let Some(rect) = rect {
        place_against(ui, popup, rect);
    }
}

/// Where the right-click menu of what stands in `rect` opens: at the
/// pointer, with the width of its own rows. Asked for with a key, under
/// the left end of what has the keyboard.
pub(crate) fn asked_at(ui: &Ui, rect: Rect) -> Rect {
    let keys = [Key::Menu, Key::F10, Key::Enter, Key::KeypadEnter];
    if keys.into_iter().any(|key| ui.is_key_pressed(key)) {
        return Rect { min: rect.min, max: [rect.min[0], rect.max[1]] };
    }
    let at = ui.io().mouse_pos();
    Rect { min: at, max: at }
}

/// Place the next window, popup `id`, against `anchor`, whoever opened
/// it: for a menu that is always its button's (the shared dropdown).
pub fn place_next_popup_against(ui: &Ui, id: &str, anchor: Rect) {
    if ui.is_popup_open(id) {
        place_against(ui, popup_id(ui, id), anchor);
    }
}

fn place_against(ui: &Ui, popup: sys::ImGuiID, anchor: Rect) {
    NEXT_POPUP_W.with(|w| w.set(0.0));
    // SAFETY: reads and sets the next window's data and reads the popup's
    // window from last frame, all on the UI thread's context.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return;
        }
        let next = &(*ctx).NextWindowData;
        let asked = (next.HasFlags & sys::ImGuiNextWindowDataFlags_HasSizeConstraint) != 0;
        let (mut min, mut max) = ([0.0f32, 0.0], [f32::MAX, f32::MAX]);
        let (callback, data) = if asked {
            let r = next.SizeConstraintRect;
            min = [r.Min.x.max(0.0), r.Min.y.max(0.0)];
            max = [if r.Max.x < 0.0 { f32::MAX } else { r.Max.x }, if r.Max.y < 0.0 { f32::MAX } else { r.Max.y }];
            (next.SizeCallback, next.SizeCallbackUserData)
        } else {
            (None, std::ptr::null_mut())
        };
        min[0] = min[0].max(anchor.w());
        max = [max[0].max(min[0]), max[1].max(min[1])];
        // The size it wants: its content as last laid out, within the
        // caller's bounds (zero before it is first drawn: Dear ImGui hides
        // a popup's first frame while it measures).
        let size = window_size(popup);
        let size = [size[0].clamp(min[0], max[0]), size[1].clamp(min[1], max[1])];
        let vp = sys::igGetWindowViewport();
        let bounds = if vp.is_null() {
            let d = ui.io().display_size();
            Rect { min: [EDGE, EDGE], max: [d[0] - EDGE, d[1] - EDGE] }
        } else {
            let (p, s) = ((*vp).WorkPos, (*vp).WorkSize);
            Rect { min: [p.x + EDGE, p.y + EDGE], max: [p.x + s.x - EDGE, p.y + s.y - EDGE] }
        };
        let at = place(anchor, size, bounds, POPUP_GAP);
        max[1] = max[1].min(at.max_h).max(1.0);
        min[1] = min[1].min(max[1]);
        sys::igSetNextWindowPos(
            sys::ImVec2_c { x: at.pos[0], y: at.pos[1] },
            sys::ImGuiCond_Always,
            sys::ImVec2_c { x: at.pivot[0], y: at.pivot[1] },
        );
        sys::igSetNextWindowSizeConstraints(
            sys::ImVec2_c { x: min[0], y: min[1] },
            sys::ImVec2_c { x: max[0], y: max[1] },
            callback,
            data,
        );
    }
}

/// The size popup `id` had when it was last up, once it has been drawn.
pub(super) fn known_size(ui: &Ui, id: &str) -> Option<[f32; 2]> {
    // SAFETY: reads the popup's window on the UI thread's context.
    let size = unsafe { window_size(popup_id(ui, id)) };
    (size[0] > 0.0 && size[1] > 0.0).then_some(size)
}

/// The size popup `popup`'s window wants from last frame: its content
/// and padding, or its size when larger. Zero when it has no window yet.
unsafe fn window_size(popup: sys::ImGuiID) -> [f32; 2] {
    let Ok(name) = std::ffi::CString::new(format!("##Popup_{popup:08x}")) else {
        return [0.0; 2];
    };
    // SAFETY: the caller is on the UI thread; the window, when found, is
    // the context's own and lives across frames.
    unsafe {
        let w = sys::igFindWindowByName(name.as_ptr());
        if w.is_null() {
            return [0.0; 2];
        }
        let (c, p, s) = ((*w).ContentSizeIdeal, (*w).WindowPadding, (*w).SizeFull);
        [s.x.max(c.x + p.x * 2.0), (c.y + p.y * 2.0).max(0.0)]
    }
}

thread_local! {
    /// The width [`next_popup_size`] asked of the next popup, so it opens
    /// clear of the window's right edge.
    static NEXT_POPUP_W: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// The right-click menu of the last item (a tab, a row, a tree item, a
/// field): opened where it was asked for
/// ([`asked_at`]), with the menus' look and padding. Its rows
/// are [`crate::ui::kit::menu::rich::MenuEntry`]s. `id` names the menu, one per item.
pub fn context_menu<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    let list = format!("##{id}-context");
    // SAFETY: reads the last item on the UI thread, immediately after drawing it.
    let item = unsafe { (*sys::igGetCurrentContext()).LastItemData };
    let on = crate::ui::kit::touch::Touch {
        id: item.ID,
        focused: crate::ui::kit::focus::keyboard_focus(ui),
        ..crate::ui::kit::touch::Touch::default()
    };
    if ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Right) || on.menu_key(ui) {
        open_popup_from(ui, &list, asked_at(ui, last_item_rect(ui)));
    }
    place_next_popup(ui, &list);
    let _style = style(ui);
    begin_placed(ui, &list)
}

/// Put the next popup at `at` (screen), its x kept inside the window as
/// a popup under its button does: for a popup a menu's row opens, which has no
/// button of its own to sit under.
pub fn next_popup_at(at: [f32; 2], ui: &Ui) {
    let wide = NEXT_POPUP_W.with(|w| w.take()).max(420.0);
    let room = ui.io().display_size()[0] - wide;
    // SAFETY: sets the next window's position on the UI thread's context.
    unsafe {
        sys::igSetNextWindowPos(
            sys::ImVec2_c { x: at[0].min(room).max(0.0), y: at[1] },
            sys::ImGuiCond_Always,
            sys::ImVec2_c { x: 0.0, y: 0.0 },
        );
    }
}

/// Bound the size of the next popup (the one a menu button opens next): at
/// least `min` and at most `max` wide and tall, scrolling past `max`.
pub fn next_popup_size(min: [f32; 2], max: [f32; 2]) {
    NEXT_POPUP_W.with(|w| w.set(min[0]));
    next_window_bounds(min, max);
}

pub(super) fn next_window_bounds(min: [f32; 2], max: [f32; 2]) {
    // SAFETY: sets the next window's constraint on the UI thread's context.
    unsafe {
        sys::igSetNextWindowSizeConstraints(
            sys::ImVec2_c { x: min[0], y: min[1] },
            sys::ImVec2_c { x: max[0], y: max[1] },
            None,
            std::ptr::null_mut(),
        );
    }
}

/// Enter (the main key or the keypad's), alone, while no text field has
/// the keys: a dialog's default action, the button
/// [`crate::ui::kit::focus::enter_ring`] marks. Escape stays Cancel.
pub fn enter_pressed(ui: &Ui) -> bool {
    let io = ui.io();
    !io.want_text_input()
        && !io.key_super()
        && !io.key_ctrl()
        && !io.key_alt()
        && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter))
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { min: [0.0, 0.0], max: [1000.0, 800.0] };

    #[test]
    fn popup_anchor_opens_below_left_aligned() {
        let button = Rect { min: [100.0, 50.0], max: [180.0, 74.0] };
        let at = place(button, [200.0, 120.0], SCREEN, POPUP_GAP);
        assert_eq!(at, Placement { pos: [100.0, 78.0], pivot: [0.0, 0.0], max_h: 722.0 });
    }

    #[test]
    fn a_menu_opens_with_its_corner_at_the_pointer() {
        let at = |x: f32, y: f32| place(Rect { min: [x, y], max: [x, y] }, [200.0, 120.0], SCREEN, POPUP_GAP);
        assert_eq!(at(700.0, 50.0), Placement { pos: [700.0, 50.0], pivot: [0.0, 0.0], max_h: 750.0 });
        assert_eq!(at(900.0, 50.0).pos, [700.0, 50.0], "at the edge it opens to the left");
        assert_eq!(at(700.0, 780.0).pivot, [0.0, 1.0], "and at the foot upwards");
    }

    #[test]
    fn popup_anchor_flips_above_without_room_below() {
        let button = Rect { min: [100.0, 700.0], max: [180.0, 724.0] };
        let at = place(button, [200.0, 300.0], SCREEN, 2.0);
        // The bottom edge sits the gap above the button, whatever height.
        assert_eq!(at, Placement { pos: [100.0, 698.0], pivot: [0.0, 1.0], max_h: 698.0 });
        assert!(at.pos[1] <= button.min[1]);
    }

    #[test]
    fn popup_anchor_takes_the_roomier_side_when_neither_fits() {
        let button = Rect { min: [100.0, 300.0], max: [180.0, 324.0] };
        let at = place(button, [200.0, 900.0], SCREEN, 2.0);
        assert_eq!(at, Placement { pos: [100.0, 326.0], pivot: [0.0, 0.0], max_h: 474.0 });
        let button = Rect { min: [100.0, 500.0], max: [180.0, 524.0] };
        let at = place(button, [200.0, 900.0], SCREEN, 2.0);
        assert_eq!(at, Placement { pos: [100.0, 498.0], pivot: [0.0, 1.0], max_h: 498.0 });
    }

    #[test]
    fn popup_anchor_right_aligns_in_the_right_half() {
        let button = Rect { min: [800.0, 50.0], max: [880.0, 74.0] };
        let at = place(button, [200.0, 120.0], SCREEN, 2.0);
        assert_eq!(at.pos, [680.0, 76.0]);
        // Near the right edge though left of centre: a wide popup.
        let button = Rect { min: [400.0, 50.0], max: [480.0, 74.0] };
        assert_eq!(place(button, [700.0, 120.0], SCREEN, 2.0).pos, [0.0, 76.0]);
    }

    #[test]
    fn popup_anchor_clamps_inside_the_bounds_and_is_never_narrower() {
        // A right-aligned popup wider than the room left of the button.
        let button = Rect { min: [520.0, 50.0], max: [600.0, 74.0] };
        assert_eq!(place(button, [700.0, 120.0], SCREEN, 2.0).pos, [0.0, 76.0]);
        // A left-aligned popup that would cross the right edge.
        let button = Rect { min: [10.0, 50.0], max: [90.0, 74.0] };
        assert_eq!(place(button, [1200.0, 120.0], SCREEN, 2.0).pos, [0.0, 76.0]);
        // A popup narrower than its button is laid out at the button's width.
        let button = Rect { min: [700.0, 50.0], max: [900.0, 74.0] };
        assert_eq!(place(button, [50.0, 120.0], SCREEN, 2.0).pos, [700.0, 76.0]);
    }

    /// Through Dear ImGui: a button near the bottom right opens its popup
    /// above it, right edges level, at least as wide as the button; a
    /// right click's popup stays at the mouse.
    #[test]
    fn popup_anchor_places_a_real_popup_against_its_button() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([800.0, 600.0], 1.0) else {
            return;
        };
        let mut seen = None;
        let mut button = None;
        for frame in 0..4 {
            h.draw(|ui| {
                ui.window("Host###popup-anchor-test").position([0.0, 0.0], dear_imgui_rs::Condition::Always).size([800.0, 600.0], dear_imgui_rs::Condition::Always).build(|| {
                    ui.set_cursor_screen_pos([600.0, 540.0]);
                    ui.invisible_button("Wide button##anchor", [150.0, 24.0]);
                    button = Some(last_item_rect(ui));
                    if frame == 0 {
                        open_popup_below(ui, "##anchor-list");
                    }
                    if let Some(_p) = begin_popup_below(ui, "##anchor-list") {
                        ui.text("A row");
                        ui.text("Another row");
                        seen = Some((ui.window_pos(), ui.window_size()));
                    }
                });
            })
            .unwrap();
        }
        let b = button.expect("drawn");
        let (pos, size) = seen.expect("the popup stays open");
        assert!(size[0] >= b.w(), "{size:?}");
        assert!((pos[0] + size[0] - b.max[0]).abs() < 1.0, "right edges level: {pos:?} {size:?} {b:?}");
        assert!((pos[1] + size[1] - (b.min[1] - POPUP_GAP)).abs() < 1.0, "above: {pos:?} {size:?} {b:?}");
    }

    #[cfg(feature = "native")]
    #[test]
    fn escape_closes_one_level_of_nested_popups() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([640.0, 360.0], 1.0) else { return };
        let frame = |h: &mut crate::headless::Headless, open: bool| {
            let mut up = [false; 2];
            h.draw(|ui| {
                ui.window("Nested popup harness").build(|| {
                    if open {
                        ui.open_popup("outer");
                    }
                    if let Some(_outer) = begin_placed(ui, "outer") {
                        up[0] = true;
                        ui.text("Parent menu");
                        if open {
                            ui.open_popup("inner");
                        }
                        if let Some(_inner) = begin_placed(ui, "inner") {
                            up[1] = true;
                            ui.text("Child menu");
                        }
                    }
                });
            }).unwrap();
            up
        };
        frame(&mut h, true);
        assert_eq!(frame(&mut h, false), [true, true]);
        h.hold(Key::Escape, true);
        frame(&mut h, false);
        h.hold(Key::Escape, false);
        assert_eq!(frame(&mut h, false), [true, false]);
    }

    #[test]
    fn popup_anchor_never_covers_its_button() {
        for y in [0.0, 100.0, 390.0, 600.0, 776.0] {
            for h in [10.0, 300.0, 790.0, 2000.0] {
                let button = Rect { min: [300.0, y], max: [380.0, y + 24.0] };
                let at = place(button, [200.0, h], SCREEN, 2.0);
                let shown = h.min(at.max_h);
                let (top, bottom) = if at.pivot[1] == 1.0 { (at.pos[1] - shown, at.pos[1]) } else { (at.pos[1], at.pos[1] + shown) };
                assert!(bottom <= button.min[1] || top >= button.max[1], "y {y} h {h}: {top}..{bottom}");
            }
        }
    }
}
