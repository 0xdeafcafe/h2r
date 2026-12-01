//! VR head look: a process-wide (yaw, pitch) offset that turns the drawn
//! camera within a window, and the player's own body past its edge, read
//! fresh every view.
//!
//! The offset is absolute — a pose to apply, not a pending turn to be
//! spent. Its producers set it or add to it (a mouse drag, the agent API,
//! a headset over the network), and the render glue
//! (`head_look_glue` in the game extension) reads [`current`] every view
//! and turns that player's drawn camera by it. What the glue applies is
//! the request clamped to the window ([`YAW_LIMIT`], [`PITCH_LIMIT`]);
//! what the request asks past the window the glue's tick turns into the
//! player's own facing and spends with [`absorb`] (`head_look_glue`'s
//! overtake), so within the window the player's aim, movement and
//! netcode never see the head, and past its edge the body follows it.
//! `touch_look` is the opposite pole — all of its turn goes to the
//! facing, and the camera follows.
//!
//! * **A window, not a wall**: [`current`] is the clamped request;
//!   [`raw`] the unclamped one; [`overtaken`] what the edge has turned
//!   into the body.
//! * **Per player**: the offset names its player, so a split-screen view
//!   applies its own.
//! * **Enabled**: [`current`] is `None` until a producer speaks and after
//!   [`clear`] (the producer is gone); [`recenter`] zeroes the pose for a
//!   headset recalibrated to looking straight and stays enabled, `Some`
//!   even at (0, 0).
//!
//! Angles are radians in the world frame: yaw about +z, from +x towards
//! +y; pitch up is positive.
//!
//! The state is atomics, no lock: a producer writes, the glue reads once
//! a view and once a tick.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

/// How far the drawn camera may yaw either way from the player's facing.
pub const YAW_LIMIT: f32 = std::f32::consts::FRAC_PI_4;
/// How far the drawn camera may pitch either way, up positive.
pub const PITCH_LIMIT: f32 = std::f32::consts::FRAC_PI_6;

/// A head-look pose: the player it belongs to and the yaw and pitch (in
/// radians, already clamped to the limits) to turn that player's drawn
/// camera by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    /// The player whose view the offset turns (the first is 0).
    pub player: u8,
    /// Yaw about +z, from +x towards +y, within ±[`YAW_LIMIT`].
    pub yaw: f32,
    /// Pitch, up positive, within ±[`PITCH_LIMIT`].
    pub pitch: f32,
}

/// The offset's yaw (f32 bits); the pitch, player and enabled flag sit
/// beside it.
static YAW: AtomicU32 = AtomicU32::new(0);
/// The offset's pitch (f32 bits).
static PITCH: AtomicU32 = AtomicU32::new(0);
/// The player the offset belongs to.
static PLAYER: AtomicU8 = AtomicU8::new(0);
/// Whether a producer has spoken and not gone away.
static ENABLED: AtomicBool = AtomicBool::new(false);
/// What the window's edge has turned into the body, yaw and pitch (f32
/// bits), for `overtaken`.
static TAKEN_YAW: AtomicU32 = AtomicU32::new(0);
static TAKEN_PITCH: AtomicU32 = AtomicU32::new(0);

/// Sets the offset for `player` to (`yaw`, `pitch`) — the raw request;
/// what a view applies of it is clamped to the limits ([`current`]) — and
/// marks head look enabled. A non-finite angle leaves everything
/// unchanged.
pub fn set(player: u8, yaw: f32, pitch: f32) {
    if !(yaw.is_finite() && pitch.is_finite()) {
        return;
    }
    YAW.store(yaw.to_bits(), Ordering::Relaxed);
    PITCH.store(pitch.to_bits(), Ordering::Relaxed);
    PLAYER.store(player, Ordering::Relaxed);
    ENABLED.store(true, Ordering::Relaxed);
}

/// Adds (`yaw`, `pitch`) to the stored player's raw request and marks
/// head look enabled. The player is unchanged. A non-finite angle is
/// ignored.
pub fn add(yaw: f32, pitch: f32) {
    if !(yaw.is_finite() && pitch.is_finite()) {
        return;
    }
    YAW.store(
        (f32::from_bits(YAW.load(Ordering::Relaxed)) + yaw).to_bits(),
        Ordering::Relaxed,
    );
    PITCH.store(
        (f32::from_bits(PITCH.load(Ordering::Relaxed)) + pitch).to_bits(),
        Ordering::Relaxed,
    );
    ENABLED.store(true, Ordering::Relaxed);
}

