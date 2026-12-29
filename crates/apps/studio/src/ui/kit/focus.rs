//! The keyboard's return path from a popup, and the next row when a focused
//! entry leaves its list. Item IDs and coordinates belong to this ImGui context.

use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::{MouseButton, Ui, sys};

#[derive(Clone, Copy)]
struct Place {
    window: sys::ImGuiID,
    scope: sys::ImGuiID,
    item: sys::ImGuiID,
    layer: sys::ImGuiNavLayer,
    rect: sys::ImRect_c,
    flags: sys::ImGuiItemFlags,
}

impl Place {
    fn group(self) -> (sys::ImGuiID, sys::ImGuiID) {
        (self.window, self.scope)
    }
}

#[derive(Clone, Copy)]
struct Popup {
    id: sys::ImGuiID,
    depth: usize,
    place: Place,
    ring: bool,
    modal: bool,
    input: bool,
}

type Rows = HashMap<(sys::ImGuiID, sys::ImGuiID), Vec<Place>>;

#[derive(Default)]
struct Frame {
    context: usize,
    frame: usize,
    old: Rows,
    rows: Rows,
    popups: Vec<Popup>,
}

thread_local! {
    static FRAME: RefCell<Frame> = RefCell::default();
}

fn with_frame<R>(ui: &Ui, use_it: impl FnOnce(&mut Frame) -> R) -> R {
    // SAFETY: gets the context on the thread drawing `ui`.
    let context = unsafe { sys::igGetCurrentContext() } as usize;
    FRAME.with_borrow_mut(|state| {
        let frame = ui.frame_count();
        if state.context != context || state.frame > frame || (frame == 1 && state.frame == 0) {
            *state = Frame { context, ..Frame::default() };
        }
        if state.frame != frame {
            state.old = std::mem::take(&mut state.rows);
            state.frame = frame;
        }
        use_it(state)
    })
}

fn current(g: &sys::ImGuiContext) -> Option<Place> {
    // SAFETY: NavWindow is owned by this live context on its drawing thread.
    let w = unsafe { g.NavWindow.as_ref() }?;
    let layer = usize::try_from(g.NavLayer).ok()?;
    Some(Place {
        window: w.ID,
        scope: g.NavFocusScopeId,
        item: g.NavId,
        layer: g.NavLayer,
        rect: *w.NavRectRel.get(layer)?,
        flags: g.NavIdItemFlags,
    })
}

/// Whether the current window's item still holds the keyboard with its
/// focus ring hidden.
pub(crate) fn owns(ui: &Ui, id: sys::ImGuiID) -> bool {
    if id == 0 || !ui.is_window_focused() {
        return false;
    }
    // SAFETY: reads the current navigation target on the UI thread.
    unsafe {
        let g = &*sys::igGetCurrentContext();
        g.NavId == id && g.NavWindow == sys::igGetCurrentWindow()
    }
}

/// The item that has the keyboard, or none (0).
pub(super) fn holder() -> sys::ImGuiID {
    // SAFETY: reads the context on the thread drawing it.
    unsafe { (*sys::igGetCurrentContext()).NavId }
}

/// Bring the keyboard and its ring to the last item, `id`, and it into sight.
pub(super) fn land(ui: &Ui, id: sys::ImGuiID) {
    if id == 0 {
        return;
    }
    // SAFETY: names the item just drawn in the current window as the
    // keyboard's, on the UI thread.
    unsafe { sys::igSetFocusID(id, sys::igGetCurrentWindow()) };
    super::keys::take();
    ui.set_nav_cursor_visible(true);
    ui.set_scroll_here_y(0.5);
}

/// The page took this frame's arrow for a pick of its own: the ring stays
/// where it is, and Return is not some other pane's.
pub(crate) fn stay(_ui: &Ui) {
    // SAFETY: edits the current context on the UI thread.
    unsafe { sys::igNavMoveRequestCancel() };
}

/// Give the next control the keyboard and show its focus ring.
pub(crate) fn next(ui: &Ui) {
    super::keys::take();
    ui.set_keyboard_focus_here();
    // SAFETY: this changes the navigation cursor of the current UI context.
    unsafe { sys::igSetNavCursorVisible(true) };
}

