//! The window's side of interaction (docs/apps/studio/studio-redesign.md,
//! "Interaction"): what is being dragged, which panel has the keyboard,
//! the keys pressed as chords of the shortcut table, the system
//! clipboard, and the Cmd+/ sheet. The edits themselves are
//! `app::interact`'s; this file turns a drag let go and a key pressed
//! into `Action::Drop` and `Action::Clipboard`.
//!
//! A drag is one Dear ImGui payload type ([`DRAG`]) with no bytes: what
//! is dragged is kept here as a [`Payload`], the same value `drop.check`
//! takes, so a row checks a drop with `App::drop_check` and the window
//! and the agent API refuse for the same reason.
mod clip;
mod keys;
pub(crate) mod navigation;

pub(crate) use navigation::{list_step, pane_context, result_step, tab_focus, tab_step};

use std::cell::RefCell;
use std::ffi::CStr;

use dear_imgui_rs::{DragDropTargetFlags, FocusedFlags, Key, PopupQueryFlags, Ui, sys};
use map::TagId;

use crate::app::Action;
use crate::app::field_clip::FieldsClip;
use crate::app::interact::{Payload, Target};
use crate::app::shortcuts::{Context, Typing};
use crate::theme;

pub(crate) use clip::{clipboard_key, copy_cursor_row, copy_row, copy_model, editor_key, model_command, note_clip, paste_model, sound_clip, tag_clip, take_row_copy};
pub(crate) use clip::{editor_clip, model_edit};
#[cfg(feature = "native")]
pub(crate) use keys::press;
pub(crate) use keys::{key_of, pressed};

/// A grid also holds its own typed cells for a subsequent Paste.
pub(crate) fn copy_table(rows: impl IntoIterator<Item = Vec<String>>) {
    let text = crate::app::interact::table_text(rows);
    with(|s| s.row_copy = Some(text));
}

/// The Dear ImGui payload type of every Studio drag.
const DRAG: &str = "h2studio";

/// A panel whose focus picks the keys' context and whose search box
/// Cmd+F goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Panel {
    /// The window the World's viewport is drawn in ([`viewport`]).
    Viewport,
    Library,
    Outliner,
    TagData,
    Scripts,
    /// The game type script's text.
    GameType,
    /// The search box of the page in front (Game content's search, UI
    /// Screens' filter): it takes Cmd+F when no focused panel has a search
    /// of its own.
    Page,
}

/// The field last clicked in a field panel: what Cmd+C, Cmd+V, Cmd+X and
/// Cmd+D act on there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FieldPick {
    pub tag: TagId,
    /// The `tag.set` path.
    pub path: String,
    /// The field is a list.
    pub list: bool,
}

/// The field rows picked with Cmd/Ctrl-click or Shift-click in one element
/// of a field panel: what Cmd+C copies as a group.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RowPick {
    pub tag: Option<TagId>,
    /// The element's path with its trailing dot (empty for the root).
    pub prefix: String,
    /// The picked fields' names.
    pub names: Vec<String>,
    /// Where a Shift-click's range starts.
    pub anchor: Option<String>,
}

impl RowPick {
    /// The element's path without its trailing dot.
    pub fn element(&self) -> String {
        self.prefix.trim_end_matches('.').to_owned()
    }
}

/// The elements of one list picked on its element strip with Cmd/Ctrl-click
/// or Shift-click (`fields::block_bar`): the chunk its copy, cut and
/// delete act on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ElementPick {
    pub tag: Option<TagId>,
    /// The list's `tag.set` path.
    pub list: String,
    /// The picked elements, in the list's order.
    pub indices: Vec<u32>,
    /// Where a Shift-click's range starts.
    pub anchor: Option<u32>,
}

/// The list elements the clipboard holds: their layout's name, an
/// element's size and how many.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ElementsClip {
    pub layout: String,
    pub size: u32,
    pub count: usize,
}

/// Fields a pasted group was asked to review for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReviewAsk {
    pub tag: TagId,
    pub element: String,
    pub clip: FieldsClip,
}

