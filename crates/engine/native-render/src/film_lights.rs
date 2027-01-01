//! The lights a film's script puts on its actors (`film_lights_set`,
//! `film_light_keep`, `film_light_add`; docs/formats/hs/haloscript.md, "Host
//! builtins"): each actor keeps a share of the level's light and is lit by
//! lamps of its own (docs/games/h3/missions.md, "Lights"). Nothing the sim
//! reads.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

/// A light from one side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Towards it, in the world.
    pub toward: [f32; 3],
    /// What a white surface facing it shows.
    pub color: [f32; 3],
}

/// How one object is lit.
#[derive(Clone, Debug, PartialEq)]
pub struct Lit {
    /// Its share of the level's light.
    pub keep: f32,
    pub lamps: Vec<Lamp>,
}

impl Default for Lit {
    fn default() -> Self {
        Self {
            keep: 1.0,
            lamps: Vec::new(),
        }
    }
}

#[derive(Default)]
struct Lights {
    /// How many stops darker everything else is.
    darker: f32,
    by_object: Option<HashMap<u32, Lit>>,
}

static LIGHTS: Mutex<Lights> = Mutex::new(Lights {
    darker: 0.0,
    by_object: None,
});

fn lights() -> MutexGuard<'static, Lights> {
    LIGHTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A shot starts: no object has lamps, and the exposure is `darker` stops
/// below what it would be. The lamps added after it make up for that.
pub fn set(darker: f32) {
    let darker = if darker.is_finite() { darker } else { 0.0 };
    *lights() = Lights {
        darker,
        by_object: None,
    };
}

fn change(object: u32, change: impl FnOnce(&mut Lit)) {
    if object != u32::MAX {
        change(
            lights()
                .by_object
                .get_or_insert_default()
                .entry(object)
                .or_default(),
        );
    }
}

/// `object` keeps `share` of the level's light.
pub fn keep(object: u32, share: f32) {
    if share.is_finite() {
        change(object, |lit| lit.keep *= share.max(0.0));
    }
}

/// Lights `object` from `lamp` too.
pub fn add(object: u32, lamp: Lamp) {
    if lamp.toward.iter().chain(&lamp.color).all(|v| v.is_finite()) {
        let up = darker().exp2();
        change(object, |lit| {
            lit.lamps.push(Lamp {
                color: lamp.color.map(|c| c * up),
                ..lamp
            })
        });
    }
}

/// How `object` is lit, when a film lights it.
pub fn of(object: u32) -> Option<Lit> {
    lights().by_object.as_ref()?.get(&object).cloned()
}

/// How many stops darker everything but the lamps is.
pub fn darker() -> f32 {
    lights().darker
}

/// A map change: nobody is lit by a film.
pub fn retire() {
    *lights() = Lights::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shot_lights_its_actors_and_the_next_starts_again() {
        // The process-wide state: this is the one test that touches it.
        set(2.0);
        keep(7, 0.5);
        add(
            7,
            Lamp {
                toward: [0.0, 0.0, 1.0],
                color: [0.25, 0.5, 1.0],
            },
        );
        keep(u32::MAX, 0.0);
        let lit = of(7).unwrap();
        assert_eq!(
            (lit.keep, lit.lamps[0].color),
            (0.5, [1.0, 2.0, 4.0]),
            "the lamps make up for the darker exposure"
        );
        assert_eq!((of(8), of(u32::MAX), darker()), (None, None, 2.0));
        set(0.0);
        assert_eq!((of(7), darker()), (None, 0.0));
        retire();
    }
}