/// Record the last item as a row, in drawing order within its list window.
pub(crate) fn row(ui: &Ui) {
    if crate::ui::kit::touch::posed().is_some() {
        return;
    }
    // SAFETY: copies the last item's navigation data inside its current window.
    let place = unsafe {
        let g = &*sys::igGetCurrentContext();
        let item = &g.LastItemData;
        if item.ID == 0 || item.ItemFlags & (sys::ImGuiItemFlags_Disabled | sys::ImGuiItemFlags_NoNav) != 0 {
            return;
        }
        let Some(w) = g.CurrentWindow.as_ref() else { return };
        Place {
            window: w.ID,
            scope: g.CurrentFocusScopeId,
            item: item.ID,
            layer: w.DC.NavLayerCurrent,
            rect: sys::igWindowRectAbsToRel(g.CurrentWindow, item.NavRect),
            flags: item.ItemFlags,
        }
    };
    with_frame(ui, |state| {
        let rows = state.rows.entry(place.group()).or_default();
        if rows.last().is_none_or(|last| last.item != place.item) {
            rows.push(place);
        }
    });
}

/// Save the focus just before a newly opened popup or modal takes it.
pub(crate) fn before_popup(ui: &Ui, id: &str) {
    remember(ui, id, false);
}

/// A mouse click inside a modal cannot be moving focus to its opener's siblings.
pub(super) fn before_modal(ui: &Ui, id: &str) {
    remember(ui, id, true);
}

fn remember(ui: &Ui, id: &str, modal: bool) {
    if !ui.is_popup_open(id) {
        return;
    }
    let id = ui.get_id(id).raw();
    // SAFETY: reads the current context's popup stack before Begin changes it.
    let popup = unsafe {
        let g = &*sys::igGetCurrentContext();
        let depth = g.BeginPopupStack.Size as usize;
        if depth >= g.OpenPopupStack.Size as usize || !(*g.OpenPopupStack.Data.add(depth)).Window.is_null() {
            return;
        }
        let Some(place) = current(g) else { return };
        Popup { id, depth, place, modal, ring: g.NavCursorVisible, input: place.item != 0 && g.ActiveId == place.item && g.InputTextState.ID == place.item }
    };
    with_frame(ui, |state| {
        if !state.popups.iter().any(|old| old.depth == popup.depth && old.id == popup.id) {
            state.popups.push(popup);
        }
    });
}

/// First surviving row after `item` in the old order, or the one before it
/// when the last row is removed. An item outside this list has no successor.
fn next_row(old: &[Place], now: &[Place], item: sys::ImGuiID) -> Option<Place> {
    let n = old.iter().position(|row| row.item == item)?;
    old[n + 1..].iter().chain(old[..n].iter().rev())
        .find_map(|row| now.iter().find(|next| next.item == row.item).copied())
}

pub(super) fn end(ui: &Ui) {
    // SAFETY: copies the live navigation and open-popup state on the UI thread.
    let (open, nav) = unsafe {
        let g = &*sys::igGetCurrentContext();
        let open = &g.OpenPopupStack;
        let ids = (0..open.Size as usize).map(|n| (*open.Data.add(n)).PopupId).collect::<Vec<_>>();
        (ids, current(g))
    };
    let clicked = [MouseButton::Left, MouseButton::Middle, MouseButton::Right].into_iter().any(|b| ui.is_mouse_clicked(b));
    let restore = with_frame(ui, |state| {
        let mut closed: Option<Popup> = None;
        state.popups.retain(|p| {
            let stays = open.get(p.depth) == Some(&p.id);
            if !stays && open.len() <= p.depth && closed.as_ref().is_none_or(|q| p.depth < q.depth) {
                // The shallowest popup closed this frame owns the return path.
                closed = Some(*p);
            }
            stays
        });
        let next = |place: Place| {
            let rows = state.rows.get(&place.group())?;
            if rows.iter().any(|row| row.item == place.item) {
                return None;
            }
            next_row(state.old.get(&place.group())?, rows, place.item)
        };
        if let Some(p) = closed {
            let same = nav.is_some_and(|nav| nav.window == p.place.window && nav.item == p.place.item);
            if p.modal || !clicked || same {
                let place = next(p.place).unwrap_or(p.place);
                return Some((place, p.ring, p.input && place.item == p.place.item));
            }
        }
        let place = nav?;
        if clicked { None } else { next(place).map(|row| (row, super::keys::steering(), false)) }
    });
    if let Some((place, ring, input)) = restore {
        give(place, ring, input);
    }
}