#[derive(Default)]
struct State {
    popup: bool,
    popup_held_keys: bool,
    /// The frame a pane gave the keyboard back on Escape.
    pane_escape: Option<usize>,
    tab: Option<(usize, u32, usize)>,
    row_copy: Option<String>,
    editor_clip_key: bool,
    model_table: Option<crate::app::interact::ModelTable>,
    model_focused: Option<crate::app::interact::ModelTable>,
    model_edit: Option<(crate::app::interact::ModelTable, crate::app::shortcuts::Command)>,
    page: Option<(crate::app::shell::Page, u64)>,
    /// The rows picked in a field panel ([`RowPick`]).
    rows: RowPick,
    /// The field group the clipboard holds, for the row menu's Paste.
    fields_clip: Option<FieldsClip>,
    value_clip: bool,
    /// The list elements picked on an element strip ([`ElementPick`]).
    elements: ElementPick,
    /// The list elements the clipboard holds, for an element's Paste.
    elements_clip: Option<ElementsClip>,
    /// A paste of fields waiting for its review dialog.
    review: Option<ReviewAsk>,
    /// What is being dragged.
    drag: Option<Payload>,
    /// A drag source was drawn this frame.
    dragging: bool,
    /// The panel whose window has the focus, as this frame's windows say.
    focus: Option<Panel>,
    /// The same, of the frame before (whole).
    focused: Option<Panel>,
    /// The panel whose search box takes the keyboard, and the frames the
    /// request has left.
    find: Option<(Panel, u8)>,
    /// The panels whose search box was drawn this frame ([`find_here`]).
    searches: Vec<Panel>,
    /// The same, of the frame before (whole).
    searched: Vec<Panel>,
    field: Option<FieldPick>,
    /// The context the keys went to this frame.
    context: Option<Context>,
    /// The page's own text was typed in this frame ([`document_text`]).
    document: bool,
    /// The same, of the frame before (whole).
    documented: bool,
    /// Files from the Finder are over the window.
    files: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Start a frame: last frame's focus is whole, a drag whose source is no
/// longer drawn has one more frame (the frame it is let go in) and ends.
/// While a menu or a popup is open (`popup`) the panel that had the focus
/// before it keeps the keys' context, so the Edit menu's Copy is that
/// panel's.
pub(crate) fn begin_frame(popup: bool) {
    with(|s| {
        s.popup_held_keys = s.popup || popup;
        s.popup = popup;
        s.row_copy = None;
        s.editor_clip_key = false;
        let table = s.model_table.take();
        if table.is_some() || !popup {
            s.model_focused = table;
        }
        if popup {
            s.tab = None;
        }
        match s.focus.take() {
            Some(panel) => s.focused = Some(panel),
            None if popup => {}
            None => s.focused = None,
        }
        if !s.dragging {
            s.drag = None;
        }
        s.dragging = false;
        s.find = match s.find {
            Some((panel, left)) if left > 0 => Some((panel, left - 1)),
            _ => None,
        };
        s.searched = std::mem::take(&mut s.searches);
        s.documented = std::mem::take(&mut s.document);
    });
}

/// Say the text just drawn is what the page in front is there for, a
/// script, and whether it is typed in (`active`).
pub(crate) fn document_text(active: bool) {
    with(|s| s.document |= active);
}

/// What the keyboard types in. `text` is whether Dear ImGui wants its
/// letters.
pub(crate) fn typing(text: bool) -> Typing {
    match with(|s| s.document || s.documented) {
        _ if !text => Typing::No,
        true => Typing::Document,
        false => Typing::Field,
    }
}

/// Say the window being drawn is `panel`'s: it has the keys' context
/// while it, or a child of it, has the focus.
pub(crate) fn panel(ui: &Ui, panel: Panel) {
    if ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) {
        with(|s| s.focus = Some(panel));
    }
}

/// Say the window being drawn holds the World's viewport: it has the
/// keys' context while that window itself has the focus (a child of it
/// is a panel of its own).
pub(crate) fn viewport(ui: &Ui) {
    if ui.is_window_focused() {
        with(|s| s.focus = Some(Panel::Viewport));
    }
}

/// The panel that had the focus last frame.
pub(crate) fn focused() -> Option<Panel> {
    with(|s| s.focused)
}

/// Read-only text can own a selection without requesting a keyboard.
pub(crate) fn text_active(ui: &Ui) -> bool {
    ui.io().want_text_input() || ui.with_bound_context(|| {
        // SAFETY: this frame has the UI thread's context bound.
        let ctx = unsafe { &*sys::igGetCurrentContext() };
        ctx.ActiveId != 0 && ctx.ActiveId == ctx.InputTextState.ID
    })
}

