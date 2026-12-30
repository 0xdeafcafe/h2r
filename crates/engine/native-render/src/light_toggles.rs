//! Live light switches (docs/extensions/agent/agent-api-edit.md, "Light
//! toggles"): `render.toggle`'s `light.*` names skip a light layer's draws
//! or one light, to find which light pass draws a fault. Read where a
//! light run records its draws (`native_lights_glue`'s `RunPass`); every
//! light draws at start and nothing here is saved.
//!
//! | name              | skips                                                   |
//! |-------------------|---------------------------------------------------------|
//! | `light.layer12`   | every light's layer 12 passes (diffuse)                 |
//! | `light.layer13`   | every light's layer 13 passes (specular)                |
//! | `light.skip<N>`   | every pass of light `N`, in the order lights were first drawn |
//! | `light.others<N>` | every pass of every light but `N`                       |
//!
//! A light is named by its origin (the frame's first three words): the
//! first draw of an origin gives it the next number ([`ordinal`]), and
//! `render.lights` lists the numbers (with `H2_NATIVE_VERBOSE` the game
//! logs each with its origin). An origin within
//! [`TOLERANCE`] world units on every axis of a numbered one is that
//! light: a light the game recomputes each frame lands a few low bits
//! apart and keeps its number. Origins are kept in cells of
//! [`TOLERANCE`], so a lookup reads the 27 cells around it, whatever the
//! count. `light.skip<N>` and `light.others<N>` exist from the first
//! `render.toggle` that names them (`hot_render::Hub::declare_toggle_family`).
//!
//! A light that moves (a projectile's, a muzzle flash, a light carried
//! with the view) has a new origin each frame, so the table is bounded:
//! past [`NUMBERED`] origins a new one gets [`UNNUMBERED`], named once
//! by a warning, and is never skipped by number: only as one of the others.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The most origins that get a number.
pub const NUMBERED: usize = 4096;
/// The number of a light past [`NUMBERED`].
pub const UNNUMBERED: u32 = u32::MAX;

/// The prefix of every light toggle.
pub const PREFIX: &str = "light.";
/// The prefix of the per-light family.
pub const SKIP_PREFIX: &str = "light.skip";
/// The prefix of the family that leaves one light alone.
pub const OTHERS_PREFIX: &str = "light.others";

/// A light layer's switch.
pub const LAYER_DIFFUSE: usize = 12;
pub const LAYER_SPECULAR: usize = 13;

/// The `render.toggle` name of a layer's switch.
pub fn layer_toggle(layer: usize) -> String {
    format!("light.layer{layer}")
}

static LAYERS_OFF: AtomicU32 = AtomicU32::new(0);
static ANY_SKIP: AtomicBool = AtomicBool::new(false);
/// The one light that draws; [`UNNUMBERED`] when every one may.
static ONLY: AtomicU32 = AtomicU32::new(UNNUMBERED);
static SKIPPED: Mutex<Option<HashSet<u32>>> = Mutex::new(None);
static SEEN: Mutex<Option<Numbers>> = Mutex::new(None);

/// How far apart, in world units on any axis, two origins may be and
/// still be one light: a few low bits of a recomputed position, well
/// under the spacing of two lights.
pub const TOLERANCE: f32 = 0.01;

/// Origins by number, and numbers by the [`TOLERANCE`] cell their origin
/// falls in (an origin that is not finite by its exact bits).
#[derive(Default)]
struct Numbers {
    origins: Vec<[u32; 3]>,
    cells: HashMap<[i64; 3], Vec<u32>>,
    exact: HashMap<[u32; 3], u32>,
}

/// The [`TOLERANCE`] cell of a finite origin.
fn cell(origin: [f32; 3]) -> [i64; 3] {
    origin.map(|v| (v / TOLERANCE).floor() as i64)
}

impl Numbers {
    /// The number of the light within [`TOLERANCE`] of `origin`, the
    /// nearest when several are.
    fn find(&self, origin: [u32; 3]) -> Option<u32> {
        let at = origin.map(f32::from_bits);
        if !at.iter().all(|v| v.is_finite()) {
            return self.exact.get(&origin).copied();
        }
        let [x, y, z] = cell(at);
        let mut best: Option<(f32, u32)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let key = [x.saturating_add(dx), y.saturating_add(dy), z.saturating_add(dz)];
                    for &n in self.cells.get(&key).into_iter().flatten() {
                        let o = self.origins[n as usize].map(f32::from_bits);
                        let far = (0..3).map(|k| (o[k] - at[k]).abs()).fold(0.0, f32::max);
                        if far <= TOLERANCE && best.is_none_or(|(d, _)| far < d) {
                            best = Some((far, n));
                        }
                    }
                }
            }
        }
        best.map(|(_, n)| n)
    }

    fn number(&mut self, origin: [u32; 3], limit: usize) -> (u32, bool) {
        if let Some(n) = self.find(origin) {
            return (n, false);
        }
        if self.origins.len() >= limit {
            return (UNNUMBERED, false);
        }
        let n = self.origins.len() as u32;
        self.origins.push(origin);
        let at = origin.map(f32::from_bits);
        if at.iter().all(|v| v.is_finite()) {
            self.cells.entry(cell(at)).or_default().push(n);
        } else {
            self.exact.insert(origin, n);
        }
        (n, true)
    }
}

