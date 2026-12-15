//! Where a squad starts when `place_squad` names a point in place of its
//! zone's firing positions ([`crate::Command::PlaceSquad`]'s `at`).
//!
//! The host log holds integers only (`host_log::Entry::canonical_bytes`),
//! so a [`Spot`] is the point, the radius and the facing in fixed point.
//! The starts are the cells of a hexagonal lattice around the point, ring
//! by ring ([`Spot::offsets`]). They are made with additions and
//! multiplications alone (no sine or cosine, whose last bit differs between
//! machines), so every machine that applies the entry writes the same
//! floats. See `docs/formats/firefight/firefight.md`, "A squad at a point".

use serde::{Deserialize, Serialize};

/// Log units in a world unit: the terrain patches' height unit.
pub const UNITS: f32 = 512.0;
/// The largest coordinate, in world units (`world.patch.*`'s limit).
pub const LIMIT: f32 = 1.0e5;
/// The radius when the command gives none, in world units.
pub const DEFAULT_RADIUS: f32 = 3.0;
/// The largest radius, in world units.
pub const MAX_RADIUS: f32 = 32.0;
/// The distance between two neighbouring starts, and between two rings.
pub const SPACING: f32 = 1.0;
/// How far below the point a start's ground may lie.
pub const GROUND_BELOW: f32 = 6.0;
/// How far above the point a start's ground may lie: the ground climbs
/// across the radius. About a doorway's height, so a start under a roof
/// stays under it.
pub const GROUND_ABOVE: f32 = 1.0;

/// `sqrt(3) / 2`: a lattice row's height in [`SPACING`]s.
const ROW: f32 = 0.866_025_4;

/// A point to place a squad around, as the host log holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// The point, in 1/512 world unit.
    pub point: [i32; 3],
    /// The radius the starts stay within, in 1/512 world unit.
    pub radius: u16,
    /// The yaw every start faces, in 1/65536 turn from +x towards +y. None
    /// leaves each start the facing the kit authored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<u16>,
}

/// Why a point, a radius or a facing is not a [`Spot`].
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SpotRefusal {
    #[error("at[{axis}] is {value}: a coordinate is finite and within {limit} world units", limit = LIMIT)]
    Point { axis: usize, value: f32 },
    #[error("radius is {0}: it is 0 to {max} world units", max = MAX_RADIUS)]
    Radius(f32),
    #[error("facing is {0}: a yaw is a finite angle in radians")]
    Facing(f32),
    #[error("{count} actors do not fit within {radius} world units of the point, which holds {holds}")]
    Count { count: u16, radius: f32, holds: usize },
}

impl Spot {
    /// The spot for a point in world units, a radius in world units
    /// ([`DEFAULT_RADIUS`] when none) and a yaw in radians.
    pub fn from_world(at: [f32; 3], radius: Option<f32>, facing: Option<f32>) -> Result<Self, SpotRefusal> {
        for (axis, value) in at.into_iter().enumerate() {
            if !(value.is_finite() && value.abs() <= LIMIT) {
                return Err(SpotRefusal::Point { axis, value });
            }
        }
        let radius = radius.unwrap_or(DEFAULT_RADIUS);
        if !(0.0..=MAX_RADIUS).contains(&radius) {
            return Err(SpotRefusal::Radius(radius));
        }
        let facing = match facing {
            Some(yaw) if !yaw.is_finite() => return Err(SpotRefusal::Facing(yaw)),
            // A whole turn is 65536, which wraps to 0.
            Some(yaw) => Some(((f64::from(yaw) / std::f64::consts::TAU).rem_euclid(1.0) * 65536.0).round() as u32 as u16),
            None => None,
        };
        Ok(Self {
            point: at.map(|c| (c * UNITS).round() as i32),
            radius: (radius * UNITS).round() as u16,
            facing,
        })
    }

    /// The point, in world units.
    pub fn point(&self) -> [f32; 3] {
        self.point.map(|c| c as f32 / UNITS)
    }

    /// The radius, in world units.
    pub fn radius(&self) -> f32 {
        f32::from(self.radius) / UNITS
    }

    /// The yaw, in radians from 0 to a turn.
    pub fn facing(&self) -> Option<f32> {
        self.facing.map(|turns| f32::from(turns) * (std::f32::consts::TAU / 65536.0))
    }