/// Whether Escape reaches the page's current edit or selection. A pane
/// giving focus back leaves the same press available here.
pub(crate) fn edit_escape(ui: &Ui) -> bool {
    ui.is_key_pressed_with_repeat(Key::Escape, false)
        && !with(|s| s.popup_held_keys)
        && !text_active(ui) && !ui.is_any_item_active()
        && !crate::ui::kit::keys::steering()
        && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
}

/// Closing a document requires the document to have the keyboard.
pub(crate) fn page_escape(ui: &Ui) -> bool {
    edit_escape(ui) && with(|s| s.pane_escape) != Some(ui.frame_count())
}

/// A pane gave the keyboard back on this press.
pub(crate) fn pane_escape(ui: &Ui) {
    with(|s| s.pane_escape = Some(ui.frame_count()));
}

pub(crate) fn consume_escape() {
    // SAFETY: called on the UI thread in the frame that handled Escape.
    unsafe {
        sys::igSetKeyOwner(Key::Escape as sys::ImGuiKey, 1, sys::ImGuiInputFlags_LockUntilRelease as sys::ImGuiInputFlags);
    }
}

/// A field being left by Tab, Return or a click keeps its edit.
/// Only an explicit cancellation of that field can put its text back.
pub(crate) fn cancelled_edit(ui: &Ui) -> bool {
    let cancel = ui.is_item_deactivated() && ui.is_key_pressed_with_repeat(Key::Escape, false);
    if cancel {
        if ui.is_item_deactivated_after_edit() {
            crate::ui::toast::push("Edit cancelled. The original text is back");
        }
        consume_escape();
    }
    cancel
}

/// A document's last field cannot own keys on the page just opened.
/// The Library is shared and stays in place while it previews a tag.
pub(crate) fn enter_page(page: crate::app::shell::Page, level: u64) {
    with(|s| {
        let Some(old) = s.page.replace((page, level)) else { return };
        if old != (page, level) {
            if old.1 != level || s.focused != Some(Panel::Library) {
                s.focused = None;
            }
            // A tag index, pending review and drag payload all refer to
            // the source level. Only the clipboard travels between levels.
            if old.1 != level {
                s.drag = None;
                s.dragging = false;
                s.tab = None;
            }
            s.review = None;
            s.model_table = None;
            s.model_focused = None;
            s.model_edit = None;
            s.documented = false;
            s.field = None;
            s.rows = RowPick::default();
            s.elements = ElementPick::default();
        }
    });
}

/// The context the keys go to this frame, for the menus.
pub(crate) fn set_context(context: Context) {
    with(|s| s.context = Some(context));
}

/// Offer the keys that work in `context` to the card shown while Option is
/// held (`ui::kit::keys::here`): those the window `answers`.
pub(crate) fn offer_keys(ui: &Ui, context: Context, answers: fn(Context, crate::app::shortcuts::Run) -> bool) {
    use crate::app::shortcuts;
    use crate::ui::kit::{keys, works::Works};
    let glyphs = |(chord, does): (String, String)| (theme::key_glyphs(&chord), does);
    keys::here(|| {
        shortcuts::here(context, typing(ui.io().want_text_input()), answers)
            .into_iter()
            .map(|(place, rows)| Works { place: place.title(), rows: rows.into_iter().map(glyphs).collect() })
            .collect()
    });
}

pub(crate) fn context() -> Context {
    with(|s| s.context).unwrap_or(Context::Global)
}

/// Which search box Cmd+F goes to: the focused panel's when it drew one
/// last frame, else the page's own search when one was drawn, else the
/// focused panel (the World's viewport finds in the Outliner), else
/// `fallback`, the surface's panel. A search box that is on screen always
/// takes the key; it never goes to a panel with none.
pub(crate) fn find_target(fallback: Panel) -> Panel {
    with(|s| target(s.focused, &s.searched, fallback))
}

fn target(focused: Option<Panel>, searched: &[Panel], fallback: Panel) -> Panel {
    match focused {
        Some(Panel::Viewport) => Panel::Outliner,
        Some(p) if searched.contains(&p) => p,
        _ if searched.contains(&Panel::Page) => Panel::Page,
        Some(p) => p,
        None => fallback,
    }
}

/// Cmd+F: `panel`'s search box takes the keyboard when it is next drawn.
pub(crate) fn find(panel: Panel) {
    with(|s| s.find = Some((panel, 3)));
}

