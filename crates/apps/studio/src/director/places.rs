//! Places: ground the Director may open in the paired game, a bank for
//! each map (`assets/director/places/<map>.json`, compiled in). A place is
//! a [`terrain::Spec`] with an id and a note; `open_place` builds and
//! applies it (docs/apps/studio/director.md, "Places").

use serde::{Deserialize, Serialize};

use super::obs::PlayerObs;
use super::terrain::{self, Spec};

/// The most bytes of a place's note.
const NOTE_BYTES: usize = 120;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// 1 to 32 characters of `[a-z0-9-]`; also the terrain's id prefix.
    pub id: String,
    /// At most 120 bytes: what the place is, shown to the model.
    pub note: String,
    pub spec: Spec,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    map: String,
    places: Vec<Place>,
}

impl Place {
    /// Lattice cells the place builds.
    pub fn cells(&self) -> usize {
        self.spec.cells.len()
    }

    /// Why this is not a place, if it is not.
    pub fn check(&self) -> Result<(), String> {
        let ok_id = (1..=32).contains(&self.id.len())
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok_id {
            return Err(format!("{}: an id is 1 to 32 characters of a-z, 0-9 and -", self.id));
        }
        if self.note.len() > NOTE_BYTES {
            return Err(format!("{}: the note is over {NOTE_BYTES} bytes", self.id));
        }
        terrain::validate(&self.spec, &self.id).map_err(|e| format!("{}: {e}", self.id))
    }
}

/// The line the model reads: `id: note (N cells, open|closed)`.
pub fn line(place: &Place, open: bool) -> String {
    format!(
        "{}: {} ({} cells, {})",
        place.id,
        place.note,
        place.cells(),
        if open { "open" } else { "closed" }
    )
}

/// The distance in xy from `(x, y)` to the nearest of the spec's cell
/// squares (lattice cell `[i, j]` spans x `32i..32i+32`, y `32j..32j+32`);
/// 0 inside one.
pub fn distance(spec: &Spec, x: f32, y: f32) -> f32 {
    let size = terrain::SIZE;
    spec.cells
        .iter()
        .map(|&[i, j]| {
            let (x0, y0) = (i as f32 * size, j as f32 * size);
            let nx = x.clamp(x0, x0 + size);
            let ny = y.clamp(y0, y0 + size);
            (x - nx).hypot(y - ny)
        })
        .fold(f32::INFINITY, f32::min)
}

/// Whether no live player stands within `wu` of the spec's cells. A live
/// player with no position refuses: where they stand is not known.
pub fn clear(players: &[PlayerObs], spec: &Spec, wu: f32) -> Result<(), String> {
    for p in players.iter().filter(|p| p.alive) {
        let Some(pos) = p.pos else {
            return Err(format!("the position of player {} is not known", p.id));
        };
        if distance(spec, pos[0], pos[1]) <= wu {
            return Err(format!("a player is within {wu:.0} wu of that ground"));
        }
    }
    Ok(())
}

/// A file's map name and places, checked.
pub fn parse(text: &str) -> Result<(String, Vec<Place>), String> {
    let file: File = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut seen = std::collections::BTreeSet::new();
    for p in &file.places {
        p.check()?;
        if !seen.insert(p.id.clone()) {
            return Err(format!("{}: the id is used twice", p.id));
        }
    }
    Ok((file.map, file.places))
}

const FILES: [&str; 1] = [include_str!("../../assets/director/places/coagulation.json")];

/// Every bank: `(map, places)`.
pub fn load() -> Vec<(String, Vec<Place>)> {
    FILES
        .iter()
        .map(|t| parse(t).unwrap_or_else(|e| panic!("a built-in place bank does not parse: {e}")))
        .collect()
}

/// The places of a map, by name, case-insensitive; an unknown map has
/// none. The name may be a path (`scenarios\...\coagulation`): its last
/// part counts.
pub fn for_map(name: &str) -> Vec<Place> {
    let last = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let last = last.strip_suffix(".map").unwrap_or(last);
    load()
        .into_iter()
        .find(|(map, _)| map.eq_ignore_ascii_case(last.trim()))
        .map(|(_, places)| places)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
