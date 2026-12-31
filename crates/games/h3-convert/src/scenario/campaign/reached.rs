//! The zone sets a mission is played in past the route linked by hand, and
//! the switch rows between all of its zone sets
//! (docs/games/h3/geometry.md, "The zone sets of a mission").
//!
//! Halo 2 holds sixteen structures a scenario: each has 32 bytes of panes in
//! the game state, and the panes of the instances follow at `0x201`
//! (`0x183fc0`, `0x184000`).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::opening_threads::word;
use super::slots::{self, Changes, STRIDE, SWITCHES};
use super::*;

/// The structures a scenario holds.
pub const STRUCTURES: usize = 16;

/// The zone sets after those of the route linked by hand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reached {
    /// Each with its own structures, in the mission's order.
    pub zones: Vec<(usize, Vec<ZoneMember>)>,
    /// A zone set with none of its own, and the one whose structures it is.
    pub shared: BTreeMap<usize, usize>,
}

impl Reached {
    /// Of the zone sets a mission is `played` in, those `linked` does not
    /// have. One with the same rooms as another is that one's structures.
    pub fn new(mission: &Mission, linked: &[usize], played: &[usize]) -> Result<Self> {
        let mut out = Self::default();
        let mask = |zone: usize| mission.zones.get(zone).map(|z| z.mask);
        for &zone in played.iter().filter(|z| !linked.contains(z)) {
            let own = linked.iter().copied().chain(out.zones.iter().map(|z| z.0));
            let same = own.into_iter().find(|&z| mask(z) == mask(zone));
            if let Some(owner) = same {
                out.shared.insert(zone, owner);
                continue;
            }
            let members = mission.zone_members(zone)?;
            out.zones.push((zone, members));
        }
        Ok(out)
    }

    /// The zone set whose structures `zone` is.
    pub fn owner(&self, zone: usize) -> usize {
        self.shared.get(&zone).copied().unwrap_or(zone)
    }

    /// The other zone sets the structures of `owner` stand for.
    pub fn sharers(&self, owner: usize) -> Vec<usize> {
        self.shared.iter().filter(|&(_, &o)| o == owner).map(|(&zone, _)| zone).collect()
    }

    /// Takes the structures of whole zone sets away until those left fit a
    /// scenario. `held` are the zone sets with structures in their order,
    /// the first `linked` of them the route's.
    pub fn fit(&mut self, held: &[Held], linked: usize) -> Result<()> {
        let Some(folds) = folds(held, linked, STRUCTURES) else {
            let count: usize = held.iter().map(|h| h.slots).sum();
            return Err(invalid(format!("the mission's zone sets take {count} structures of the {STRUCTURES} there are")));
        };
        for owner in self.shared.values_mut() {
            *owner = folds.get(owner).copied().unwrap_or(*owner);
        }
        self.zones.retain(|(zone, _)| !folds.contains_key(zone));
        self.shared.extend(folds);
        Ok(())
    }
}

/// A zone set with structures of its own.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub zone: usize,
    pub mask: u32,
    /// How many structures.
    pub slots: usize,
}

/// The zone sets that become another's, so that at most `limit` structures
/// are left: each into one that has all of its rooms, the one that adds the
/// fewest first. One of the route only becomes an earlier one with the very
/// same rooms, and the first stays. `None` when that is not enough.
fn folds(held: &[Held], linked: usize, limit: usize) -> Option<BTreeMap<usize, usize>> {
    let mut into = vec![None; held.len()];
    let mut count: usize = held.iter().map(|h| h.slots).sum();
    while count > limit {
        let fits = |i: usize, j: usize| {
            let (a, b) = (held[i].mask, held[j].mask);
            i != j && into[i].is_none() && into[j].is_none() && a & !b == 0 && (i >= linked || (a == b && j < i))
        };
        let pairs = (1..held.len()).flat_map(|i| (0..held.len()).map(move |j| (i, j)));
        let extra = |i: usize, j: usize| (held[j].mask & !held[i].mask).count_ones();
        let (i, j) = pairs.filter(|&(i, j)| fits(i, j)).min_by_key(|&(i, j)| (extra(i, j), Reverse(held[i].slots), Reverse(i), j))?;
        into[i] = Some(j);
        count -= held[i].slots;
    }
    let last = |mut i: usize| {
        while let Some(j) = into[i] {
            i = j;
        }
        i
    };
    let folded = (0..held.len()).filter(|&i| into[i].is_some());
    Some(folded.map(|i| (held[i].zone, held[last(i)].zone)).collect())
}