pub(crate) fn find_requested(panel: Panel) -> bool {
    with(|s| s.find.is_some_and(|(target, _)| target == panel))
}

/// Before a panel's search box: give it the keyboard if Cmd+F asked.
pub(crate) fn find_here(ui: &Ui, panel: Panel) {
    if find_asked(panel) {
        ui.set_keyboard_focus_here();
    }
}

/// `panel`'s search box is drawn this frame: whether Cmd+F asked for it
/// (the request is then taken). For a box that draws more than its input
/// (`theme::search_focus`), which focuses the input itself.
pub(crate) fn find_asked(panel: Panel) -> bool {
    with(|s| {
        if !s.searches.contains(&panel) {
            s.searches.push(panel);
        }
        match s.find {
            Some((p, _)) if p == panel => {
                s.find = None;
                true
            }
            _ => false,
        }
    })
}

/// A field panel's label was clicked.
pub(crate) fn pick_field(tag: TagId, path: &str, list: bool) {
    with(|s| s.field = Some(FieldPick { tag, path: path.to_owned(), list }));
}

/// A list change moved the field at `old` of `tag` (its `tag.set` path)
/// to `new`, or took it away (`None`), as the form's selection followed
/// it (`fields::PanelState::keep_selection`). The keys' picks go with it:
/// the field Cmd+C, Cmd+V, Cmd+X and Cmd+D act on and the rows picked in
/// its element move to `new` or are dropped, and the elements picked on a
/// strip of the tag, whose indices may name other elements after any
/// change of its lists, are dropped. A paste then goes where the form
/// shows the selection, never to an index the change left behind.
pub(crate) fn moved_field(tag: TagId, old: &str, new: Option<&str>) {
    let prefix = |path: &str| path.rfind('.').map_or_else(String::new, |dot| path[..=dot].to_owned());
    with(|s| {
        if s.field.as_ref().is_some_and(|f| f.tag == tag && f.path == old) {
            match new {
                Some(path) => s.field.as_mut().expect("checked").path = path.to_owned(),
                None => s.field = None,
            }
        }
        if s.rows.tag == Some(tag) && s.rows.prefix == prefix(old) {
            match new {
                Some(path) => s.rows.prefix = prefix(path),
                None => s.rows = RowPick::default(),
            }
        }
        if s.elements.tag == Some(tag) {
            s.elements = ElementPick::default();
        }
    });
}

/// How a click on a row's label changes the picked rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Cmd/Ctrl-click: the row joins or leaves.
    Toggle,
    /// Shift-click: the rows from the anchor to this one.
    Range,
}

/// A Cmd/Ctrl- or Shift-click on field `name` of the element with `prefix`.
/// `order` is the element's pickable fields in row order; `seed` the row
/// last picked alone, which starts a selection that has none.
pub(crate) fn pick_row(tag: TagId, prefix: &str, name: &str, how: Pick, order: &[String], seed: Option<&str>) {
    with(|s| {
        let rows = &mut s.rows;
        if rows.tag != Some(tag) || rows.prefix != prefix {
            *rows = RowPick { tag: Some(tag), prefix: prefix.to_owned(), ..RowPick::default() };
        }
        if rows.names.is_empty()
            && let Some(seed) = seed
        {
            rows.names.push(seed.to_owned());
            rows.anchor = Some(seed.to_owned());
        }
        match how {
            Pick::Toggle => {
                match rows.names.iter().position(|n| n == name) {
                    Some(i) => {
                        rows.names.remove(i);
                    }
                    None => rows.names.push(name.to_owned()),
                }
                rows.anchor = Some(name.to_owned());
            }
            Pick::Range => {
                let from = rows.anchor.clone().unwrap_or_else(|| name.to_owned());
                let at = |n: &str| order.iter().position(|o| o == n);
                if let (Some(a), Some(b)) = (at(&from), at(name)) {
                    rows.names = order[a.min(b)..=a.max(b)].to_vec();
                } else {
                    rows.names = vec![name.to_owned()];
                    rows.anchor = Some(name.to_owned());
                }
            }
        }
    });
}

/// Drop the picked rows (a plain click, Esc).
pub(crate) fn clear_rows() {
    with(|s| s.rows = RowPick::default());
}

pub(crate) fn row_picked(tag: TagId, prefix: &str, name: &str) -> bool {
    with(|s| s.rows.tag == Some(tag) && s.rows.prefix == prefix && s.rows.names.iter().any(|n| n == name))
}

