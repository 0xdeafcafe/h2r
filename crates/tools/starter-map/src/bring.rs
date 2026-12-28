//! The bases and weapons of the level a starter takes its tags from, brought
//! into the new one (docs/apps/studio/editor-scenario.md, "The bases and
//! weapons of the source level").
//!
//! ```text
//! the level's scenario ─► starts, goals, weapons, vehicles ─┐
//! the player's pack ────► its structures, where they stood ─┼─► the template, and
//!                         and each other copy of them       │   what stands in it
//! level ground under all of it, met with their feet ────────┘
//! ```
//!
//! Everything keeps the place it has in the source level. The ground is new:
//! it is level, so what stood on the source's hills stands on it, and what
//! stood in a structure keeps its height there.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

use ground_edit::{Brush, Ground, Op, Step, Stroke};
use map::Map;
use scenario_edit::{BlockKind, Role, Scenario, Value};
use structure_pack::along::TELEPORTER;
use structure_pack::{Index, Packed, Recipe, Stand, Thing};

use crate::coverage::Census;
use crate::ground::{Land, Recipe as Sheet};
use crate::placed::{Pack, Placements, block_of, meet};
use crate::template::{Flag, FlagKind, Item, Kind, Spawn, Template};
use crate::{Error, Result};

/// How far over level ground a thing that stood on the source's own is put,
/// in world units: as the starters have theirs.
const OVER: f32 = 0.05;
/// How much ground there is round the outermost thing.
const ROUND: f32 = 16.0;
/// How far a wall of a structure reaches for what belongs to it.
const NEAR: f32 = 0.5;
/// How far two things of two copies of one structure may differ.
const SAME: f32 = 0.6;
/// The fewest things that say a copy stands there, and the share of all.
const ENOUGH: (usize, f32) = (4, 0.6);
/// The most copies of one structure that are looked for.
const COPIES: usize = 7;

/// What the source level has that a new one can take.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    pub spawns: Vec<Spawn>,
    pub flags: Vec<Flag>,
    pub items: Vec<Item>,
    /// The ends of its teleporters: one in a structure comes with it.
    pub teleporters: Vec<[f32; 3]>,
    /// How many of what kind stay there.
    pub left: BTreeMap<&'static str, usize>,
}

/// A structure of the source level, and where it stood.
#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub recipe: Recipe,
    pub home: Stand,
    /// The least and the most of it, in its own axes.
    pub bounds: [[f32; 3]; 2],
    pub rims: Vec<Vec<[f32; 3]>>,
}

/// A template with the source's things in it, and the structures to stand in
/// the map once it is written ([`crate::place_structures`]).
#[derive(Clone, Debug)]
pub struct Brought {
    pub template: Template,
    pub structures: Placements,
    /// What was brought and what was not, a line each.
    pub notes: Vec<String>,
}

/// Why `template` cannot have the bases and weapons of its source, if it
/// cannot. `level` is what a person calls the source, `pack` the list of the
/// player's structures.
pub fn off(template: &Template, kind: Kind, level: &str, pack: Option<&Index>) -> Option<String> {
    if kind == Kind::Campaign {
        return Some(format!("{level} is a campaign level: its squads and scripts need the level they are from"));
    }
    if template.land.is_none() {
        return Some(format!("{} has a floor of its own, with no room for them. Start from Ground", template.title));
    }
    let Some(pack) = pack else {
        return Some("You have no structures yet. ick makes them from your disc in the background, and `h2 structures pack` makes them at once".into());
    };
    let base = template.common(kind).base;
    (of_level(pack, base).next().is_none()).then(|| format!("Your structures have none from {level}"))
}

/// Whether the source's structures are all that `template` lacks.
pub fn lacks_pack(template: &Template, kind: Kind, pack: Option<&Index>) -> bool {
    let has = pack.is_some_and(|pack| of_level(pack, template.common(kind).base).next().is_some());
    kind != Kind::Campaign && template.land.is_some() && !has
}

