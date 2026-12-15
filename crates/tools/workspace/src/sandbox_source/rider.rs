//! Retail maps prune the player's graph to the vehicles that can appear
//! there. A mixed sandbox can introduce a vehicle from another level or
//! another game. [`complete`] copies its missing seats from installed
//! copies of the *same* graph with the same skeleton; [`share`] then gives
//! each seat label still missing a mode the graph already has, of the same
//! seat kind. Never change the player's existing modes.

use super::SeatKind;
use super::sheets::{child, ref_at};
use crate::edit::def_of;
use level_store::{SourceKind, key::Game};
use map::FourCC;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use tags::defs::{Record, Str, Val, decode, encode_as};
use tags::repo::{Body, LooseTag, TagKey, TagRepo, Tree, Value};

fn labels(tree: &Tree, at: u32, name: u32) -> impl Iterator<Item = &String> {
    child(tree, 0, at)
        .and_then(|i| tree.nodes.get(i))
        .into_iter()
        .flat_map(move |node| {
            node.fields
                .iter()
                .filter_map(move |(offset, field)| match field {
                    Value::String(label) if node.size != 0 && offset % node.size == name => {
                        Some(label)
                    }
                    _ => None,
                })
        })
}

/// Seat labels are the rider mode names checked at admission (0xc8200).
pub(super) fn seats(vehicle: &Tree) -> impl Iterator<Item = &String> {
    labels(vehicle, 0x1c8, 4)
}

/// The mode names of a rider graph (`jmad` modes, `+0x34`).
pub(super) fn modes(graph: &Tree) -> BTreeSet<String> {
    labels(graph, 0x34, 0).cloned().collect()
}

/// A vehicle's seat: its label (`+0x4`) and its flags (`+0x0`), whose
/// driver and gunner bits give its [`SeatKind`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Seat {
    pub label: String,
    pub flags: u32,
}

impl Seat {
    pub fn kind(&self) -> SeatKind {
        SeatKind::of(self.flags)
    }
}

/// Each seat of a vehicle (`vehi` seats, `+0x1c8`), in block order.
pub(super) fn seat_rows(vehicle: &Tree) -> Vec<Seat> {
    let Some(node) = child(vehicle, 0, 0x1c8).and_then(|i| vehicle.nodes.get(i)) else {
        return Vec::new();
    };
    if node.size == 0 {
        return Vec::new();
    }
    node.fields
        .iter()
        .filter_map(|(offset, field)| match field {
            Value::String(label) if offset % node.size == 4 => {
                let at = (offset - 4) as usize;
                let flags = node
                    .bytes
                    .get(at..at + 4)
                    .and_then(|b| <[u8; 4]>::try_from(b).ok())
                    .map_or(0, u32::from_le_bytes);
                Some(Seat {
                    label: label.clone(),
                    flags,
                })
            }
            _ => None,
        })
        .collect()
}

/// Gives each seat of `seats` whose label the graph has no mode for
/// (`modes`, the graph's own names) one of its modes of the same seat
/// kind, recorded in `aliases` (label to mode, [`super::seat_modes::add`]).
/// The ladder's rungs are tried in order, each rung's vehicles in order,
/// each vehicle's seats in order: the first seat of the kind whose label
/// is a mode of the graph gives it. A label already in `modes` or in
/// `aliases` is left alone. Returns the labels no rung gives a mode.
pub(super) fn share(
    modes: &BTreeSet<String>,
    seats: &[Seat],
    ladder: &[Vec<&[Seat]>],
    aliases: &mut BTreeMap<String, String>,
) -> Vec<String> {
    let mut gaps = Vec::new();
    for seat in seats {
        if modes.contains(&seat.label) || aliases.contains_key(&seat.label) {
            continue;
        }
        let kind = seat.kind();
        let found = ladder
            .iter()
            .flat_map(|rung| rung.iter().flat_map(|donor| donor.iter()))
            .find(|d| d.kind() == kind && modes.contains(&d.label));
        match found {
            Some(d) => {
                aliases.insert(seat.label.clone(), d.label.clone());
            }
            None if !gaps.contains(&seat.label) => gaps.push(seat.label.clone()),
            None => {}
        }
    }
    gaps
}

