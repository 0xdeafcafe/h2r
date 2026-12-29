//! Where the last frame drew each labelled widget and window, for the
//! headless screenshots' scripted input, crops and callouts: Dear ImGui's
//! test-engine hooks (`ItemAdd` gives an item's rectangle and window,
//! `ItemInfo` its label), switched on per frame by [`begin`]. The real
//! window never calls [`begin`], so the hooks stay idle there.
//!
//! Some widgets (combos) never report a label. For those, [`want`] names
//! labels to look for: an added item whose id is that label hashed on its
//! window's ID stack is recorded under it.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};

use dear_imgui_rs::sys;

pub(crate) mod pose;

/// Popup windows drawn on the last headless frame, back to front.
pub(crate) fn popups() -> Vec<String> {
    // SAFETY: the capture's ImGui context owns the popup stack and windows.
    unsafe {
        let Some(ctx) = sys::igGetCurrentContext().as_ref() else { return Vec::new() };
        let open = &ctx.OpenPopupStack;
        (0..open.Size).filter_map(|i| {
            let w = (*open.Data.add(i as usize)).Window;
            w.as_ref().filter(|w| w.Active && !w.Hidden)?;
            Some(name_of(w))
        }).collect()
    }
}

/// A labelled widget the last frame drew: its full label (with any `##`
/// id), the name of the window it is in, and its rectangle in points
/// (`[x0, y0, x1, y1]`).
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub label: String,
    pub window: String,
    pub rect: [f32; 4],
    /// Its place and its width are as they should be, however near another
    /// and however narrow ([`exact_last_item`]).
    pub exact: bool,
    /// Its words read down the window's edge ([`down_last_item`]).
    pub down: bool,
    /// What its tooltip says: the last one it was given, its name first.
    pub tip: String,
    /// The kit shortened its words on purpose ([`cut_last_item`]).
    pub cut: Option<Cut>,
    pub(crate) graph_hit: Option<GraphHit>,
}

/// Words shortened to fit, as the kit drew them.
#[derive(Clone, Debug, Default)]
pub struct Cut {
    /// How wide the shortened words are, in the font they are drawn in.
    pub width: f32,
    /// All of them.
    pub whole: String,
}

/// A menu graph card's edge port takes the press before the card underneath.
/// Both carry the node's ID within the canvas window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphHit {
    /// The card body or preview.
    Card(u32),
    Port(u32),
}

impl Window {
    /// Whether the content scrolls along `axis` (0 is x, 1 is y).
    pub fn scrolls(&self, axis: usize) -> bool {
        !self.no_scroll && self.scroll_max[axis] > 0.5
    }
}

/// A window the last frame drew.
#[derive(Clone, Debug, Default)]
pub struct Window {
    pub name: String,
    pub rect: [f32; 4],
    /// Where its content shows: the rectangle less its title bar and
    /// scrollbars (`[x0, y0, x1, y1]`). All zero when not read.
    pub inner: [f32; 4],
    /// How far its content runs past the content rectangle in x and y.
    pub scroll_max: [f32; 2],
    /// It has no scrollbar and no wheel: content past its edge stays there.
    pub no_scroll: bool,
    /// A docked panel, whose edges are the dock's.
    pub docked: bool,
    /// A child, a popup or a tooltip: drawn inside or over another window.
    pub transient: bool,
}

#[derive(Default)]
struct Frame {
    #[cfg(test)]
    words: Vec<(String, String)>,
    added: HashMap<u32, ([f32; 4], String)>,
    items: Vec<Item>,
    /// Where in `items` those with one rectangle are: a page with thousands
    /// of rows asks for its last item once for each of them.
    at: HashMap<[u32; 4], Vec<usize>>,
}

/// A rectangle as a key, with both zeros the same.
fn place(rect: [f32; 4]) -> [u32; 4] {
    rect.map(|v| (v + 0.0).to_bits())
}

impl Frame {
    fn push(&mut self, item: Item) {
        self.at.entry(place(item.rect)).or_default().push(self.items.len());
        self.items.push(item);
    }

    /// The places in `items` of those at `rect`, in the order they were drawn.
    fn standing(&self, rect: [f32; 4]) -> &[usize] {
        self.at.get(&place(rect)).map_or(&[], Vec::as_slice)
    }
}

thread_local! {
    static FRAME: RefCell<Frame> = RefCell::default();
    static WANTED: RefCell<Vec<CString>> = const { RefCell::new(Vec::new()) };
}

/// Labels to find even on widgets that never report one.
pub fn want(labels: Vec<String>) {
    let mut labels: Vec<CString> = labels
        .into_iter()
        .filter_map(|l| CString::new(l).ok())
        .collect();
    labels.sort();
    labels.dedup();
    WANTED.with(|w| *w.borrow_mut() = labels);
}

type ItemAddFn =
    unsafe extern "C" fn(*mut sys::ImGuiContext, u32, *const sys::ImRect, *const c_void);
