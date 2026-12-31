//! Menus and what floats: a menu's rows, the menu bar and its mnemonics,
//! a right-click menu, a popup's actions and its face.

use std::cell::Cell;

pub(crate) mod rich;

use dear_imgui_rs::{Key, MouseButton, PopupQueryFlags, StyleColor, Ui, WindowHoveredFlags, sys};

use super::button::{Button, Tone};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, fill_value, label, line, mid, text, tight, touch, within};
use crate::theme;
use crate::ui::kit::popup_anchor::{self, AnchoredPopup, Rect};

/// The popup's one point border, and [`END`] over its first row and under its
/// last.
pub(super) const POPUP_INSET: [f32; 2] = [1.0, 1.0 + END];
/// What the first row reaches up and the last row down ([`reaching`]), so the
/// pointer is on a row all the way to the border.
const END: f32 = 4.0;
const ICON_COLUMN: f32 = 20.0;
const LABEL_X: f32 = 4.0 + ICON_COLUMN + 8.0;
/// A group's rule has this much over it and under it.
const RULE_GAP: f32 = 5.0;
pub(super) const RULE_HEIGHT: f32 = 2.0 * RULE_GAP + 1.0;
const RULE_X: f32 = 28.0;
const RULE_COLOUR: [f32; 4] = t::RULE_COLOUR;
const TRAIL_GAP: f32 = 8.0 + 24.0;
const MORE_SIZE: f32 = 12.0;
const HEAD_H: f32 = 20.0;
const HEAD_TRACKING: f32 = 0.01 * theme::FONT_SIZE;
const LEAST_W: f32 = 160.0;

/// Words with their mnemonic marked: `&File` is File, opened by F.
/// Answers the words, the letter's place in them and the letter.
fn mnemonic(words: &str) -> (String, Option<(usize, char)>) {
    for (at, _) in words.match_indices('&') {
        if let Some(c) = words[at + 1..].chars().next().filter(char::is_ascii_alphanumeric) {
            let plain = format!("{}{}", &words[..at], &words[at + 1..]);
            return (plain, Some((at, c.to_ascii_lowercase())));
        }
    }
    (words.to_owned(), None)
}

/// Draw `words` with the letter at `under` underlined.
fn words_at(ui: &Ui, dl: &theme::Paint, [x, y]: [f32; 2], h: f32, ink: [f32; 4], words: &str, under: Option<usize>) {
    text(ui, dl, x, y, h, f32::MAX, ink, words);
    let Some(at) = under else { return };
    let Some(letter) = words[at..].chars().next() else { return };
    let from = x + ui.calc_text_size(&words[..at])[0];
    let to = from + ui.calc_text_size(&words[at..at + letter.len_utf8()])[0];
    let foot = crate::ui::kit::words::text_top(ui, y, h) + theme::FONT_SIZE + 1.0;
    fill(dl, [from.round(), foot.round()], [to.round(), foot.round() + 1.0], ink);
}

#[derive(Clone, Copy)]
struct Press {
    popup: u32,
    from: [f32; 2],
    dragged: bool,
}

impl Press {
    fn moved(self, to: [f32; 2]) -> bool {
        self.dragged || (to[0] - self.from[0]).hypot(to[1] - self.from[1]) >= 3.0
    }
}

/// The letters typed in an open list go to a name: from the row that has the
/// ring on, and round from the first.
#[derive(Default)]
struct Jump {
    frame: usize,
    /// The row that has the ring as the frame begins.
    ring: u32,
    passed: bool,
    landed: bool,
    settled: bool,
}

impl Jump {
    /// Whether the ring goes to the row `id`, the next one drawn, which `fits`
    /// the letters. One letter goes on to the next name, `more` stay on a
    /// name that still fits.
    fn row(&mut self, id: u32, fits: bool, more: bool) -> bool {
        let here = id == self.ring;
        let after = self.passed || (here && more);
        self.passed |= here;
        if !fits || self.settled || (!after && self.landed) {
            return false;
        }
        self.settled = after;
        self.landed = true;
        true
    }
}

thread_local! {
    static JUMP: std::cell::RefCell<Jump> = const { std::cell::RefCell::new(Jump { frame: 0, ring: 0, passed: false, landed: false, settled: false }) };
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
    /// A row was picked this frame: every menu over it closes too.
    static PICKED: Cell<bool> = const { Cell::new(false) };
    /// The focused submenu row seen last frame owns Right.
    static SUBMENU_FOCUS: Cell<Option<(usize, u32)>> = const { Cell::new(None) };
    /// The popup that is a drop-down's list: its rows are [`size::PICK_ROW`].
    static LIST: Cell<u32> = const { Cell::new(0) };
    /// The kit's page draws one ([`list_face`]).
    static SHOWN_LIST: Cell<bool> = const { Cell::new(false) };
    /// Give a pointer moving into a child time to cross the parent.
    static AIM: Cell<Option<(u32, f64)>> = const { Cell::new(None) };
}

fn start_press(ui: &Ui, popup: u32) {
    PRESS.set(Some(Press { popup, from: ui.io().mouse_pos(), dragged: false }));
}

/// The popup currently drawing and whether it is part of the press's
/// menu. The menu may itself be open inside a dialog or another popup.
fn popup_press(ui: &Ui) -> (Option<u32>, Option<Press>) {
    // SAFETY: reads the current context's begun popup stack during this frame.
    unsafe {
        let stack = &(*sys::igGetCurrentContext()).BeginPopupStack;
        if stack.Size == 0 {
            return (None, None);
        }
        let stack = std::slice::from_raw_parts(stack.Data, stack.Size as usize);
        let press = PRESS.get().filter(|p| stack.iter().any(|entry| entry.PopupId == p.popup) && ui.is_mouse_pos_valid());
        (stack.last().map(|p| p.PopupId), press)
    }
}

/// Open a list under the last item. The caller passes whether the press
/// that opened it is still down.
pub(crate) fn open_below(ui: &Ui, id: &str, held: bool) {
    crate::ui::kit::popup_anchor::open_popup_below(ui, id);
    if held {
        start_press(ui, ui.get_id(id).raw());
    }
}

/// The popup `id` is a drop-down's list, not a menu.
pub(super) fn is_list(ui: &Ui, id: &str) {
    LIST.set(ui.get_id(id).raw());
}

/// How far a row reaches past itself on each side of an axis: to `inner`, the
/// inside of the popup's border, across the popup's own inset `pad` and no
/// further. A row that is not beside the inset reaches nowhere.
fn reach(inner: [f32; 2], pad: f32, row: [f32; 2]) -> [f32; 2] {
    [row[0] - inner[0], inner[1] - row[1]].map(|gap| if gap >= 0.5 && gap <= pad + 0.5 { gap } else { 0.0 })
}

