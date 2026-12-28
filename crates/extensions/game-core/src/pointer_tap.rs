//! The menu pointer: a mouse or a hand's aim becomes pad bits on controller 0
//! (docs/extensions/game/ui-screens.md, "Pointer"). The tap hit-tests the
//! guest's own widget tree at each pad read and drives the retail focus with
//! the d-pad and A/B, so every screen's own handlers run unchanged.
//!
//! Hover follows mouse motion or a new panel target, one d-pad step per
//! press/release pair. A click holds A once the focus is on the hovered
//! widget, and gives up after [`CLICK_MS`]. The wheel is one step; the
//! hover rests until the pointer moves again.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::DatumHandle;
use guest_layout::ui::WidgetHeader;
use input::gamepad::{AnalogButton, Buttons, Gamepad};
use xapi::tap::{InputTap, PACKET};

use crate::ui_audit::{self, BUTTON, ITEM, LIST, TABS, Widget};

// Private pulse masks. The original Xbox stores A/B in the pressure
// array, so these bits must never go into the guest's digital field.
const A: u16 = 0x1000;
const B: u16 = 0x2000;

fn apply_pulse(pad: &mut Gamepad, bits: u16) {
    pad.buttons.0 |= bits & !(A | B);
    for (mask, button) in [(A, AnalogButton::A), (B, AnalogButton::B)] {
        if bits & mask != 0 {
            pad.analog[button.index()] = u8::MAX;
        }
    }
}
/// Reads a pulse is held, and then released: one d-pad step is one pair.
const HOLD_READS: u32 = 2;
/// Maximum wait for each step of the focus walk.
pub const CLICK_MS: u64 = 500;
/// Steps one hover or click may take before it gives up.
const MAX_STEPS: u32 = 48;
const PORT: u32 = 0;

/// What the pointer model gives one pad read (`input::pointer`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointerInput {
    /// Normalised to the presented frame, top-left origin; `None` when the
    /// pointer is off.
    pub pos: Option<[f32; 2]>,
    /// A locally drawn headset pointer. It can arrive before the first
    /// interactive pad read of a menu.
    pub panel: bool,
    /// The pointer moved since the last read.
    pub moved: bool,
    /// A press (`Some(true)`) or release of the primary button since the
    /// last read.
    pub primary_edge: Option<bool>,
    pub secondary_edge: Option<bool>,
    /// Wheel notches since the last read, positive away from the user.
    pub scroll: i32,
}

/// Where the tap gets the pointer, and where it says whether a menu is up.
/// The input crate's pointer implements it.
pub trait PointerSource: Send {
    /// The pointer's state at this pad read; `None` with no pointer.
    fn read(&mut self) -> Option<PointerInput>;
    /// The presented frame's size in pixels, for the canvas fit.
    fn output(&self) -> (u32, u32);
    /// `menu_up`: whether a guest menu takes the pad, published every read.
    fn publish_menu_up(&mut self, up: bool);
    fn receiver_changed(&mut self) {}
}

/// [`PointerSource`] over `input::pointer`: the active slot's position,
/// motion (a changed `motion_seq`), button edges and wheel notches.
pub struct InputPointer {
    seen: Option<(input::pointer::PointerId, u32)>,
    /// The game frame's size now; the 4:3 canvas size without a renderer.
    output: Option<crate::run_opts::NativeSize>,
}

impl InputPointer {
    pub fn new(output: Option<crate::run_opts::NativeSize>) -> Self {
        Self { seen: None, output }
    }
}

impl PointerSource for InputPointer {
    fn read(&mut self) -> Option<PointerInput> {
        use input::pointer::{self, Button};
        let hand = crate::pointer_cursor::panel_hand();
        let id = hand.map_or_else(pointer::active, pointer::PointerId::Hand);
        if hand.is_some() {
            // A desktop press during the headset session must not emerge
            // on the first mouse read after disconnect.
            pointer::take_edges(pointer::PointerId::Mouse);
            pointer::take_scroll(pointer::PointerId::Mouse);
        }
        let seq = pointer::motion_seq(id);
        let moved = self.seen.is_some_and(|(i, s)| i != id || s != seq);
        self.seen = Some((id, seq));
        let (edges, pos) = pointer::global().take_input(id);
        let edge = |b| match (edges.pressed(b), edges.released(b)) {
            (true, _) => Some(true),
            (false, true) => Some(false),
            _ => None,
        };
        Some(PointerInput {
            pos,
            panel: hand.is_some(),
            moved,
            primary_edge: edge(Button::Primary),
            secondary_edge: edge(Button::Secondary),
            scroll: pointer::take_scroll(id).round() as i32,
        })
    }

