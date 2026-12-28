//! Pointers over the game's menus: the host mouse and VR hands as screen
//! positions, buttons and scroll, shared lock-free between the window feed
//! (writers) and the pad read (reader). See `docs/platform/input/input.md`,
//! "Menu pointer".
//!
//! A pointer's position is normalised to the presented frame, top-left
//! origin, `[0, 1]` on both axes; `None` is off screen. The active pointer
//! is the one that last moved or was pressed. `menu_up` says a menu owns
//! the screen (set by the pad read), so the window routes the mouse here
//! rather than to mouse look.

use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed,
};

/// VR hands the global state has slots for.
pub const HANDS: usize = 2;
/// Slots in the global state: the mouse, then the hands.
pub const SLOTS: usize = 1 + HANDS;

/// Scroll is stored in thousandths of a notch.
const NOTCH: f32 = 1000.0;
/// Position bits for "off screen": a NaN pair no clamped position has.
const OFF: u64 = u64::MAX;

/// Which pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerId {
    Mouse,
    /// A VR hand, by index.
    Hand(u8),
}

impl PointerId {
    fn slot(self) -> usize {
        match self {
            Self::Mouse => 0,
            Self::Hand(h) => 1 + h as usize,
        }
    }

    fn from_slot(slot: usize) -> Self {
        if slot == 0 { Self::Mouse } else { Self::Hand((slot - 1) as u8) }
    }
}

/// A pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Click: the game's A.
    Primary,
    /// Back: the game's B.
    Secondary,
}

/// One controller's menu ray and trigger from a headset pose.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
pub struct HandSample {
    pub pos: Option<[f32; 2]>,
    pub down: bool,
    /// The trigger was pulled, even if it was released before this sample.
    pub pressed: bool,
}

impl Button {
    const fn bit(self) -> u8 {
        match self {
            Self::Primary => 1,
            Self::Secondary => 2,
        }
    }
}

/// Button transitions since the last [`Pointers::take_edges`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub primary_pressed: bool,
    pub primary_released: bool,
    pub secondary_pressed: bool,
    pub secondary_released: bool,
}

impl Edges {
    /// A press of `b` was seen.
    pub fn pressed(&self, b: Button) -> bool {
        match b {
            Button::Primary => self.primary_pressed,
            Button::Secondary => self.secondary_pressed,
        }
    }

    /// A release of `b` was seen.
    pub fn released(&self, b: Button) -> bool {
        match b {
            Button::Primary => self.primary_released,
            Button::Secondary => self.secondary_released,
        }
    }
}

struct Slot {
    /// `x.to_bits() << 32 | y.to_bits()`, or [`OFF`].
    pos: AtomicU64,
    /// A hand press and its position are one atomic event. A later
    /// hover must never move a queued press before the next pad read.
    hand_press: AtomicU64,
    /// Buttons held now.
    held: AtomicU8,
    /// Presses since the last take, by button bit.
    pressed: AtomicU8,
    /// Releases since the last take, by button bit.
    released: AtomicU8,
    /// Thousandths of a notch since the last take.
    scroll: AtomicI32,
    /// Counts position changes.
    seq: AtomicU32,
}

impl Slot {
    const fn new() -> Self {
        Self {
            pos: AtomicU64::new(OFF),
            hand_press: AtomicU64::new(OFF),
            held: AtomicU8::new(0),
            pressed: AtomicU8::new(0),
            released: AtomicU8::new(0),
            scroll: AtomicI32::new(0),
            seq: AtomicU32::new(0),
        }
    }
}

/// `N` pointer slots; slot 0 is the mouse, the rest are hands. The process
/// has one ([`SLOTS`], the free functions); tests make their own.
pub struct Pointers<const N: usize> {
    slots: [Slot; N],
    active: AtomicUsize,
    menu_up: AtomicBool,
}

impl<const N: usize> Default for Pointers<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Pointers<N> {
    pub const fn new() -> Self {
        Self {
            slots: [const { Slot::new() }; N],
            active: AtomicUsize::new(0),
            menu_up: AtomicBool::new(false),
        }
    }

    fn slot(&self, id: PointerId) -> Option<&Slot> {
        self.slots.get(id.slot())
    }

    /// Moves a pointer (`None`: off screen). A position that differs from
    /// the last makes it the active pointer. Non-finite positions are
    /// ignored; others are clamped to the frame.
    pub fn set_pos(&self, id: PointerId, pos: Option<[f32; 2]>) {
        if self.write_pos(id, pos) && pos.is_some() {
            self.active.store(id.slot(), Relaxed);
        }
    }