/// Zeroes the offset: a headset recalibrated to looking straight. Head
/// look stays enabled, and what was overtaken stays overtaken.
pub fn recenter() {
    YAW.store(0.0f32.to_bits(), Ordering::Relaxed);
    PITCH.store(0.0f32.to_bits(), Ordering::Relaxed);
}

/// Disables head look and zeroes the offset: the producer is gone.
pub fn clear() {
    YAW.store(0.0f32.to_bits(), Ordering::Relaxed);
    PITCH.store(0.0f32.to_bits(), Ordering::Relaxed);
    ENABLED.store(false, Ordering::Relaxed);
}

fn raw_parts() -> Option<(u8, f32, f32)> {
    (ENABLED.load(Ordering::Relaxed)).then(|| {
        (
            PLAYER.load(Ordering::Relaxed),
            f32::from_bits(YAW.load(Ordering::Relaxed)),
            f32::from_bits(PITCH.load(Ordering::Relaxed)),
        )
    })
}

/// The offset to apply this view, with its player: the raw request clamped
/// to the limits. `None` while head look is disabled; `Some` even at a
/// recentered (0, 0).
pub fn current() -> Option<Offset> {
    let (player, yaw, pitch) = raw_parts()?;
    Some(Offset {
        player,
        yaw: yaw.clamp(-YAW_LIMIT, YAW_LIMIT),
        pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
    })
}

/// The raw request, unclamped, with its player: what the window's edge
/// measures its excess against (`head_look_glue`'s overtake).
pub fn raw() -> Option<Offset> {
    let (player, yaw, pitch) = raw_parts()?;
    Some(Offset { player, yaw, pitch })
}

/// The window's edge turned (`yaw`, `pitch`) of the request into the
/// body: the request comes back by as much, so the excess is spent, and
/// [`overtaken`] keeps the tally.
pub fn absorb(yaw: f32, pitch: f32) {
    if !yaw.is_finite() || !pitch.is_finite() {
        return;
    }
    YAW.store(
        (f32::from_bits(YAW.load(Ordering::Relaxed)) - yaw).to_bits(),
        Ordering::Relaxed,
    );
    PITCH.store(
        (f32::from_bits(PITCH.load(Ordering::Relaxed)) - pitch).to_bits(),
        Ordering::Relaxed,
    );
    TAKEN_YAW.store(
        (f32::from_bits(TAKEN_YAW.load(Ordering::Relaxed)) + yaw).to_bits(),
        Ordering::Relaxed,
    );
    TAKEN_PITCH.store(
        (f32::from_bits(TAKEN_PITCH.load(Ordering::Relaxed)) + pitch).to_bits(),
        Ordering::Relaxed,
    );
}

/// What the window's edge has turned into the body so far, (`yaw`,
/// `pitch`).
pub fn overtaken() -> (f32, f32) {
    (
        f32::from_bits(TAKEN_YAW.load(Ordering::Relaxed)),
        f32::from_bits(TAKEN_PITCH.load(Ordering::Relaxed)),
    )
}

