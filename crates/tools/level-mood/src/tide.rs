//! The level's water part of the way from one look to another.

use water_edit::{Look, Waters};

use crate::{Ask, Mood};

/// The looks `waters` has water of, by name.
fn used(waters: &Waters) -> Vec<&str> {
    let mut names: Vec<&str> = waters.bodies.iter().map(|body| &*body.look).collect();
    names.push(&waters.level.look);
    names.sort_unstable();
    names.dedup();
    names
}

/// The water there is now with its looks as they were `before`: what was
/// poured, moved or given another look since is as it is.
pub(crate) fn based(before: Option<&Waters>, now: Option<&Waters>) -> Option<Waters> {
    let now = now?;
    let Some(before) = before else { return Some(now.clone()) };
    let mut next = now.clone();
    for name in used(now) {
        match before.looks.iter().find(|look| look.name == name) {
            Some(had) => put(&mut next, had.clone()),
            // It was as every map has it.
            None if before.look(name).is_some() => next.looks.retain(|look| look.name != name),
            None => {}
        }
    }
    Some(next)
}

/// Whether a look that both have water of is another one now.
pub(crate) fn differs(left: Option<&Waters>, now: Option<&Waters>) -> bool {
    let (Some(left), Some(now)) = (left, now) else { return false };
    used(now).into_iter().any(|name| left.look(name).is_some_and(|look| now.look(name) != Some(look)))
}

fn put(waters: &mut Waters, look: Look) {
    match waters.looks.iter_mut().find(|had| had.name == look.name) {
        Some(had) => *had = look,
        None => waters.looks.push(look),
    }
}

/// `waters` with every look in it so far on the way to the one of `ask`, or
/// to the look `name`. Each keeps its own name, so no water has to be given
/// another.
pub(crate) fn under(waters: &Waters, ask: &Ask, name: Option<&str>) -> Waters {
    let to = match (name, &ask.mix) {
        (Some(name), _) => Look::preset(name),
        (None, None) => ask.mood.water(),
        (None, Some((other, share))) => match (ask.mood.water(), other.water()) {
            (Some(one), Some(two)) => Some(one.towards(&two, *share)),
            _ => ask.lead().water(),
        },
    };
    let Some(to) = to else { return waters.clone() };
    let mut next = waters.clone();
    for look in used(waters).into_iter().filter_map(|name| waters.look(name)) {
        let made = look.towards(&to, ask.strong);
        if made != look {
            put(&mut next, made);
        }
    }
    next
}

/// `waters` with every look in it as the look `name` is.
pub fn watered(waters: &Waters, name: &str) -> Waters {
    under(waters, &Ask { strong: 1.0, ..Ask::of(Mood::BrightDay) }, Some(name))
}
