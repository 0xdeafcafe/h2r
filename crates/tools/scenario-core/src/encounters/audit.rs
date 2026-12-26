//! The encounter checks (docs/tools/scenario-edit/encounters.md, "Checks"):
//! what keeps a squad from spawning, from finding a place to fight, or
//! from walking there, read from the blocks and the level's pathfinding.
//! Sapien leaves these to `ai_verify_tags` and the in-game render
//! switches; c20's encounter guides name the setup they check
//! (docs/apps/studio/notes/2026-12-07-c20-h2-ai.md).
//!
//! Islands follow pathfinding links only, so `position_unreachable` is a
//! warning: a jump, climb or hoist hint may join two islands in the game.
use std::collections::BTreeSet;

use super::{EncounterState, Encounters, Target, i16_at, position_area, position_at, start_character, start_position};
use crate::nav_view::{LevelPathfinding, OnSector};
use tags::bytes::u32_at;

/// How bad a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The game cannot do what the data asks: an actor with no character,
    /// a firing position off the pathfinding.
    Error,
    /// Likely wrong: a squad with no zone, a position not bound to its
    /// sector.
    Warning,
    /// Worth a look: an area with few positions.
    Info,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

/// One finding.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// Stable code, as the docs' table names it.
    pub code: &'static str,
    pub severity: Severity,
    /// What it is about; `None` for the level as a whole.
    pub target: Option<Target>,
    pub message: String,
    /// Where to look, when it has a place.
    pub at: Option<[f32; 3]>,
    /// `encounters.edit {op: "bind"}` fixes it.
    pub bindable: bool,
}

/// The codes `encounters.edit {op: "bind"}` fixes.
pub const BINDABLE: [&str; 2] = ["position_unbound", "position_stale_sector"];

/// Fewer firing positions than this in an area is worth a look (c20's
/// advanced encounter guide suggests 10 to 20).
pub const FEW_POSITIONS: usize = 3;

/// The firing position's sector as stored: `None` for all ones.
pub fn stored_sector(raw: &[u8]) -> Option<u32> {
    let s = u32_at(raw, super::layout::POSITION_SECTOR);
    (s != u32::MAX).then_some(s)
}

/// The zone's fixed BSP (`zone+0x24`), if it has one.
pub fn zone_bsp(raw: &[u8]) -> Option<usize> {
    usize::try_from(i16_at(raw, 0x24)).ok()
}

/// Where a firing position stands on the pathfinding: its zone's BSP
/// first, then any.
pub fn locate_position(nav: &LevelPathfinding, zone_raw: &[u8], at: [f32; 3]) -> Option<OnSector> {
    zone_bsp(zone_raw).and_then(|b| nav.locate(at, Some(b))).or_else(|| nav.locate(at, None))
}

fn index_ok(v: i16, n: usize) -> bool {
    v == -1 || (v >= 0 && (v as usize) < n)
}

/// The areas `(zone, area)` a squad fights in: its order's primary areas,
/// else every area of its zone.
fn squad_areas(e: &Encounters, squad: usize) -> Vec<(usize, usize)> {
    let s = &e.squads[squad];
    let mut out = BTreeSet::new();
    if let Some(o) = usize::try_from(s.order()).ok().and_then(|o| e.orders.get(o)) {
        for r in &o.primary {
            if let (Ok(z), Ok(a)) = (usize::try_from(r.zone), usize::try_from(r.area))
                && e.zones.get(z).is_some_and(|zone| a < zone.areas.len())
            {
                out.insert((z, a));
            }
        }
    }
    if out.is_empty()
        && let Some(z) = usize::try_from(s.zone()).ok().filter(|&z| z < e.zones.len())
    {
        out.extend((0..e.zones[z].areas.len()).map(|a| (z, a)));
    }
    out.into_iter().collect()
}