    fn write_pos(&self, id: PointerId, pos: Option<[f32; 2]>) -> bool {
        let Some(s) = self.slot(id) else { return false };
        let bits = match pos {
            None => OFF,
            Some([x, y]) => {
                if !(x.is_finite() && y.is_finite()) {
                    return false;
                }
                (u64::from(x.clamp(0.0, 1.0).to_bits()) << 32)
                    | u64::from(y.clamp(0.0, 1.0).to_bits())
            }
        };
        let was = s.pos.swap(bits, Relaxed);
        if was != bits {
            s.seq.fetch_add(1, Relaxed);
        }
        was != bits
    }

    /// Publishes both rays without letting small tracking movements from
    /// the other hand steal focus. A trigger press always selects its ray.
    pub fn set_hand_samples(&self, samples: [HandSample; HANDS]) {
        let before = self.active();
        let mut entered = false;
        let visible = samples.map(|s| s.pos.filter(|xy| xy.iter().all(|v| (0.0..=1.0).contains(v))));
        for (i, pos) in visible.iter().copied().enumerate() {
            let id = PointerId::Hand(i as u8);
            entered |= pos.is_some() && self.pos(id).is_none();
            self.write_pos(id, pos);
            if let Some(slot) = self.slot(id) {
                let bit = Button::Primary.bit();
                if pos.is_none() {
                    slot.held.fetch_and(!bit, Relaxed);
                    slot.hand_press.store(OFF, Relaxed);
                    slot.pressed.fetch_and(!bit, Relaxed);
                    slot.released.fetch_and(!bit, Relaxed);
                } else if samples[i].down {
                    slot.held.fetch_or(bit, Relaxed);
                } else {
                    slot.held.fetch_and(!bit, Relaxed);
                }
            }
        }
        let live = |i: usize| visible[i].is_some() && self.slot(PointerId::Hand(i as u8)).is_some();
        let press = |i: usize| live(i) && samples[i].pressed;
        let current = match before {
            PointerId::Hand(h) if usize::from(h) < HANDS => Some(usize::from(h)),
            _ => None,
        };
        let hit = current.filter(|&i| press(i)).or_else(|| (0..HANDS).rev().find(|&i| press(i)));
        if let Some(i) = hit {
            let id = PointerId::Hand(i as u8);
            if let Some(slot) = self.slot(id) {
                slot.hand_press.store(slot.pos.load(Relaxed), Relaxed);
                self.active.store(id.slot(), Relaxed);
            }
        } else if !current.is_some_and(live) && (entered || current.is_some()) {
            let next = (0..HANDS).rev().find(|&i| live(i))
                .map_or(PointerId::Mouse, |i| PointerId::Hand(i as u8));
            let _ = self.active.compare_exchange(before.slot(), next.slot(), Relaxed, Relaxed);
        }
    }

    /// Where the pointer is; `None` off screen.
    pub fn pos(&self, id: PointerId) -> Option<[f32; 2]> {
        let bits = self.slot(id)?.pos.load(Relaxed);
        (bits != OFF)
            .then(|| [f32::from_bits((bits >> 32) as u32), f32::from_bits(bits as u32)])
    }

    /// Counts changes of position (including leaving and entering the
    /// screen); wraps.
    pub fn motion_seq(&self, id: PointerId) -> u32 {
        self.slot(id).map_or(0, |s| s.seq.load(Relaxed))
    }

    /// A button goes down or up. A press makes the pointer active; a
    /// repeat of the held state records no edge.
    pub fn set_button(&self, id: PointerId, b: Button, down: bool) {
        let Some(s) = self.slot(id) else { return };
        let bit = b.bit();
        if down {
            if s.held.fetch_or(bit, Relaxed) & bit == 0 {
                s.pressed.fetch_or(bit, Relaxed);
                self.active.store(id.slot(), Relaxed);
            }
        } else if s.held.fetch_and(!bit, Relaxed) & bit != 0 {
            s.released.fetch_or(bit, Relaxed);
        }
    }

    /// Whether the button is held now.
    pub fn held(&self, id: PointerId, b: Button) -> bool {
        self.slot(id).is_some_and(|s| s.held.load(Relaxed) & b.bit() != 0)
    }

    /// Adds scroll (notches, up positive). Non-finite is ignored.
    pub fn add_scroll(&self, id: PointerId, notches: f32) {
        if let Some(s) = self.slot(id)
            && notches.is_finite()
        {
            s.scroll.fetch_add((notches * NOTCH).round() as i32, Relaxed);
        }
    }

    /// The scroll since the last take, in notches; clears it.
    pub fn take_scroll(&self, id: PointerId) -> f32 {
        self.slot(id).map_or(0.0, |s| s.scroll.swap(0, Relaxed) as f32 / NOTCH)
    }

    /// The button transitions since the last take; clears them.
    pub fn take_edges(&self, id: PointerId) -> Edges {
        self.take_input(id).0
    }