/// The player units the resolved map spawns (any game's, retail Halo 2's
/// too) and the seats of each vehicle it can spawn. Netgame equipment can
/// name collections, and the multiplayer globals can supply vehicles
/// absent from the scenario's palette.
pub(super) fn multiplayer(
    globals: &TagKey,
    scenario: &TagKey,
    mut read: impl FnMut(&TagKey) -> tags::repo::Result<Option<LooseTag>>,
) -> tags::repo::Result<(BTreeSet<TagKey>, BTreeMap<TagKey, Vec<Seat>>)> {
    let mut players = BTreeSet::new();
    let mut wanted = BTreeMap::new();
    let globals = read(globals)?;
    let Some(tree) = globals.as_ref().and_then(LooseTag::tree) else {
        return Ok((players, wanted));
    };
    // matg.player_representations[2,3].unit after the biped swap.
    if let Some(reps) = child(tree, 0, 0x138).and_then(|i| tree.nodes.get(i)) {
        for i in [2, 3] {
            if let Some(key) = ref_at(reps, i * reps.size as usize + 0xb0) {
                players.insert(key);
            }
        }
    }
    if players.is_empty() {
        return Ok((players, wanted));
    }
    let mut pending = vec![scenario.clone()];
    if let Some(mulg) = tree.nodes.first().and_then(|n| ref_at(n, 0x168)) {
        pending.push(mulg);
    }
    let mut seen = BTreeSet::new();
    while let Some(key) = pending.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        let tag = read(&key)?;
        let Some(tree) = tag.as_ref().and_then(LooseTag::tree) else {
            continue;
        };
        if key.group == FourCC(*b"vehi") {
            wanted.insert(key.clone(), seat_rows(tree));
            // A mounted turret can be a separate vehicle attached by
            // the hull's model variant. It owns the gunner's seat.
            if let Some(model) = tree.nodes.first().and_then(|n| ref_at(n, 0x34)) {
                pending.push(model);
            }
            continue;
        }
        for (_, field) in tree.nodes.iter().flat_map(|n| &n.fields) {
            if let Value::Ref(k) = field
                && matches!(&k.group.0, b"vehi" | b"vehc" | b"itmc")
            {
                pending.push(k.clone());
            }
        }
    }
    Ok((players, wanted))
}

pub(super) fn complete(
    store: &Path,
    graph: &mut LooseTag,
    mut wanted: BTreeSet<String>,
) -> Result<(), String> {
    let Some(game) = Game::ALL.into_iter().find(|g| g.owns(&graph.key)) else {
        return Ok(());
    };
    let base = graph.tree().ok_or("missing rider graph")?;
    for mode in labels(base, 0x34, 0) {
        wanted.remove(mode);
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let original = skeleton(base).ok_or("missing rider skeleton")?;

    // Use only currently installed disc copies. Every graph and raw
    // resource comes from the tag repository, never from another scenario.
    let (index, levels) = level_store::index::read(game, store).map_err(|e| e.to_string())?;
    let Some(entries) = index.get(&graph.key) else {
        return Ok(());
    };
    let mut variants = BTreeSet::new();
    for level in levels.values().filter(|l| l.source == SourceKind::Disc) {
        if let Some(v) = level.variants.get(&graph.key) {
            variants.insert(Some(v.as_str()));
        } else if entries
            .iter()
            .any(|e| e.source == SourceKind::Disc && e.map == level.stem && e.variant.is_none())
        {
            variants.insert(None);
        }
    }
    let repo = TagRepo::open(store).map_err(|e| e.to_string())?;
    let mut candidates = Vec::new();
    for variant in variants {
        let path = repo.path_of(&graph.key, variant);
        let bytes = hostfs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let tag = tags::repo::format::decode(&bytes).map_err(|e| e.to_string())?;
        let Some(tree) = tag.tree() else { continue };
        if tag.key != graph.key || tree.format != base.format || skeleton(tree) != Some(original) {
            continue;
        }
        let hits = labels(tree, 0x34, 0)
            .filter(|s| wanted.contains(*s))
            .count();
        if hits != 0 {
            candidates.push((hits, tag));
        }
    }
    if candidates.is_empty() {
        return Ok(());
    }
    // Prefer the copy covering the most seats, breaking ties by variant.
    candidates.sort_by_key(|(hits, _)| std::cmp::Reverse(*hits));
    let def = def_of(graph.key.group)?;
    let mut build = decode(def, graph).map_err(|e| e.to_string())?;
    for (_, tag) in candidates {
        let source = decode(def, &tag).map_err(|e| e.to_string())?;
        supplement(&mut build, &source, &mut wanted)?;
        if wanted.is_empty() {
            break;
        }
    }
    let mut merged = encode_as(def, graph.key.clone(), &build, base.region, base.format)
        .map_err(|e| e.to_string())?;
    if let Body::Tree(tree) = &mut merged.body {
        tree.losses = base.losses.clone();
    }
    *graph = merged;
    Ok(())
}

fn skeleton(tree: &Tree) -> Option<&tags::repo::Node> {
    tree.nodes.get(child(tree, 0, 0x0c)?)
}

fn block<'a>(r: &'a Record, key: &str) -> Result<&'a [Record], String> {
    match r.get(key) {
        Some(Val::Block(rows)) => Ok(rows),
        _ => Err(format!("missing {key} in rider graph")),
    }
}