/// The rows picked, when any are.
pub(crate) fn picked_rows() -> Option<RowPick> {
    with(|s| (!s.rows.names.is_empty()).then(|| s.rows.clone()))
}

/// A Cmd/Ctrl- or Shift-click on element `index` of the list at `list`.
/// `seed` is the element the list shows, which starts a selection that
/// has none.
pub(crate) fn pick_element(tag: TagId, list: &str, index: u32, how: Pick, seed: u32) {
    with(|s| {
        let pick = &mut s.elements;
        if pick.tag != Some(tag) || pick.list != list {
            *pick = ElementPick { tag: Some(tag), list: list.to_owned(), ..ElementPick::default() };
        }
        if pick.indices.is_empty() {
            pick.indices.push(seed);
            pick.anchor = Some(seed);
        }
        match how {
            Pick::Toggle => {
                match pick.indices.iter().position(|&i| i == index) {
                    Some(at) => {
                        pick.indices.remove(at);
                    }
                    None => pick.indices.push(index),
                }
                pick.anchor = Some(index);
            }
            Pick::Range => {
                let from = pick.anchor.unwrap_or(index);
                pick.indices = (from.min(index)..=from.max(index)).collect();
            }
        }
        pick.indices.sort_unstable();
    });
}

/// Pick exactly `indices` of the list at `list`.
pub(crate) fn set_elements(tag: TagId, list: &str, mut indices: Vec<u32>) {
    indices.sort_unstable();
    let anchor = indices.first().copied();
    with(|s| s.elements = ElementPick { tag: Some(tag), list: list.to_owned(), indices, anchor });
}

/// Drop the picked elements (a plain click, a change to the list).
pub(crate) fn clear_elements() {
    with(|s| s.elements = ElementPick::default());
}

/// The elements picked in the list at `list` of `tag`, in the list's
/// order; empty when the pick is another list's or there is none.
pub(crate) fn picked_elements(tag: TagId, list: &str) -> Vec<u32> {
    with(|s| {
        if s.elements.tag == Some(tag) && s.elements.list == list {
            s.elements.indices.clone()
        } else {
            Vec::new()
        }
    })
}

/// The list elements the clipboard holds this frame.
pub(crate) fn note_elements_clip(clip: Option<ElementsClip>) {
    with(|s| {
        if s.elements_clip != clip {
            s.elements_clip = clip;
        }
    });
}

pub(crate) fn elements_clip() -> Option<ElementsClip> {
    with(|s| s.elements_clip.clone())
}

/// A scalar can also come from the system clipboard outside Studio.
pub(crate) fn note_value_clip(available: bool) {
    with(|s| s.value_clip = available);
}

pub(crate) fn value_clip() -> bool {
    with(|s| s.value_clip)
}

/// The field group the clipboard holds this frame.
pub(crate) fn note_fields_clip(clip: Option<&FieldsClip>) {
    with(|s| {
        if s.fields_clip.as_ref() != clip {
            s.fields_clip = clip.cloned();
        }
    });
}

pub(crate) fn fields_clip() -> Option<FieldsClip> {
    with(|s| s.fields_clip.clone())
}

/// Ask for the paste review of `clip` onto the element at `element`.
pub(crate) fn ask_review(tag: TagId, element: String, clip: FieldsClip) {
    with(|s| s.review = Some(ReviewAsk { tag, element, clip }));
}

/// The review asked for, if it is for `tag`.
pub(crate) fn take_review(tag: TagId) -> Option<ReviewAsk> {
    with(|s| match &s.review {
        Some(r) if r.tag == tag => s.review.take(),
        _ => None,
    })
}

pub(crate) fn picked_field() -> Option<FieldPick> {
    with(|s| s.field.clone())
}

/// What is being dragged, if anything is.
pub(crate) fn dragged() -> Option<Payload> {
    with(|s| s.drag.clone())
}

/// Cancel before any target can accept a release in this frame.
pub(crate) fn cancel_drag() -> bool {
    with(|s| {
        s.dragging = false;
        s.drag.take().is_some()
    })
}

