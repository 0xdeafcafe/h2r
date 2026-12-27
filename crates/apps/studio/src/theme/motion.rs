//! Motion: the hover, press, slide and fade transitions every shared
//! control draws through (docs/apps/studio/design-standards.md, "Motion").
//!
//! One small table keyed by a `u32` (an ImGui id, or one hashed from a
//! strip's id): [`fade`] eases a value between 0 and 1 toward a flag,
//! linear, with its own rise and fall; [`slide`] eases a position toward
//! a target, ease-out cubic, restarting from where it is when the target
//! moves. A key is made at rest (a fade at 0 or at its target when it
//! first shows hovered, a slide at its target), so nothing animates on
//! first sight. An entry two frames leave untouched is dropped.
//!
//! The idle rule: [`end_frame`] says whether any value is still between
//! rest and target, and the frame loop asks for another frame only then
//! (`crate::perf::keep_drawing("motion")`). With nothing mid-transition the
//! window may idle. With the system's Reduce Motion on (macOS
//! `accessibilityDisplayShouldReduceMotion`, [`set_reduced`]) every value
//! snaps to its target.
use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::Ui;

#[derive(Clone, Copy, Debug)]
struct Entry {
    /// The value drawn this frame.
    value: f32,
    /// A slide's start and end, and its progress 0..=1.
    from: f32,
    to: f32,
    t: f32,
    /// The frame it was last touched in.
    seen: u64,
    /// Two callers touched it in one frame with different targets: it
    /// snaps from then on, rather than restarting every frame and never
    /// settling, until a frame leaves it out.
    contested: bool,
}

#[derive(Default)]
struct Table {
    entries: HashMap<u32, Entry>,
    frame: u64,
    dt: f32,
    /// The system's Reduce Motion ([`set_reduced`]), and a caller's
    /// override of it ([`force_reduced`]: headless captures snap).
    reduced: bool,
    forced: Option<bool>,
    /// The ImGui frame [`sync`] last started a motion frame for.
    imgui: Option<usize>,
}

/// The longest step one frame advances a transition, seconds.
pub const MAX_STEP: f32 = 1.0 / 30.0;
/// A slide target closer than this to the last is the same target (layout
/// jitter does not restart it).
const EPS: f32 = 0.01;

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(Table::default());
}

/// Start a frame `dt` seconds after the last: drops the entries the last
/// frame did not touch and starts a new frame number.
pub fn begin_frame(dt: f32) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        let frame = t.frame;
        t.entries.retain(|_, e| e.seen.saturating_add(1) >= frame);
        t.frame += 1;
        // Capped at a 30 Hz step: the first frame after an idle wait (up to
        // 100 ms, `perf::Redraw`) would otherwise finish an 80 ms hover in
        // one jump.
        t.dt = if dt.is_finite() { dt.clamp(0.0, MAX_STEP) } else { 0.0 };
    });
}

/// Follow ImGui: the first motion call of each ImGui frame starts a motion
/// frame with that frame's delta time. Every `Ui` helper below calls it,
/// so a control animates in any window loop, not only Studio's.
pub fn sync(_ui: &Ui) {
    sync_current();
}

/// [`sync`] on the current ImGui context, for painters that hold no `Ui`
/// ([`super::paint_face`]). False with no context: the caller snaps.
fn sync_current() -> bool {
    use dear_imgui_rs::sys;
    // SAFETY: reads the frame count and delta time of the current context,
    // checked non-null first.
    let (n, dt) = unsafe {
        if sys::igGetCurrentContext().is_null() {
            return false;
        }
        (sys::igGetFrameCount() as usize, (*sys::igGetIO_Nil()).DeltaTime)
    };
    if TABLE.with(|t| t.borrow().imgui) != Some(n) {
        begin_frame(dt);
        TABLE.with(|t| t.borrow_mut().imgui = Some(n));
    }
    true
}

/// The last item's ImGui id (0 with none or no context).
fn last_item() -> u32 {
    use dear_imgui_rs::sys;
    // SAFETY: the last item's id in the current context, checked non-null.
    unsafe { if sys::igGetCurrentContext().is_null() { 0 } else { sys::igGetItemID() } }
}