/// Every finding for the encounters as they are now. `nav` is the level's
/// pathfinding; with none (or none that reads) the checks that need it
/// are left out and one level finding says so.
pub fn audit(state: &EncounterState, nav: Option<&LevelPathfinding>) -> Vec<Finding> {
    let mut out = Vec::new();
    if state.error.is_some() {
        return out;
    }
    let e = &state.now;
    let mut push = |code, severity, target: Option<Target>, at: Option<[f32; 3]>, message: String| {
        out.push(Finding { code, severity, target, message, at, bindable: false });
    };
    let nav = nav.filter(|n| !n.is_empty());
    if nav.is_none() && !e.squads.is_empty() {
        push(
            "no_pathfinding",
            Severity::Error,
            None,
            None,
            "the level has no pathfinding sectors: actors cannot walk, and no firing position can be checked. Use nav.build for a derived campaign, ground.build for multiplayer or a BSP with pathfinding".into(),
        );
    }
    let islands = nav.map(LevelPathfinding::islands);
    let chars = &state.now.characters;
    let char_ok = |c: i16| usize::try_from(c).ok().and_then(|c| chars.get(c)).is_some_and(|r| !r.is_none());

    for (si, s) in e.squads.iter().enumerate() {
        let t = Some(Target::Squad(si));
        let name = s.name();
        let centre = s.centre();
        for (field, v, n) in [
            ("zone", s.zone(), e.zones.len()),
            ("order", s.order(), e.orders.len()),
            ("group", s.group(), e.groups.len()),
            ("character", s.character(), chars.len()),
        ] {
            if !index_ok(v, n) {
                push("squad_bad_index", Severity::Error, t, centre, format!("squad {name}: its {field} {v} is not one of the {n} there are"));
            }
        }
        if s.starts.is_empty() {
            push("squad_no_spawns", Severity::Warning, t, None, format!("squad {name} has no starting locations: ai_place places no one"));
            continue;
        }
        if s.zone() < 0 {
            push("squad_no_zone", Severity::Warning, t, centre, format!("squad {name} has no zone: give it the zone whose firing positions it fights from"));
        }
        if s.order() < 0 {
            push("squad_no_order", Severity::Warning, t, centre, format!("squad {name} has no initial order: its actors are given no areas until a script sets one (ai_set_orders)"));
        }
        for (i, raw) in s.starts.iter().enumerate() {
            let at = start_position(raw);
            let own = start_character(raw);
            let ok = if own >= 0 { char_ok(own) } else { char_ok(s.character()) };
            if !ok {
                push(
                    "spawn_no_character",
                    Severity::Error,
                    Some(Target::Start(si, i)),
                    Some(at),
                    format!("squad {name} spawn {i} has no character (its own and the squad's are none or an empty palette entry): no actor is made"),
                );
            }
            let in_vehicle = i16_at(raw, 0x28) >= 0 || i16_at(&s.raw, 0x34) >= 0;
            if let Some(nav) = nav
                && !in_vehicle
                && nav.locate(at, None).is_none()
            {
                push(
                    "spawn_off_mesh",
                    Severity::Warning,
                    Some(Target::Start(si, i)),
                    Some(at),
                    format!("squad {name} spawn {i} is not over a pathfinding sector: the actor cannot path from there"),
                );
            }
        }
        // Can the squad walk to where it fights?
        if let (Some(nav), Some(islands)) = (nav, &islands) {
            let home: BTreeSet<usize> = s
                .starts
                .iter()
                .filter_map(|r| nav.locate(start_position(r), None))
                .map(|o| islands[o.index])
                .collect();
            if home.is_empty() {
                continue;
            }
            for (z, a) in squad_areas(e, si) {
                let zone = &e.zones[z];
                let run = zone.area_positions(a);
                let cut = run
                    .iter()
                    .filter(|&&p| {
                        locate_position(nav, &zone.raw, position_at(&zone.positions[p]))
                            .is_some_and(|o| !home.contains(&islands[o.index]))
                    })
                    .count();
                if cut > 0 {
                    push(
                        "position_unreachable",
                        Severity::Warning,
                        Some(Target::Area(z, a)),
                        zone.area_mean(a),
                        format!(
                            "squad {name}: {cut} of the {} firing positions of {}/{} are on sectors no link joins to its spawns (a jump or climb hint may)",
                            run.len(),
                            zone.name(),
                            zone.area_name(a).unwrap_or_default()
                        ),
                    );
                }
            }
        }
    }

    for (zi, z) in e.zones.iter().enumerate() {
        let zname = z.name();
        if z.areas.is_empty() {
            push("zone_no_areas", Severity::Warning, Some(Target::Zone(zi)), None, format!("zone {zname} has no areas: orders name areas, so nothing can send a squad here"));
        }
        for a in 0..z.areas.len() {
            let n = z.area_positions(a).len();
            let aname = z.area_name(a).unwrap_or_default();
            if n == 0 {
                push("area_no_positions", Severity::Warning, Some(Target::Area(zi, a)), z.area_mean(a), format!("area {zname}/{aname} has no firing positions: a squad sent here has nowhere to stand"));
            } else if n < FEW_POSITIONS {
                push("area_few_positions", Severity::Info, Some(Target::Area(zi, a)), z.area_mean(a), format!("area {zname}/{aname} has {n} firing positions: 10 to 20 give actors room to move"));
            }
        }
        for (pi, raw) in z.positions.iter().enumerate() {
            let at = position_at(raw);
            let t = Some(Target::Position(zi, pi));
            let area = position_area(raw);
            if area < 0 || area as usize >= z.areas.len() {
                push("position_bad_area", Severity::Error, t, Some(at), format!("zone {zname} firing position {pi} names area {area}, which the zone does not have"));
            }
            let Some(nav) = nav else { continue };
            let stored = stored_sector(raw);
            match locate_position(nav, &z.raw, at) {
                None => push("position_off_mesh", Severity::Error, t, Some(at), format!("zone {zname} firing position {pi} is not on a pathfinding sector: actors cannot reach it")),
                Some(on) if stored.is_none() => push("position_unbound", Severity::Warning, t, Some(at), format!("zone {zname} firing position {pi} has no sector: bind it to sector {}", on.sector)),
                Some(on) if stored != Some(on.sector as u32) => push("position_stale_sector", Severity::Warning, t, Some(at), format!("zone {zname} firing position {pi} keeps sector {} but stands on {}", stored.unwrap_or(0), on.sector)),
                Some(_) => {}
            }
        }
    }

    for (oi, o) in e.orders.iter().enumerate() {
        let name = o.name();
        let t = Some(Target::Order(oi));
        if o.primary.is_empty() {
            push("order_no_areas", Severity::Warning, t, None, format!("order {name} has no primary areas: squads given it have nowhere to go"));
        }
        for r in o.primary.iter().chain(&o.secondary) {
            let ok = usize::try_from(r.zone)
                .ok()
                .and_then(|z| e.zones.get(z))
                .is_some_and(|z| usize::try_from(r.area).is_ok_and(|a| a < z.areas.len()));
            if !ok {
                push("order_bad_area", Severity::Error, t, None, format!("order {name} names zone {} area {}, which is not there", r.zone, r.area));
            }
        }
    }
    for f in &mut out {
        f.bindable = BINDABLE.contains(&f.code);
    }
    out.sort_by_key(|f| f.severity);
    out
}

#[cfg(test)]
mod tests;