    /// The lattice rings within the radius, past the centre.
    fn rings(&self) -> i32 {
        i32::from(self.radius) / (SPACING * UNITS) as i32
    }

    /// The starts the radius holds: the centre and `6 k` on ring `k`.
    pub fn capacity(&self) -> usize {
        let k = self.rings() as usize;
        1 + 3 * k * (k + 1)
    }

    /// Refuse a squad the radius cannot hold.
    pub fn check_count(&self, count: u16) -> Result<(), SpotRefusal> {
        let holds = self.capacity();
        if usize::from(count) > holds {
            return Err(SpotRefusal::Count { count, radius: self.radius(), holds });
        }
        Ok(())
    }

    /// Every start the radius holds as an `[x, y]` in world units, in the
    /// order they are taken: the point itself, then each ring outwards. A
    /// ring's cells are taken in [`ring_order`] from a cell `seed` picks, so
    /// the first few of a ring stand around the point and not in a row
    /// along one side of it.
    pub fn offsets(&self, seed: u32) -> impl Iterator<Item = [f32; 2]> {
        let [x, y, _] = self.point();
        let rings = self.rings();
        (0..=rings).flat_map(move |k| {
            let cells = (6 * k).max(1);
            let first = (mix(seed, k as u32) % cells as u32) as i32;
            ring_order(cells).into_iter().map(move |i| {
                let (q, r) = ring_cell(k, (first + i) % cells);
                [x + SPACING * (q as f32 + r as f32 * 0.5), y + SPACING * (r as f32 * ROW)]
            })
        })
    }
}

/// The seed of a placement's starts: the entry's own integers, so the same
/// entry gives the same starts on every machine and two squads at one point
/// do not take the same cells first.
pub fn seed(slot: u8, spot: &Spot) -> u32 {
    let [x, y, z] = spot.point.map(|c| c as u32);
    mix(mix(mix(u32::from(slot), x), y), z)
}

/// One round of a 32-bit mix (the finaliser of MurmurHash3).
fn mix(a: u32, b: u32) -> u32 {
    let mut h = a ^ b.wrapping_mul(0x9e37_79b1);
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// The order a ring's `cells` are taken in: cell `i` is the golden ratio's
/// `i`th multiple around the ring (0.618 of a turn on, in 16-bit fixed
/// point), or the next free cell after it. Each cell comes up once, and any
/// first few are spread around the ring.
fn ring_order(cells: i32) -> Vec<i32> {
    let mut taken = vec![false; cells as usize];
    (0..cells as u32)
        .map(|i| {
            let mut cell = ((((i * 40503) & 0xffff) * cells as u32) >> 16) as usize;
            while taken[cell] {
                cell = (cell + 1) % cells as usize;
            }
            taken[cell] = true;
            cell as i32
        })
        .collect()
}

/// Cell `i` of lattice ring `k` in axial coordinates: `6 k` cells walked
/// from the corner on +x, the centre alone on ring 0.
fn ring_cell(k: i32, i: i32) -> (i32, i32) {
    const CORNER: [(i32, i32); 6] = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)];
    const STEP: [(i32, i32); 6] = [(-1, 1), (-1, 0), (0, -1), (1, -1), (1, 0), (0, 1)];
    if k == 0 {
        return (0, 0);
    }
    let (side, along) = ((i / k) as usize % 6, i % k);
    (CORNER[side].0 * k + STEP[side].0 * along, CORNER[side].1 * k + STEP[side].1 * along)
}

/// How far a ship's approach to a point starts from it at most, and how
/// far on it flies when it leaves, in world units: the volume's edge when
/// that is nearer.
pub const APPROACH: f32 = 240.0;
/// How far above its hover point a ship's approach starts and its leaving
/// ends, so the straight line between clears ground that rises on the way.
pub const CLIMB: f32 = 40.0;

/// How high over a point's ground a ship of `kind` hovers while it
/// unloads: the kit's own hover for a kind whose tag gives none
/// (`firefight_kit::ship::Dims::default_for`).
pub const fn hover_height(kind: crate::ShipKind) -> f32 {
    match kind {
        crate::ShipKind::Phantom => 6.0,
        crate::ShipKind::Pelican => 4.0,
    }
}

/// A ship's way to a point and on: a straight approach from the play
/// volume's edge down to the hover point, then on the same way out.
///
/// ```text
///  run_in o                           o run_out      CLIMB above the hover
///          \                         /
///           \                       /
///   edge     '------> o hover -----'                 hover_height over the point
///   of the            |
///   volume            X the point
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    pub run_in: [f32; 3],
    pub hover: [f32; 3],
    pub run_out: [f32; 3],
}