/// The last item's hover and press, eased, for a painter with no `Ui`:
/// `(hover, press)`, each 0..=1. Hover rises over `ANIM_HOVER_IN` and
/// falls over `ANIM_HOVER_OUT`; a press lands at once and lets go over
/// `ANIM_HOVER_IN`, so a click reads the moment it lands.
pub fn item_states(hovered: bool, held: bool) -> (f32, f32) {
    let key = last_item();
    if key == 0 || !sync_current() {
        return (f32::from(u8::from(hovered || held)), f32::from(u8::from(held)));
    }
    (
        fade(key, hovered || held, super::ANIM_HOVER_IN, super::ANIM_HOVER_OUT),
        fade(salted(key, 1), held, 0.0, super::ANIM_HOVER_IN),
    )
}

/// The last item's hover, eased: 0 at rest, 1 hovered (rise
/// `ANIM_HOVER_IN`, fall `ANIM_HOVER_OUT`). Keyed by the item's ImGui id;
/// an item with no id (id 0) snaps.
pub fn hover(ui: &Ui, hovered: bool) -> f32 {
    hover_key(ui, ui.item_id().raw(), hovered)
}

/// [`hover`] for an explicit key (a row painted after its item, a
/// splitter, a drawn cell).
pub fn hover_key(ui: &Ui, key: u32, hovered: bool) -> f32 {
    sync(ui);
    if key == 0 {
        return if hovered { 1.0 } else { 0.0 };
    }
    fade(key, hovered, super::ANIM_HOVER_IN, super::ANIM_HOVER_OUT)
}

/// A slide on `key` toward `target`, synced to ImGui's frame.
pub fn slide_ui(ui: &Ui, key: u32, target: f32, dur: f32) -> f32 {
    sync(ui);
    slide(key, target, dur)
}

/// A fade on `key`, synced to ImGui's frame.
pub fn fade_ui(ui: &Ui, key: u32, on: bool, rise: f32, fall: f32) -> f32 {
    sync(ui);
    fade(key, on, rise, fall)
}

/// End the frame: whether any value is still moving, so the loop draws
/// another frame. `false` lets the window idle.
pub fn end_frame() -> bool {
    TABLE.with(|t| {
        let t = t.borrow();
        t.entries.values().any(|e| e.seen == t.frame && !e.contested && e.value != e.to)
    })
}

/// A fade in on `key` over `rise` seconds (0 snaps) on the current ImGui
/// context, for a pass with no `Ui` (a popup's fade in,
/// `theme::fade_floating`). 1 with no context.
pub fn fade_ui_current(key: u32, rise: f32) -> f32 {
    if !sync_current() {
        return 1.0;
    }
    fade(key, true, rise, 0.0)
}

/// [`end_frame`] for the ImGui frame being drawn: a frame no control
/// touched has nothing moving.
pub fn settle(ui: &Ui) -> bool {
    sync(ui);
    end_frame()
}

/// Whether `key` has an entry (touched in the last two frames).
pub fn known(key: u32) -> bool {
    TABLE.with(|t| t.borrow().entries.contains_key(&key))
}

/// Whether `key` is away from rest (above 0 or heading up): a painter of
/// many small cells touches only the hovered one and the ones still
/// fading, rather than one entry per cell every frame.
pub fn live(key: u32) -> bool {
    TABLE.with(|t| t.borrow().entries.get(&key).is_some_and(|e| e.value > 0.0 || e.to > 0.0))
}

/// Snap every transition while `on` (the system's Reduce Motion, read
/// each frame by the window loop from [`system_reduced`]).
pub fn set_reduced(on: bool) {
    TABLE.with(|t| t.borrow_mut().reduced = on);
}

/// Override [`set_reduced`] on this thread: `Some(true)` snaps whatever the
/// system says (headless captures, so a picture is never mid-ease),
/// `Some(false)` animates (a test of the motion itself), `None` follows
/// the system.
pub fn force_reduced(on: Option<bool>) {
    TABLE.with(|t| t.borrow_mut().forced = on);
}

pub fn reduced() -> bool {
    TABLE.with(|t| {
        let t = t.borrow();
        t.forced.unwrap_or(t.reduced)
    })
}

/// Ease `key` toward 1 while `on`, else toward 0: linear, `rise` seconds
/// from 0 to 1 and `fall` from 1 to 0. The value this frame.
pub fn fade(key: u32, on: bool, rise: f32, fall: f32) -> f32 {
    let target = if on { 1.0 } else { 0.0 };
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        let (frame, dt, reduced) = (t.frame, t.dt, t.forced.unwrap_or(t.reduced));
        let e = t.entries.entry(key).or_insert(Entry {
            value: 0.0,
            from: 0.0,
            to: target,
            t: 1.0,
            seen: frame.wrapping_sub(1),
            contested: false,
        });
        let again = e.seen == frame;
        if again && e.to != target {
            e.contested = true;
        }
        e.seen = frame;
        // A second touch in one frame (a fill and its label) reads the
        // value, rather than stepping it twice.
        if again && !e.contested {
            return e.value;
        }
        e.to = target;
        if reduced || e.contested {
            e.value = target;
            return target;
        }
        let span = if target > e.value { rise } else { fall };
        let step = if span <= 0.0 { 1.0 } else { dt / span };
        e.value = if target > e.value { (e.value + step).min(target) } else { (e.value - step).max(target) };
        e.value
    })
}