type Box3 = [[f32; 2]; 3];

/// Consecutive structures that stand for the same zone sets.
#[derive(Clone, Debug)]
struct Stand {
    zones: Vec<usize>,
    mask: u32,
    base: usize,
    /// For each structure, the rooms it has all the collision of.
    whole: Vec<u32>,
}

/// A trigger volume that commits a zone set.
#[derive(Clone, Copy, Debug)]
struct Commit {
    volume: usize,
    zone: usize,
    /// `None` for one that moves with an object.
    bounds: Option<Box3>,
    vehicles: bool,
    /// Whether its record has room for a transfer's clusters.
    plain: bool,
}

/// What the scenario gets after the route's own structures and rows.
#[derive(Default)]
pub(super) struct Further {
    /// The volumes that move the players between the parts of one zone set,
    /// to follow every volume the scenario has.
    pub(super) volumes: Vec<Block>,
    /// The rooms of the zone sets, and the structure each is whole in.
    pub(super) homes: Vec<(ZoneMember, u16)>,
    /// The structures each room is in, a bit each.
    pub(super) within: BTreeMap<usize, u16>,
    rows: Vec<Block>,
    internal: Vec<Block>,
    /// The mission's own volumes: a row past them is between two parts.
    source: usize,
    /// The volumes the route commits its zone sets with.
    linked: BTreeSet<usize>,
    /// How many structures the route has, and the scenario's block of all.
    route: usize,
    whole: Option<FixupKind>,
}

/// The groups of structures past the route, with what they stand for.
#[derive(Clone, Copy)]
pub(super) struct Groups<'a> {
    pub(super) reached: &'a Reached,
    /// One for each of [`Reached::zones`].
    pub(super) slots: &'a [&'a [ActiveSlot]],
}

