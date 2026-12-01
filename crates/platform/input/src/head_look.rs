//! VR head look: a process-wide (yaw, pitch) offset that turns only the
//! drawn camera, read fresh every view.
//!
//! The offset is absolute — a pose to apply, not a pending turn to be
//! spent. Its producers set it or add to it (a mouse drag, the agent API,
//! later a headset over the network), and the render glue
//! (`head_look_glue` in the game extension) reads [`current`] every view
//! and turns that player's drawn camera by it. Nothing else moves: the
//! player's aim, movement and netcode never see the offset. `touch_look`
//! is the opposite — it writes the player's facing through the
//! player-control record and lets the camera follow.
//!
//! * **Clamped**: yaw to ±[`YAW_LIMIT`], pitch to ±[`PITCH_LIMIT`], so no
//!   producer turns the view past a comfortable glance.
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
//! The state is four atomics, no lock: a producer writes, the glue reads
//! once a view.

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

/// Sets the offset for `player` to (`yaw`, `pitch`), clamped to the
/// limits, and marks head look enabled. A non-finite angle leaves
/// everything unchanged.
pub fn set(player: u8, yaw: f32, pitch: f32) {
    if !(yaw.is_finite() && pitch.is_finite()) {
        return;
    }
    YAW.store(
        yaw.clamp(-YAW_LIMIT, YAW_LIMIT).to_bits(),
        Ordering::Relaxed,
    );
    PITCH.store(
        pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT).to_bits(),
        Ordering::Relaxed,
    );
    PLAYER.store(player, Ordering::Relaxed);
    ENABLED.store(true, Ordering::Relaxed);
}

/// Adds (`yaw`, `pitch`) to the stored player's offset, clamped to the
/// limits, and marks head look enabled. The player is unchanged. A
/// non-finite angle is ignored.
pub fn add(yaw: f32, pitch: f32) {
    if !(yaw.is_finite() && pitch.is_finite()) {
        return;
    }
    let yaw = f32::from_bits(YAW.load(Ordering::Relaxed)) + yaw;
    let pitch = f32::from_bits(PITCH.load(Ordering::Relaxed)) + pitch;
    YAW.store(
        yaw.clamp(-YAW_LIMIT, YAW_LIMIT).to_bits(),
        Ordering::Relaxed,
    );
    PITCH.store(
        pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT).to_bits(),
        Ordering::Relaxed,
    );
    ENABLED.store(true, Ordering::Relaxed);
}

/// Zeroes the offset: a headset recalibrated to looking straight. Head
/// look stays enabled.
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

/// The offset to apply this view, with its player, or `None` while head
/// look is disabled. `Some` even at a recentered (0, 0).
pub fn current() -> Option<Offset> {
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    Some(Offset {
        player: PLAYER.load(Ordering::Relaxed),
        yaw: f32::from_bits(YAW.load(Ordering::Relaxed)),
        pitch: f32::from_bits(PITCH.load(Ordering::Relaxed)),
    })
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
}