/// What the choice does, and what it leaves.
pub fn told(level: &str) -> String {
    format!("{level}'s hills, scenery and sky stay behind: its bases stand on level ground")
}

/// The whole structures of level `base`, not the parts of one.
fn of_level<'a>(pack: &'a Index, base: &'a str) -> impl Iterator<Item = &'a Recipe> {
    let recipes = pack.structures.iter().map(|row| &row.summary.recipe);
    recipes.filter(move |r| r.part_of.is_none() && r.level.eq_ignore_ascii_case(base))
}

/// `template` with what its source has, read from the source's `level` and
/// the player's pack in `data_root`.
pub fn bring(template: &Template, kind: Kind, data_root: &Path, level: &[u8]) -> Result<Brought> {
    let pack = Pack::open(data_root)?;
    let name = template.common(kind).base;
    if let Some(why) = off(template, kind, name, Some(&pack.index)) {
        return Err(Error::Structure(why));
    }
    let unread = |e: &dyn std::fmt::Display| Error::Base(format!("{name}: {e}"));
    let mut map = Map::from_reader(Cursor::new(level)).map_err(|e| unread(&e))?;
    let scenario = Scenario::read(&mut map).map_err(|e| unread(&e))?;
    let mut lost = Vec::new();
    let mut bases = Vec::new();
    for recipe in of_level(&pack.index, name) {
        let packed = pack.read(&recipe.key)?;
        match base(&packed, &scenario) {
            Some(base) => bases.push(base),
            None => lost.push(format!("{} is left out: nothing in it says where it stood", recipe.name)),
        }
    }
    let mut out = lay(template, &source(&scenario)?, &bases)?;
    out.notes.extend(lost);
    Ok(out)
}

/// `packed` where `scenario`, the level it was cut from, has it: found by a
/// thing that came along with it.
fn base(packed: &Packed, scenario: &Scenario) -> Option<Base> {
    let recipe = &packed.summary.recipe;
    let mut bounds = [[f32::MAX; 3], [f32::MIN; 3]];
    for p in packed.faces.iter().flat_map(|f| &f.corners).map(|c| c.position) {
        for k in 0..3 {
            bounds[0][k] = bounds[0][k].min(p[k]);
            bounds[1][k] = bounds[1][k].max(p[k]);
        }
    }
    let home = packed.things.iter().find_map(|thing| home(recipe, thing, scenario))?;
    (bounds[0][0] <= bounds[1][0]).then(|| Base { recipe: recipe.clone(), home, bounds, rims: packed.rims.clone() })
}

fn home(recipe: &Recipe, thing: &Thing, scenario: &Scenario) -> Option<Stand> {
    let block = block_of(thing.kind);
    let field = scenario.block(block).def.role(Role::Position)?;
    let at = scenario.get(block, thing.index as usize, field.name).ok()?.as_vec3()?;
    let mut stand = Stand { at: [0.0; 3], turn: recipe.front };
    let from = stand.vector(thing.at);
    stand.at = std::array::from_fn(|k| at[k] - from[k]);
    Some(stand)
}