/// Ease `key` toward `target` over `dur` seconds, ease-out cubic,
/// starting again from where it is whenever the target moves. A new key
/// starts at its target.
pub fn slide(key: u32, target: f32, dur: f32) -> f32 {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        let (frame, dt, reduced) = (t.frame, t.dt, t.forced.unwrap_or(t.reduced));
        let e = t.entries.entry(key).or_insert(Entry {
            value: target,
            from: target,
            to: target,
            t: 1.0,
            seen: frame.wrapping_sub(1),
            contested: false,
        });
        let again = e.seen == frame;
        if again && (e.to - target).abs() > EPS {
            e.contested = true;
        }
        e.seen = frame;
        if reduced || e.contested || dur <= 0.0 {
            *e = Entry { value: target, from: target, to: target, t: 1.0, ..*e };
            return target;
        }
        if (e.to - target).abs() > EPS {
            e.from = e.value;
            e.to = target;
            e.t = 0.0;
        }
        if again {
            return e.value;
        }
        e.t = (e.t + dt / dur).min(1.0);
        let k = 1.0 - (1.0 - e.t).powi(3);
        e.value = if e.t >= 1.0 { e.to } else { e.from + (e.to - e.from) * k };
        e.value
    })
}

/// `a` to `b` by `t`: straight sRGB components, alpha too. A clear `a`
/// (alpha 0) takes `b`'s colour, so a fill fades in rather than through
/// black.
pub fn blend(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    let a = if a[3] == 0.0 { [b[0], b[1], b[2], 0.0] } else { a };
    let b = if b[3] == 0.0 { [a[0], a[1], a[2], 0.0] } else { b };
    [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// A key for a second value of one item (`salt` names it): the item's
/// press, its focus ring, a strip's underline x and width.
pub fn salted(key: u32, salt: u32) -> u32 {
    key.rotate_left(7) ^ salt.wrapping_mul(0x9E37_79B9)
}

/// The system's Reduce Motion (Windows' Animation effects), read at most
/// once a second.
#[cfg(any(target_os = "macos", all(windows, feature = "native")))]
pub fn system_reduced() -> bool {
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    thread_local! {
        static READ: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
    }
    let now = Instant::now();
    if let Some((at, on)) = READ.with(Cell::get)
        && now.duration_since(at) < Duration::from_secs(1)
    {
        return on;
    }
    let on = read_reduce_motion();
    READ.with(|c| c.set(Some((now, on))));
    on
}

#[cfg(target_os = "macos")]
fn read_reduce_motion() -> bool {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    let Some(class) = AnyClass::get(c"NSWorkspace") else { return false };
    // SAFETY: `sharedWorkspace` and `accessibilityDisplayShouldReduceMotion`
    // are plain getters on NSWorkspace (macOS 10.12 and later), callable
    // from any thread.
    unsafe {
        let ws: *mut AnyObject = msg_send![class, sharedWorkspace];
        if ws.is_null() {
            return false;
        }
        let on: Bool = msg_send![ws, accessibilityDisplayShouldReduceMotion];
        on.as_bool()
    }
}

#[cfg(all(windows, feature = "native"))]
fn read_reduce_motion() -> bool {
    crate::os::animations_off()
}

#[cfg(not(any(target_os = "macos", all(windows, feature = "native"))))]
pub fn system_reduced() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(dt: f32, f: impl FnOnce()) -> bool {
        begin_frame(dt);
        f();
        end_frame()
    }

    #[test]
    fn a_hover_fades_in_over_80_ms_and_out_over_140() {
        set_reduced(false);
        let (rise, fall) = (0.08, 0.14);
        // First sight, at rest: nothing moves.
        assert!(!frame(0.016, || assert_eq!(fade(1, false, rise, fall), 0.0)));
        let mut v = 0.0;
        assert!(frame(0.02, || v = fade(1, true, rise, fall)));
        assert!(frame(0.02, || v = fade(1, true, rise, fall)));
        assert!((v - 0.5).abs() < 1e-4, "{v}");
        frame(0.02, || v = fade(1, true, rise, fall));
        assert!(!frame(0.02, || v = fade(1, true, rise, fall)), "it arrives and stops asking");
        assert_eq!(v, 1.0);
        for _ in 0..3 {
            assert!(frame(0.0233334, || v = fade(1, false, rise, fall)));
        }
        assert!((v - 0.5).abs() < 1e-3, "{v}");
        for _ in 0..2 {
            frame(0.0233334, || v = fade(1, false, rise, fall));
        }
        assert!(!frame(0.0233334, || v = fade(1, false, rise, fall)));
        assert_eq!(v, 0.0);
    }

    #[test]
    fn a_long_frame_steps_no_more_than_30_hz() {
        set_reduced(false);
        let mut v = 0.0;
        frame(0.016, || v = fade(7, false, 0.08, 0.14));
        // The first frame after a 100 ms idle wait.
        frame(0.1, || v = fade(7, true, 0.08, 0.14));
        assert!((v - MAX_STEP / 0.08).abs() < 1e-4, "{v}");
    }

    /// The idle rule: a frame with no transition asks for no redraw.
    #[test]
    fn an_idle_frame_asks_for_no_redraw() {
        set_reduced(false);
        for _ in 0..3 {
            assert!(!frame(0.016, || {
                fade(10, false, 0.08, 0.14);
                slide(11, 42.0, 0.16);
            }));
        }
        // Settled hovered stays quiet too.
        for _ in 0..4 {
            frame(0.033, || {
                fade(12, true, 0.08, 0.14);
            });
        }
        assert!(!frame(0.016, || {
            fade(12, true, 0.08, 0.14);
        }));
    }

    #[test]
    fn a_slide_eases_out_from_where_it_is() {
        set_reduced(false);
        let mut v = 0.0;
        frame(0.016, || v = slide(2, 10.0, 0.16));
        assert_eq!(v, 10.0, "a new slide starts at its target");
        assert!(frame(0.02, || v = slide(2, 20.0, 0.16)));
        for _ in 0..3 {
            assert!(frame(0.02, || v = slide(2, 20.0, 0.16)));
        }
        // Half the time, ease-out cubic: 7/8 of the way.
        assert!((v - 18.75).abs() < 1e-3, "{v}");
        // Retargeted mid-way it goes on from there.
        assert!(frame(0.0, || v = slide(2, 0.0, 0.16)));
        assert!((v - 18.75).abs() < 1e-3);
        for _ in 0..7 {
            frame(0.0233, || v = slide(2, 0.0, 0.16));
        }
        assert!(!frame(0.0233, || v = slide(2, 0.0, 0.16)));
        assert_eq!(v, 0.0);
        // Layout jitter is the same target.
        assert!(!frame(0.016, || v = slide(2, 0.004, 0.16)));
    }

    #[test]
    fn reduced_motion_snaps_and_a_contested_key_never_loops() {
        set_reduced(true);
        assert!(!frame(0.001, || assert_eq!(fade(3, true, 0.08, 0.14), 1.0)));
        assert!(!frame(0.001, || assert_eq!(slide(4, 5.0, 0.16), 5.0)));
        set_reduced(false);
        // Two strips on one key: each frame both targets; it snaps.
        frame(0.016, || {
            slide(5, 1.0, 0.16);
        });
        frame(0.016, || {
            slide(5, 1.0, 0.16);
            slide(5, 9.0, 0.16);
        });
        for _ in 0..3 {
            assert!(!frame(0.016, || {
                slide(5, 1.0, 0.16);
                assert_eq!(slide(5, 9.0, 0.16), 9.0);
            }));
        }
        // An entry a frame leaves out is gone: it comes back at rest.
        frame(0.016, || {
            fade(6, true, 0.08, 0.14);
        });
        frame(0.016, || {});
        frame(0.016, || {});
        let mut v = 1.0;
        frame(0.0, || v = fade(6, false, 0.08, 0.14));
        assert_eq!(v, 0.0);
    }

    #[test]
    fn a_fill_blends_from_clear_without_going_dark() {
        let clear = [0.0, 0.0, 0.0, 0.0];
        let hover = [0.2, 0.3, 0.4, 1.0];
        assert_eq!(blend(clear, hover, 0.5), [0.2, 0.3, 0.4, 0.5]);
        assert_eq!(blend(hover, clear, 1.0), [0.2, 0.3, 0.4, 0.0]);
        assert_eq!(blend([0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0], 0.25), [0.25, 0.25, 0.25, 1.0]);
    }
}
