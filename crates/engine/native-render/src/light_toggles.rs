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
//!
//! A light is named by its origin (the frame's first three words): the
//! first draw of an origin gives it the next number ([`ordinal`]), and
//! the game logs the number with the origin. `light.skip<N>` exists from
//! the first `render.toggle` that names it
//! (`hot_render::Hub::declare_toggle_family`).
//!
//! A light that moves (a projectile's, a muzzle flash, a light carried
//! with the view) has a new origin each frame, so the table is bounded:
//! past [`NUMBERED`] origins a new one gets [`UNNUMBERED`], named once
//! by a warning, and is never skipped by number.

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

/// A light layer's switch.
pub const LAYER_DIFFUSE: usize = 12;
pub const LAYER_SPECULAR: usize = 13;

/// The `render.toggle` name of a layer's switch.
pub fn layer_toggle(layer: usize) -> String {
    format!("light.layer{layer}")
}

static LAYERS_OFF: AtomicU32 = AtomicU32::new(0);
static ANY_SKIP: AtomicBool = AtomicBool::new(false);
static SKIPPED: Mutex<Option<HashSet<u32>>> = Mutex::new(None);
static SEEN: Mutex<Option<Numbers>> = Mutex::new(None);

/// Origins by number and numbers by origin.
#[derive(Default)]
struct Numbers {
    origins: Vec<[u32; 3]>,
    by_origin: HashMap<[u32; 3], u32>,
}

impl Numbers {
    fn number(&mut self, origin: [u32; 3], limit: usize) -> (u32, bool) {
        if let Some(&n) = self.by_origin.get(&origin) {
            return (n, false);
        }
        if self.origins.len() >= limit {
            return (UNNUMBERED, false);
        }
        let n = self.origins.len() as u32;
        self.origins.push(origin);
        self.by_origin.insert(origin, n);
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

/// Whether light `n` draws.
pub fn light_drawn(n: u32) -> bool {
    !ANY_SKIP.load(Ordering::Acquire)
        || !SKIPPED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(&n))
}

/// Applies a `light.skip<N>` name: the setter the hub's family calls.
pub fn apply(name: &str, on: bool) -> Result<(), String> {
    let n = name
        .strip_prefix(SKIP_PREFIX)
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<u32>().ok())
        .ok_or_else(|| format!("{name:?} is not light.skip<N> (N from the native-lights log line)"))?;
    set_light(n, on);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A light that moves has a new origin every frame: the table stops
    /// at its bound instead of growing by one a frame.
    #[test]
    fn a_moving_light_does_not_grow_the_numbers_past_the_bound() {
        let mut numbers = Numbers::default();
        for frame in 0..100u32 {
            numbers.number([frame, 0, 0], 8);
        }
        assert_eq!(numbers.origins.len(), 8);
        assert_eq!(numbers.by_origin.len(), 8);
        assert_eq!(numbers.number([3, 0, 0], 8), (3, false), "a numbered light keeps its number");
        assert_eq!(numbers.number([500, 0, 0], 8), (UNNUMBERED, false));
        assert!(light_drawn(UNNUMBERED));
    }

    #[test]
    fn layers_and_lights_switch_and_reset() {
        assert!(layer_drawn(LAYER_DIFFUSE) && layer_drawn(LAYER_SPECULAR));
        set_layer(LAYER_SPECULAR, false);
        assert!(layer_drawn(LAYER_DIFFUSE) && !layer_drawn(LAYER_SPECULAR));
        set_layer(LAYER_SPECULAR, true);
        assert!(layer_drawn(LAYER_SPECULAR));

        let (a, new_a) = ordinal([1, 2, 3]);
        let (b, new_b) = ordinal([4, 5, 6]);
        assert!(new_a && new_b && a != b);
        assert_eq!(ordinal([1, 2, 3]), (a, false));
        apply(&format!("light.skip{b}"), false).unwrap();
        assert!(light_drawn(a) && !light_drawn(b));
        apply(&format!("light.skip{b}"), true).unwrap();
        assert!(light_drawn(b));
        assert!(apply("light.skipx", false).is_err() && apply("light.skip", false).is_err());
    }
}