fn rows<'a>(r: &'a mut Record, key: &str) -> Result<&'a mut Vec<Record>, String> {
    match r.get_mut(key) {
        Some(Val::Block(rows)) => Ok(rows),
        _ => Err(format!("missing {key} in rider graph")),
    }
}

fn supplement(
    build: &mut Record,
    source: &Record,
    wanted: &mut BTreeSet<String>,
) -> Result<(), String> {
    let mut copy = ModeCopy {
        source,
        build,
        indices: BTreeMap::new(),
        pending: Vec::new(),
    };
    for mode in block(source, "modes")? {
        let Some(Val::String(Str::Text(label))) = mode.get("name") else {
            continue;
        };
        if wanted.remove(label) {
            let mut mode = mode.clone();
            copy.mode(&mut mode)?;
            rows(copy.build, "modes")?.push(mode);
        }
    }
    // A link can point back to a clip already in the work list.
    while let Some(index) = copy.pending.pop() {
        let mut clip = block(copy.source, "animations")?[index].clone();
        copy.clip(&mut clip)?;
        let new = copy.indices[&("animations", index)];
        rows(copy.build, "animations")?[new] = clip;
    }
    Ok(())
}

struct ModeCopy<'a> {
    source: &'a Record,
    build: &'a mut Record,
    indices: BTreeMap<(&'static str, usize), usize>,
    pending: Vec<usize>,
}

impl ModeCopy<'_> {
    /// The data resource record retains its raw hash, byte count and owner.
    /// The definition encoder resolves its raw index in the assembled graph.
    fn index(&mut self, key: &'static str, old: i64) -> Result<i64, String> {
        if old == -1 {
            return Ok(old);
        }
        let i = usize::try_from(old).map_err(|_| format!("invalid {key} index {old}"))?;
        if let Some(new) = self.indices.get(&(key, i)) {
            return Ok(*new as i64);
        }
        let row = block(self.source, key)?
            .get(i)
            .ok_or_else(|| format!("{key} index {i} out of range"))?;
        let dest = rows(self.build, key)?;
        if key != "animations"
            && let Some(n) = dest.iter().position(|v| v == row)
        {
            self.indices.insert((key, i), n);
            return Ok(n as i64);
        }
        let n = dest.len();
        self.indices.insert((key, i), n);
        if key == "animations" {
            self.pending.push(i);
            dest.push(Record::default());
        } else {
            dest.push(row.clone());
        }
        Ok(n as i64)
    }

    fn mode(&mut self, r: &mut Record) -> Result<(), String> {
        if let Some(Val::Int(i)) = r.get("graph_index")
            && *i != -1
        {
            return Err("cannot extend a rider mode with inherited animation links".into());
        }
        for (name, value) in &mut r.fields {
            match (name.as_str(), value) {
                ("animation_index", Val::Int(i)) => *i = self.index("animations", *i)?,
                ("resource", Val::Int(i)) => *i = self.index("data_resources", *i)?,
                (_, Val::Block(children)) => {
                    for child in children {
                        self.mode(child)?
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn clip(&mut self, clip: &mut Record) -> Result<(), String> {
        for (field, key) in [
            ("resource_index", "data_resources"),
            ("linked_animation_a", "animations"),
            ("linked_animation_b", "animations"),
            ("static_pose", "static_poses"),
        ] {
            let Some(Val::Int(i)) = clip.get_mut(field) else {
                return Err(format!("missing {field} on rider clip"));
            };
            *i = self.index(key, *i)?;
        }
        let screen = clip.bytes("@0x12", 1).ok_or("missing rider blend screen")?[0];
        if screen != 0xff {
            let i = self.index("blend_screens", i64::from(screen))?;
            if i >= 0xff {
                return Err("too many rider blend screens".into());
            }
            clip.set("@0x12", Val::Bytes(vec![i as u8]))
                .map_err(|e| e.to_string())?;
        }
        for (events, reference, key) in [
            ("sound_events", "sound", "sound_references"),
            ("effect_events", "effect", "effect_references"),
        ] {
            for event in rows(clip, events)? {
                let Some(Val::Int(i)) = event.get_mut(reference) else {
                    return Err(format!("missing rider event {reference}"));
                };
                *i = self.index(key, *i)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