/// Switches a light layer (12 or 13) on or off.
pub fn set_layer(layer: usize, on: bool) {
    let bit = 1u32 << layer;
    if on {
        LAYERS_OFF.fetch_and(!bit, Ordering::Relaxed);
    } else {
        LAYERS_OFF.fetch_or(bit, Ordering::Relaxed);
    }
}

/// Whether light layer `layer` draws.
pub fn layer_drawn(layer: usize) -> bool {
    layer >= 32 || LAYERS_OFF.load(Ordering::Relaxed) & (1 << layer) == 0
}

/// The number of the light at `origin` (its frame's first three words),
/// and whether it is new: [`UNNUMBERED`] once [`NUMBERED`] origins have
/// one.
pub fn ordinal(origin: [u32; 3]) -> (u32, bool) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let (n, new) = seen.get_or_insert_with(Numbers::default).number(origin, NUMBERED);
    if n == UNNUMBERED {
        logging::warn_once!(
            target: "native_lights",
            "{NUMBERED} light origins have a number; lights at new origins (moving ones) get none and render.toggle light.skip<N> does not reach them"
        );
    }
    (n, new)
}

/// The origin of light `n` (the frame's first three words, as floats), when
/// a light has had that number.
pub fn origin(n: u32) -> Option<[f32; 3]> {
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.as_ref()?.origins.get(n as usize).map(|o| o.map(f32::from_bits))
}

/// How many lights have a number.
pub fn count() -> u32 {
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |s| s.origins.len() as u32)
}

/// Skips (`on` false) or draws light `n`.
pub fn set_light(n: u32, on: bool) {
    let mut guard = SKIPPED.lock().unwrap_or_else(|e| e.into_inner());
    let set = guard.get_or_insert_with(HashSet::new);
    if on {
        set.remove(&n);
    } else {
        set.insert(n);
    }
    ANY_SKIP.store(!set.is_empty(), Ordering::Release);
}

/// Draws no light but `n` (`on` false), or the others again. The last one
/// left alone counts; the others of another are drawn already.
pub fn set_others(n: u32, on: bool) {
    if on {
        let _ = ONLY.compare_exchange(n, UNNUMBERED, Ordering::Relaxed, Ordering::Relaxed);
    } else {
        ONLY.store(n, Ordering::Relaxed);
    }
}

/// Whether light `n` draws.
pub fn light_drawn(n: u32) -> bool {
    let only = ONLY.load(Ordering::Relaxed);
    if only != UNNUMBERED && only != n {
        return false;
    }
    !ANY_SKIP.load(Ordering::Acquire)
        || !SKIPPED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(&n))
}

/// Applies a `light.skip<N>` name: the setter the hub's family calls.
pub fn apply(name: &str, on: bool) -> Result<(), String> {
    set_light(number_in(name, SKIP_PREFIX)?, on);
    Ok(())
}

/// Applies a `light.others<N>` name, as [`apply`].
pub fn apply_others(name: &str, on: bool) -> Result<(), String> {
    set_others(number_in(name, OTHERS_PREFIX)?, on);
    Ok(())
}