impl Route {
    /// The route to `point` for a ship that hovers `hover` over it, in the
    /// play volume `bounds` (its least and greatest corner). The ship
    /// comes in from the nearest of the volume's four sides, square to it
    /// (the -x side, then +x, -y, +y on a tie), from the side itself or
    /// [`APPROACH`] out, and leaves on the same heading as far again or to
    /// the far side. Both ends are [`CLIMB`] above the hover, or at the
    /// volume's top when that is lower. None for a point outside the
    /// volume's sides. Additions, multiplications and comparisons alone,
    /// so every machine flies the same floats.
    pub fn to(point: [f32; 3], hover: f32, bounds: [[f32; 3]; 2]) -> Option<Self> {
        let [min, max] = bounds;
        let [x, y, z] = point;
        if !(min[0] <= x && x <= max[0] && min[1] <= y && y <= max[1]) {
            return None;
        }
        // Each side's distance and the heading of a ship that comes from it.
        let sides = [
            (x - min[0], max[0] - x, [1.0, 0.0]),
            (max[0] - x, x - min[0], [-1.0, 0.0]),
            (y - min[1], max[1] - y, [0.0, 1.0]),
            (max[1] - y, y - min[1], [0.0, -1.0]),
        ];
        let mut best = sides[0];
        for side in &sides[1..] {
            if side.0 < best.0 {
                best = *side;
            }
        }
        let (near, far, [dx, dy]) = best;
        let (before, after) = (near.min(APPROACH), far.min(APPROACH));
        let level = z + hover;
        let high = (level + CLIMB).min(max[2]).max(level);
        Some(Self {
            run_in: [x - dx * before, y - dy * before, high],
            hover: [x, y, level],
            run_out: [x + dx * after, y + dy * after, high],
        })
    }

    /// The points of the flight in.
    pub fn fly_in(&self) -> Vec<[f32; 3]> {
        vec![self.run_in, self.hover]
    }