/// A row of a menu or a list, `size` at the cursor. In a popup its hit box and
/// its highlight run from border to border, over the first row and under the
/// last too, so no strip inside the border belongs to nothing. `draw` makes
/// the item at the size it is given. Answers it and the row's own box, where
/// its words go; the menu is as large as those boxes make it.
fn reaching(ui: &Ui, size: [f32; 2], draw: impl FnOnce([f32; 2]) -> Touch) -> (Touch, Rect) {
    let a = ui.cursor_screen_pos();
    let b = [a[0] + size[0], a[1] + size[1]];
    // SAFETY: reads the window being drawn on the UI thread's context.
    let [across, down] = unsafe {
        let w = &*sys::igGetCurrentWindow();
        let popup = w.Flags & sys::ImGuiWindowFlags_Popup != 0;
        let child = w.Flags & sys::ImGuiWindowFlags_ChildWindow != 0;
        let edge = w.WindowBorderSize;
        let (p, s) = (w.Pos, w.Size);
        let mut down = [f32::INFINITY, f32::NEG_INFINITY];
        if child {
            down[0] = w.DC.CursorStartPos.y;
        }
        if popup && !child && (w.DC.CursorStartPos.y - a[1]).abs() < 0.5 {
            // Its own place while the list scrolls, not the window's.
            down[0] = a[1] - (w.WindowPadding.y - edge).max(0.0);
        }
        // A list that scrolls ends at its last row only at its foot.
        if (popup || child) && w.Scroll.y >= w.ScrollMax.y - 0.5 {
            down[1] = p.y + s.y - edge;
        }
        let across = if popup && !child { [p.x + edge, p.x + s.x - edge] } else { [f32::INFINITY, f32::NEG_INFINITY] };
        let pad = if child { [0.0, END] } else { [w.WindowPadding.x - edge, w.WindowPadding.y - edge] };
        [reach(across, pad[0], [a[0], b[0]]), reach(down, pad[1], [a[1], b[1]])]
    };
    let on = within(b, || {
        ui.set_cursor_screen_pos([a[0] - across[0], a[1] - down[0]]);
        tight(ui, || draw([across[0] + size[0] + across[1], down[0] + size[1] + down[1]]))
    });
    // What comes after it, under it or on its line, goes by the row itself.
    ui.set_cursor_screen_pos([a[0], b[1]]);
    // SAFETY: as above; the line just ended is the row's.
    unsafe {
        let dc = &mut (*sys::igGetCurrentWindow()).DC;
        (dc.CursorPosPrevLine.x, dc.CursorPosPrevLine.y) = (b[0], a[1]);
        dc.PrevLineSize.y = size[1];
    }
    (on, Rect { min: a, max: b })
}

/// The rows of a menu or a list in a part of it that scrolls, `size` at the
/// cursor. It takes the strip over it when it is the first thing in the popup
/// and the one under it when it is the `last`.
pub(crate) fn scroll_rows(ui: &Ui, id: &str, [w, h]: [f32; 2], last: bool, rows: impl FnOnce()) {
    let [x, y] = ui.cursor_screen_pos();
    // SAFETY: reads the window being drawn on the UI thread's context.
    let first = unsafe {
        let window = &*sys::igGetCurrentWindow();
        window.Flags & sys::ImGuiWindowFlags_Popup != 0 && (window.DC.CursorStartPos.y - y).abs() < 0.5
    };
    let [up, down] = [first, last].map(|edge| if edge { END } else { 0.0 });
    within([x + w, y + h], || {
        ui.set_cursor_screen_pos([x, y - up]);
        tight(ui, || {
            super::touch::scroll(ui, id, [w, up + h + down], || {
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x, y + up]);
                rows();
            });
        });
    });
    ui.set_cursor_screen_pos([x, y + h]);
}

/// The press ends with the frame its button is let go in.
pub(super) fn end(ui: &Ui) {
    PICKED.set(false);
    if ui.is_mouse_down(MouseButton::Left) {
        if let Some(mut press) = PRESS.get().filter(|_| ui.is_mouse_pos_valid()) {
            press.dragged = press.moved(ui.io().mouse_pos());
            PRESS.set(Some(press));
        }
    } else {
        PRESS.set(None);
    }
}

const MENU_HOVER: WindowHoveredFlags = WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_POPUP.union(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM);

fn menu_hovered(ui: &Ui) -> bool {
    ui.is_window_hovered_with_flags(MENU_HOVER)
}

/// Close the popup immediately above this window's level.
fn close_popup_here(_ui: &Ui) {
    // SAFETY: the currently begun popup count indexes the next open level.
    unsafe {
        let ctx = &*sys::igGetCurrentContext();
        let depth = ctx.BeginPopupStack.Size;
        if depth < ctx.OpenPopupStack.Size {
            sys::igClosePopupToLevel(depth, true);
        }
    }
}

/// The list `id`, while it is open, under the part that opened it.
pub(crate) fn popup<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    popup_anchor::place_next_popup(ui, id);
    begin_popup(ui, id)
}

/// A searchable menu anchored to a field. Its width is limited to the
/// window and its height is limited to the room beside the field.
pub(crate) fn field_popup<'ui>(ui: &'ui Ui, id: &str, anchor: Rect, width: f32) -> Option<AnchoredPopup<'ui>> {
    if !ui.is_popup_open(id) {
        return None;
    }
    let width = width.min((ui.io().display_size()[0] - 2.0 * space::EDGE).max(1.0));
    // SAFETY: places the next popup in the current UI frame.
    unsafe {
        sys::igSetNextWindowSizeConstraints(
            sys::ImVec2_c { x: width, y: 0.0 },
            sys::ImVec2_c { x: width, y: f32::MAX },
            None,
            std::ptr::null_mut(),
        );
    }
    popup_anchor::place_next_popup_against(ui, id, anchor);
    begin_popup(ui, id)
}

/// [`popup`] around a small form, whose fields stand clear of its border.
pub(crate) fn form_popup<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    popup_anchor::place_next_popup(ui, id);
    begin_popup_inset(ui, id, [space::edge() + 1.0; 2])
}

fn begin_popup<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    begin_popup_inset(ui, id, POPUP_INSET)
}

fn begin_popup_inset<'ui>(ui: &'ui Ui, id: &str, inset: [f32; 2]) -> Option<AnchoredPopup<'ui>> {
    let _look = theme::Around::default()
        .colour(StyleColor::PopupBg, t::POPUP)
        .colour(StyleColor::Border, t::LINE)
        .pair(sys::ImGuiStyleVar_WindowPadding, inset)
        .one(sys::ImGuiStyleVar_PopupRounding, 0.0)
        .one(sys::ImGuiStyleVar_PopupBorderSize, 1.0);
    popup_anchor::begin_placed(ui, id)
}

/// [`begin_popup`] for a menu of the bar. Dear ImGui keeps a popup back for one
/// frame to measure it; one that was up before is drawn at the size it had,
/// so going along the bar never leaves a frame with no menu.
fn begin_bar_popup<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    let known = ui.is_popup_open(id).then(|| popup_anchor::known_size(ui, id)).flatten();
    if let Some([x, y]) = known {
        // SAFETY: sets the next window's size on the UI thread's context.
        unsafe { sys::igSetNextWindowSize(sys::ImVec2_c { x, y }, sys::ImGuiCond_Appearing) };
    }
    let popup = begin_popup(ui, id)?;
    if known.is_some() {
        // SAFETY: the popup just begun is the current window; its rows are
        // laid out in a hidden frame like in any other.
        unsafe {
            let w = &mut *sys::igGetCurrentWindow();
            w.HiddenFramesCannotSkipItems = 0;
            w.Hidden = w.HiddenFramesCanSkipItems > 0 || w.HiddenFramesForRenderOnly > 0;
        }
    }
    Some(popup)
}