    /// Take edges together with the point to hit-test this read.
    pub fn take_input(&self, id: PointerId) -> (Edges, Option<[f32; 2]>) {
        let Some(s) = self.slot(id) else { return (Edges::default(), None) };
        let press = s.hand_press.swap(OFF, Relaxed);
        let point = if press == OFF {
            self.pos(id)
        } else {
            Some([f32::from_bits((press >> 32) as u32), f32::from_bits(press as u32)])
        };
        let (p, r) = (s.pressed.swap(0, Relaxed), s.released.swap(0, Relaxed));
        (Edges {
            primary_pressed: press != OFF || p & Button::Primary.bit() != 0,
            primary_released: r & Button::Primary.bit() != 0,
            secondary_pressed: p & Button::Secondary.bit() != 0,
            secondary_released: r & Button::Secondary.bit() != 0,
        }, point)
    }

    /// The pointer that last moved or was pressed (the mouse until one has).
    pub fn active(&self) -> PointerId {
        PointerId::from_slot(self.active.load(Relaxed).min(N.saturating_sub(1)))
    }

    /// Whether a menu owns the screen.
    pub fn menu_up(&self) -> bool {
        self.menu_up.load(Relaxed)
    }

    /// Sets [`menu_up`](Self::menu_up); returns the value it had.
    pub fn set_menu_up(&self, up: bool) -> bool {
        self.menu_up.swap(up, Relaxed)
    }
}

static GLOBAL: Pointers<SLOTS> = Pointers::new();

/// The process's pointers, for a caller that takes them as a value (the
/// agent's `pointer.*` methods).
pub fn global() -> &'static Pointers<SLOTS> {
    &GLOBAL
}