fn number_in(name: &str, prefix: &str) -> Result<u32, String> {
    name.strip_prefix(prefix)
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|&n| n != UNNUMBERED)
        .ok_or_else(|| format!("{name:?} is not {prefix}<N> (N from the native-lights log line)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A light that moves has a new origin every frame: the table stops
    /// at its bound instead of growing by one a frame.
    #[test]
    fn a_moving_light_does_not_grow_the_numbers_past_the_bound() {
        let mut numbers = Numbers::default();
        let at = |x: f32| [x.to_bits(), 0, 0];
        for frame in 0..100u32 {
            numbers.number(at(frame as f32 * 0.5), 8);
        }
        assert_eq!(numbers.origins.len(), 8);
        assert_eq!(numbers.cells.values().map(Vec::len).sum::<usize>(), 8);
        assert_eq!(numbers.number(at(1.5), 8), (3, false), "a numbered light keeps its number");
        assert_eq!(numbers.number(at(500.0), 8), (UNNUMBERED, false));
        assert!(light_drawn(UNNUMBERED));
    }

    /// The light the owner's log numbered 34 to 114: one origin the game
    /// recomputes each frame, a few low bits apart. It keeps its first
    /// number.
    #[test]
    fn a_light_whose_origin_jitters_keeps_its_number() {
        let mut numbers = Numbers::default();
        let base = [96.00097f32, -159.94739, -2.4001];
        let (n, new) = numbers.number(base.map(f32::to_bits), NUMBERED);
        assert!(new);
        for k in 1..200u32 {
            // Up to 64 ulps either way on every axis.
            let jitter = |v: f32, axis: u32| {
                let ulps = ((k * 37 + axis * 11) % 129) as i32 - 64;
                f32::from_bits((v.to_bits() as i32 + ulps) as u32)
            };
            let origin = [jitter(base[0], 0), jitter(base[1], 1), jitter(base[2], 2)];
            assert_eq!(numbers.number(origin.map(f32::to_bits), NUMBERED), (n, false), "frame {k}: {origin:?}");
        }
        assert_eq!(numbers.origins.len(), 1);
    }

    /// Two lights a little more than [`TOLERANCE`] apart stay two, on
    /// either side of a cell edge, and an origin between them takes the
    /// nearer.
    #[test]
    fn lights_past_the_tolerance_are_apart_and_the_nearest_wins() {
        let mut numbers = Numbers::default();
        let at = |x: f32, y: f32| [x.to_bits(), y.to_bits(), 1.0f32.to_bits()];
        let (a, _) = numbers.number(at(0.995, 5.0), NUMBERED);
        let (b, new) = numbers.number(at(1.010, 5.0), NUMBERED);
        assert!(new && a != b, "0.015 apart is two lights");
        assert_eq!(numbers.number(at(1.004, 5.0), NUMBERED), (b, false), "across the cell edge, the nearer");
        assert_eq!(numbers.number(at(0.999, 5.0), NUMBERED), (a, false));
        let (c, new) = numbers.number(at(0.995, 5.02), NUMBERED);
        assert!(new && c != a, "another axis past the tolerance");
    }

    #[test]
    fn an_origin_that_is_not_finite_is_named_by_its_bits() {
        let mut numbers = Numbers::default();
        let nan = [f32::NAN.to_bits(), 0, 0];
        let (n, new) = numbers.number(nan, NUMBERED);
        assert!(new);
        assert_eq!(numbers.number(nan, NUMBERED), (n, false));
        assert!(numbers.number([f32::INFINITY.to_bits(), 0, 0], NUMBERED).1);
    }

    #[test]
    fn layers_and_lights_switch_and_reset() {
        assert!(layer_drawn(LAYER_DIFFUSE) && layer_drawn(LAYER_SPECULAR));
        set_layer(LAYER_SPECULAR, false);
        assert!(layer_drawn(LAYER_DIFFUSE) && !layer_drawn(LAYER_SPECULAR));
        set_layer(LAYER_SPECULAR, true);
        assert!(layer_drawn(LAYER_SPECULAR));

        let at = |o: [f32; 3]| o.map(f32::to_bits);
        let (a, new_a) = ordinal(at([1.0, 2.0, 3.0]));
        let (b, new_b) = ordinal(at([4.0, 5.0, 6.0]));
        assert!(new_a && new_b && a != b);
        assert_eq!(ordinal(at([1.0, 2.0, 3.0])), (a, false));
        apply(&format!("light.skip{b}"), false).unwrap();
        assert!(light_drawn(a) && !light_drawn(b));
        apply(&format!("light.skip{b}"), true).unwrap();
        assert!(light_drawn(b));
        assert!(apply("light.skipx", false).is_err() && apply("light.skip", false).is_err());

        // One alone: a light that never had a number goes with the others.
        // Letting go of another's leaves it so.
        apply_others(&format!("light.others{a}"), false).unwrap();
        assert!(light_drawn(a) && !light_drawn(b) && !light_drawn(UNNUMBERED));
        apply_others(&format!("light.others{b}"), true).unwrap();
        assert!(!light_drawn(b));
        apply_others(&format!("light.others{a}"), true).unwrap();
        assert!(light_drawn(b) && light_drawn(UNNUMBERED));
        assert!(apply_others("light.others", false).is_err());
    }
}