/// The clamps as (`yaw`, `pitch`), for a producer that works in fractions
/// of the range.
pub fn limits() -> (f32, f32) {
    (YAW_LIMIT, PITCH_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share the module's statics; one at a time.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn current_is_none_before_anything_is_set() {
        let _g = lock();
        clear();
        assert_eq!(current(), None, "nothing has spoken yet");
    }

    #[test]
    fn set_clamps_to_the_limits() {
        let _g = lock();
        assert_eq!(limits(), (YAW_LIMIT, PITCH_LIMIT));
        set(1, 10.0, -10.0);
        let off = current().expect("enabled after set");
        assert_eq!(off.player, 1);
        assert_eq!(off.yaw, YAW_LIMIT, "{off:?}");
        assert_eq!(off.pitch, -PITCH_LIMIT, "{off:?}");
        set(1, -10.0, 10.0);
        let off = current().expect("enabled after set");
        assert_eq!(off.yaw, -YAW_LIMIT, "{off:?}");
        assert_eq!(off.pitch, PITCH_LIMIT, "{off:?}");
        set(1, 0.1, -0.2);
        let off = current().expect("enabled after set");
        assert!((off.yaw - 0.1).abs() < 1e-6, "{off:?}");
        assert!((off.pitch + 0.2).abs() < 1e-6, "{off:?}");
    }

    #[test]
    fn add_accumulates_and_clamps() {
        let _g = lock();
        clear();
        set(0, 0.1, 0.0);
        add(0.05, -0.2);
        let off = current().expect("enabled after add");
        assert!((off.yaw - 0.15).abs() < 1e-6, "{off:?}");
        assert!((off.pitch + 0.2).abs() < 1e-6, "{off:?}");
        add(YAW_LIMIT, PITCH_LIMIT * 2.0);
        let off = current().expect("enabled after add");
        assert_eq!(off.yaw, YAW_LIMIT, "accumulated past the yaw limit");
        assert_eq!(off.pitch, PITCH_LIMIT, "accumulated past the pitch limit");
    }

    #[test]
    fn recenter_zeroes_but_stays_enabled() {
        let _g = lock();
        set(1, 0.3, -0.2);
        recenter();
        assert_eq!(
            current(),
            Some(Offset {
                player: 1,
                yaw: 0.0,
                pitch: 0.0
            }),
            "recentered, still enabled"
        );
    }

    #[test]
    fn clear_disables() {
        let _g = lock();
        set(0, 0.1, 0.1);
        clear();
        assert_eq!(current(), None, "the producer is gone");
    }

    #[test]
    fn non_finite_is_ignored_by_set_and_add() {
        let _g = lock();
        set(2, 0.1, -0.1);
        let before = current();
        set(3, f32::NAN, 0.0);
        assert_eq!(current(), before, "a non-finite yaw leaves all state");
        set(3, 0.0, f32::INFINITY);
        assert_eq!(current(), before, "a non-finite pitch leaves all state");
        add(f32::NAN, 0.0);
        add(0.0, f32::NEG_INFINITY);
        assert_eq!(current(), before, "add ignores non-finite");
    }

    #[test]
    fn set_chooses_the_player_and_add_keeps_it() {
        let _g = lock();
        clear();
        set(3, 0.1, 0.0);
        assert_eq!(current().expect("enabled after set").player, 3);
        add(0.0, 0.1);
        let off = current().expect("enabled after add");
        assert_eq!(off.player, 3, "add keeps the stored player");
        assert!((off.pitch - 0.1).abs() < 1e-6, "{off:?}");
        set(1, 0.0, 0.0);
        assert_eq!(
            current().expect("enabled after set").player,
            1,
            "set moves the offset to the player"
        );
    }

    #[test]
    fn the_request_is_raw_and_the_view_clamps_it() {
        let _g = lock();
        clear();
        set(0, YAW_LIMIT * 2.0, -PITCH_LIMIT);
        let view = current().expect("enabled");
        assert_eq!(view.yaw, YAW_LIMIT, "the view clamps");
        let ask = raw().expect("enabled");
        assert!(
            (ask.yaw - YAW_LIMIT * 2.0).abs() < 1e-6,
            "the request keeps its ask"
        );
        // The overtake spends the excess; the tally keeps it.
        absorb(YAW_LIMIT, 0.0);
        assert_eq!(current().expect("enabled").yaw, YAW_LIMIT, "the view holds the edge");
        assert!((raw().expect("enabled").yaw - YAW_LIMIT).abs() < 1e-6, "spent");
        assert_eq!(overtaken(), (YAW_LIMIT, 0.0));
        // A head returning into the window is a request inside the limits;
        // the tally keeps what was taken.
        set(0, 0.2, 0.0);
        assert!((current().expect("enabled").yaw - 0.2).abs() < 1e-6);
        assert_eq!(overtaken(), (YAW_LIMIT, 0.0), "the body keeps its turn");
        clear();
    }

    #[test]
    fn absorb_ignores_nonsense() {
        let _g = lock();
        clear();
        set(0, YAW_LIMIT, 0.1);
        absorb(f32::NAN, f32::INFINITY);
        assert!(
            (raw().expect("enabled").yaw - YAW_LIMIT).abs() < 1e-6,
            "unchanged"
        );
        assert_eq!(overtaken(), (0.0, 0.0), "nothing tallied");
        clear();
    }
}