/// After an item: it can be dragged. `payload` is asked for once the drag
/// starts; `label` is the line that follows the cursor.
pub(crate) fn drag_source(ui: &Ui, label: &str, payload: impl FnOnce() -> Payload) {
    let Some(tip) = ui.drag_drop_source_config(DRAG).begin() else {
        return;
    };
    ui.text(label);
    tip.end();
    with(|s| {
        if s.drag.is_none() {
            s.drag = Some(payload());
        }
        s.dragging = true;
    });
}

fn outline(ui: &Ui, colour: [f32; 4]) {
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    ui.get_foreground_draw_list()
        .add_rect(min, max, colour)
        .rounding(theme::CONTROL_R)
        .thickness(2.0)
        .build();
}

/// After an item: it takes a drop. `target` says what the item is for
/// the payload dragged (none: not for this kind of payload, and the item
/// shows nothing); `check` is what the drop would do or why it is
/// refused. While the drag is over the item it is outlined, green with
/// what the drop does or red with the refusal; let go, the drop is
/// returned to run (a refused one too: the app refuses it with the same
/// reason, in the status bar).
pub(crate) fn drop_target(
    ui: &Ui,
    target: impl FnOnce(&Payload) -> Option<Target>,
    check: impl FnOnce(&Payload, &Target) -> Result<String, String>,
) -> Option<Action> {
    dropped(ui, target, check).map(|(payload, target)| Action::Drop { payload, target })
}

/// [`drop_target`], giving what was dropped and where in place of the
/// action.
pub(crate) fn dropped(
    ui: &Ui,
    target: impl FnOnce(&Payload) -> Option<Target>,
    check: impl FnOnce(&Payload, &Target) -> Result<String, String>,
) -> Option<(Payload, Target)> {
    let payload = dragged()?;
    let slot = ui.drag_drop_target()?;
    let mut out = None;
    if let Some(target) = target(&payload) {
        let flags = DragDropTargetFlags::BEFORE_DELIVERY | DragDropTargetFlags::NO_DRAW_DEFAULT_RECT;
        if let Some(hit) = slot.accept_payload_empty(DRAG, flags) {
            match check(&payload, &target) {
                Ok(does) => {
                    outline(ui, theme::OK);
                    ui.tooltip_text(does);
                }
                Err(why) => {
                    outline(ui, theme::ERROR);
                    ui.tooltip_text(format!("{} {why}", theme::icon::ALERT));
                }
            }
            if hit.delivery {
                out = Some((payload, target));
            }
        }
    }
    slot.pop();
    out
}

/// A drag is over the last item (a button that opens what the drop goes
/// on, which its own hover does not see while something is dragged).
pub(crate) fn dragging_over(ui: &Ui, kind: impl FnOnce(&Payload) -> bool) -> bool {
    let Some(payload) = dragged() else {
        return false;
    };
    if !kind(&payload) {
        return false;
    }
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    let m = ui.io().mouse_pos();
    m[0] >= min[0] && m[0] < max[0] && m[1] >= min[1] && m[1] < max[1]
}

// --- Trackpad pinch ---

/// How long a pinch waits to be taken: a pinch over a panel that does not
/// zoom is gone by the time the pointer reaches one that does.
const PINCH_FRESH: std::time::Duration = std::time::Duration::from_millis(150);

thread_local! {
    /// The magnification the window's pinch events add up to since it was
    /// last taken, and when the last came.
    static PINCH: std::cell::Cell<(f32, Option<std::time::Instant>)> = const { std::cell::Cell::new((0.0, None)) };
}

/// A trackpad pinch of `delta` (the window's `PinchGesture`: positive
/// spreads the fingers). Dear ImGui has no pinch of its own.
pub fn pinch(delta: f64) {
    PINCH.with(|p| {
        let (sum, _) = p.get();
        p.set((sum + delta as f32, Some(std::time::Instant::now())));
    });
}

/// The pinch since it was last taken, while fresh, for the panel under
/// the pointer to zoom by (the Cinematics timeline,
/// `timeline::pinch_factor`); 0 with none.
pub(crate) fn pinch_take() -> f32 {
    PINCH.with(|p| {
        let (sum, at) = p.replace((0.0, None));
        if at.is_some_and(|t| t.elapsed() <= PINCH_FRESH) { sum } else { 0.0 }
    })
}

// --- Files from the Finder ---

/// Files are over the window, or left it (the window's own events).
pub fn files_hover(on: bool) {
    with(|s| s.files = on);
}