fn give(place: Place, ring: bool, input: bool) {
    // SAFETY: only re-focus a live window of this context, after its items
    // have been drawn. The saved ID, layer and focus scope came from it.
    unsafe {
        let w = sys::igFindWindowByID(place.window);
        if w.is_null() || !(*w).Active {
            return;
        }
        let g = sys::igGetCurrentContext();
        if (*g).NavWindow != w {
            sys::igFocusWindow(w, sys::ImGuiFocusRequestFlags_UnlessBelowModal);
        }
        if (*g).NavWindow != w {
            return;
        }
        sys::igSetNavID(place.item, place.layer, place.scope, place.rect);
        (*g).NavIdItemFlags = place.flags;
        if ring {
            super::keys::take();
            sys::igSetNavCursorVisible(true);
        }
        if input {
            // Focus the existing text field again on its next draw.
            (*g).NavNextActivateId = place.item;
            (*g).NavNextActivateFlags = sys::ImGuiActivateFlags_PreferInput | sys::ImGuiActivateFlags_TryToPreserveState;
        }
    }
    crate::perf::keep_drawing("keyboard focus");
}

/// Draw the focus stroke inside the hit area so it fits tight rows.
pub(crate) fn focus_ring(ui: &Ui) {
    focus_ring_ink(ui, crate::theme::ACCENT_BRIGHT);
}

/// [`focus_ring`] in `colour`: a primary button's is [`crate::theme::TEXT`], as the
/// accent on itself would vanish.
pub(crate) fn focus_ring_ink(ui: &Ui, colour: [f32; 4]) {
    crate::theme::paint().outline(ui.item_rect_min(), ui.item_rect_max(), crate::theme::ink(colour));
}

/// A primary button needs the same contrast for page keys and native navigation.
pub(crate) fn primary_key_ring(ui: &Ui) {
    focus_ring_ink(ui, crate::theme::PRIMARY_INK);
}

/// Let go of the text box that has the keyboard, so the keys that follow
/// are the page's, not the box's.
pub(crate) fn leave_text() {
    // SAFETY: on the UI thread; lets go of the active item this frame.
    unsafe { dear_imgui_rs::sys::igClearActiveID() };
}

/// Activate a text input as it is drawn, so the next frame's characters
/// go straight to the editor.
pub(crate) fn activate_text<T>(item: sys::ImGuiID, draw: impl FnOnce() -> T) -> T {
    // SAFETY: the next widget is this input in the current UI context.
    // Restore the frame's navigation request once the input has read it.
    let g = unsafe { sys::igGetCurrentContext() };
    let previous = unsafe { ((*g).NavActivateId, (*g).NavActivateFlags) };
    unsafe {
        (*g).NavActivateId = item;
        (*g).NavActivateFlags = sys::ImGuiActivateFlags_PreferInput;
    }
    let result = draw();
    unsafe { ((*g).NavActivateId, (*g).NavActivateFlags) = previous };
    result
}

/// A dialog's Enter target: the focus stroke on the button Enter runs
/// (`crate::ui::kit::popup_anchor::enter_pressed`), so the key's target is seen before it
/// is pressed.
pub(crate) fn enter_ring(ui: &Ui) {
    focus_ring(ui);
}

/// Keyboard navigation shows the same stroke on the focused control.
pub(crate) fn nav_ring(ui: &Ui) {
    if keyboard_focus(ui) {
        focus_ring(ui);
    }
}

/// A card focused by the page's own keys, as on Games.
pub(crate) fn card_key_ring(ui: &Ui) {
    focus_ring_ink(ui, crate::theme::ACCENT);
}

pub(crate) fn card_nav_ring(ui: &Ui) {
    if keyboard_focus(ui) {
        card_key_ring(ui);
    }
}

pub(crate) fn keyboard_focus(ui: &Ui) -> bool {
    // SAFETY: reads the current context's IO on the UI thread.
    let nav = unsafe { (*dear_imgui_rs::sys::igGetIO_Nil()).NavVisible };
    match super::touch::posed() {
        None => nav && ui.is_item_focused(),
        Some(p) => p == super::touch::Pose::Focused,
    }
}

thread_local! {
    /// The text field typed in whose edge its surround draws.
    static EDGED: std::cell::Cell<sys::ImGuiID> = const { std::cell::Cell::new(0) };
}

/// The last item is a text field in a box that shows the focus itself, as the
/// assistant's composer: [`active_field_ring`] draws no second edge in it.
pub(crate) fn edged_by_its_box(ui: &Ui) {
    if ui.is_item_active() {
        // SAFETY: reads the active widget in this UI thread's current frame.
        EDGED.set(unsafe { sys::igGetActiveID() });
    }
}