type ItemInfoFn = unsafe extern "C" fn(*mut sys::ImGuiContext, u32, *const c_char, i32);

unsafe extern "C" {
    // dear-imgui-sys's test-engine shim (the `test-engine` feature).
    fn dear_imgui_rs_set_test_engine_hooks(
        item_add: Option<ItemAddFn>,
        item_info: Option<ItemInfoFn>,
        log_v: Option<unsafe extern "C" fn()>,
        find_item_debug_label: Option<unsafe extern "C" fn()>,
    );
}

unsafe fn name_of(w: *const sys::ImGuiWindow) -> String {
    if w.is_null() || unsafe { (*w).Name.is_null() } {
        return String::new();
    }
    unsafe { CStr::from_ptr((*w).Name) }
        .to_string_lossy()
        .into_owned()
}

/// The name of the window being built, or nothing outside a frame.
pub fn current_window() -> String {
    // SAFETY: called on the UI thread; the context and its current
    // window are only read.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return String::new();
        }
        name_of((*ctx).CurrentWindow)
    }
}

unsafe extern "C" fn item_add(
    ctx: *mut sys::ImGuiContext,
    id: u32,
    bb: *const sys::ImRect,
    _data: *const c_void,
) {
    if ctx.is_null() || bb.is_null() || id == 0 {
        return;
    }
    let w = unsafe { (*ctx).CurrentWindow };
    if w.is_null() {
        return;
    }
    let (b, window) = unsafe { (*bb, name_of(w)) };
    let rect = [b.Min.x, b.Min.y, b.Max.x, b.Max.y];
    // The seed the widget hashed its label on: the window's ID stack top.
    let seed = unsafe {
        let stack = &(*w).IDStack;
        (stack.Size > 0).then(|| *stack.Data.add(stack.Size as usize - 1))
    };
    let named: Vec<String> = match seed {
        Some(seed) => WANTED.with(|wanted| {
            wanted
                .borrow()
                .iter()
                .filter(|l| unsafe { sys::igImHashStr(l.as_ptr(), 0, seed) } == id)
                .map(|l| l.to_string_lossy().into_owned())
                .collect()
        }),
        None => Vec::new(),
    };
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        for label in named {
            f.push(Item {
                label,
                window: window.clone(),
                rect,
                ..Item::default()
            });
        }
        f.added.insert(id, (rect, window));
    });
}

unsafe extern "C" fn item_info(
    _ctx: *mut sys::ImGuiContext,
    id: u32,
    label: *const c_char,
    _: i32,
) {
    if label.is_null() {
        return;
    }
    let label = unsafe { CStr::from_ptr(label) }
        .to_string_lossy()
        .into_owned();
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        if let Some((rect, window)) = f.added.get(&id).cloned()
            && !f.standing(rect).iter().any(|&i| f.items[i].label == label)
        {
            f.push(Item {
                label,
                window,
                rect,
                ..Item::default()
            });
        }
    });
}

/// Names the last item as `label` for the probe, as `ItemInfo` does for a
/// stock widget: an invisible button (the theme's drawn controls) reports
/// no label of its own. Idle while nothing records.
pub fn label_last_item(label: &str) {
    let Ok(label) = CString::new(label) else { return };
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() || !(*ctx).TestEngineHookItems {
            return;
        }
        item_info(ctx, (*ctx).LastItemData.ID, label.as_ptr(), 0);
    }
}

/// Tells the probe the last item shows `shown` and not its label (the first
/// line of a name on two): its recorded label becomes `<shown>##<label>`,
/// so the text checks measure what is drawn and a find by the whole label
/// still matches its part. Words shortened with a … are said with
/// [`cut_last_item`]. Idle while nothing records.
pub fn shown_last_item(shown: &str) {
    last_item(|item| {
        if !item.label.starts_with(&format!("{shown}##")) {
            item.label = format!("{shown}##{}", item.label);
        }
    });
}

/// Tells the probe the kit shortened the last item's words on purpose, from
/// `whole` to `shown`, in the font in hand. The text check then holds that
/// `shown` fits and that the item's tooltip has all of `whole`. A part that
/// a bar left out is not the last item, whose label then lacks `whole`.
/// Idle while nothing records.
pub fn cut_last_item(shown: &str, whole: &str) {
    let mut its = false;
    last_item(|item| its = item.label.contains(whole));
    if its || !shown.is_empty() {
        shown_last_item(shown);
    }
    if !its {
        return;
    }
    last_item(|item| {
        let from = shown.as_ptr().cast::<c_char>();
        // SAFETY: measures `shown` in the frame being built, on its thread.
        let width = unsafe { sys::igCalcTextSize(from, from.add(shown.len()), false, -1.0) }.x;
        item.cut = Some(Cut { width, whole: whole.to_owned() });
    });
}