/// [`Pointers::set_pos`] on the process's pointers.
pub fn set_pos(id: PointerId, pos: Option<[f32; 2]>) {
    GLOBAL.set_pos(id, pos);
}
/// [`Pointers::pos`].
pub fn pos(id: PointerId) -> Option<[f32; 2]> {
    GLOBAL.pos(id)
}
/// [`Pointers::motion_seq`].
pub fn motion_seq(id: PointerId) -> u32 {
    GLOBAL.motion_seq(id)
}
/// [`Pointers::set_button`].
pub fn set_button(id: PointerId, b: Button, down: bool) {
    GLOBAL.set_button(id, b, down);
}
/// [`Pointers::held`].
pub fn held(id: PointerId, b: Button) -> bool {
    GLOBAL.held(id, b)
}
/// [`Pointers::add_scroll`].
pub fn add_scroll(id: PointerId, notches: f32) {
    GLOBAL.add_scroll(id, notches);
}
/// [`Pointers::take_scroll`].
pub fn take_scroll(id: PointerId) -> f32 {
    GLOBAL.take_scroll(id)
}
/// [`Pointers::take_edges`].
pub fn take_edges(id: PointerId) -> Edges {
    GLOBAL.take_edges(id)
}
/// [`Pointers::active`].
pub fn active() -> PointerId {
    GLOBAL.active()
}
/// [`Pointers::menu_up`].
pub fn menu_up() -> bool {
    GLOBAL.menu_up()
}
/// [`Pointers::set_menu_up`]: returns the previous value.
pub fn set_menu_up(up: bool) -> bool {
    GLOBAL.set_menu_up(up)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PointerId::{Hand, Mouse};

    #[test]
    fn the_last_pointer_to_move_or_press_is_active() {
        let p = Pointers::<SLOTS>::new();
        assert_eq!(p.active(), Mouse);
        p.set_pos(Hand(1), Some([0.5, 0.5]));
        assert_eq!(p.active(), Hand(1));
        p.set_pos(Mouse, Some([0.1, 0.2]));
        assert_eq!(p.active(), Mouse);
        p.set_button(Hand(0), Button::Primary, true);
        assert_eq!(p.active(), Hand(0));
        // A move to where it already is changes nothing.
        p.set_pos(Mouse, Some([0.1, 0.2]));
        assert_eq!(p.active(), Hand(0));
        // Leaving the screen does not take over.
        p.set_pos(Hand(1), None);
        assert_eq!(p.active(), Hand(0));
    }

    #[test]
    fn both_menu_rays_move_but_the_trigger_owns_the_click() {
        let p = Pointers::<SLOTS>::new();
        let left = HandSample { pos: Some([0.25, 0.4]), down: false, pressed: true };
        let right = HandSample { pos: Some([0.75, 0.4]), ..HandSample::default() };
        p.set_hand_samples([left, right]);
        assert_eq!(p.active(), Hand(0));
        assert_eq!(p.pos(Hand(1)), right.pos);
        assert!(p.take_edges(Hand(0)).primary_pressed);
        assert!(!p.held(Hand(0), Button::Primary));

        p.set_hand_samples([
            HandSample { pressed: false, ..left },
            HandSample { pos: Some([0.8, 0.3]), ..right },
        ]);
        assert_eq!(p.active(), Hand(0));
        assert!(!p.take_edges(Hand(0)).primary_pressed);
        p.set_hand_samples([HandSample::default(), right]);
        assert_eq!(p.active(), Hand(1));
        p.set_hand_samples([HandSample::default(); HANDS]);
        assert_eq!(p.active(), Mouse);
        assert_eq!(p.pos(Hand(1)), None);
    }

    #[test]
    fn a_release_and_a_new_aim_do_not_retarget_a_queued_press() {
        let p = Pointers::<SLOTS>::new();
        let press = HandSample { pos: Some([0.5, 0.41]), down: true, pressed: true };
        let hover = HandSample { pos: Some([0.5, 0.51]), ..Default::default() };
        p.set_hand_samples([press, HandSample::default()]);
        p.set_hand_samples([hover, HandSample::default()]);
        let (edges, point) = p.take_input(Hand(0));
        assert!(edges.primary_pressed);
        assert_eq!(point, press.pos);
        assert_eq!(p.take_input(Hand(0)), (Edges::default(), hover.pos));
        p.set_hand_samples([press, HandSample::default()]);
        p.set_hand_samples(Default::default());
        assert_eq!(p.take_input(Hand(0)), (Edges::default(), None));
    }

    #[test]
    fn off_screen_clamping_and_sequence() {
        let p = Pointers::<SLOTS>::new();
        assert_eq!(p.pos(Mouse), None);
        p.set_pos(Mouse, Some([0.25, 0.75]));
        assert_eq!(p.pos(Mouse), Some([0.25, 0.75]));
        p.set_pos(Mouse, Some([2.0, -1.0]));
        assert_eq!(p.pos(Mouse), Some([1.0, 0.0]));
        p.set_pos(Mouse, Some([f32::NAN, 0.5]));
        assert_eq!(p.pos(Mouse), Some([1.0, 0.0]));
        let seq = p.motion_seq(Mouse);
        p.set_pos(Mouse, Some([1.0, 0.0]));
        assert_eq!(p.motion_seq(Mouse), seq, "no move, no tick");
        p.set_pos(Mouse, None);
        assert_eq!(p.pos(Mouse), None);
        assert_eq!(p.motion_seq(Mouse), seq + 1);
    }

    #[test]
    fn scroll_accumulates_until_taken() {
        let p = Pointers::<SLOTS>::new();
        p.add_scroll(Mouse, 1.0);
        p.add_scroll(Mouse, 0.5);
        p.add_scroll(Mouse, -3.0);
        p.add_scroll(Mouse, f32::INFINITY);
        p.add_scroll(Hand(0), 2.0);
        assert_eq!(p.take_scroll(Mouse), -1.5);
        assert_eq!(p.take_scroll(Mouse), 0.0);
        assert_eq!(p.take_scroll(Hand(0)), 2.0);
    }

    #[test]
    fn edges_are_read_once_and_held_state_persists() {
        let p = Pointers::<SLOTS>::new();
        p.set_button(Mouse, Button::Primary, true);
        p.set_button(Mouse, Button::Primary, true);
        p.set_button(Mouse, Button::Secondary, false);
        let e = p.take_edges(Mouse);
        assert!(e.pressed(Button::Primary) && !e.released(Button::Primary));
        assert!(!e.pressed(Button::Secondary) && !e.released(Button::Secondary));
        assert_eq!(p.take_edges(Mouse), Edges::default());
        assert!(p.held(Mouse, Button::Primary));
        p.set_button(Mouse, Button::Primary, false);
        assert!(p.take_edges(Mouse).released(Button::Primary));
        assert!(!p.held(Mouse, Button::Primary));
    }

    #[test]
    fn a_press_and_release_between_takes_shows_both() {
        let p = Pointers::<SLOTS>::new();
        p.set_button(Hand(1), Button::Secondary, true);
        p.set_button(Hand(1), Button::Secondary, false);
        let e = p.take_edges(Hand(1));
        assert!(e.pressed(Button::Secondary) && e.released(Button::Secondary));
    }

    #[test]
    fn slot_count_is_a_parameter_and_unknown_pointers_are_inert() {
        let p = Pointers::<1>::new();
        p.set_pos(Hand(0), Some([0.5, 0.5]));
        p.set_button(Hand(0), Button::Primary, true);
        assert_eq!(p.pos(Hand(0)), None);
        assert_eq!(p.active(), Mouse);
        assert_eq!(p.take_edges(Hand(0)), Edges::default());
    }

    #[test]
    fn menu_up_reports_the_previous_value() {
        let p = Pointers::<SLOTS>::new();
        assert!(!p.menu_up());
        assert!(!p.set_menu_up(true));
        assert!(p.menu_up());
        assert!(p.set_menu_up(false));
    }
}