/// The focus stroke of the text field being typed in, in whichever window
/// holds it: every `input_text` gets the search box's outline
/// ([`focus_ring`]) for as long as it has the keys, steady between the
/// caret's blinks and painted inside its frame, so focus moves neither its
/// width nor its text. Call once after the frame's last window has ended
/// (`ui::Studio::frame`), as [`super::popup_anchor::paint_edges`].
pub(crate) fn active_field_ring() {
    use dear_imgui_rs::sys;
    // SAFETY: as `float_edges`: reads the UI thread's context after every
    // window of the frame has ended and appends to the live draw list of
    // the active field's window before the frame is rendered; the clip
    // push is popped in turn.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return;
        }
        let g = &*ctx;
        let w = g.ActiveIdWindow;
        // A text field has the keys: the active item is the one the text
        // state edits, and activating it made it the nav item, whose rect
        // (kept each frame) is its frame.
        if g.ActiveId == 0 || g.InputTextState.ID != g.ActiveId || g.NavId != g.ActiveId || EDGED.get() == g.ActiveId {
            return;
        }
        if w.is_null() || !(*w).Active || (*w).Hidden || (*w).DrawList.is_null() {
            return;
        }
        let layer = g.NavLayer.clamp(0, 1) as usize;
        let (r, off) = ((*w).NavRectRel[layer], (*w).DC.CursorStartPos);
        let a = [r.Min.x + off.x, r.Min.y + off.y];
        let b = [r.Max.x + off.x, r.Max.y + off.y];
        if b[0] <= a[0] || b[1] <= a[1] {
            return;
        }
        // The menu bar's layer lies outside the inner clip.
        let clip = if layer == 0 { (*w).InnerClipRect } else { (*w).OuterRectClipped };
        let dl = crate::theme::Paint((*w).DrawList);
        sys::ImDrawList_PushClipRect(dl.0, clip.Min, clip.Max, false);
        dl.outline(a, b, crate::theme::look_colour(crate::theme::ACCENT_BRIGHT));
        sys::ImDrawList_PopClipRect(dl.0);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::ui::kit::{keys, menu, row::Row};
    use dear_imgui_rs::{Condition, Key};

    #[test]
    fn menu_keys_open_beside_the_row_and_focus_returns_to_it_or_its_successor() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 360.0], 1.0) else { return };
        let frame = |h: &mut Headless, seed: bool, removed: bool| {
            let mut ids = [0; 2];
            let mut appeared = None;
            let mut focused = 0;
            h.draw(|ui| {
                crate::ui::kit::begin_frame(ui);
                ui.window("Menu focus harness").position([0.0; 2], Condition::Always).size([300.0, 320.0], Condition::Always).build(|| {
                    Row::new("first", "First").list().show(ui);
                    if !removed {
                        let second = Row::new("second", "Second").list().show(ui).at;
                        ids[0] = second.id;
                        if seed {
                            keys::take();
                            // SAFETY: gives the last item initial focus in the test window.
                            unsafe { sys::igSetFocusID(second.id, sys::igGetCurrentWindow()) };
                            ui.set_nav_cursor_visible(true);
                        }
                        if let Some(_menu) = menu::context(ui, "second", &second) {
                            menu::MenuRow::new("command", "Open it").show(ui);
                            appeared = Some((ui.window_pos()[1], second.max[1]));
                        }
                    }
                    ids[1] = Row::new("third", "Third").list().show(ui).at.id;
                });
                crate::ui::kit::end_frame(ui);
                focused = crate::ui::kit::touch::roll::focused();
            }).unwrap();
            (ids, appeared, focused)
        };
        h.mouse([500.0, 250.0], true);
        frame(&mut h, false, false);
        h.mouse([500.0, 250.0], false);
        let ([second, third], _, _) = frame(&mut h, true, false);
        frame(&mut h, false, false);
        for (key, shift) in [(Key::Menu, false), (Key::F10, true)] {
            h.hold(Key::ModShift, shift);
            h.hold(key, true);
            frame(&mut h, false, false);
            h.hold(key, false);
            h.hold(Key::ModShift, false);
            let (_, shown, _) = frame(&mut h, false, false);
            let (top, bottom) = shown.expect("the keyboard opens the menu");
            assert!((top - bottom - crate::ui::kit::popup_anchor::POPUP_GAP).abs() < 1.0);
            h.hold(Key::Escape, true);
            let (_, _, focused) = frame(&mut h, false, false);
            assert_eq!(focused, second, "Escape returns to the row");
            h.hold(Key::Escape, false);
            assert!(frame(&mut h, false, false).1.is_none());
        }
        assert_eq!(frame(&mut h, false, true).2, third, "the next row takes focus");
    }
}
