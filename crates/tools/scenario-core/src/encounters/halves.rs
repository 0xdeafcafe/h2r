//! The squads of one half of a level on the other as well
//! (docs/apps/studio/ground.md, "Mirror").
//!
//! No squad and no zone goes: scripts, orders and groups name them by their
//! place. One of the half that is made anew loses its starting locations, and
//! takes a copy's when it has the name that copy gets.
use std::collections::BTreeMap;

use super::*;
use crate::halves::{HalfPlane, Side, free_partner, partner_name};

/// The area's own list, which only a map's areas have.
const AREA_KEPT: usize = 0x80;
const POSITION_YAW: usize = 0x18;

/// What [`EncounterState::over_half`] did, in squads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SquadsOver {
    /// Emptied, and those that took a copy.
    pub taken: usize,
    pub copied: usize,
    /// Of the half that is made anew, but the map's scripts may name their
    /// starting locations, so they stay as they are.
    pub kept: usize,
}

struct Across<'a> {
    plane: &'a HalfPlane,
    side: &'a dyn Fn([f32; 3]) -> Side,
    over: &'a dyn Fn([f32; 3]) -> [f32; 3],
}

impl Across<'_> {
    /// The half all of `rows` are on; none for a row that rides something, or
    /// where they are on both.
    fn all(&self, rows: &[Vec<u8>], rides: usize, at: fn(&[u8]) -> [f32; 3]) -> Option<Side> {
        let mut sides = rows.iter().map(|r| if i16_at(r, rides) >= 0 { Side::Stays } else { (self.side)(at(r)) });
        let first = sides.next()?;
        sides.all(|s| s == first).then_some(first)
    }

    fn start(&self, raw: &[u8]) -> Vec<u8> {
        let mut out = raw.to_vec();
        // The name is the script's handle on the first one.
        put_u32(&mut out, 0, 0);
        put_vec3(&mut out, layout::START_POSITION, (self.over)(start_position(raw)));
        put_f32(&mut out, layout::START_FACING, self.plane.yaw(start_facing(raw)[0]));
        out
    }

    fn position(&self, raw: &[u8]) -> Vec<u8> {
        let mut out = raw.to_vec();
        put_vec3(&mut out, layout::POSITION_AT, (self.over)(position_at(raw)));
        put_f32(&mut out, POSITION_YAW, self.plane.yaw(f32_at(raw, POSITION_YAW)));
        // Paths are worked out where it is.
        put_i16(&mut out, layout::POSITION_CLUSTER, -1);
        put_u32(&mut out, layout::POSITION_SECTOR, u32::MAX);
        out
    }

    /// `zone` on the other half, with the lists of the one it takes the place
    /// of, or its own.
    fn zone(&self, zone: &Zone, name: &str, there: Option<&Zone>) -> Result<Zone> {
        let mut raw = zone.raw.clone();
        put_name32(&mut raw, 0, name)?;
        for at in [layout::POSITIONS.0, layout::AREAS.0] {
            put_pair(&mut raw, at, there.map_or((0, 0), |z| pair(&z.raw, at)));
        }
        let areas = zone.areas.iter().enumerate().map(|(k, a)| {
            let mut out = a.clone();
            let own = there.and_then(|z| z.areas.get(k)).map_or((0, 0), |a| pair(a, AREA_KEPT));
            put_pair(&mut out, AREA_KEPT, own);
            put_vec3(&mut out, layout::AREA_MEAN, (self.over)(vec3(a, layout::AREA_MEAN)));
            out
        });
        Ok(Zone { areas: areas.collect(), positions: zone.positions.iter().map(|p| self.position(p)).collect(), raw })
    }
}

