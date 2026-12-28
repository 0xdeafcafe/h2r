//! Shots one after another. A shot lasts until the next one, and the last
//! until the film ends, so moving one or its edge is moving cuts.

use short_film::{Film, Id, Shot};

use crate::LEAST;

/// A shot and how long it is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub id: Id,
    pub name: String,
    pub from: f64,
    pub to: f64,
}

impl Laid {
    pub fn seconds(&self) -> f64 {
        self.to - self.from
    }
}

/// The shots in the order they are seen.
pub fn laid(film: &Film) -> Vec<Laid> {
    let mut shots: Vec<&Shot> = film.shots.iter().collect();
    shots.sort_by(|a, b| a.at.total_cmp(&b.at));
    let ends = shots.iter().skip(1).map(|s| s.at).chain([film.range.to]).collect::<Vec<_>>();
    shots.iter().zip(ends).map(|(s, to)| Laid { id: s.id, name: s.name.clone(), from: s.at, to: to.max(s.at) }).collect()
}

pub(crate) fn at(film: &Film, at: f64) -> Option<&Shot> {
    let id = laid(film).into_iter().rfind(|s| s.from <= at + 1e-6)?.id;
    film.shots.iter().find(|s| s.id == id)
}

/// The shots with `id` let go of at `from`: it goes between the two whose
/// middles it is between, every shot keeps its length, and they start where
/// the first one did.
pub(crate) fn moved(film: &Film, id: Id, from: f64) -> Result<Vec<Shot>, String> {
    let now = laid(film);
    let own = now.iter().find(|s| s.id == id).ok_or("That shot is not in the film")?.clone();
    let start = now[0].from;
    let middle = from + own.seconds() / 2.0;
    let mut order: Vec<Laid> = Vec::new();
    let mut before = start;
    let mut place = 0;
    for shot in now.iter().filter(|s| s.id != id) {
        if before + shot.seconds() / 2.0 < middle {
            place = order.len() + 1;
        }
        before += shot.seconds();
        order.push(shot.clone());
    }
    order.insert(place, own);
    let mut next = start;
    let mut out = Vec::new();
    for laid in order {
        if let Some(shot) = film.shots.iter().find(|s| s.id == laid.id) {
            out.push(Shot { at: next, ..shot.clone() });
        }
        next += laid.seconds();
    }
    Ok(out)
}

/// The cut that ends `id`, and how far it can go: no shot gets shorter than
/// [`LEAST`]. None is the end of the film.
pub(crate) fn end_of(film: &Film, id: Id) -> Result<(Option<Id>, [f64; 2]), String> {
    let now = laid(film);
    let n = now.iter().position(|s| s.id == id).ok_or("That shot is not in the film")?;
    let least = now[n].from + LEAST;
    Ok(match now.get(n + 1) {
        Some(next) => (Some(next.id), [least, (next.to - LEAST).max(least)]),
        None => (None, [least, f64::MAX]),
    })
}