/// The whole-window outline while files from the Finder are over it.
pub(crate) fn files_overlay(ui: &Ui, assistant: bool, references: bool) {
    if !with(|s| s.files) {
        return;
    }
    #[cfg(all(target_os = "macos", feature = "rules-web"))]
    super::rules_slot::obstruct("file drop");
    let size = ui.io().display_size();
    let list = ui.get_foreground_draw_list();
    list.add_rect([3.0, 3.0], [size[0] - 3.0, size[1] - 3.0], theme::ACCENT)
        .rounding(theme::CONTAINER_R)
        .thickness(3.0)
        .build();
    let text = match (assistant, references) {
        (true, _) => "Drop to send it along with your message",
        (_, true) => "Drop a picture to add it as a reference",
        _ => "Drop to import: .wav, .png, a model .yaml, or a map, disc image or folder to open",
    };
    let w = ui.calc_text_size(text)[0];
    let at = [(size[0] - w) / 2.0, size[1] - 48.0];
    list.add_rect([at[0] - 10.0, at[1] - 6.0], [at[0] + w + 10.0, at[1] + 24.0], theme::CHROME)
        .filled(true)
        .rounding(theme::CONTAINER_R)
        .build();
    list.add_text(at, theme::TEXT, text);
}

// --- The system clipboard ---

/// The system clipboard's text.
pub(crate) fn system_text(ui: &Ui) -> Option<String> {
    ui.with_bound_context(|| {
        // SAFETY: the clipboard backend's NUL-terminated result is copied
        // while the context is bound, before the next clipboard call.
        let ptr = unsafe { sys::igGetClipboardText() };
        if ptr.is_null() {
            return None;
        }
        Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
    })
    .filter(|s| !s.is_empty())
}

/// Put `text` on the system clipboard.
#[cfg(feature = "native")]
pub(crate) fn set_system_text(ui: &Ui, text: &str) {
    crate::ui::console::copy_text(ui, text);
}

/// Browser clipboard events exchange this buffer with the system.
/// A button outside such an event writes only to the local buffer.
#[cfg(not(feature = "native"))]
pub(crate) fn set_system_text(ui: &Ui, text: &str) {
    if let Ok(text) = std::ffi::CString::new(text.replace('\0', " ")) {
        // SAFETY: the owned C string outlives the synchronous clipboard call.
        ui.with_bound_context(|| unsafe { sys::igSetClipboardText(text.as_ptr()) });
    }
}

// --- The Cmd+/ sheet ---

/// Cmd+/ and Help > Keyboard shortcuts: the shortcuts page to the front,
/// or closed when it is in front (docs/apps/studio/frame.md, "Tool pages").
pub(crate) fn toggle_sheet(app: &mut crate::app::App) {
    use crate::app::shell::{LinkPage, Page};
    if app.front_page() == Page::Link(LinkPage::Shortcuts) {
        app.close_tool_page(LinkPage::Shortcuts);
    } else {
        app.open_tool_page(LinkPage::Shortcuts);
    }
}

/// One press of Delete or Backspace over a track of keys. The caller
/// supplies its exact hit area, which can be smaller than the window.
pub(super) fn delete_pressed(ui: &Ui, over: bool, captured: bool) -> bool {
    (ui.is_key_pressed_with_repeat(Key::Delete, false) || ui.is_key_pressed_with_repeat(Key::Backspace, false))
        && shortcut_allowed(ui, over, captured, false)
}

/// Whether a track's own keys may act now.
pub(super) fn shortcut_allowed(ui: &Ui, over: bool, captured: bool, allow_shift: bool) -> bool {
    let io = ui.io();
    keyboard_is_ours(
        io.want_text_input(),
        over,
        captured,
        ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP),
        ui.is_any_item_active(),
        io.key_ctrl() || io.key_alt() || io.key_super() || (io.key_shift() && !allow_shift),
    )
}

/// A track may itself be the active item during a drag.
pub(super) fn pointer_allowed(ui: &Ui, captured: bool) -> bool {
    !captured && !ui.io().want_text_input() && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
}