/// Tells the probe what the last item's tooltip says, line by line, and
/// under it why the item is off.
pub fn tip_last_item(said: [&str; 3], off: Option<&str>) {
    let mut tip = said.join("\n");
    if let Some(why) = off {
        tip = format!("{}\n{why}", tip.trim_end_matches('\n'));
    }
    let mut its = None;
    last_item(|item| {
        item.tip.clone_from(&tip);
        its = Some((item.label.clone(), item.rect, item.window.clone()));
    });
    let Some((label, rect, window)) = its else { return };
    // One that was asked for by name ([`want`]) was recorded under that name too.
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        for i in f.standing(rect).to_vec() {
            let item = &mut f.items[i];
            if item.window == window && label.ends_with(&item.label) {
                item.tip.clone_from(&tip);
            }
        }
    });
}

/// Tells the probe that what decides where the last item is and how wide is
/// not the layout: a key or a clip stands at its time, two of them as near
/// as their times are, and the edge between two columns is thin. The checks
/// of the layout leave its width, its text and another such item over it
/// alone. Idle while nothing records.
pub fn exact_last_item() {
    last_item(|item| item.exact = true);
}

/// Tells the probe the last item's words read downwards: what they have to
/// fit is its height.
pub fn down_last_item() {
    last_item(|item| item.down = true);
}

/// Records which menu graph card owns this target.
pub(crate) fn graph_last_item(hit: GraphHit) {
    last_item(|item| item.graph_hit = Some(hit));
}

/// `does` to what was recorded of the last item, if anything was.
fn last_item(does: impl FnOnce(&mut Item)) {
    // SAFETY: reads the current context on the UI thread.
    let id = unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() || !(*ctx).TestEngineHookItems {
            return;
        }
        (*ctx).LastItemData.ID
    };
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        let Some((rect, window)) = f.added.get(&id).cloned() else { return };
        let last = f.standing(rect).iter().rev().copied().find(|&i| f.items[i].window == window);
        if let Some(i) = last {
            does(&mut f.items[i]);
        }
    });
}

/// Starts recording the frame Dear ImGui is building (call after
/// `NewFrame`, which switches the hooks off).
pub fn begin() {
    unsafe {
        dear_imgui_rs_set_test_engine_hooks(Some(item_add), Some(item_info), None, None);
        let ctx = sys::igGetCurrentContext();
        if !ctx.is_null() {
            (*ctx).TestEngineHookItems = true;
        }
    }
    FRAME.with(|f| *f.borrow_mut() = Frame::default());
}

/// The labelled widgets recorded since [`begin`], in submission order.
pub fn items() -> Vec<Item> {
    FRAME.with(|f| f.borrow().items.clone())
}

/// How many are recorded so far, and those after the first `n`: what one
/// part of a page drew.
#[cfg(test)]
pub(crate) fn count() -> usize {
    FRAME.with_borrow(|f| f.items.len())
}

#[cfg(test)]
pub(crate) fn items_from(n: usize) -> Vec<Item> {
    FRAME.with_borrow(|f| f.items.get(n..).map(<[Item]>::to_vec).unwrap_or_default())
}

/// What the kit painted, after fitting. A widget's ID can still carry its
/// full name even when its caption is cut short or scrolled out of view.
#[cfg(test)]
pub(crate) fn painted(text: &str) {
    FRAME.with_borrow_mut(|f| f.words.push((current_window(), text.to_owned())));
}

#[cfg(test)]
pub(crate) fn says(window: &str, words: &str) -> bool {
    FRAME.with_borrow(|f| f.words.iter().any(|(w, t)| w.contains(window) && t.contains(words)))
}

/// The windows drawn this frame (after it is built), front-most last.
pub fn windows() -> Vec<Window> {
    let mut out = Vec::new();
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return out;
        }
        let list = &(*ctx).Windows;
        for i in 0..list.Size.max(0) as usize {
            let w = *list.Data.add(i);
            if w.is_null() || !(*w).Active || (*w).Hidden {
                continue;
            }
            let (p, s) = ((*w).Pos, (*w).Size);
            let (inner, scroll) = ((*w).InnerRect, (*w).ScrollMax);
            let transient = sys::ImGuiWindowFlags_ChildWindow
                | sys::ImGuiWindowFlags_Tooltip
                | sys::ImGuiWindowFlags_Popup;
            let no_scroll = sys::ImGuiWindowFlags_NoScrollbar | sys::ImGuiWindowFlags_NoScrollWithMouse;
            out.push(Window {
                name: name_of(w),
                rect: [p.x, p.y, p.x + s.x, p.y + s.y],
                inner: [inner.Min.x, inner.Min.y, inner.Max.x, inner.Max.y],
                scroll_max: [scroll.x, scroll.y],
                no_scroll: (*w).Flags & no_scroll == no_scroll,
                docked: !(*w).DockNode.is_null(),
                transient: (*w).Flags & transient != 0,
            });
        }
    }
    out
}