/// What `scenario` has for a new level.
fn source(scenario: &Scenario) -> Result<Source> {
    let get = |kind: BlockKind, i: usize, field: &str| {
        let value = scenario.get(kind, i, field);
        value.map_err(|e| Error::Base(format!("{} {i}: {e}", kind.name())))
    };
    let place = |kind, i| get(kind, i, "position").map(|v| v.as_vec3().unwrap_or_default());
    let real = |kind, i, field| get(kind, i, field).map(|v| v.as_f32().unwrap_or_default());
    let whole = |kind, i, field| get(kind, i, field).map(|v| v.as_int().unwrap_or_default());
    let mut out = Source::default();

    let block = BlockKind::StartingLocations;
    for i in 0..scenario.block(block).len() {
        out.spawns.push(Spawn {
            at: place(block, i)?,
            facing: real(block, i, "facing")?.to_degrees(),
            team: Some(whole(block, i, "team")?),
        });
    }
    let block = BlockKind::NetgameFlags;
    for i in 0..scenario.block(block).len() {
        let is = whole(block, i, "type")?;
        if TELEPORTER.contains(&is) {
            out.teleporters.push(place(block, i)?);
            continue;
        }
        let Some((kind, hill)) = flag_kind(is) else {
            *out.left.entry("markers no starter has").or_default() += 1;
            continue;
        };
        let rules = whole(block, i, "flags")?;
        out.flags.push(Flag {
            kind,
            at: place(block, i)?,
            facing: real(block, i, "facing")?.to_degrees(),
            team: Some(whole(block, i, "team")?),
            hill,
            rules: (rules != 0).then_some(rules),
        });
    }
    let block = BlockKind::NetgameEquipment;
    for i in 0..scenario.block(block).len() {
        let tag = match get(block, i, "item")? {
            Value::Tag(r) if !r.is_none() => scenario.tags.get(&r.id).and_then(|t| Some((r.group.0, t.name.clone()?))),
            _ => None,
        };
        let Some((group, path)) = tag else {
            *out.left.entry("spawners of nothing").or_default() += 1;
            continue;
        };
        let turn = get(block, i, "orientation")?.as_vec3().unwrap_or_default();
        let respawn = whole(block, i, "respawn time")?;
        let mut games = [0; 4];
        for (game, field) in games.iter_mut().zip(crate::build::ITEM_SLOTS) {
            *game = whole(block, i, field)?;
        }
        out.items.push(Item {
            tag: format!("{}:{path}", String::from_utf8_lossy(&group)),
            at: place(block, i)?,
            facing: turn[0].to_degrees(),
            respawn: i16::try_from(respawn).ok().filter(|s| *s != 0),
            games: Some(games),
        });
    }
    Ok(out)
}

/// The kind of a netgame flag of type `n`, and which hill it is a corner of.
fn flag_kind(n: i64) -> Option<(FlagKind, Option<u8>)> {
    if let Ok(hill @ 0..=7) = u8::try_from(n - 11) {
        return Some((FlagKind::HillCorner, Some(hill)));
    }
    let plain = FlagKind::ALL.into_iter().filter(|k| *k != FlagKind::HillCorner);
    plain.into_iter().find(|k| i64::from(k.flag_type(0)) == n).map(|k| (k, None))
}

/// Something that says where a copy of a structure stands.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    what: String,
    at: [f32; 3],
}

fn marks(source: &Source) -> Vec<Mark> {
    let flags = source.flags.iter().map(|f| Mark { what: format!("flag {}", f.flag_type()), at: f.at });
    let items = source.items.iter().map(|i| Mark { what: i.tag.clone(), at: i.at });
    flags.chain(items).collect()
}

/// `at` as a structure that stands at `stand` has it.
fn within(stand: &Stand, at: [f32; 3]) -> [f32; 3] {
    let back = Stand { at: [0.0; 3], turn: -stand.turn };
    back.vector(std::array::from_fn(|k| at[k] - stand.at[k]))
}

impl Base {
    fn holds(&self, stand: &Stand, at: [f32; 3]) -> bool {
        let p = within(stand, at);
        (0..3).all(|k| p[k] >= self.bounds[0][k] - NEAR && p[k] <= self.bounds[1][k] + NEAR)
    }

    /// Every place it stands: its own, and where the same things lie the same
    /// way round it. A pack has one cut of a base a level has two of.
    fn stands(&self, marks: &[Mark]) -> Vec<Stand> {
        let mut out = vec![self.home];
        let (mine, mut rest): (Vec<Mark>, Vec<Mark>) = marks.iter().cloned().partition(|m| self.holds(&self.home, m.at));
        while out.len() <= COPIES
            && let Some(stand) = self.copy(&mine, &rest)
        {
            rest.retain(|m| !self.holds(&stand, m.at));
            out.push(stand);
        }
        out
    }