impl Further {
    /// Appends the structures of `groups` to `bsps`, and works out the rows
    /// from each zone set of the level to the ones a volume commits.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build(
        mission: &Mission,
        opening: &Opening,
        level: &Level<'_>,
        active: &[ActiveSlot],
        partitions: &[&[ActiveSlot]],
        steps: &[(&Switch, &Geometry)],
        groups: Groups<'_>,
        changes: &mut Changes,
        bsps: &mut Vec<BspRef>,
    ) -> Result<Self> {
        let Groups { reached, slots: further } = groups;
        let scenario = &mission.scenario.root;
        let source = rows(scenario, "trigger_volumes")?.len();
        let mut out = Self { source, route: bsps.len(), ..Self::default() };
        out.linked = steps.iter().flat_map(|(s, _)| &s.commit).map(|v| v.volume).collect();

        let mut stands = vec![Stand::new(reached, opening.zone_index, &opening.members, 0, active)];
        let mut base = active.len().max(1);
        for ((step, _), group) in steps.iter().zip(partitions) {
            stands.push(Stand::new(reached, step.to, &step.members, base, group));
            base += group.len();
        }
        if base != bsps.len() || further.len() != reached.zones.len() {
            return Err(invalid("the route's structures do not match its zone sets"));
        }
        let mut parts = Changes::default();
        for ((zone, members), group) in reached.zones.iter().zip(further) {
            let homes = slots::owners(group, members, *zone)?;
            parts.partition(source + changes.extra.len(), group, &homes, base)?;
            out.homes.extend(members.iter().cloned().zip(homes.iter().map(|home| base as u16 + home)));
            stands.push(Stand::new(reached, *zone, members, base, group));
            for (local, slot) in group.iter().enumerate() {
                let c = &slot.geometry.structure;
                let mut path = format!(r"{}\zone_{zone}", level.key.path);
                if local != 0 {
                    path.push_str(&format!("_slot_{local}"));
                }
                // A set of one structure is that structure, by its own name.
                let joined = members.len() > 1;
                if joined && (c.sbsp != TagKey::new(FourCC(*b"sbsp"), &path) || c.ltmp != TagKey::new(FourCC(*b"ltmp"), &path)) {
                    return Err(invalid(format!("expected campaign slot {path}")));
                }
                bsps.push(BspRef::from(c));
            }
            base += group.len();
        }
        if base > STRUCTURES {
            return Err(invalid(format!("{base} campaign structures of the {STRUCTURES} there are")));
        }
        out.within = within(&stands);
        out.volumes = parts.extra;
        out.internal = parts.internal;

        let every = || active.iter().chain(partitions.iter().chain(further).flat_map(|g| g.iter()));
        let commits = commits(scenario)?;
        for commit in &commits {
            let to = stands.iter().position(|s| s.zones.contains(&commit.zone));
            let (Some(to), Some(zone)) = (to, mission.zones.get(commit.zone)) else { continue };
            // Its box is only tested in the zone set it was worked out for.
            if changes.transfers.contains_key(&commit.volume) {
                continue;
            }
            let touched = touched(commit.bounds, zone.mask, |bsp| boxes(every(), bsp));
            let passes = passes(&stands, to, commit, zone.mask, touched, &commits);
            if let Some(clusters) = transfer(&stands, commit, zone.mask, &passes, |zone, bsp| clusters(every(), zone, bsp)) {
                changes.transfers.insert(commit.volume, clusters);
            }
            for (from, to) in passes {
                out.rows.push(slots::change(commit.volume, from, to as u16)?);
            }
        }
        Ok(out)
    }

    /// Leaves the route's structures alone in `root`. What is linked by hand
    /// checks that it has these and no other.
    pub(super) fn hide(&mut self, root: &mut Block) {
        let Some(f) = root.fixups.iter_mut().find(|f| f.offset == BSPS) else { return };
        let FixupKind::Block { count, child } = &f.kind else { return };
        if self.route == 0 || *count as usize <= self.route {
            return;
        }
        let end = self.route * BSP;
        let mut own = child.clone();
        own.bytes.truncate(end);
        own.fixups.retain(|f| (f.offset as usize) < end);
        let own = FixupKind::Block { count: self.route as u32, child: own };
        self.whole = Some(std::mem::replace(&mut f.kind, own));
    }

    /// Puts the structures back that [`Self::hide`] took, and adds the rows
    /// to those the route has by now. A volume the route has taken out of
    /// them is a script's to watch, and keeps out.
    pub(super) fn install(self, root: &mut Block) {
        if let (Some(whole), Some(f)) = (self.whole, root.fixups.iter_mut().find(|f| f.offset == BSPS)) {
            f.kind = whole;
        }
        if self.rows.is_empty() && self.internal.is_empty() {
            return;
        }
        let old = root.fixups.iter().find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset == SWITCHES => Some(child.bytes.clone()),
            _ => None,
        });
        let old = old.unwrap_or_default();
        let merged = merge(&old, self.rows, self.internal, self.source, &self.linked);
        root.fixups.retain(|f| f.offset != SWITCHES);
        put_block(root, SWITCHES, STRIDE, merged);
    }
}