impl EncounterState {
    /// The encounters with the squads of `plane`'s kept half on the other as
    /// well: `side` says which half a place is on, and `over` where it is on
    /// the other. A copy has no order, for an order's areas are the first
    /// one's; its firing positions go along when they are all on the kept
    /// half. A squad on both halves is one squad, the same on either.
    pub fn over_half(
        &self,
        plane: &HalfPlane,
        side: &dyn Fn([f32; 3]) -> Side,
        over: &dyn Fn([f32; 3]) -> [f32; 3],
    ) -> Result<(Encounters, SquadsOver)> {
        if let Some(why) = &self.error {
            return Err(Error::Declined(format!("the encounters do not read: {why}")));
        }
        let across = Across { plane, side, over };
        let mut next = self.now.clone();
        let mut done = SquadsOver::default();
        // On a scripted map a squad keeps as many as the map gave it.
        let least = |i: usize| self.source.squads.get(i).filter(|_| self.scripted).map_or(0, |s| s.starts.len());
        let sides: Vec<Option<Side>> = self.now.squads.iter().map(|s| across.all(&s.starts, 0x10, start_position)).collect();
        let mut filled = vec![false; sides.len()];
        let mut zones: BTreeMap<usize, i16> = BTreeMap::new();
        for (i, squad) in self.now.squads.iter().enumerate() {
            if squad.starts.is_empty() {
                continue;
            }
            match sides[i] {
                Some(Side::Copied) => {
                    let starts: Vec<Vec<u8>> = squad.starts.iter().map(|s| across.start(s)).collect();
                    let gone = |j: usize| matches!(sides.get(j), Some(Some(Side::Gone))) || next.squads[j].starts.is_empty();
                    let name = partner_name(&squad.name(), 31);
                    let there = (0..sides.len())
                        .find(|&j| j != i && !filled[j] && next.squads[j].name().eq_ignore_ascii_case(&name) && gone(j) && starts.len() >= least(j));
                    let zone = match usize::try_from(squad.zone()) {
                        Ok(z) => self.zone_over(&across, z, &mut zones, &mut next)?,
                        Err(_) => squad.zone(),
                    };
                    let mut raw = squad.raw.clone();
                    let pairs = there.map_or((0, 0), |j| pair(&next.squads[j].raw, layout::STARTS.0));
                    put_pair(&mut raw, layout::STARTS.0, pairs);
                    put_i16(&mut raw, layout::SQUAD_ORDER, -1);
                    put_i16(&mut raw, layout::SQUAD_ZONE, zone);
                    let name = there.map_or_else(|| free_partner(&squad.name(), 31, |n| next.named(n, None)), |j| next.squads[j].name());
                    put_name32(&mut raw, 0, &name)?;
                    let copy = Squad { raw, starts };
                    match there {
                        Some(j) => {
                            next.squads[j] = copy;
                            filled[j] = true;
                            done.taken += 1;
                        }
                        None => next.squads.push(copy),
                    }
                    done.copied += 1;
                }
                Some(Side::Stays | Side::Gone) => {}
                None => {
                    // On both: what is left of it, and that on the other half.
                    let of = |s: &Vec<u8>| if i16_at(s, 0x10) >= 0 { Side::Stays } else { side(start_position(s)) };
                    let mut starts: Vec<Vec<u8>> = squad.starts.iter().filter(|s| of(s) != Side::Gone).cloned().collect();
                    starts.extend(squad.starts.iter().filter(|s| of(s) == Side::Copied).map(|s| across.start(s)));
                    if starts.len() < least(i) {
                        done.kept += 1;
                    } else {
                        next.squads[i].starts = starts;
                        done.taken += 1;
                        done.copied += 1;
                    }
                }
            }
        }
        for i in (0..sides.len()).filter(|&i| sides[i] == Some(Side::Gone) && !filled[i]) {
            if least(i) > 0 {
                done.kept += 1;
            } else {
                next.squads[i].starts.clear();
                done.taken += 1;
            }
        }
        if next != self.now {
            self.check(&next)?;
        }
        Ok((next, done))
    }