    fn copy(&self, mine: &[Mark], rest: &[Mark]) -> Option<Stand> {
        let wanted = ENOUGH.0.max((ENOUGH.1 * mine.len() as f32).ceil() as usize);
        if mine.len() < wanted {
            return None;
        }
        let mut best: Option<(usize, Stand)> = None;
        for turn in [180.0, 0.0, 90.0, 270.0] {
            let mut stand = Stand { at: [0.0; 3], turn: (self.home.turn + turn).rem_euclid(360.0) };
            let from: Vec<[f32; 3]> = mine.iter().map(|m| stand.vector(within(&self.home, m.at))).collect();
            // One of the first few has a like in any copy with enough of them.
            let tries = mine.len() - wanted + 1;
            for (m, off) in mine.iter().zip(&from).take(tries) {
                for other in rest.iter().filter(|o| o.what == m.what) {
                    stand.at = std::array::from_fn(|k| other.at[k] - off[k]);
                    let fits = mine.iter().zip(&from).filter(|(m, off)| {
                        let at: [f32; 3] = std::array::from_fn(|k| stand.at[k] + off[k]);
                        rest.iter().any(|o| o.what == m.what && (0..3).all(|k| (o.at[k] - at[k]).abs() <= SAME))
                    });
                    let n = fits.count();
                    if n >= wanted && best.is_none_or(|(most, _)| n > most) {
                        best = Some((n, stand));
                    }
                }
            }
        }
        best.map(|(_, stand)| stand)
    }
}

/// The height of `ground` under `at`; `None` where it has none.
fn height(ground: &Ground, at: [f32; 3]) -> Option<f32> {
    ground.at_place([at[0], at[1]]).map(|p| p.z)
}