    fn output(&self) -> (u32, u32) {
        self.output.as_ref().map_or((640, 480), |fallback| {
            // The UI can be fitted to a display whose aspect differs from
            // its render target. Each headset eye inherits the same fit.
            crate::render_aspect::layout_report().map_or_else(|| fallback(), |(size, _, _)| size)
        })
    }

    fn receiver_changed(&mut self) {
        crate::pointer_cursor::receiver_changed();
    }

    fn publish_menu_up(&mut self, up: bool) {
        input::pointer::set_menu_up(up);
    }
}

/// What the tap tells the agent (`crate::pointer_agent`): written at each
/// pad read, read at the agent's boundaries. The process has one
/// ([`TapShared::global`]); tests make their own.
#[derive(Default)]
pub struct TapShared {
    /// Pad reads the tap has made with a menu up or not.
    reads: AtomicU64,
    /// A hover, a click or a pulse is still being walked.
    pending: AtomicBool,
    /// Click pulses the tap has held and released, including Forge tab changes.
    delivered: AtomicU64,
    out_w: AtomicU32,
    out_h: AtomicU32,
}

impl TapShared {
    pub fn global() -> Arc<TapShared> {
        static G: OnceLock<Arc<TapShared>> = OnceLock::new();
        G.get_or_init(Arc::default).clone()
    }
    pub fn reads(&self) -> u64 {
        self.reads.load(Relaxed)
    }
    pub fn pending(&self) -> bool {
        self.pending.load(Relaxed)
    }
    pub fn delivered(&self) -> u64 {
        self.delivered.load(Relaxed)
    }
    /// The presented frame's size at the last read; the canvas before any.
    pub fn output(&self) -> (u32, u32) {
        match (self.out_w.load(Relaxed), self.out_h.load(Relaxed)) {
            (0, _) | (_, 0) => (640, 480),
            o => o,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An item of a list (type 2).
    Row,
    /// A button (type 3).
    Button,
    /// An in-game Forge footer control, owned by the list screen.
    Panel(crate::forge_view::PanelAction),
    /// The tab strip (type 5) where no selected-child widget is.
    Tabs,
}

/// The widget under the pointer.
#[derive(Clone, Debug)]
pub struct Under {
    pub target: ui_audit::Target,
    pub widget: u32,
    pub kind: Kind,
    /// The list a row belongs to.
    pub list: Option<u32>,
    /// A row's datum index, or a button's `+0xf8` order.
    pub row: Option<u32>,
    /// `[x0, y0, x1, y1]` on the 640x480 canvas, Y down.
    pub rect: [f32; 4],
}

/// A frame position (0 to 1, top-left) on the 640x480 canvas, undoing the
/// window's uniform fit.
pub fn frame_to_canvas(pos: [f32; 2], output: (u32, u32)) -> [f32; 2] {
    let c = canvas_fit::CANVAS;
    let guest = [pos[0] * c[0], pos[1] * c[1]];
    match canvas_fit::window_fit(output, [c[0] / 2.0, c[1] / 2.0]) {
        Some(fit) => canvas_fit::unmap_point(fit, guest),
        None => guest,
    }
}

struct Cand {
    widget: u32,
    bounds: u32,
    kind: Kind,
    list: Option<u32>,
    row: Option<u32>,
}

fn ptr(m: &dyn GuestMemory, at: u32, offset: u32) -> Option<u32> {
    m.u32(at.checked_add(offset)?).ok().filter(|p| *p != 0)
}

// The widgets a press can reach: enabled rows (0x24c1c5 binds +0x70), buttons,
// and the selected child of a tab strip.
fn collect(m: &dyn GuestMemory, w: &Widget, parent: u32, out: &mut Vec<Cand>) {
    if !w.enabled {
        return;
    }
    match w.kind {
        ITEM => {
            let handle = m.u32(w.at + 0x70).unwrap_or(u32::MAX);
            let list = ptr(m, w.at, 0x10).filter(|p| m.u32(p + 4).ok() == Some(LIST));
            if handle != u32::MAX && list.is_some() {
                out.push(Cand {
                    widget: w.at,
                    bounds: row_bounds(m, w, parent),
                    kind: Kind::Row,
                    list,
                    row: Some(u32::from(DatumHandle(handle).index())),
                });
            }
        }
        BUTTON => out.push(Cand {
            widget: w.at,
            bounds: w.at,
            kind: Kind::Button,
            list: None,
            row: m
                .u16(w.at + 0xf8)
                .ok()
                .filter(|i| *i != u16::MAX)
                .map(u32::from),
        }),
        TABS => {
            out.push(Cand { widget: w.at, bounds: w.at, kind: Kind::Tabs, list: None, row: None });
            let selected = ptr(m, w.at, 0x70);
            for c in w.children.iter().filter(|c| Some(c.at) == selected) {
                collect(m, c, w.at, out);
            }
        }
        _ => w.children.iter().for_each(|c| collect(m, c, w.at, out)),
    }
}

// custom_games::repitch moves the children of these two lists. The
// container can still be on a different row, or have no area at all.
fn row_bounds(m: &dyn GuestMemory, item: &Widget, list: u32) -> u32 {
    let repitched = matches!(m.u32(list).ok(),
        Some(crate::ui_kit::main_menu::VTABLE | crate::custom_games::HANDLER_VTABLE));
    let usable = |at| rect_of(m, at).is_some_and(|[l, t, r, b]| l < r && t < b);
    if repitched || !usable(item.at) {
        for child in &item.children {
            if child.enabled && child.kind == ui_audit::TEXT && usable(child.at) {
                return child.at;
            }
        }
    }
    item.at
}

fn rect_of(m: &dyn GuestMemory, widget: u32) -> Option<[f32; 4]> {
    let header = WidgetHeader::read(widget, |at| m.u32(at).ok())?;
    Some(header.canvas_rect())
}

/// The widget of the menu that takes the pad, under `pos` (normalised to
/// the presented frame of `output` pixels). The last candidate in the tree
/// whose rectangle holds the point wins, as the later sibling draws over.
/// `None` with no menu, during a screen transition, or off every widget.
pub fn hit(m: &dyn GuestMemory, pos: [f32; 2], output: (u32, u32)) -> Option<Under> {
    let owner = ui_audit::pointed(m)?;
    if let Some(panel) = crate::forge_view::panel().filter(|p| p.screen == owner.target.screen) {
        if let Some((action, [l, t, r, b])) = panel.command_at(pos, output) {
            let [x0, y0] = frame_to_canvas([l, t], output);
            let [x1, y1] = frame_to_canvas([r, b], output);
            return Some(Under {
                widget: panel.screen,
                kind: Kind::Panel(action),
                target: owner.target,
                list: None,
                row: None,
                rect: [x0, y0, x1, y1],
            });
        }
        let (row, [l, t, r, b]) = panel.hit(pos, output)?;
        let [x0, y0] = frame_to_canvas([l, t], output);
        let [x1, y1] = frame_to_canvas([r, b], output);
        // A scrolled item can be rebound to another widget en route.
        // Aim at the logical list row and let the usual handler select it.
        let list = owner.list?;
        return Some(Under {
            target: owner.target,
            widget: list,
            kind: Kind::Row,
            list: Some(list),
            row: Some(row as u32),
            rect: [x0, y0, x1, y1],
        });
    }
    let tree = Widget::read(m, owner.target.screen, &mut HashSet::new(), 0, true)?;
    let mut cands = Vec::new();
    collect(m, &tree, 0, &mut cands);
    let [x, y] = frame_to_canvas(pos, output);
    cands.into_iter().rev().find_map(|c| {
        let rect = rect_of(m, c.bounds)?;
        (x >= rect[0] && x < rect[2] && y >= rect[1] && y < rect[3]).then(|| Under {
            target: owner.target.clone(),
            widget: c.widget,
            kind: c.kind,
            list: c.list,
            row: c.row,
            rect,
        })
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    fn bits(self) -> u16 {
        match self {
            Dir::Up => Buttons::DPAD_UP.0,
            Dir::Down => Buttons::DPAD_DOWN.0,
            Dir::Left => Buttons::DPAD_LEFT.0,
            Dir::Right => Buttons::DPAD_RIGHT.0,
        }
    }
}

struct Goal {
    widget: u32,
    kind: Kind,
    list: Option<u32>,
    row: Option<u32>,
    rect: [f32; 4],
    /// Started by a click: A follows when the focus arrives.
    click_at: Option<u64>,
    steps: u32,
    /// The focus before the last step, to see a step that did nothing.
    before: Option<(u32, Option<u32>)>,
}

/// The tap's state. Everything is re-read from the guest at each pad read.
pub struct PointerTap {
    inner: Option<Box<dyn InputTap>>,
    source: Box<dyn PointerSource>,
    ports: HashMap<u32, u32>,
    clock: Box<dyn Fn() -> u64 + Send>,
    goal: Option<Goal>,
    /// Bits held, and reads left to hold them.
    hold: Option<(u16, u32)>,
    /// Reads of neutral pad left after a pulse.
    gap: u32,
    queued: Option<u16>,
    screen: u32,
    // React once per target, even on a stationary first sample. Noise
    // inside one row must not restart a walk or defeat its step limit.
    hover: Option<(u32, Option<u32>)>,
    shared: Arc<TapShared>,
}

impl PointerTap {
    pub fn new(inner: Option<Box<dyn InputTap>>, source: Box<dyn PointerSource>) -> Self {
        // The host's clock: std's Instant panics in the browser.
        let start = timeline::host_clock::Instant::now();
        Self::with_clock(inner, source, Box::new(move || start.elapsed().as_millis() as u64))
    }

    pub fn with_clock(
        inner: Option<Box<dyn InputTap>>,
        source: Box<dyn PointerSource>,
        clock: Box<dyn Fn() -> u64 + Send>,
    ) -> Self {
        Self {
            inner,
            source,
            ports: HashMap::new(),
            clock,
            goal: None,
            hold: None,
            gap: 0,
            queued: None,
            screen: 0,
            hover: None,
            shared: TapShared::global(),
        }
    }

    /// The same tap reporting to `shared` rather than the process's.
    #[cfg(test)]
    pub fn with_shared(mut self, shared: Arc<TapShared>) -> Self {
        self.shared = shared;
        self
    }

    fn reset(&mut self) {
        // A menu may close on the first read of a pulse. Count that
        // press, but never carry the second read onto the next screen.
        if let Some((bits, _)) = self.hold {
            self.finish_pulse(bits);
        }
        self.goal = None;
        self.hold = None;
        self.gap = 0;
        self.queued = None;
        self.hover = None;
    }

    fn finish_pulse(&self, bits: u16) {
        if bits & (A | B) != 0
            || (self.goal.is_none() && (bits == Dir::Left.bits() || bits == Dir::Right.bits()))
        {
            self.shared.delivered.fetch_add(1, Relaxed);
        }
    }

    /// The pad bits to add at this read.
    pub fn bits(&mut self, m: &dyn GuestMemory) -> u16 {
        crate::pointer_cursor::note_species(m);
        let bits = self.step(m);
        let s = &self.shared;
        let (w, h) = self.source.output();
        s.out_w.store(w, Relaxed);
        s.out_h.store(h, Relaxed);
        s.pending.store(
            self.goal.is_some() || self.hold.is_some() || self.gap > 0 || self.queued.is_some(),
            Relaxed,
        );
        s.reads.fetch_add(1, Relaxed);
        bits
    }

    fn step(&mut self, m: &dyn GuestMemory) -> u16 {
        let input = self.source.read();
        let owner = ui_audit::pointed(m);
        // A pending Pause screen still owns the headset pad. Keep the
        // floating view through the transition, without dispatching input.
        let panel = input.is_some_and(|p| p.panel);
        let occupied = panel && crate::ui_watch::controller_has_screen(&crate::layout_glue::ReadGm(m), PORT);
        self.source.publish_menu_up(owner.is_some() || occupied);
        let changed = owner.as_ref().map_or(0, |o| o.target.screen) != self.screen;
        if changed {
            self.source.receiver_changed();
        }
        let Some(owner) = owner else {
            self.reset();
            self.screen = 0;
            return 0;
        };
        if owner.target.screen != self.screen {
            self.reset();
            self.screen = owner.target.screen;
        }
        let output = self.source.output();
        let now = (self.clock)();

        if let Some(p) = input {
            if p.secondary_edge == Some(true) {
                self.queued = Some(B);
            }
            if p.scroll != 0 {
                // A wheel notch is one step; the hover rests.
                self.goal = None;
                self.queued = Some(if p.scroll > 0 { Dir::Up } else { Dir::Down }.bits());
            }
            let under = p.pos.and_then(|pos| hit(m, pos, output));
            let hover = under.as_ref().map(|u| (u.widget, u.row));
            let left_panel = !p.panel && self.hover.is_some();
            let acquire = if p.panel { self.hover != hover } else { p.moved && !left_panel };
            self.hover = if p.panel { hover } else { None };
            if left_panel || (p.panel && p.pos.is_none()) {
                // A miss, a stick takeover or lost tracking cancels a walk.
                self.goal = None;
                self.queued = None;
                if self.hold.is_some_and(|(bits, _)| bits & (A | B) == 0) {
                    self.hold = None;
                }
            }
            if acquire
                && self
                    .goal
                    .as_ref()
                    .is_none_or(|goal| goal.click_at.is_none())
            {
                self.goal = under
                    .as_ref()
                    .filter(|u| !matches!(u.kind, Kind::Panel(_)))
                    .map(|u| Self::goal_of(u, None));
            }
            if p.primary_edge == Some(true) && !(p.panel && changed)
                && let Some(u) = under
            {
                if let Kind::Panel(command) = u.kind {
                    use crate::forge_view::PanelAction;
                    self.goal = None;
                    self.queued = Some(match command {
                        PanelAction::Back => B,
                        PanelAction::Select => A,
                        PanelAction::Left => Dir::Left.bits(),
                        PanelAction::Right => Dir::Right.bits(),
                    });
                } else {
                    self.goal = Some(Self::goal_of(&u, Some(now)));
                }
            }
        }

        if let Some((bits, left)) = self.hold {
            self.hold = (left > 1).then_some((bits, left - 1));
            if self.hold.is_none() {
                self.gap = HOLD_READS;
                self.finish_pulse(bits);
            }
            return bits;
        }
        if self.gap > 0 {
            self.gap -= 1;
            return 0;
        }
        if let Some(bits) = self.queued.take() {
            self.hold = Some((bits, HOLD_READS - 1));
            return bits;
        }
        let Some(goal) = &mut self.goal else { return 0 };
        if goal.kind == Kind::Tabs {
            logging::gap!(
                (),
                "menu pointer: screen {} has a tab strip under the pointer; the pointer leaves it to the pad",
                owner.target.id
            );
            self.goal = None;
            return 0;
        }
        if goal.click_at.is_some_and(|t| now.saturating_sub(t) > CLICK_MS) {
            self.goal = None;
            return 0;
        }
        // Scrolling can rebind a visible widget while the pad walks.
        // Confirm the logical row even when the widget address survived.
        let arrived = if goal.kind == Kind::Row && goal.row.is_some() {
            owner.list == goal.list && owner.row == goal.row
        } else {
            focused(m, owner.leaf, goal.widget)
        };
        if arrived {
            let click = goal.click_at.is_some();
            self.goal = None;
            if click {
                self.hold = Some((A, HOLD_READS - 1));
                return A;
            }
            return 0;
        }
        let here = (owner.leaf, owner.row);
        if goal.before == Some(here) || goal.steps >= MAX_STEPS {
            // The last step did not move the focus: an edge, or a widget
            // the d-pad cannot reach.
            self.goal = None;
            return 0;
        }
        let Some(dir) = direction(m, &owner, goal) else {
            self.goal = None;
            return 0;
        };
        // Traversing several rows takes four pad reads per step. Give
        // each successful move the same grace even on a slow frame.
        if goal.click_at.is_some() {
            goal.click_at = Some(now);
        }
        goal.before = Some(here);
        goal.steps += 1;
        self.hold = Some((dir.bits(), HOLD_READS - 1));
        dir.bits()
    }

    fn goal_of(u: &Under, click_at: Option<u64>) -> Goal {
        Goal {
            widget: u.widget,
            kind: u.kind,
            list: u.list,
            row: u.row,
            rect: u.rect,
            click_at,
            steps: 0,
            before: None,
        }
    }
}

/// Whether the focused leaf is the widget or inside it.
fn focused(m: &dyn GuestMemory, leaf: u32, widget: u32) -> bool {
    let mut at = leaf;
    for _ in 0..64 {
        if at == widget {
            return true;
        }
        match ptr(m, at, 0x10) {
            Some(p) => at = p,
            None => return false,
        }
    }
    false
}

fn direction(m: &dyn GuestMemory, owner: &ui_audit::Pointed, goal: &Goal) -> Option<Dir> {
    if let (Some(list), Some(row), Some(have)) = (goal.list, goal.row, owner.row)
        && owner.list == Some(list)
        && goal.kind == Kind::Row
    {
        return Some(if row > have { Dir::Down } else { Dir::Up });
    }
    let from = rect_of(m, owner.leaf)?;
    let centre = |r: [f32; 4]| [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
    let (a, b) = (centre(from), centre(goal.rect));
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    Some(if dx.abs() > dy.abs() {
        if dx > 0.0 { Dir::Right } else { Dir::Left }
    } else if dy > 0.0 {
        Dir::Down
    } else {
        Dir::Up
    })
}

impl InputTap for PointerTap {
    fn read(&mut self, handle: u32, status: &mut u32, packet: &mut [u8; PACKET]) {
        self.read_with_memory(handle, status, packet, None);
    }

    fn read_with_memory(
        &mut self,
        handle: u32,
        status: &mut u32,
        packet: &mut [u8; PACKET],
        memory: Option<&dyn xapi::GuestMemory>,
    ) {
        if *status == 0
            && self.ports.get(&handle) == Some(&PORT)
            && let Some(mem) = memory
        {
            let bits = self.bits(&XMem(mem));
            if bits != 0 {
                let raw: &[u8; Gamepad::SIZE] =
                    (&packet[4..]).try_into().expect("a packet is a number and a gamepad");
                let mut pad = Gamepad::from_bytes(raw);
                apply_pulse(&mut pad, bits);
                packet[4..].copy_from_slice(&pad.to_bytes());
            }
        }
        if let Some(t) = &mut self.inner {
            t.read_with_memory(handle, status, packet, memory);
        }
        // What the pad holds as the guest reads it, for screens that take
        // only a fresh press (`ui_kit::input::HeldLatch`).
        if *status == 0 {
            let raw: &[u8; Gamepad::SIZE] =
                (&packet[4..]).try_into().expect("a packet is a number and a gamepad");
            crate::ui_kit::input::pad_read(handle, crate::ui_kit::input::held_mask(&Gamepad::from_bytes(raw)));
        } else {
            crate::ui_kit::input::pad_closed(handle);
        }
    }

    fn look(&mut self, handle: u32, turn: &mut xapi::tap::Turn) {
        if let Some(t) = &mut self.inner {
            t.look(handle, turn);
        }
    }

    fn sync(&mut self, input: &mut input::InputManager) {
        match &mut self.inner {
            Some(t) => t.sync(input),
            None => input.sync(),
        }
    }

    fn restore_input(&mut self, cursor: u64, input: &mut input::InputManager) -> Result<(), String> {
        match &mut self.inner {
            Some(t) => t.restore_input(cursor, input),
            None => Ok(()),
        }
    }

    fn opened(&mut self, handle: u32, port: u32) {
        self.ports.insert(handle, port);
        if let Some(t) = &mut self.inner {
            t.opened(handle, port);
        }
    }

    fn closed(&mut self, handle: u32) {
        self.ports.remove(&handle);
        crate::ui_kit::input::pad_closed(handle);
        if let Some(t) = &mut self.inner {
            t.closed(handle);
        }
    }

    fn cursor(&self) -> Option<u64> {
        self.inner.as_ref().and_then(|t| t.cursor())
    }

    fn seek(&mut self, cursor: u64) -> Result<(), String> {
        match &mut self.inner {
            Some(t) => t.seek(cursor),
            None => Ok(()),
        }
    }
}

struct XMem<'a>(&'a dyn xapi::GuestMemory);

impl GuestMemory for XMem<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.0.read(addr, buf).map_err(|_| MemFault {
            addr,
            len: buf.len() as u32,
            write: false,
        })
    }
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), MemFault> {
        Err(MemFault { addr, len: buf.len() as u32, write: true })
    }
}

/// Wraps `xapi`'s input tap (a recording's, a replay's, or none) in the
/// pointer. Call once, before the agent installs its own tap over the result.
pub fn install_tap<S: xapi::Storage>(
    xapi: Option<&Mutex<xapi::Xapi<S>>>,
    source: Box<dyn PointerSource>,
) {
    let Some(x) = xapi else { return };
    let mut x = x.lock().unwrap_or_else(|e| e.into_inner());
    let inner = x.take_input_tap();
    x.set_input_tap(Some(Box::new(PointerTap::new(inner, source))));
}

#[cfg(test)]
#[path = "pointer_tap_tests.rs"]
pub mod tests;