    /// The zone of a copy whose squad is in zone `z`: that one's copy when all
    /// its firing positions are on the kept half, else the same.
    fn zone_over(&self, across: &Across<'_>, z: usize, zones: &mut BTreeMap<usize, i16>, next: &mut Encounters) -> Result<i16> {
        if let Some(there) = zones.get(&z) {
            return Ok(*there);
        }
        let Some(zone) = self.now.zones.get(z) else { return Ok(z as i16) };
        let half = |zone: &Zone| across.all(&zone.positions, 0xc, position_at);
        let mut there = z as i16;
        if half(zone) == Some(Side::Copied) {
            let name = partner_name(&zone.name(), 31);
            let same = |k: &usize| {
                let old = &self.now.zones[*k];
                *k != z && old.name().eq_ignore_ascii_case(&name) && old.areas.len() == zone.areas.len() && half(old) == Some(Side::Gone)
            };
            let at = (0..self.now.zones.len()).find(same);
            let taken = |n: &str| next.zones.iter().any(|z| z.name().eq_ignore_ascii_case(n));
            let name = if at.is_some() { name } else { free_partner(&zone.name(), 31, taken) };
            let copy = across.zone(zone, &name, at.map(|k| &self.now.zones[k]))?;
            let index = at.unwrap_or(next.zones.len());
            match at {
                Some(k) => next.zones[k] = copy,
                None => next.zones.push(copy),
            }
            there = i16::try_from(index).map_err(|_| Error::Refused("the zone block is full"))?;
        }
        zones.insert(z, there);
        Ok(there)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A squad of one place, and one in a zone; what is east is kept.
    fn camp(at: &[[f32; 3]]) -> EncounterState {
        let mut now = Encounters::default();
        now.zones.push(Zone { raw: new_zone("hill").unwrap(), positions: Vec::new(), areas: vec![new_area("top").unwrap()] });
        now.add_positions(0, 0, &[[6.0, 0.0, 0.0], [8.0, 0.0, 0.0]]).unwrap();
        now.add_squad("guards").unwrap();
        put_i16(&mut now.squads[0].raw, layout::SQUAD_ZONE, 0);
        put_i16(&mut now.squads[0].raw, layout::SQUAD_ORDER, 0);
        for at in at {
            now.add_start(0, *at, 0.0).unwrap();
        }
        EncounterState { source: now.clone(), now, ..EncounterState::default() }
    }

    fn over(state: &EncounterState) -> (Encounters, SquadsOver) {
        let plane = HalfPlane::new([[0.0, 9.0], [0.0, -9.0]], false).unwrap();
        let there = |p: [f32; 3]| [-p[0], p[1], p[2] + 1.0];
        state.over_half(&plane, &|p| plane.side([p[0], p[1]]), &there).unwrap()
    }

    #[test]
    fn a_squad_of_the_kept_half_is_another_on_the_other_with_its_zone() {
        let mut state = camp(&[[4.0, 1.0, 0.0], [5.0, 1.0, 0.0]]);
        let (next, done) = over(&state);
        assert_eq!(done, SquadsOver { taken: 0, copied: 1, kept: 0 });
        let copy = &next.squads[1];
        assert_eq!((copy.name().as_str(), copy.zone(), copy.order()), ("guards_b", 1, -1));
        assert_eq!(start_position(&copy.starts[1]), [-5.0, 1.0, 1.0]);
        assert!((start_facing(&copy.starts[0])[0].abs() - std::f32::consts::PI).abs() < 1e-4);
        assert_eq!(next.zones[1].name(), "hill_b");
        assert_eq!(position_at(&next.zones[1].positions[0]), [-6.0, 0.0, 1.0]);
        assert_eq!(next.zones[1].area_mean(0), Some([-7.0, 0.0, 1.0]));
        assert_eq!(next.squads[0], state.now.squads[0]);

        // Once more, and there are no more of them.
        state.now = next;
        state.now.squads[0].starts.pop();
        let (again, done) = over(&state);
        assert_eq!(done, SquadsOver { taken: 1, copied: 1, kept: 0 });
        assert_eq!((again.squads.len(), again.zones.len(), again.squads[1].starts.len()), (2, 2, 1));
    }

    #[test]
    fn a_squad_on_both_halves_is_the_same_on_either() {
        let state = camp(&[[4.0, 1.0, 0.0], [-3.0, 1.0, 0.0], [0.0, 2.0, 0.0]]);
        let (next, _) = over(&state);
        let at: Vec<[f32; 3]> = next.squads[0].starts.iter().map(|s| start_position(s)).collect();
        assert_eq!(at, [[4.0, 1.0, 0.0], [0.0, 2.0, 0.0], [-4.0, 1.0, 1.0]]);
        assert_eq!((next.squads.len(), next.squads[0].order()), (1, 0));
    }

    #[test]
    fn a_squad_of_the_other_half_keeps_its_place_and_a_scripted_one_its_starts() {
        let mut state = camp(&[[-4.0, 1.0, 0.0]]);
        let (next, done) = over(&state);
        assert_eq!((next.squads.len(), next.squads[0].starts.len(), done.taken), (1, 0, 1));
        state.scripted = true;
        let (next, done) = over(&state);
        assert_eq!((next, done.kept), (state.now.clone(), 1));
    }
}
