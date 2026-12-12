//! The curve editor's edits as functions of keys (docs/apps/studio/
//! cinematics.md, "Recording curves"): what a drag, an add, a delete and
//! a new interpolation make of a channel's keys, and a flag channel as
//! the blocks it is drawn as. No UI and no document: the panel
//! (`ui::cinematic_curves`) and the tests read the same numbers.

use std::collections::BTreeSet;

use hs::recording_curves::{Interp, Key, Kind, kind};

/// The value range a channel is drawn over and held to.
pub fn range(name: &str, keys: &[Key]) -> (f32, f32) {
    match name {
        n if n.starts_with("throttle") => (-1.0, 1.0),
        n if n.ends_with("_yaw") => (-180.0, 180.0),
        n if n.ends_with("_pitch") => (-90.0, 90.0),
        _ if kind(name) == Some(Kind::Flag) => (0.0, 1.0),
        _ => {
            let top = keys.iter().map(|k| k.value).fold(3.0f32, f32::max);
            (-1.0, top.ceil() + 1.0)
        }
    }
}

/// `value` held to the channel's range, a whole number for a slot.
pub fn clamp_value(name: &str, value: f32) -> f32 {
    let (lo, hi) = range(name, &[]);
    let v = if value.is_finite() { value } else { 0.0 };
    match kind(name) {
        Some(Kind::Slot) => v.round().clamp(lo, 127.0),
        Some(Kind::Flag) => f32::from(u8::from(v >= 0.5)),
        _ => v.clamp(lo, hi),
    }
}

/// Sorted by tick, the later of two on a tick kept.
fn sorted(mut keys: Vec<Key>) -> Vec<Key> {
    keys.sort_by_key(|k| k.tick);
    let mut out: Vec<Key> = Vec::with_capacity(keys.len());
    for k in keys {
        match out.last_mut() {
            Some(l) if l.tick == k.tick => *l = k,
            _ => out.push(k),
        }
    }
    out
}

/// The keys at `picked` ticks moved `dt` ticks and `dv` in value: held
/// inside `0..ticks` and the range, the moved keys winning a tick they
/// land on. The delta is cut so the whole group stays inside.
pub fn move_keys(name: &str, keys: &[Key], picked: &BTreeSet<u32>, dt: i64, dv: f32, ticks: u32) -> Vec<Key> {
    let moving: Vec<&Key> = keys.iter().filter(|k| picked.contains(&k.tick)).collect();
    let dt = group_dt(keys, picked, dt, ticks);
    let mut out: Vec<Key> = keys.iter().filter(|k| !picked.contains(&k.tick)).copied().collect();
    out.extend(moving.iter().map(|k| Key {
        tick: (i64::from(k.tick) + dt) as u32,
        value: clamp_value(name, k.value + dv),
        interp: k.interp,
    }));
    // The unmoved come first and the sort is stable, so the moved win a
    // shared tick.
    sorted(out)
}

/// The tick shift a move of `picked` by `dt` really makes: cut so the whole
/// group stays inside `0..ticks`.
fn group_dt(keys: &[Key], picked: &BTreeSet<u32>, dt: i64, ticks: u32) -> i64 {
    let last = i64::from(ticks.max(1)) - 1;
    let moving = keys.iter().filter(|k| picked.contains(&k.tick)).map(|k| i64::from(k.tick));
    let (lo, hi) = moving.fold((i64::MAX, i64::MIN), |(lo, hi), t| (lo.min(t), hi.max(t)));
    if lo > hi {
        return 0;
    }
    dt.clamp(-lo, (last - hi).max(-lo))
}

/// The ticks the picked keys are at after [`move_keys`] by `dt`: the same
/// cut shift for the whole group, so a pick never names a key that did
/// not move there. Only keys that exist are named.
pub fn moved_ticks(keys: &[Key], picked: &BTreeSet<u32>, dt: i64, ticks: u32) -> BTreeSet<u32> {
    let dt = group_dt(keys, picked, dt, ticks);
    keys.iter()
        .filter(|k| picked.contains(&k.tick))
        .map(|k| (i64::from(k.tick) + dt) as u32)
        .collect()
}

/// How far one nudge moves a value on channel `name`: a slot or a flag is
/// a whole number, an angle a degree, the rest a tenth.
pub fn value_step(name: &str) -> f32 {
    match kind(name) {
        Some(Kind::Slot | Kind::Flag) => 1.0,
        _ if name.ends_with("_yaw") || name.ends_with("_pitch") => 1.0,
        _ => 0.1,
    }
}