/// The menu `id` at the pointer, for a part that says itself what was
/// pressed: open it with [`open_here`] in the frame of the press, and call
/// this every frame after. Its rows are [`MenuRow`]s.
pub(crate) fn here<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    if !ui.is_popup_open(id) {
        return None;
    }
    begin_popup(ui, id)
}

pub(crate) fn open_here(ui: &Ui, id: &str) {
    popup_anchor::forget(ui, id);
    ui.open_popup(id);
}

/// A context menu for a custom canvas item, or at the pointer over its background.
pub(crate) fn open_at(ui: &Ui, id: &str, anchor: Option<Rect>) {
    if let Some(rect) = anchor {
        popup_anchor::open_popup_from(ui, id, rect);
    } else {
        open_here(ui, id);
    }
}

/// What floats over a place of the page while it is open ([`open_here`]): at
/// `at`, `width` wide. A field over the words it changes.
pub(crate) fn over<'ui>(ui: &'ui Ui, id: &str, at: [f32; 2], width: f32) -> Option<AnchoredPopup<'ui>> {
    if !ui.is_popup_open(id) {
        return None;
    }
    let screen = ui.io().display_size();
    crate::ui::kit::popup_anchor::next_popup_size([width, 0.0], [width, screen[1]]);
    crate::ui::kit::popup_anchor::next_popup_at([at[0].min(screen[0] - width).max(0.0), at[1].max(0.0)], ui);
    begin_popup(ui, id)
}

/// The right-click menu of the part just drawn (the menu key and Shift+F10
/// open it while the part has the ring). It opens at the pointer
/// ([`popup_anchor::asked_at`]). Its rows are [`MenuRow`]s.
pub(crate) fn context<'ui>(ui: &'ui Ui, id: &str, on: &super::touch::Touch) -> Option<AnchoredPopup<'ui>> {
    context_at(ui, id, on.rect(), on.asks_menu(ui))
}

/// A context menu for a sub-item whose containing control owns the keys.
pub(crate) fn context_at<'ui>(ui: &'ui Ui, id: &str, rect: Rect, asked: bool) -> Option<AnchoredPopup<'ui>> {
    let list = format!("##{id}-context");
    if asked {
        popup_anchor::open_popup_from(ui, &list, popup_anchor::asked_at(ui, rect));
    }
    popup_anchor::place_next_popup(ui, &list);
    begin_popup(ui, &list)
}

/// One command in a menu.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MenuRow<'a> {
    id: &'a str,
    label: Option<&'a str>,
    words: &'a str,
    does: &'a str,
    icon: Option<Icon>,
    mark: Option<(super::weapon_mark::Mark, [f32; 2])>,
    key: Bound,
    note: &'a str,
    checked: bool,
    picked: bool,
    lit: bool,
    danger: bool,
    more: bool,
    stay: bool,
    off: Option<&'a str>,
}

impl<'a> MenuRow<'a> {
    /// `words` may mark a mnemonic: `&Open`.
    pub(crate) fn new(id: &'a str, words: &'a str) -> Self {
        Self { id, words, ..Self::default() }
    }

    /// An option with an existing Dear ImGui label, including its ID.
    pub(crate) fn from_label(label: &'a str) -> Self {
        let words = label.split("##").next().unwrap_or(label);
        Self { label: Some(label), ..Self::new(label, words) }
    }