    /// The points of the flight out.
    pub fn fly_out(&self) -> Vec<[f32; 3]> {
        vec![self.hover, self.run_out]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;

    fn spot(radius: f32) -> Spot {
        Spot::from_world([10.0, -20.0, 3.5], Some(radius), None).unwrap()
    }

    #[test]
    fn a_point_is_held_in_512ths_and_a_yaw_in_65536ths_of_a_turn() {
        let s = Spot::from_world([1.5, -2.25, 100.0], None, Some(std::f32::consts::FRAC_PI_2)).unwrap();
        assert_eq!(s, Spot { point: [768, -1152, 51200], radius: 1536, facing: Some(16384) });
        assert_eq!(s.point(), [1.5, -2.25, 100.0]);
        assert_eq!(s.radius(), DEFAULT_RADIUS);
        assert!((s.facing().unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        // A negative yaw and a whole turn wrap.
        let back = Spot::from_world([0.0; 3], None, Some(-std::f32::consts::FRAC_PI_2)).unwrap();
        assert_eq!(back.facing, Some(49152));
        let turn = Spot::from_world([0.0; 3], None, Some(std::f32::consts::TAU)).unwrap();
        assert_eq!(turn.facing, Some(0));
        assert_eq!(Spot::from_world([0.0; 3], None, None).unwrap().facing(), None);
    }

    #[test]
    fn a_point_a_radius_or_a_yaw_that_is_not_a_number_in_range_is_refused() {
        assert_eq!(
            Spot::from_world([0.0, f32::NAN, 0.0], None, None).map_err(|e| e.to_string()).unwrap_err(),
            "at[1] is NaN: a coordinate is finite and within 100000 world units"
        );
        assert!(matches!(
            Spot::from_world([0.0, 0.0, f32::INFINITY], None, None),
            Err(SpotRefusal::Point { axis: 2, .. })
        ));
        assert!(matches!(Spot::from_world([2.0e5, 0.0, 0.0], None, None), Err(SpotRefusal::Point { axis: 0, .. })));
        for radius in [-0.5, 32.5, f32::NAN] {
            assert!(matches!(Spot::from_world([0.0; 3], Some(radius), None), Err(SpotRefusal::Radius(_))), "{radius}");
        }
        assert!(matches!(Spot::from_world([0.0; 3], None, Some(f32::NAN)), Err(SpotRefusal::Facing(_))));
    }

    #[test]
    fn a_radius_holds_the_centre_and_six_more_a_ring() {
        assert_eq!(spot(0.0).capacity(), 1);
        assert_eq!(spot(0.99).capacity(), 1);
        assert_eq!(spot(1.0).capacity(), 7);
        assert_eq!(spot(3.0).capacity(), 37);
        assert_eq!(spot(MAX_RADIUS).capacity(), 3169);
        assert_eq!(spot(3.0).check_count(37), Ok(()));
        assert_eq!(
            spot(1.0).check_count(8).map_err(|e| e.to_string()).unwrap_err(),
            "8 actors do not fit within 1 world units of the point, which holds 7"
        );
    }

    #[test]
    fn the_starts_are_the_point_then_rings_a_spacing_apart_within_the_radius() {
        let s = spot(3.0);
        let starts: Vec<[f32; 2]> = s.offsets(7).collect();
        assert_eq!(starts.len(), s.capacity());
        assert_eq!(starts[0], [10.0, -20.0]);
        let from = |p: [f32; 2]| ((p[0] - 10.0).powi(2) + (p[1] + 20.0).powi(2)).sqrt();
        for (i, &p) in starts.iter().enumerate() {
            assert!(from(p) <= 3.0 + 1e-4, "start {i} at {p:?}");
            for &q in &starts[..i] {
                let gap = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
                assert!(gap >= SPACING - 1e-4, "{p:?} and {q:?} are {gap} apart");
            }
        }
        // Ring 1 is the next six, each a spacing from the point.
        for &p in &starts[1..7] {
            assert!((from(p) - SPACING).abs() < 1e-4, "{p:?}");
        }
        // The first three of a ring stand around the point, not on one side:
        // no two within a spacing and a half.
        for (i, &p) in starts[7..10].iter().enumerate() {
            for &q in &starts[7..7 + i] {
                assert!(((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt() > 1.5 * SPACING);
            }
        }
    }

    #[test]
    fn the_seed_turns_the_rings_and_nothing_else() {
        let s = spot(2.0);
        let a: Vec<[f32; 2]> = s.offsets(1).collect();
        assert_eq!(a, s.offsets(1).collect::<Vec<_>>());
        let sorted = |mut v: Vec<[f32; 2]>| {
            v.sort_by(|p, q| p.partial_cmp(q).unwrap());
            v
        };
        // Some of sixteen seeds give another order; each gives the same cells.
        let others: Vec<Vec<[f32; 2]>> = (2..18).map(|seed| s.offsets(seed).collect()).collect();
        assert!(others.iter().any(|b| *b != a));
        for b in others {
            assert_eq!(sorted(b), sorted(a.clone()));
        }
        // The entry's own integers seed it: another slot, another seed.
        assert_ne!(seed(0, &s), seed(1, &s));
        assert_eq!(seed(3, &s), seed(3, &spot(2.0)));
    }

    #[test]
    fn a_rings_order_takes_every_cell_once_and_spreads_the_first_few() {
        for k in 1..=32 {
            let cells = 6 * k;
            let mut seen: Vec<(i32, i32)> = ring_order(cells).into_iter().map(|i| ring_cell(k, i)).collect();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), cells as usize, "ring {k}");
            // Every cell of ring k is k steps from the centre.
            assert!(seen.iter().all(|&(q, r)| (q.abs() + r.abs() + (q + r).abs()) / 2 == k));
        }
        // Ring 1: the second start is across the point from the first, and
        // the third is not beside the second.
        assert_eq!(ring_order(6), [0, 3, 1, 5, 2, 4]);
        assert_eq!(ring_order(12)[..3], [0, 7, 2]);
        assert_eq!(ring_order(1), [0]);
    }

    #[test]
    fn the_command_keeps_its_bytes_without_a_point_and_holds_integers_with_one() {
        let plain = Command::PlaceSquad { slot: 1, class: "elite".into(), count: 3, zone: 0, weapon_tier: 2, at: None };
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"place_squad":{"slot":1,"class":"elite","count":3,"zone":0,"weapon_tier":2}}"#
        );
        let at = Spot::from_world([1.5, -2.25, 100.0], Some(2.0), Some(0.0)).unwrap();
        let placed = Command::PlaceSquad { slot: 1, class: "elite".into(), count: 3, zone: 0, weapon_tier: 2, at: Some(at) };
        let value = serde_json::to_value(&placed).unwrap();
        assert_eq!(
            value["place_squad"]["at"],
            serde_json::json!({"point": [768, -1152, 51200], "radius": 1024, "facing": 0})
        );
        // The host log's canonical form takes integers alone.
        content::canonicalize(&value).unwrap();
        assert_eq!(serde_json::from_value::<Command>(value).unwrap(), placed);
        // An entry written before the field reads as one with no point.
        let old = serde_json::json!({"place_squad": {"slot": 1, "class": "elite", "count": 3, "zone": 0, "weapon_tier": 2}});
        assert_eq!(serde_json::from_value::<Command>(old).unwrap(), plain);
    }

    #[test]
    fn a_drop_to_a_point_holds_integers_and_may_name_no_zone() {
        let at = Spot::from_world([400.0, 50.0, 3.0], None, None).unwrap();
        let dropped = Command::DropSquadAt {
            slot: 2,
            class: "elite".into(),
            count: 3,
            zone: crate::NO_ZONE,
            weapon_tier: 1,
            arrival: crate::Arrival::Pod,
            ship: crate::ShipKind::Phantom,
            at,
        };
        let value = serde_json::to_value(&dropped).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"drop_squad_at": {
                "slot": 2, "class": "elite", "count": 3, "zone": 255, "weapon_tier": 1,
                "arrival": "pod", "ship": "phantom",
                "at": {"point": [204800, 25600, 1536], "radius": 1536},
            }})
        );
        content::canonicalize(&value).unwrap();
        assert_eq!(serde_json::from_value::<Command>(value).unwrap(), dropped);
    }

    /// A play volume of 42 by 14 cells of 32 units, 192 tall.
    const VOLUME: [[f32; 3]; 2] = [[-32.0, -224.0, -32.0], [1312.0, 224.0, 160.0]];

    #[test]
    fn a_ship_comes_from_the_nearest_side_and_goes_on_the_same_way() {
        // Nearest the +y side, 174 units off: from the side itself, and on
        // for the approach's most.
        let r = Route::to([400.0, 50.0, 3.0], 6.0, VOLUME).unwrap();
        assert_eq!(r.hover, [400.0, 50.0, 9.0]);
        assert_eq!(r.run_in, [400.0, 224.0, 49.0]);
        assert_eq!(r.run_out, [400.0, -190.0, 49.0]);
        assert_eq!((r.fly_in(), r.fly_out()), (vec![r.run_in, r.hover], vec![r.hover, r.run_out]));
        // Near the pad: from the -x side, 42 units off, and on 240.
        let r = Route::to([10.0, 0.0, 0.0], 4.0, VOLUME).unwrap();
        assert_eq!((r.run_in, r.hover, r.run_out), ([-32.0, 0.0, 44.0], [10.0, 0.0, 4.0], [250.0, 0.0, 44.0]));
        // In the middle of a wide volume the approach is its most.
        let wide = [[-1000.0, -1000.0, 0.0], [1000.0, 1000.0, 500.0]];
        let r = Route::to([0.0, 0.0, 0.0], 6.0, wide).unwrap();
        assert_eq!((r.run_in, r.run_out), ([-240.0, 0.0, 46.0], [240.0, 0.0, 46.0]));
    }

    #[test]
    fn a_route_keeps_under_the_volumes_top_and_refuses_a_point_outside_it() {
        // The ends climb to the top and no higher; a hover over the top is level.
        let r = Route::to([400.0, 0.0, 140.0], 6.0, VOLUME).unwrap();
        assert_eq!((r.run_in[2], r.hover[2], r.run_out[2]), (160.0, 146.0, 160.0));
        let r = Route::to([400.0, 0.0, 158.0], 6.0, VOLUME).unwrap();
        assert_eq!((r.run_in[2], r.hover[2], r.run_out[2]), (164.0, 164.0, 164.0));
        assert_eq!(Route::to([-40.0, 0.0, 0.0], 6.0, VOLUME), None);
        assert_eq!(Route::to([0.0, 300.0, 0.0], 6.0, VOLUME), None);
        assert_eq!(Route::to([f32::NAN, 0.0, 0.0], 6.0, VOLUME), None);
        assert_eq!((hover_height(crate::ShipKind::Phantom), hover_height(crate::ShipKind::Pelican)), (6.0, 4.0));
    }
}
