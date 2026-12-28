//! The level's water part of the way from one look to another.

use water_edit::{Foam, Look, Waters, Waves};

use crate::kinds::{self, mix, mixed};
use crate::{Ask, Mood};

fn blended(a: &Look, b: &Look, t: f32) -> Look {
    Look {
        name: a.name.clone(),
        colour: mixed(a.colour, b.colour, t),
        clarity: mix(a.clarity, b.clarity, t),
        waves: Waves {
            height: mix(a.waves.height, b.waves.height, t),
            length: mix(a.waves.length, b.waves.length, t),
            speed: mix(a.waves.speed, b.waves.speed, t),
        },
        ripples: mix(a.ripples, b.ripples, t),
        foam: Foam {
            width: mix(a.foam.width, b.foam.width, t),
            amount: mix(a.foam.amount, b.foam.amount, t),
            crests: mix(a.foam.crests, b.foam.crests, t),
        },
        shine: mix(a.shine, b.shine, t),
        // How the edge goes is the water's own: no mood has one.
        shore: a.shore,
        // A material is drawn in place of the numbers, so the numbers need it
        // gone. One cannot be blended.
        material: if t < 0.5 { a.material.clone() } else { b.material.clone() },
    }
}

fn preset(name: &str) -> Option<Look> {
    Look::presets().into_iter().find(|look| look.name == name)
}

/// `waters` with every look in it so far on the way to the one of `ask`, or
/// to the look `name`. Each keeps its own name, so no water has to be given
/// another.
pub(crate) fn under(waters: &Waters, ask: &Ask, name: Option<&str>) -> Waters {
    let of = |mood: Mood| preset(kinds::water(mood));
    let to = match (name, ask.mix) {
        (Some(name), _) => preset(name),
        (None, None) => of(ask.mood),
        (None, Some((other, share))) => of(ask.mood).zip(of(other)).map(|(a, b)| blended(&a, &b, share)),
    };
    let Some(to) = to else { return waters.clone() };
    let mut names: Vec<&str> = waters.bodies.iter().map(|body| &*body.look).collect();
    names.push(&waters.level.look);
    names.sort_unstable();
    names.dedup();
    let mut next = waters.clone();
    for look in names.into_iter().filter_map(|name| waters.look(name)) {
        let made = blended(&look, &to, ask.strong);
        if made == look {
            continue;
        }
        match next.looks.iter_mut().find(|had| had.name == look.name) {
            Some(had) => *had = made,
            None => next.looks.push(made),
        }
    }
    next
}

/// `waters` with every look in it as the look `name` is.
pub fn watered(waters: &Waters, name: &str) -> Waters {
    under(waters, &Ask { strong: 1.0, ..Ask::of(Mood::BrightDay) }, Some(name))
}