    /// What it does, in one sentence.
    pub(crate) fn does(mut self, does: &'a str) -> Self {
        self.does = does;
        self
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Its place for the picture of a weapon, in the rows of a searched
    /// list. Every row of the list has one, so the names line up.
    pub(crate) fn weapon(mut self, mark: super::weapon_mark::Mark) -> Self {
        self.mark = Some((mark, super::weapon_mark::SLOT));
        self
    }

    /// The icon of a tag's class, or the game's own glyph of the item it is.
    pub(crate) fn tag(mut self, group: map::FourCC, path: &str) -> Self {
        let mark = super::weapon_mark::of(&tags::defs::fourcc_text(group), path);
        self.mark = mark.map(|mark| (mark, super::weapon_mark::NARROW));
        self.icon(crate::ui::tags::class::icon(group))
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    /// A few words at its end, where one with a key has that.
    pub(crate) fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    /// A switch that is on: the menu stays open when it is pressed.
    pub(crate) fn check(mut self, on: bool) -> Self {
        (self.checked, self.stay) = (on, true);
        self
    }

    /// What it does shows in this menu, which stays open when it is pressed.
    pub(crate) fn stays(mut self) -> Self {
        self.stay = true;
        self
    }

    /// A command that is on: the menu closes when it is picked.
    pub(crate) fn mark(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }

    /// The choice in effect, of a list of them.
    pub(crate) fn radio(mut self, on: bool) -> Self {
        self.picked = on;
        self
    }

    /// Lit though the pointer is not on it: the arrows of a search are.
    pub(super) fn pointed(mut self, on: bool) -> Self {
        self.lit = on;
        self
    }

    pub(crate) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// It opens a menu of its own.
    pub(crate) fn more(mut self) -> Self {
        (self.more, self.stay) = (true, true);
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Whether it was picked. A pick closes the menu.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        self.show_row(ui).1
    }

    fn show_row(&self, ui: &Ui) -> (Touch, bool) {
        let (words, letter) = if self.label.is_some() {
            (self.words.to_owned(), None)
        } else {
            mnemonic(self.words)
        };
        let _paint = crate::paint_probe::role("menu-item");
        let chord = if self.note.is_empty() { self.key.chord() } else { self.note.into() };
        let chord_w = ui.calc_text_size(&chord)[0];
        let more = if self.more { MORE_SIZE } else { 0.0 };
        let natural = LABEL_X + ui.calc_text_size(&words)[0] + TRAIL_GAP + chord_w + more + space::word();
        // Search pickers put menu choices in a fixed-width scrolling child.
        // Ordinary menus still measure themselves from the full command.
        // SAFETY: this menu is drawn in the current window of the UI frame.
        let picker = unsafe {
            let flags = (*sys::igGetCurrentWindow()).Flags;
            flags & sys::ImGuiWindowFlags_ChildWindow != 0 && flags & sys::ImGuiWindowFlags_ChildMenu == 0
        };
        let list = LIST.get() != 0 && popup_press(ui).0 == Some(LIST.get());
        let height = if list || SHOWN_LIST.get() { size::PICK_ROW } else if picker { size::dialog_row() } else { size::MENU_ROW };
        let available = ui.content_region_avail()[0];
        let w = if picker { available.max(1.0) } else { natural.max(available).max(LEAST_W).ceil() };
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let disabled = crate::ui::kit::touch::disabled::off_now().is_some();
        let tip = Tip::new(&words, self.does).key(self.key).note(self.note).row();
        let item = self.label.map_or_else(|| std::borrow::Cow::Owned(label(&words, &format!("menu-{}", self.id))), std::borrow::Cow::Borrowed);
        let (on, body) = reaching(ui, [w, height], |size| touch(ui, &item, size, &tip));
        super::focus::row(ui);
        if list && self.picked && !picker && ui.is_window_appearing() {
            // The keys begin at the choice in effect, and it is in sight.
            ui.set_item_default_focus();
            ui.set_scroll_here_y(0.5);
        }
        if list && !picker && !disabled && ui.is_window_focused() && let Some(typed) = super::keys::typing(ui) {
            let lands = JUMP.with_borrow_mut(|jump| {
                if jump.frame != ui.frame_count() {
                    *jump = Jump { frame: ui.frame_count(), ring: super::focus::holder(), ..Jump::default() };
                }
                jump.row(on.id, words.to_lowercase().starts_with(&typed), typed.chars().count() > 1)
            });
            if lands {
                super::focus::land(ui, on.id);
            }
        }
        drop(off);
        let (popup, press) = popup_press(ui);
        if !disabled
            && on.pressed
            && press.is_none()
            && let Some(popup) = popup
        {
            start_press(ui, popup);
        }
        let drag_over = press.is_some_and(|p| p.moved(ui.io().mouse_pos())) && menu_hovered(ui) && ui.is_mouse_hovering_rect(on.min, on.max);
        let over = on.hovered || drag_over;
        let dl = theme::paint();
        let lit = !disabled && ((on.held && (over || on.focused)) || (drag_over && ui.is_mouse_down(MouseButton::Left)));
        let hover = !disabled && (over || self.lit || on.focused);
        // At once, on and off: a menu under a moving pointer has one row lit.
        if lit || hover {
            fill_value(&dl, on.min, on.max, theme::look_colour(if lit { t::ACCENT } else { t::MENU_HOVER }));
        }
        let [left, y] = body.min;
        let marked = self.checked || self.picked;
        let mut grid = picker.then(|| super::row::RowGrid::new(ui, left, w, 0, more));
        if let (Some(grid), Some((_, slot))) = (&mut grid, self.mark) {
            grid.name += slot[0] - size::ICON;
        }
        let icon_alpha = if disabled { 0.35 } else { 1.0 };
        let mark_x = grid.map_or(left + 4.0 + (ICON_COLUMN - size::ICON) * 0.5, |g| g.icon);
        if let (Some(icon), Some((mark, slot)), true) = (self.icon, self.mark, picker) {
            let at = [mark_x, mid(y, height, slot[1])];
            if marked {
                let mut edge = t::LINK;
                edge[3] = icon_alpha;
                line(&dl, [at[0] - 2.0, at[1] - 2.0], [at[0] + slot[0] + 2.0, at[1] + slot[1] + 2.0], edge);
            }
            super::weapon_mark::draw(ui, mark, icon, at, slot, icon_alpha, lit);
        } else if let Some(icon) = self.icon {
            let at = [mark_x, mid(y, height, size::ICON)];
            if marked {
                let mut edge = t::LINK;
                edge[3] = icon_alpha;
                line(&dl, [at[0] - 2.0, at[1] - 2.0], [at[0] + 18.0, at[1] + 18.0], edge);
            }
            icon::on_face(ui, icon, at, size::ICON, icon_alpha, lit);
        }
        let ink = if disabled {
            t::DISABLED
        } else if lit {
            t::ON_SELECTED
        } else if self.danger {
            t::ERROR
        } else {
            t::TEXT
        };
        if marked && self.icon.is_none() {
            let at = [mark_x + (size::ICON - size::CHECK) * 0.5, mid(y, height, size::CHECK)];
            super::field::tick_mark(&dl, at, ink);
        }
        let underline = (ui.io().key_alt() || super::keys::labels() || on.focused || (ui.is_window_focused() && super::keys::steering())).then(|| letter.map(|(at, _)| at)).flatten();
        let dim = if lit {
            t::ON_SELECTED
        } else if hover {
            t::LABEL
        } else {
            t::DIM
        };
        let right = if let Some(grid) = grid {
            super::audit::row(ui, self.id, grid, y, height);
            super::audit::list_row(&words, [left, y, body.max[0], body.max[1]], grid, false, self.icon.is_some() || marked);
            let fit = grid.fit(ui, &words, &chord);
            let name = super::words::fit_key(ui, &words, fit.room);
            words_at(ui, &dl, [grid.name, y], height, ink, &name, underline.filter(|_| name == words));
            text(ui, &dl, fit.x, y, height, fit.width, dim, fit.value);
            grid.action
        } else {
            words_at(ui, &dl, [left + LABEL_X, y], height, ink, &words, underline);
            let right = body.max[0] - space::word() - more;
            text(ui, &dl, right - chord_w, y, height, chord_w + 1.0, dim, &chord);
            right
        };
        super::keys::wrote(&chord);
        if self.more {
            icon::on_face(ui, Icon::Closed, [right, mid(y, height, more)], more, icon_alpha, lit);
        }
        on.ring(ui, &dl, lit);
        let typed = letter.is_some_and(|(_, c)| ui.is_window_focused() && super::keys::letter(ui) == Some(c));
        let released = drag_over && ui.is_mouse_released(MouseButton::Left);
        let picked = !disabled && crate::ui::kit::touch::posed().is_none() && !PICKED.get() && (on.clicked || typed || released);
        if picked {
            if typed {
                super::keys::take();
            }
            if released && !self.more {
                PRESS.set(None);
            }
            if !self.stay {
                PICKED.set(true);
                ui.close_current_popup();
            }
        }
        (on, picked)
    }
}

/// A row with a menu of its own beside it, drawn by `rows`. The pointer
/// over it, a press, or Right while it has the ring opens it. Left, or
/// the pointer over another row, closes it, and a pick in it closes every
/// menu it came from.
pub(crate) fn sub(ui: &Ui, id: &str, words: &str, does: &str, off: Option<&str>, rows: impl FnOnce()) {
    sub_with_icon(ui, id, words, does, off, None, rows);
}

/// A submenu row with a command icon in the same column as regular rows.
pub(crate) fn sub_with_icon(ui: &Ui, id: &str, words: &str, does: &str, off: Option<&str>, icon: Option<Icon>, rows: impl FnOnce()) {
    let list = format!("##{id}-sub");
    let popup = ui.get_id(&list).raw();
    let open = ui.is_popup_open(&list);
    let enabled = off.is_none() && crate::ui::kit::touch::disabled::off_now().is_none();
    let top = ui.cursor_screen_pos()[1];
    let (on, hit) = MenuRow { lit: open, icon, ..MenuRow::new(id, words).does(does).off(off).more() }.show_row(ui);
    // The first and last row reach to the border; the menu opens level with
    // the row's own top.
    let row = Rect { min: on.min, max: on.max };
    let level = Rect { min: [on.min[0], top], max: on.max };
    if crate::ui::kit::touch::posed().is_some() {
        return;
    }
    if !enabled {
        if open {
            close_popup_here(ui);
        }
        return;
    }
    if on.focused {
        SUBMENU_FOCUS.set(Some((ui.frame_count(), on.id)));
    }
    let child = submenu_window(ui);
    let aiming = child.is_some_and(|child| !child.hidden && submenu_aim(ui, child));
    let recently_aimed = child.is_some_and(|child| AIM.get().is_some_and(|(id, _)| id == child.id));
    let on_parent = menu_hovered(ui) && (!super::keys::steering() || ui.io().mouse_delta() != [0.0; 2] || recently_aimed);
    let pointed = on_parent && ui.is_mouse_hovering_rect(row.min, row.max);
    if open && on_parent && !pointed && !aiming {
        close_popup_here(ui);
        return;
    }
    let right = on.key(ui, Key::RightArrow);
    if !open && (hit || right || (pointed && !aiming)) {
        ui.open_popup(&list);
        AIM.set(None);
        if right {
            super::keys::take();
            ui.set_nav_cursor_visible(true);
        }
    }
    if !ui.is_popup_open(&list) {
        return;
    }
    let screen = ui.io().display_size();
    let measured = child.filter(|child| child.id == popup).map(|child| child.size);
    let at = submenu_position(level, measured.unwrap_or([LEAST_W, 0.0]), screen);
    crate::ui::kit::popup_anchor::next_popup_size([0.0; 2], screen);
    popup_anchor::next_at(at);
    if let Some(_menu) = begin_popup(ui, &list) {
        let back = ui.is_window_focused() && ui.is_key_pressed(Key::LeftArrow);
        rows();
        if back {
            ui.close_current_popup();
        }
    }
    if PICKED.get() {
        ui.close_current_popup();
    }
}

fn submenu_position(row: Rect, size: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
    // The row stops one point inside its popup's border.
    let left = row.min[0] - POPUP_INSET[0];
    let right = row.max[0] + POPUP_INSET[0];
    let wide = size[0].min(screen[0]);
    let x = if right + wide <= screen[0] || screen[0] - right >= left { right } else { left - wide };
    let y = row.min[1] - POPUP_INSET[1];
    [x.clamp(0.0, screen[0] - wide), y.clamp(0.0, (screen[1] - size[1]).max(0.0))]
}

#[derive(Clone, Copy)]
struct Child {
    id: u32,
    rect: Rect,
    size: [f32; 2],
    hidden: bool,
}

/// The child opened by the menu currently drawing, including a sibling
/// whose row has yet to be submitted this frame.
fn submenu_window(_ui: &Ui) -> Option<Child> {
    // SAFETY: reads the open-popup stack and its live child window.
    unsafe {
        let ctx = &*sys::igGetCurrentContext();
        let depth = ctx.BeginPopupStack.Size;
        if ctx.OpenPopupStack.Size <= depth {
            return None;
        }
        let pop = &*ctx.OpenPopupStack.Data.add(depth as usize);
        let w = pop.Window.as_ref()?;
        if w.ParentWindowInBeginStack != ctx.CurrentWindow {
            return None;
        }
        let p = w.Pos;
        let s = w.Size;
        let c = w.ContentSizeIdeal;
        Some(Child {
            id: pop.PopupId,
            rect: Rect { min: [p.x, p.y], max: [p.x + s.x, p.y + s.y] },
            size: [s.x.max(c.x + 2.0 * POPUP_INSET[0]), s.y.max(c.y + 2.0 * POPUP_INSET[1])],
            hidden: w.Hidden,
        })
    }
}

/// A pointer advancing inside the triangle from its previous position
/// to the child's near edge is heading to that child.
fn towards_submenu(from: [f32; 2], at: [f32; 2], child: Rect, right: bool) -> bool {
    let edge = if right { child.min[0] } else { child.max[0] };
    let run = edge - from[0];
    if run == 0.0 || (run > 0.0) != right {
        return false;
    }
    let progress = (at[0] - from[0]) / run;
    if !(0.0 < progress && progress <= 1.0) {
        return false;
    }
    let slope = (at[1] - from[1]) / progress;
    let slack = (run.abs() * 0.3).clamp(6.0, 30.0);
    (child.min[1] - from[1] - slack..=child.max[1] - from[1] + slack).contains(&slope)
}

fn submenu_aim(ui: &Ui, child: Child) -> bool {
    if !menu_hovered(ui) || !ui.is_mouse_pos_valid() {
        return false;
    }
    let at = ui.io().mouse_pos();
    let [dx, dy] = ui.io().mouse_delta();
    if [dx, dy] != [0.0, 0.0] {
        let right = child.rect.min[0] > ui.window_pos()[0];
        let aiming = towards_submenu([at[0] - dx, at[1] - dy], at, child.rect, right);
        AIM.set(aiming.then_some((child.id, ui.time() + 0.3)));
    }
    let keeping = AIM.get().is_some_and(|(id, until)| id == child.id && ui.time() < until);
    if keeping {
        crate::perf::keep_drawing("submenu aim");
    }
    keeping
}

/// A line between groups of rows.
pub(crate) fn rule(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(LEAST_W);
    fill(&theme::paint(), [x + RULE_X, y + RULE_GAP], [x + w, y + RULE_GAP + 1.0], RULE_COLOUR);
    tight(ui, || ui.dummy([1.0, RULE_HEIGHT]));
}

/// A group's name over its rows.
pub(crate) fn group(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = text(ui, &theme::paint(), x + space::word(), y, size::MENU_ROW, f32::MAX, t::DIM, words);
    tight(ui, || ui.dummy([w + 2.0 * space::word(), size::MENU_ROW]));
}

/// The menu bar: `heads` with their mnemonics marked (`&File`), drawn in
/// capitals. Option and the letter, or F10 and the arrows, open one;
/// while one is open, pointing at another opens that. `ask` opens one
/// from outside. `rows` draws the open menu's rows.
pub(crate) fn bar(ui: &Ui, id: &str, heads: &[&str], ask: Option<usize>, rows: impl FnMut(&Ui, usize)) {
    bar_with_labels(ui, id, heads, ask, false, rows);
}

/// The viewport's menu bar. It reserves its height in the viewport's
/// work area. Each heading keeps its existing label as its item ID.
pub(crate) fn viewport_bar(ui: &Ui, id: &str, heads: &[&str], rows: impl FnMut(&Ui, usize)) {
    let pad = ((size::MENU_BAR - ui.text_line_height()) * 0.5).max(0.0);
    let look = theme::Around::default().pair(sys::ImGuiStyleVar_FramePadding, [space::FIELD, pad]);
    let window = ui.begin_main_menu_bar();
    drop(look);
    let Some(_window) = window else { return };
    super::bar::top(ui, super::bar::Top::Menu, ui.window_size()[0]);
    bar_with_labels(ui, id, heads, None, true, rows);
}

pub(crate) fn heads_fit(ui: &Ui, width: f32, heads: &[&str]) -> bool {
    let headings: f32 = heads.iter().map(|head| head_width(ui, &mnemonic(&head.to_uppercase()).0)).sum();
    headings + 2.0 * space::FIELD <= width
}

/// Not rounded: ten headings would drift a point each.
fn head_width(ui: &Ui, words: &str) -> f32 {
    ui.calc_text_size(words)[0] + words.chars().count() as f32 * HEAD_TRACKING + 2.0 * space::word()
}

fn bar_with_labels(
    ui: &Ui,
    id: &str,
    heads: &[&str],
    ask: Option<usize>,
    heading_is_id: bool,
    mut rows: impl FnMut(&Ui, usize),
) {
    let list = |n: usize| format!("##{id}-{n}");
    let open = (0..heads.len()).find(|n| ui.is_popup_open(list(*n)));
    let pointer = menu_hovered(ui);
    let pressed = pointer && ui.is_mouse_clicked(MouseButton::Left);
    let moved = pointer && ui.io().mouse_delta() != [0.0, 0.0];
    let mut hot = None;
    let mut chosen = None;
    let mut focused = None;
    let mut labels = Vec::with_capacity(heads.len());
    for (n, head) in heads.iter().enumerate() {
        let (words, letter) = mnemonic(&head.to_uppercase());
        if n > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let w = head_width(ui, &words);
        let item = if heading_is_id { mnemonic(head).0 } else { label(&words, &format!("{id}-head-{n}")) };
        let on = touch(ui, &item, [w, size::MENU_BAR], &Tip::new(&words, "Opens its menu"));
        if (pressed || moved) && ui.is_mouse_hovering_rect(on.min, on.max) {
            hot = Some(n);
        }
        if on.focused {
            focused = Some(n);
            if on.clicked || on.key(ui, Key::DownArrow) {
                chosen = Some(n);
            }
        }
        labels.push((words, letter, on));
    }

    let io = ui.io();
    let plain = !io.key_shift() && !io.key_ctrl() && !io.key_super() && !io.key_alt() && !io.want_text_input();
    let accepts_keys = open.is_some() || !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
    let alt = io.key_alt() && !io.key_shift() && !io.key_ctrl() && !io.key_super();
    let match_key = |c| labels.iter().position(|(_, letter, _)| letter.is_some_and(|(_, l)| l == c));
    if accepts_keys && crate::ui::kit::touch::posed().is_none() {
        if alt {
            chosen = chosen.or_else(|| super::keys::option_letter(ui).and_then(match_key));
        } else if plain {
            if open.is_none() && ui.is_key_pressed_with_repeat(Key::F10, false) && !heads.is_empty() {
                chosen = focused.or(Some(0));
            } else if open.is_none() && focused.is_some() {
                chosen = chosen.or_else(|| super::keys::letter(ui).and_then(match_key));
            }
            if let Some(n) = open {
                let step = i32::from(ui.is_key_pressed(Key::RightArrow)) - i32::from(ui.is_key_pressed(Key::LeftArrow));
                if step != 0 && !submenu_owns_arrow(ui, ui.get_id(&list(n)).raw(), step) {
                    chosen = Some(step_head(n, step, heads.len()));
                }
            }
        }
    }

    // Decide the active head after laying out every label. No earlier
    // sibling's popup can see a press intended for one later in the bar.
    let mut active = open;
    let mut next = ask.filter(|n| *n < heads.len()).or(chosen);
    if crate::ui::kit::touch::posed().is_none() {
        if let Some(n) = hot.filter(|_| pressed || open.is_some()) {
            if pressed && open == Some(n) {
                close_popup_here(ui);
                PRESS.set(None);
                active = None;
                next = None;
            } else if open != Some(n) {
                next = Some(n);
            }
        }
    }
    if let Some(n) = next.filter(|n| Some(*n) != active) {
        let old = active.map(|n| ui.get_id(&list(n)).raw());
        let target = list(n);
        ui.open_popup(&target);
        active = Some(n);
        let popup = ui.get_id(&target).raw();
        if pressed && hot == Some(n) {
            start_press(ui, popup);
        } else if moved
            && hot == Some(n)
            && let Some(mut press) = PRESS.get().filter(|p| Some(p.popup) == old)
        {
            press.popup = popup;
            PRESS.set(Some(press));
        } else if chosen == Some(n) {
            super::keys::take();
            ui.set_nav_cursor_visible(true);
        }
    }

    let dl = theme::paint();
    let mnemonics = io.key_alt() || super::keys::labels() || focused.is_some() || (active.is_some() && super::keys::steering());
    let inset = (size::MENU_BAR - HEAD_H) * 0.5;
    for (n, (words, letter, on)) in labels.iter().enumerate() {
        let _paint = crate::paint_probe::role("menu");
        let a = [on.min[0], on.min[1] + inset];
        let b = [on.max[0], on.max[1] - inset];
        if active == Some(n) {
            fill(&dl, a, b, t::POPUP);
            line(&dl, [a[0] - 1.0, a[1] - 1.0], [b[0] + 1.0, b[1] + 1.0], t::LINE);
        }
        let underline = letter.filter(|_| mnemonics).map(|(at, _)| at);
        // CalcTextSize rounds each prefix up to a point. Preserve the
        // face's advances and the tracking until the device-pixel snap.
        let mut font = ui.current_baked_font();
        let left = a[0] + space::word();
        let mut x = left;
        // The caption is painted one letter at a time for tracking. The
        // measurement reports its full text and actual accumulated advance.
        let letters = crate::paint_probe::role("tracked-menu-letter");
        for (byte, ch) in words.char_indices() {
            let glyph = &words[byte..byte + ch.len_utf8()];
            words_at(ui, &dl, [x, a[1]], HEAD_H, t::TEXT, glyph, (underline == Some(byte)).then_some(0));
            x += font.char_advance(ch).unwrap_or_else(|| ui.calc_text_size(glyph)[0]) + HEAD_TRACKING;
        }
        drop(letters);
        if crate::paint_probe::active() {
            let top = crate::ui::kit::words::text_top(ui, a[1], HEAD_H);
            crate::paint_probe::text_run(&dl, [left, top, x - HEAD_TRACKING, top + ui.text_line_height()],
                words, theme::u32_colour(theme::ink(t::TEXT)));
        }
        super::touch::finish(ui, &dl, a, b, on.focused, false);
    }

    if let Some(n) = active {
        let (_, _, on) = &labels[n];
        let anchor = Rect { min: on.min, max: [on.max[0], on.max[1] - popup_anchor::POPUP_GAP] };
        let list = list(n);
        let popup = ui.get_id(&list).raw();
        let over_bar = pointer && labels.iter().any(|(_, _, head)| ui.is_mouse_hovering_rect(head.min, head.max));
        popup_anchor::place_next_popup_against(ui, &list, anchor);
        if let Some(_menu) = begin_bar_popup(ui, &list) {
            if id == "menus" {
                crate::paint_probe::pose::menu(&labels[n].0);
            }
            rows(ui, n);
            if !over_bar
                && ui.is_mouse_released(MouseButton::Left)
                && PRESS.get().is_some_and(|p| p.popup == popup && ui.is_mouse_pos_valid() && p.moved(ui.io().mouse_pos()))
                && !ui.is_window_hovered_with_flags(MENU_HOVER | WindowHoveredFlags::CHILD_WINDOWS)
            {
                ui.close_current_popup();
            }
        }
    }
}

fn step_head(on: usize, step: i32, count: usize) -> usize {
    (on as i32 + step).rem_euclid(count as i32) as usize
}

fn submenu_owns_arrow(ui: &Ui, popup: u32, step: i32) -> bool {
    // SAFETY: reads the current navigation target and open popup chain.
    unsafe {
        let ctx = &*sys::igGetCurrentContext();
        let depth = ctx.BeginPopupStack.Size;
        let nested = ctx.OpenPopupStack.Size > depth + 1 && (*ctx.OpenPopupStack.Data.add(depth as usize)).PopupId == popup;
        nested || (step > 0 && SUBMENU_FOCUS.get().is_some_and(|(frame, id)| frame + 1 == ui.frame_count() && id == ctx.NavId))
    }
}

/// [`popup_face`] of a drop-down's open list.
pub(crate) fn list_face(ui: &Ui, body: impl FnOnce()) {
    SHOWN_LIST.set(true);
    popup_face(ui, body);
    SHOWN_LIST.set(false);
}

/// A popup's face drawn in place around `body`, for the kit's page.
pub(crate) fn popup_face(ui: &Ui, body: impl FnOnce()) {
    let [x, y] = ui.cursor_screen_pos();
    let pad = POPUP_INSET;
    let layers = theme::Layers::split();
    layers.labels();
    ui.set_cursor_screen_pos([x + pad[0], y + pad[1]]);
    ui.group(body);
    let end = ui.item_rect_max();
    let b = [end[0] + pad[0], end[1] + pad[1]];
    layers.fills();
    let dl = theme::paint();
    fill(&dl, [x, y], b, t::POPUP);
    line(&dl, [x, y], b, t::LINE);
    drop(layers);
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([b[0] - x, b[1] - y]);
}

/// The two actions under the contents of a small anchored popup.
pub(crate) fn popup_actions(ui: &Ui, id: &str, does: &str, danger: bool, off: Option<&str>) -> Option<bool> {
    let ok = format!("{id}-ok");
    let cancel = format!("{id}-cancel");
    let tone = if danger { Tone::Danger } else { Tone::Primary };
    let go = Button::new(&ok, does, does).tone(tone).key(Bound::Own("Return")).off(off);
    let leave = Button::new(&cancel, "Cancel", "Closes it and changes nothing").key(Bound::Own("Escape"));
    let (yes, no) = super::bar::action_group(ui, |row| (row.show(go), row.show(leave)));
    let keys = super::touch::posed().is_none() && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID);
    if no || (keys && ui.is_key_pressed(Key::Escape)) {
        Some(false)
    } else {
        (yes || (keys && off.is_none() && super::popup_anchor::enter_pressed(ui))).then_some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    #[test]
    fn an_ampersand_marks_the_mnemonic() {
        assert_eq!(mnemonic("&File"), ("File".into(), Some((0, 'f'))));
        assert_eq!(mnemonic("Save &As..."), ("Save As...".into(), Some((5, 'a'))));
        assert_eq!(mnemonic("Café &Tools"), ("Café Tools".into(), Some((6, 't'))));
        assert_eq!(mnemonic("Tools & Settings"), ("Tools & Settings".into(), None));
        assert_eq!(mnemonic("Plain"), ("Plain".into(), None));
    }

    #[test]
    fn a_held_click_turns_into_a_drag_at_three_points() {
        let press = Press { popup: 1, from: [10.0, 20.0], dragged: false };
        assert!(!press.moved([10.0, 20.0]));
        assert!(!press.moved([12.0, 22.0]));
        assert!(press.moved([13.0, 20.0]));
        assert!(Press { dragged: true, ..press }.moved(press.from));
    }

    #[test]
    fn submenu_aim_follows_the_near_edge_on_either_side() {
        let to_right = Rect { min: [200.0, 20.0], max: [360.0, 165.0] };
        let to_left = Rect { min: [20.0, 20.0], max: [180.0, 165.0] };
        assert!(towards_submenu([150.0, 36.0], [168.0, 51.0], to_right, true));
        assert!(towards_submenu([230.0, 36.0], [212.0, 51.0], to_left, false));
        assert!(!towards_submenu([150.0, 36.0], [150.0, 60.0], to_right, true));
        assert!(!towards_submenu([150.0, 36.0], [149.0, 40.0], to_right, true));
        assert!(!towards_submenu([150.0, 36.0], [151.0, 70.0], to_right, true));
    }

    #[test]
    fn a_submenu_abuts_its_parent_and_flips_to_fit() {
        let row = Rect { min: [101.0, 305.0], max: [299.0, 333.0] };
        let wide = [160.0, 96.0];
        assert_eq!(submenu_position(row, wide, [800.0, 600.0]), [300.0, 300.0]);
        assert_eq!(submenu_position(row, [180.0, 240.0], [320.0, 420.0]), [0.0, 180.0]);
        let right = Rect { min: [501.0, 305.0], max: [699.0, 333.0] };
        assert_eq!(submenu_position(right, wide, [800.0, 350.0]), [340.0, 254.0]);
    }

    #[test]
    fn the_end_rows_reach_the_border_and_no_further() {
        // A menu from 101 to 299 inside its border, rows from 105 to 295.
        let inner = [101.0, 299.0];
        assert_eq!(reach(inner, 4.0, [105.0, 133.0]), [4.0, 0.0]);
        assert_eq!(reach(inner, 4.0, [133.0, 161.0]), [0.0, 0.0]);
        assert_eq!(reach(inner, 4.0, [267.0, 295.0]), [0.0, 4.0]);
        assert_eq!(reach(inner, 4.0, [105.0, 295.0]), [4.0, 4.0], "a menu of one row");
        assert_eq!(reach([f32::INFINITY, f32::NEG_INFINITY], 4.0, [105.0, 133.0]), [0.0, 0.0], "no menu");
    }

    #[test]
    fn letters_go_on_from_the_ring_and_round() {
        let land = |ring: u32, fits: [bool; 4], more: bool| {
            let mut jump = Jump { ring, ..Jump::default() };
            (1..=4).filter(|id| jump.row(*id, fits[*id as usize - 1], more)).last()
        };
        assert_eq!(land(0, [false, true, true, false], false), Some(2));
        assert_eq!(land(2, [false, true, true, false], false), Some(3), "one letter goes on to the next");
        assert_eq!(land(3, [false, true, true, false], false), Some(2), "and round");
        assert_eq!(land(3, [false, true, true, false], true), Some(3), "more stay while they fit");
        assert_eq!(land(1, [false; 4], false), None);
    }

    /// Down a menu point by point, from inside the border to inside the
    /// border and at both its sides, the pointer is on a row.
    #[test]
    fn no_strip_of_a_menu_belongs_to_no_row() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 360.0], 1.0) else { return };
        let frame = |h: &mut Headless, open: bool| {
            let mut at = None;
            h.draw(|ui| {
                super::super::begin_frame(ui);
                ui.window("Menu harness").position([0.0, 0.0], dear_imgui_rs::Condition::Always).size([600.0, 340.0], dear_imgui_rs::Condition::Always).build(|| {
                    if open {
                        open_at(ui, "strips", Some(Rect { min: [40.0, 40.0], max: [90.0, 60.0] }));
                    }
                    if let Some(_menu) = popup(ui, "strips") {
                        at = Some((ui.window_pos(), ui.window_size()));
                        for id in ["one", "two", "three"] {
                            MenuRow::new(id, id).show(ui);
                        }
                    }
                });
                super::super::end_frame(ui);
            })
            .unwrap();
            // SAFETY: reads the UI thread's context after its frame.
            (at, unsafe { (*sys::igGetCurrentContext()).HoveredId })
        };
        frame(&mut h, true);
        frame(&mut h, false);
        let (Some((p, s)), _) = frame(&mut h, false) else { panic!("the menu is up") };
        assert_eq!(s[1], 3.0 * size::MENU_ROW + 2.0 * POPUP_INSET[1], "the strips add nothing to it");
        let mut bare = Vec::new();
        for x in [p[0] + 1.5, p[0] + s[0] * 0.5, p[0] + s[0] - 1.5] {
            let mut y = p[1] + 1.5;
            while y < p[1] + s[1] - 1.0 {
                h.mouse([x, y], false);
                frame(&mut h, false);
                if frame(&mut h, false).1 == 0 {
                    bare.push([x, y]);
                }
                y += 1.0;
            }
        }
        assert!(bare.is_empty(), "on no row at {bare:?}");
        assert_eq!(frame(&mut h, false).0, Some((p, s)), "pointing at it moves nothing");
    }

    /// A row pointed at for a second has no tooltip over the menu: what it
    /// does, or why it is off, is for the status bar. The menu is at full
    /// strength from its first frame.
    #[test]
    fn a_menu_has_no_tooltip_over_it_and_no_fade() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 360.0], 1.0) else { return };
        let frame = |h: &mut Headless, open: bool| {
            let mut strength = None;
            h.draw(|ui| {
                super::super::begin_frame(ui);
                ui.window("Menu harness").position([0.0, 0.0], dear_imgui_rs::Condition::Always).size([600.0, 340.0], dear_imgui_rs::Condition::Always).build(|| {
                    if open {
                        open_at(ui, "quiet", Some(Rect { min: [40.0, 40.0], max: [90.0, 60.0] }));
                    }
                    if let Some(_menu) = popup(ui, "quiet") {
                        // SAFETY: reads the style of the menu being drawn.
                        strength = Some(unsafe { (*sys::igGetCurrentContext()).Style.Alpha });
                        MenuRow::new("copy", "Copy").does("Copies what is picked").show(ui);
                        MenuRow::new("cut", "Cut").off(Some("Nothing is picked")).show(ui);
                    }
                });
                super::super::end_frame(ui);
            })
            .unwrap();
            strength
        };
        assert!([true, false, false].map(|open| frame(&mut h, open)).iter().all(|a| a.is_none_or(|a| a == 1.0)), "the menu fades in");
        for (row, says) in [("###menu-copy", "Copies what is picked"), ("###menu-cut", "Nothing is picked")] {
            super::super::tips::row_taken();
            h.mouse(h.scene.find(row).unwrap().1, false);
            for _ in 0..60 {
                assert_eq!(frame(&mut h, false), Some(1.0));
                assert!(!h.scene.windows.iter().any(|w| w.name.starts_with("##Tooltip")), "a tooltip over {row}");
            }
            assert_eq!(super::super::tips::row_taken(), says);
        }
    }

    /// A menu of the bar that was up before is drawn in the frame it opens.
    #[test]
    fn going_along_the_bar_leaves_no_frame_with_no_menu() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 360.0], 1.0) else { return };
        let frame = |h: &mut Headless| {
            let mut up = None;
            h.draw(|ui| {
                super::super::begin_frame(ui);
                ui.window("Menu harness").position([0.0, 0.0], dear_imgui_rs::Condition::Always).size([400.0, 320.0], dear_imgui_rs::Condition::Always).build(|| {
                    bar(ui, "again", &["&File", "&Edit"], None, |ui, n| {
                        MenuRow::new("only", "Only").show(ui);
                        // SAFETY: reads the menu being drawn.
                        up = Some((n, unsafe { (*sys::igGetCurrentWindow()).Hidden }));
                    });
                });
                super::super::end_frame(ui);
            })
            .unwrap();
            up
        };
        frame(&mut h);
        let at = |h: &Headless, label| h.scene.find(label).unwrap().1;
        let (file, edit) = (at(&h, "###again-head-0"), at(&h, "###again-head-1"));
        h.mouse(file, false);
        frame(&mut h);
        h.mouse(file, true);
        frame(&mut h);
        h.mouse(file, false);
        for at in [edit, file] {
            frame(&mut h);
            h.mouse(at, false);
            frame(&mut h);
            frame(&mut h);
        }
        h.mouse(edit, false);
        assert_eq!(frame(&mut h), Some((1, false)));
        h.mouse(file, false);
        assert_eq!(frame(&mut h), Some((0, false)));
    }

    #[test]
    fn the_menu_bar_arrows_wrap() {
        assert_eq!(step_head(0, -1, 3), 2);
        assert_eq!(step_head(2, 1, 3), 0);
        assert_eq!(step_head(0, 1, 1), 0);
    }

    #[test]
    fn dragging_through_a_sibling_picks_only_an_enabled_row() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 360.0], 1.0) else { return };
        let frame = |h: &mut Headless| {
            let mut shown = None;
            let mut picked = None;
            h.draw(|ui| {
                super::super::begin_frame(ui);
                ui.window("Menu harness").position([0.0, 0.0], dear_imgui_rs::Condition::Always).size([400.0, 320.0], dear_imgui_rs::Condition::Always).build(
                    || {
                        bar(ui, "test-menu", &["&File", "&Edit"], None, |ui, n| {
                            shown = Some(n);
                            if MenuRow::new("cut", "Cu&t").off(Some("There is no selection")).show(ui) {
                                picked = Some("cut");
                            }
                            if MenuRow::new("paste", "&Paste").show(ui) {
                                picked = Some("paste");
                            }
                        });
                    },
                );
                super::super::end_frame(ui);
            })
            .unwrap();
            (shown, picked)
        };
        let at = |h: &Headless, label| h.scene.find(label).unwrap().1;
        frame(&mut h);
        let file = at(&h, "###test-menu-head-0");
        let edit = at(&h, "###test-menu-head-1");

        h.mouse(file, false);
        frame(&mut h);
        h.mouse(file, true);
        assert_eq!(frame(&mut h).0, Some(0));
        h.mouse(edit, true);
        assert_eq!(frame(&mut h).0, Some(1));
        frame(&mut h);
        let cut = at(&h, "###menu-cut");
        h.mouse(cut, true);
        frame(&mut h);
        h.mouse(cut, false);
        assert_eq!(frame(&mut h), (Some(1), None));

        h.mouse(edit, true);
        assert_eq!(frame(&mut h).0, None);
        h.mouse(edit, false);
        frame(&mut h);
        h.hold(Key::ModAlt, true);
        h.hold(Key::E, true);
        assert_eq!(frame(&mut h).0, Some(1));
        h.hold(Key::ModAlt, false);
        h.hold(Key::E, false);
        frame(&mut h);
        h.hold(Key::T, true);
        assert_eq!(frame(&mut h), (Some(1), None));
        h.hold(Key::T, false);
        frame(&mut h);

        h.mouse(file, true);
        assert_eq!(frame(&mut h).0, Some(0));
        h.mouse(edit, true);
        assert_eq!(frame(&mut h).0, Some(1));
        frame(&mut h);
        let paste = at(&h, "###menu-paste");
        h.mouse(paste, true);
        frame(&mut h);
        h.mouse(paste, false);
        assert_eq!(frame(&mut h), (Some(1), Some("paste")));
        assert_eq!(frame(&mut h), (None, None));
    }
}