/// Whether a keyboard shortcut of a track may act: the pointer is over it,
/// and no text field, popup, game capture, drag in progress or modifier has
/// the key.
fn keyboard_is_ours(text: bool, hovered: bool, captured: bool, popup: bool, dragging: bool, modifier: bool) -> bool {
    hovered && !text && !captured && !popup && !dragging && !modifier
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drag lasts through the frame it is let go in (no source is drawn
    /// then) and is gone the frame after.
    #[test]
    fn a_drag_ends_the_frame_after_its_source_stops() {
        with(|s| *s = State::default());
        begin_frame(false);
        with(|s| {
            s.drag = Some(Payload::Tag("tag:weap:x".into()));
            s.dragging = true;
        });
        begin_frame(false);
        assert!(dragged().is_some(), "the frame it is let go in");
        begin_frame(false);
        assert_eq!(dragged(), None);
    }

    #[cfg(feature = "native")]
    #[test]
    fn returning_from_a_pane_leaves_escape_for_the_edit_but_not_page_close() {
        use crate::headless::{Headless, ONE_CONTEXT};

        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 360.0], 1.0) else { return };
        with(|s| *s = State::default());
        h.draw(|ui| crate::ui::kit::begin_frame(ui)).unwrap();
        h.hold(Key::Escape, true);
        h.draw(|ui| {
            crate::ui::kit::begin_frame(ui);
            assert!(page_escape(ui));
            pane_escape(ui);
            assert!(edit_escape(ui));
            assert!(!page_escape(ui));
        }).unwrap();
        h.hold(Key::Escape, false);
        h.draw(|ui| crate::ui::kit::begin_frame(ui)).unwrap();
        h.hold(Key::Escape, true);
        h.draw(|ui| {
            crate::ui::kit::begin_frame(ui);
            assert!(page_escape(ui));
        }).unwrap();
    }

    #[test]
    fn escape_drops_the_payload_before_delivery() {
        with(|s| {
            s.drag = Some(Payload::Tag("tag:weap:x".into()));
            s.dragging = true;
        });
        assert!(cancel_drag());
        assert!(dragged().is_none());
        assert!(!cancel_drag());
    }

    /// Cmd+F goes to the focused panel's visible search box, else the page's.
    #[test]
    fn find_goes_to_a_search_box_on_screen() {
        use Panel::*;
        assert_eq!(target(None, &[Page], Scripts), Page, "Game content's search, nothing focused");
        assert_eq!(target(Some(TagData), &[Page], Scripts), Page, "the focused panel has no search");
        assert_eq!(target(Some(TagData), &[TagData, Page], Scripts), TagData);
        assert_eq!(target(Some(Viewport), &[Page], Scripts), Outliner);
        assert_eq!(target(Some(Scripts), &[], Scripts), Scripts);
        assert_eq!(target(None, &[], Outliner), Outliner);
        // Drawn this frame, it is last frame's to the next.
        with(|s| *s = State::default());
        with(|s| s.searches.push(Page));
        begin_frame(false);
        assert_eq!(find_target(Scripts), Page);
        begin_frame(false);
        assert_eq!(find_target(Scripts), Scripts, "no longer drawn");
    }

    #[test]
    fn a_search_request_goes_to_its_panel_and_expires() {
        with(|s| *s = State::default());
        find(Panel::Page);
        begin_frame(false);
        assert_eq!(with(|s| s.find.map(|f| f.0)), Some(Panel::Page));
        for _ in 0..4 {
            begin_frame(false);
        }
        assert_eq!(with(|s| s.find), None, "a panel that is not drawn does not take it later");
    }

    /// Delete and the other shortcuts of a track act only when the pointer
    /// is over it and nothing else has the keyboard.
    #[test]
    fn the_keyboard_is_a_tracks_only_when_nothing_else_has_it() {
        assert!(keyboard_is_ours(false, true, false, false, false, false));
        for (text, hovered, captured, popup, dragging, modifier) in [
            (true, true, false, false, false, false),
            (false, false, false, false, false, false),
            (false, true, true, false, false, false),
            (false, true, false, true, false, false),
            (false, true, false, false, true, false),
            (false, true, false, false, false, true),
        ] {
            assert!(!keyboard_is_ours(text, hovered, captured, popup, dragging, modifier));
        }
    }

    #[test]
    fn the_focused_panel_is_last_frames() {
        with(|s| *s = State::default());
        with(|s| s.focus = Some(Panel::TagData));
        assert_eq!(focused(), None);
        begin_frame(false);
        assert_eq!(focused(), Some(Panel::TagData));
        // A menu is open: no panel has the focus, and the one that had it
        // keeps the keys.
        begin_frame(true);
        assert_eq!(focused(), Some(Panel::TagData));
        begin_frame(false);
        assert_eq!(focused(), None);
    }
}