/// Whether the channel's keys interpolate (a curve); a slot or a flag
/// holds its value (step), so its interpolation is not a choice.
pub fn interpolates(name: &str) -> bool {
    kind(name) == Some(Kind::Curve)
}

/// A key at `tick` (replacing one there), its value held to the range.
pub fn add_key(name: &str, keys: &[Key], tick: u32, value: f32, ticks: u32) -> Vec<Key> {
    let interp = if kind(name) == Some(Kind::Curve) { Interp::Linear } else { Interp::Step };
    let mut out = keys.to_vec();
    out.push(Key { tick: tick.min(ticks.max(1) - 1), value: clamp_value(name, value), interp });
    sorted(out)
}

/// The keys without `picked`; the first key stays when they would all go
/// (a channel needs one).
pub fn delete_keys(keys: &[Key], picked: &BTreeSet<u32>) -> Vec<Key> {
    let out: Vec<Key> = keys.iter().filter(|k| !picked.contains(&k.tick)).copied().collect();
    if out.is_empty() { keys.iter().take(1).copied().collect() } else { out }
}

/// `picked` keys given `interp`.
pub fn set_interp(keys: &[Key], picked: &BTreeSet<u32>, interp: Interp) -> Vec<Key> {
    keys.iter()
        .map(|k| if picked.contains(&k.tick) { Key { interp, ..*k } } else { *k })
        .collect()
}

/// The ticks of the keys inside the box `[t0, t1] x [v0, v1]` (either
/// way round).
pub fn in_box(keys: &[Key], (t0, t1): (f32, f32), (v0, v1): (f32, f32)) -> BTreeSet<u32> {
    let (ta, tb) = (t0.min(t1), t0.max(t1));
    let (va, vb) = (v0.min(v1), v0.max(v1));
    keys.iter()
        .filter(|k| (ta..=tb).contains(&(k.tick as f32)) && (va..=vb).contains(&k.value))
        .map(|k| k.tick)
        .collect()
}

/// A flag channel as its on blocks `[start, end)`; a block still on at
/// the last key runs to `ticks`.
pub fn spans(keys: &[Key], ticks: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut on: Option<u32> = None;
    for k in keys {
        match (k.value >= 0.5, on) {
            (true, None) => on = Some(k.tick),
            (false, Some(s)) => {
                if k.tick > s {
                    out.push((s, k.tick));
                }
                on = None;
            }
            _ => {}
        }
    }
    if let Some(s) = on.filter(|&s| s < ticks) {
        out.push((s, ticks));
    }
    out
}

/// Blocks as a flag channel's keys: overlapping blocks merge, a block
/// to the end of the recording has no off key. No block is no key.
pub fn from_spans(blocks: &[(u32, u32)], ticks: u32) -> Vec<Key> {
    let mut b: Vec<(u32, u32)> = blocks
        .iter()
        .map(|&(s, e)| (s.min(ticks), e.min(ticks)))
        .filter(|(s, e)| e > s && *s < ticks)
        .collect();
    b.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (s, e) in b {
        match merged.last_mut() {
            Some(l) if s <= l.1 => l.1 = l.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    let key = |tick, value| Key { tick, value, interp: Interp::Step };
    merged
        .into_iter()
        .flat_map(|(s, e)| [Some(key(s, 1.0)), (e < ticks).then(|| key(e, 0.0))])
        .flatten()
        .collect()
}

/// Block `(start, end)` dragged: moved `dt` ticks (`edge` 0), or its
/// start (-1) or end (1) moved, held to a block of at least a tick inside
/// `0..ticks`.
pub fn drag_span((s, e): (u32, u32), edge: i8, dt: i64, ticks: u32) -> (u32, u32) {
    let (s, e, t) = (i64::from(s), i64::from(e), i64::from(ticks));
    let (s, e) = match edge {
        0 => {
            let dt = dt.clamp(-s, t - e);
            (s + dt, e + dt)
        }
        n if n < 0 => ((s + dt).clamp(0, e - 1), e),
        _ => (s, (e + dt).clamp(s + 1, t)),
    };
    (s as u32, e as u32)
}

#[cfg(test)]
#[path = "curves_edit_tests.rs"]
mod tests;