/// The rows that commit a zone set before those between two parts of one:
/// the engine takes the first that holds.
fn merge(old: &[u8], more: Vec<Block>, internal: Vec<Block>, source: usize, linked: &BTreeSet<usize>) -> Vec<Block> {
    let volume = |row: &[u8]| usize::from(word(row, 0));
    let have: BTreeSet<_> = old.chunks_exact(STRIDE).map(|r| (volume(r), word(r, 2))).collect();
    let kept = |v: usize| have.iter().any(|&(volume, _)| volume == v);
    let more = more.into_iter().filter(|b| {
        let v = volume(&b.bytes);
        !have.contains(&(v, word(&b.bytes, 2))) && (kept(v) || !linked.contains(&v))
    });
    let old = |parts: bool| {
        let rows = old.chunks_exact(STRIDE).filter(move |r| (volume(r) >= source) == parts);
        rows.map(|r| Block::new(r.to_vec())).collect::<Vec<_>>()
    };
    old(false).into_iter().chain(more).chain(old(true)).chain(internal).collect()
}

impl Stand {
    fn new(reached: &Reached, zone: usize, members: &[ZoneMember], base: usize, slots: &[ActiveSlot]) -> Self {
        let mask = rooms(members.iter());
        let whole = |s: &ActiveSlot| rooms(members.iter().zip(&s.full).filter(|&(_, &full)| full).map(|(m, _)| m));
        let mut zones = reached.sharers(zone);
        zones.insert(0, zone);
        Self { zones, mask, base, whole: if slots.is_empty() { vec![mask] } else { slots.iter().map(whole).collect() } }
    }

    /// The structure of this zone set for a player who comes from one with
    /// the rooms `there` whole, by a box in the rooms `touched`. `kept` are
    /// the rooms both zone sets have.
    fn landing(&self, there: u32, touched: u32, kept: u32) -> usize {
        let count = |own: u32, rooms: u32| (own & rooms).count_ones();
        let best = self.whole.iter().enumerate().max_by_key(|&(i, &own)| {
            (count(own, touched & there), count(own, touched), count(own, kept & there), count(own, kept), Reverse(i))
        });
        self.base + best.map_or(0, |(i, _)| i)
    }
}

fn rooms<'a>(members: impl Iterator<Item = &'a ZoneMember>) -> u32 {
    members.fold(0, |mask, m| mask | 1 << m.bsp_index)
}

/// The structures each room is in, whole or not: they all draw all of it.
fn within(stands: &[Stand]) -> BTreeMap<usize, u16> {
    let mut out = BTreeMap::new();
    for s in stands {
        for bsp in (0..32).filter(|bsp| s.mask >> bsp & 1 != 0) {
            *out.entry(bsp).or_default() |= (s.base..s.base + s.whole.len()).fold(0u16, |on, slot| on | 1 << slot);
        }
    }
    out
}

/// Every volume that commits a zone set.
fn commits(scenario: &Struct) -> Result<Vec<Commit>> {
    let volumes = rows(scenario, "trigger_volumes")?;
    let mut out = Vec::new();
    for row in rows(scenario, "zone_set_switch_trigger_volumes")? {
        let Ok(zone) = usize::try_from(int(row, "commit_zone_set_index")?) else { continue };
        let volume = usize::try_from(int(row, "trigger_volume_index")?).unwrap_or(usize::MAX);
        let v = volumes.get(volume).ok_or_else(|| invalid("missing zone switch volume"))?;
        out.push(Commit {
            volume,
            zone,
            bounds: slots::gate_bounds(v).ok(),
            vehicles: int(row, "flags")? & 1 != 0,
            plain: int(v, "object_name_index")? == -1
                && int(v, "kill_trigger_volume_index")? == -1
                && matches!(int(v, "node_index")?, -1 | 0),
        });
    }
    Ok(out)
}

/// The boxes of a room's clusters, from any structure that has it.
fn boxes<'a>(mut slots: impl Iterator<Item = &'a ActiveSlot>, bsp: usize) -> Option<&'a [Box3]> {
    slots.find_map(|s| {
        let member = s.geometry.members.iter().find(|m| m.source.bsp_index == bsp)?;
        s.cluster_bounds.get(member.clusters.clone())
    })
}