/// `template` with everything of `source` and `bases` in the places they had,
/// on level ground of its own.
pub fn lay(template: &Template, source: &Source, bases: &[Base]) -> Result<Brought> {
    let marks = marks(source);
    let mut structures = Placements::default();
    let mut stood: Vec<(u32, &Base, Stand)> = Vec::new();
    for base in bases {
        for stand in base.stands(&marks) {
            stood.push((structures.add(&base.recipe, stand), base, stand));
        }
    }
    let Some(first) = stood.first() else {
        return Err(Error::Structure("none of the level's structures could be placed".into()));
    };

    // The ground: level, at the height the first of them stood on, and raised
    // or dug to the foot of each other one.
    let level = first.2.at[2];
    let corners = stood.iter().flat_map(|(_, base, stand)| {
        let [lo, hi] = base.bounds;
        [[lo[0], lo[1]], [lo[0], hi[1]], [hi[0], lo[1]], [hi[0], hi[1]]].map(|[x, y]| stand.point([x, y, 0.0]))
    });
    let things = source.spawns.iter().map(|s| s.at);
    let things = things.chain(source.flags.iter().map(|f| f.at)).chain(source.items.iter().map(|i| i.at));
    let (mut lo, mut hi) = ([f32::MAX, f32::MAX, level], [f32::MIN, f32::MIN, level]);
    for p in corners.chain(things) {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k] - ROUND);
            hi[k] = hi[k].max(p[k] + ROUND);
        }
    }
    let mut sheet = Sheet::under(lo, hi);
    let refused = |e: ground_edit::Error| Error::Ground(e.to_string());
    // The ground so far: each structure adds its steps to it, and none is done
    // again for the next.
    let mut ground = sheet.bare().map_err(refused)?;
    let mut notes = Vec::new();
    for (id, base, stand) in &stood {
        let [lo, hi] = base.bounds;
        let across = (hi[0] - lo[0]).hypot(hi[1] - lo[1]) * 0.5;
        let flat = Brush::Flatten { to: Some(stand.at[2]), amount: 1.0, side: Default::default(), lean: [0.0; 2] };
        let mut stroke = Stroke::new(flat, vec![[stand.at[0], stand.at[1]]], across + ROUND);
        stroke.soft = (ROUND * 0.75 / (across + ROUND)).clamp(0.0, 1.0);
        let step = |ops| Step { name: format!("Under {}", base.recipe.name), ops, made: true };
        sheet.steps.push(step(vec![Op::Stroke(stroke)]));
        sheet.go_on(&mut ground, sheet.steps.len() - 1).map_err(refused)?;
        let feet = meet(*id, stand, &base.rims, &[]);
        if feet.is_empty() {
            continue;
        }
        sheet.steps.push(step(feet));
        let flat = ground.clone();
        if let Err(why) = sheet.go_on(&mut ground, sheet.steps.len() - 1) {
            ground = flat;
            sheet.steps.pop();
            notes.push(format!("the ground under {} is flat and does not meet its foot: {why}", base.recipe.name));
        }
    }
    ground.set_pools(&sheet.pools).map_err(refused)?;

    // A template's heights are over the ground ([`Template::stood`]).
    let [west, south] = sheet.at.map(|cell| cell as f32 * SIZE);
    let [east, north] = [west + sheet.blocks[0] as f32 * SIZE, south + sheet.blocks[1] as f32 * SIZE];
    let mut off_it = 0;
    let mut settle = |at: &mut [f32; 3]| {
        if at[0] <= west || at[0] >= east || at[1] <= south || at[1] >= north {
            off_it += 1;
            return false;
        }
        let inside = stood.iter().any(|(_, base, stand)| base.holds(stand, *at));
        at[2] = match height(&ground, *at) {
            Some(z) if inside => at[2] - z,
            Some(_) => OVER,
            None => at[2],
        };
        true
    };
    let mut out = template.clone();
    let mp = &mut out.multiplayer;
    mp.spawns.clone_from(&source.spawns);
    mp.flags.clone_from(&source.flags);
    mp.items.clone_from(&source.items);
    mp.spawns.retain_mut(|s| settle(&mut s.at));
    mp.flags.retain_mut(|f| settle(&mut f.at));
    mp.items.retain_mut(|i| settle(&mut i.at));
    let census = Census::of_template(mp)?;
    mp.modes.retain(|mode| match census.missing(*mode) {
        Some(why) => {
            notes.push(format!("not made for {}: the level lacks {why}", mode.name()));
            false
        }
        None => true,
    });
    if mp.modes.is_empty() {
        return Err(Error::Coverage(format!("the level has no starts and goals for these: {}", notes.join("; "))));
    }
    if let Some(why) = census.items() {
        return Err(Error::Coverage(format!("the level lacks {why}")));
    }
    let had = format!(
        "brought {} structures, {} starts, {} goals, {} weapons and vehicles",
        stood.len(),
        mp.spawns.len(),
        mp.flags.len(),
        mp.items.len()
    );
    notes.insert(0, had);
    notes.extend(source.left.iter().map(|(what, n)| format!("left out: {what} ({n})")));
    let loose = source.teleporters.iter().filter(|at| !stood.iter().any(|(_, base, stand)| base.holds(stand, **at)));
    match loose.count() {
        0 => {}
        n => notes.push(format!("left out: ends of teleporters outside its structures ({n})")),
    }
    if off_it > 0 {
        notes.push(format!("left out: things too far away for the ground ({off_it})"));
    }
    out.land = Some(Land { sheet, look: template.land.as_ref().and_then(|l| l.look) });
    out.laid = None;
    Ok(Brought { template: out, structures, notes })
}

/// The side of a block of ground, in world units.
const SIZE: f32 = 32.0;

#[cfg(test)]
#[path = "bring_tests.rs"]
mod tests;