/// A room's clusters among those of a zone set.
fn clusters<'a>(mut slots: impl Iterator<Item = &'a ActiveSlot>, zone: usize, bsp: usize) -> Option<Range<usize>> {
    let slot = slots.find(|s| s.zone == zone)?;
    slot.geometry.members.iter().find(|m| m.source.bsp_index == bsp).map(|m| m.clusters.clone())
}

/// Which of the rooms `mask` a box reaches. One nothing is known of counts.
fn touched<'a>(bounds: Option<Box3>, mask: u32, boxes: impl Fn(usize) -> Option<&'a [Box3]>) -> u32 {
    let Some(bounds) = bounds else { return mask };
    let reaches = |bsp: &usize| boxes(*bsp).is_none_or(|all| all.iter().any(|&b| slots::touches(bounds, b)));
    (0..32).filter(|bsp| mask >> bsp & 1 != 0).filter(reaches).fold(0, |on, bsp| on | 1 << bsp)
}

/// From which structure to which a volume leads: from every zone set that
/// has a room it stands in. One that comes later in the mission is left
/// this way only when a volume leads on to it and none of those overlaps
/// this one, or the two would take turns.
fn passes(stands: &[Stand], to: usize, commit: &Commit, mask: u32, touched: u32, commits: &[Commit]) -> Vec<(usize, usize)> {
    let overlaps = |other: &Commit| match (commit.bounds, other.bounds) {
        (Some(a), Some(b)) => slots::touches(a, b),
        _ => true,
    };
    let mut out = Vec::new();
    for (_, from) in stands.iter().enumerate().filter(|&(i, s)| i != to && s.mask & touched != 0) {
        if from.zones.iter().all(|&zone| zone > commit.zone) {
            let mut own = commits.iter().filter(|c| from.zones.contains(&c.zone)).peekable();
            if own.peek().is_none() || own.any(overlaps) {
                continue;
            }
        }
        for (local, &there) in from.whole.iter().enumerate() {
            out.push((from.base + local, stands[to].landing(there, touched, mask & from.mask)));
        }
    }
    out
}

/// The clusters a volume that takes vehicles along is tested in: those of
/// the one room both zone sets have, when it leads from one zone set only.
fn transfer(
    stands: &[Stand],
    commit: &Commit,
    mask: u32,
    passes: &[(usize, usize)],
    clusters: impl Fn(usize, usize) -> Option<Range<usize>>,
) -> Option<Range<usize>> {
    if !commit.vehicles || !commit.plain || commit.bounds.is_none() {
        return None;
    }
    let of = |slot: usize| stands.iter().position(|s| (s.base..s.base + s.whole.len()).contains(&slot));
    let from = of(passes.first()?.0)?;
    let kept = stands[from].mask & mask;
    let whole = |slot: usize| of(slot).is_some_and(|i| stands[i].whole[slot - stands[i].base] & kept == kept);
    if kept.count_ones() != 1 || passes.iter().any(|&(f, t)| of(f) != Some(from) || !whole(t)) {
        return None;
    }
    clusters(stands[from].zones[0], kept.trailing_zeros() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(zones: &[(usize, u32, usize)]) -> Vec<Held> {
        zones.iter().map(|&(zone, mask, slots)| Held { zone, mask, slots }).collect()
    }

    fn stand(zones: &[usize], mask: u32, base: usize, whole: &[u32]) -> Stand {
        Stand { zones: zones.to_vec(), mask, base, whole: whole.to_vec() }
    }

    fn commit(volume: usize, zone: usize, x: f32) -> Commit {
        let bounds = Some([[x, x + 1.0], [0.0, 1.0], [0.0, 1.0]]);
        Commit { volume, zone, bounds, vehicles: false, plain: true }
    }

    fn row(volume: usize, from: usize, to: u16) -> Block {
        slots::change(volume, from, to).unwrap()
    }

    #[test]
    fn a_mission_that_fits_keeps_every_zone_set() {
        let zones = held(&[(0, 0b1, 1), (1, 0b11, 2), (2, 0b10, 1)]);
        assert_eq!(folds(&zones, 1, 4), Some(BTreeMap::new()));
    }

    #[test]
    fn the_smallest_loss_goes_first() {
        // The last is inside the third, and one room short of it.
        let zones = held(&[(0, 0b1, 1), (1, 0b111, 2), (4, 0b11100, 2), (5, 0b11000, 2)]);
        assert_eq!(folds(&zones, 1, 5), Some(BTreeMap::from([(5, 4)])));
        // A set of the route only becomes its double, whatever else is inside another.
        let zones = held(&[(1, 0b111, 2), (2, 0b111, 2), (3, 0b11, 2), (6, 0b1000, 1)]);
        assert_eq!(folds(&zones, 3, 5), Some(BTreeMap::from([(2, 1)])));
        assert_eq!(folds(&zones, 3, 4), None);
    }

    #[test]
    fn a_set_folded_twice_is_the_last_ones() {
        let zones = held(&[(0, 0b1, 1), (1, 0b10, 1), (2, 0b110, 1), (3, 0b1110, 1)]);
        assert_eq!(folds(&zones, 1, 2), Some(BTreeMap::from([(1, 3), (2, 3)])));
        let mut reached = Reached { zones: Vec::new(), shared: BTreeMap::from([(9, 1)]) };
        let many = held(&[(0, 0b1, 15), (1, 0b10, 1), (2, 0b110, 1), (3, 0b1110, 1)]);
        reached.fit(&many, 1).unwrap();
        assert_eq!(reached.shared.len(), 3);
        assert_eq!((reached.owner(9), reached.sharers(3)), (3, vec![1, 2, 9]), "what was the folded one's goes along");
        assert!(reached.fit(&held(&[(0, 1, 17)]), 1).is_err());
    }

    #[test]
    fn a_volume_leads_from_every_zone_set_that_has_its_room() {
        let stands = [
            stand(&[0], 0b011, 0, &[0b011]),
            stand(&[1], 0b110, 1, &[0b010, 0b100]),
            stand(&[2], 0b1100, 3, &[0b1100]),
            stand(&[3], 0b10000, 4, &[0b10000]),
        ];
        let commits = [commit(10, 1, 0.0), commit(11, 2, 5.0)];
        // Into the second, by a box in the third room: only the third has it besides.
        let from = passes(&stands, 1, &commits[0], 0b110, 0b100, &commits);
        assert_eq!(from, [(3, 2)], "back too, to the part that has the room");
        // By a box in the second room, from the first.
        assert_eq!(passes(&stands, 1, &commits[0], 0b110, 0b010, &commits), [(0, 1)]);
        // From both parts.
        assert_eq!(passes(&stands, 2, &commits[1], 0b1100, 0b100, &commits), [(1, 3), (2, 3)]);
    }

    #[test]
    fn a_room_is_in_every_structure_of_its_zone_sets() {
        let stands = [stand(&[0], 0b01, 0, &[0b01]), stand(&[1], 0b11, 1, &[0b01, 0b10])];
        assert_eq!(within(&stands), BTreeMap::from([(0, 0b111), (1, 0b110)]));
    }

    #[test]
    fn two_volumes_never_take_turns() {
        let stands = [stand(&[0], 0b11, 0, &[0b11]), stand(&[1], 0b110, 1, &[0b110])];
        let over = [commit(10, 0, 0.0), commit(11, 1, 0.5)];
        assert!(passes(&stands, 0, &over[0], 0b11, 0b10, &over).is_empty(), "the later one's overlaps");
        assert_eq!(passes(&stands, 1, &over[1], 0b110, 0b10, &over), [(0, 1)]);
        let scripted = [commit(10, 0, 0.0)];
        assert!(passes(&stands, 0, &scripted[0], 0b11, 0b10, &scripted).is_empty(), "a script chose the later one");
    }

    #[test]
    fn a_box_reaches_the_rooms_whose_clusters_it_meets() {
        let near = [[[0.0, 1.0], [0.0, 1.0], [0.0, 1.0]]];
        let far = [[[9.0, 10.0], [0.0, 1.0], [0.0, 1.0]]];
        let boxes = |bsp: usize| match bsp {
            0 => Some(&near[..]),
            1 => Some(&far[..]),
            _ => None,
        };
        let bounds = Some([[0.5, 2.0], [0.0, 1.0], [0.0, 1.0]]);
        assert_eq!(touched(bounds, 0b111, boxes), 0b101, "a room nothing is known of counts");
        assert_eq!(touched(bounds, 0b010, boxes), 0);
        assert_eq!(touched(None, 0b011, boxes), 0b011);
    }

    #[test]
    fn vehicles_are_held_to_the_one_room_they_cross_in() {
        let stands = [stand(&[0], 0b011, 0, &[0b011]), stand(&[1], 0b110, 1, &[0b010, 0b100]), stand(&[2], 0b111, 3, &[0b111])];
        let clusters = |zone: usize, bsp: usize| Some(zone * 10 + bsp..zone * 10 + bsp + 1);
        let mut v = commit(7, 1, 0.0);
        assert_eq!(transfer(&stands, &v, 0b110, &[(0, 1)], clusters), None, "it takes no vehicle");
        v.vehicles = true;
        assert_eq!(transfer(&stands, &v, 0b110, &[(0, 1)], clusters), Some(1..2));
        assert_eq!(transfer(&stands, &v, 0b110, &[(0, 2)], clusters), None, "the room is not whole there");
        assert_eq!(transfer(&stands, &v, 0b110, &[(0, 1), (3, 1)], clusters), None, "from two zone sets");
        assert_eq!(transfer(&stands, &v, 0b110, &[(3, 1)], clusters), None, "two rooms are shared");
    }

    #[test]
    fn the_route_is_linked_with_its_own_structures_alone() {
        let mut root = Block::zeroed(0x400);
        let all = (0..3u32).map(|k| {
            let mut b = Block::zeroed(BSP);
            b.fixup(0, FixupKind::Bsp { section: k as usize, field: BspField::Size });
            b
        });
        put_block(&mut root, BSPS, BSP, all.collect());
        let before = root.clone();
        let mut further = Further { route: 2, ..Further::default() };
        further.hide(&mut root);
        let FixupKind::Block { count, child } = &root.fixups[0].kind else { panic!() };
        assert_eq!((*count, child.bytes.len(), child.fixups.len()), (2, 2 * BSP, 2));
        further.install(&mut root);
        assert_eq!(root, before);
        Further::default().hide(&mut root);
        assert_eq!(root, before, "nothing past the route");
    }

    #[test]
    fn rows_are_added_before_those_between_two_parts() {
        let old = [row(4, 0, 1).bytes, row(30, 1, 2).bytes].concat();
        let more = vec![row(4, 0, 1), row(4, 3, 1), row(5, 1, 3), row(6, 1, 3)];
        // The route has 5 too, and took it out for a script to watch.
        let merged = merge(&old, more, vec![row(31, 3, 4)], 30, &BTreeSet::from([4, 5]));
        let keys: Vec<_> = merged.iter().map(|b| (word(&b.bytes, 0), word(&b.bytes, 2), word(&b.bytes, 4))).collect();
        assert_eq!(keys, [(4, 0, 1), (4, 3, 1), (6, 1, 3), (30, 1, 2), (31, 3, 4)]);
    }
}
