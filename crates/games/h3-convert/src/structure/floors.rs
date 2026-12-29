//! Where to put the player in a level whose scenario does not say.
//!
//! The two film levels (`h3_map::campaign::Cutscene`) name camera points
//! and flags, which can hang in the air. This finds the floors of the
//! converted collision, and stands the player on one: at a starting
//! location, else under a camera point or flag, else in the middle of the
//! largest floor (docs/games/h3/campaign.md, "The two film levels").
use std::collections::HashMap;
use std::ops::Range;

use h3_map::campaign::{PlayerStart, Stand, StandKind};
use tags::collision::Bsp;

use super::Converted;
use super::zone::ActiveSlot;

type V3 = [f32; 3];

/// The least upward part of a floor's normal: 45 degrees.
const WALKABLE: f32 = 0.707;
/// How far under a named place its floor may be.
const DROP: f32 = 10.0;
/// Clear height over a floor. A standing player is 0.7 tall.
const HEAD: f32 = 0.9;
/// Clear width each way. A player is 0.2 in radius.
const SIDE: f32 = 0.3;
/// Eye height over the floor.
const EYE: f32 = 0.6;
/// A start sits this far over its floor, so rounding cannot put it under.
const LIFT: f32 = 0.02;
/// How far ahead the view must be clear to keep the source's direction.
const VIEW: f32 = 2.0;
const FAR: f32 = 100.0;

fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

struct Triangle {
    points: [V3; 3],
    low: V3,
    high: V3,
    /// Faces up at a slope a player can stand on.
    floor: bool,
}

impl Triangle {
    fn area(&self) -> f32 {
        let [a, b, c] = self.points;
        let n = cross(sub(b, a), sub(c, a));
        0.5 * dot(n, n).sqrt()
    }

    fn centre(&self) -> V3 {
        let [a, b, c] = self.points;
        std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.0)
    }

    /// Where the segment from `from` along `ray` meets it, in parts of `ray`.
    fn hit(&self, from: V3, ray: V3) -> Option<f32> {
        let to = add(from, ray);
        if (0..3).any(|i| from[i].max(to[i]) < self.low[i] || from[i].min(to[i]) > self.high[i]) {
            return None;
        }
        let [a, b, c] = self.points;
        let (ab, ac) = (sub(b, a), sub(c, a));
        let p = cross(ray, ac);
        let det = dot(ab, p);
        if det.abs() < 1e-9 {
            return None;
        }
        let s = sub(from, a);
        let u = dot(s, p) / det;
        let q = cross(s, ab);
        let v = dot(ray, q) / det;
        // A little slack, so a ray cannot pass between two neighbours.
        if u < -1e-4 || v < -1e-4 || u + v > 1.0002 {
            return None;
        }
        let t = dot(ac, q) / det;
        (0.0..=1.0).contains(&t).then_some(t)
    }
}

/// The collision of one structure slot, and the source structures that are
/// whole in it.
pub struct Ground<'a> {
    structure: &'a Converted,
    /// Source structure index and its clusters in `structure`.
    whole: Vec<(usize, Range<usize>)>,
    triangles: Vec<Triangle>,
}

/// Where the four players start.
#[derive(Debug)]
pub struct Placed {
    pub starts: [PlayerStart; 4],
    /// What the first start was worked out from, for the import's report.
    pub from: String,
    /// Whether they stand on a floor. Without one they fall.
    pub on_floor: bool,
}

impl<'a> Ground<'a> {
    /// The ground of a composed slot.
    pub fn of_slot(slot: &'a ActiveSlot) -> Self {
        let members = slot.geometry.members.iter().zip(&slot.full);
        let whole = members
            .filter(|(_, full)| **full)
            .map(|(m, _)| (m.source.bsp_index, m.clusters.clone()))
            .collect();
        Self::new(&slot.geometry.structure, whole)
    }

    /// The ground of source structure `bsp_index`, loaded on its own.
    pub fn of_structure(structure: &'a Converted, bsp_index: usize) -> Self {
        Self::new(structure, vec![(bsp_index, 0..structure.source_clusters)])
    }

    fn new(structure: &'a Converted, whole: Vec<(usize, Range<usize>)>) -> Self {
        let mut triangles = Vec::new();
        read(&structure.collision, |p| p, |n| n, &mut triangles);
        for p in structure.placements.iter().filter(|p| p.collidable()) {
            let Some(d) = structure.definitions.get(p.definition as usize) else { continue };
            read(&d.collision, |v| p.point(v), |n| p.direction(n), &mut triangles);
        }
        Self { structure, whole, triangles }
    }

    /// The nearest face from `from` along `ray`.
    fn first(&self, from: V3, ray: V3) -> Option<(f32, usize)> {
        self.triangles
            .iter()
            .enumerate()
            .filter_map(|(i, t)| Some((t.hit(from, ray)?, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    fn clear(&self, from: V3, ray: V3) -> bool {
        !self.triangles.iter().any(|t| t.hit(from, ray).is_some())
    }

    /// The source structure whose open space holds `p`, when it is whole here.
    fn owner(&self, p: V3) -> Option<usize> {
        let leaf = self.structure.collision.leaf_at(p)? as usize;
        let cluster = usize::from(*self.structure.leaf_clusters.get(leaf)?);
        let (bsp, _) = self.whole.iter().find(|(_, clusters)| clusters.contains(&cluster))?;
        Some(*bsp)
    }

    /// The floor under `p`. `None` when the first thing below is no floor,
    /// or it is in no structure that is whole here.
    fn below(&self, p: V3, drop: f32) -> Option<Spot> {
        let from = add(p, [0.0, 0.0, 0.1]);
        let reach = drop + 0.1;
        let (t, face) = self.first(from, [0.0, 0.0, -reach])?;
        if !self.triangles[face].floor {
            return None;
        }
        let floor = [p[0], p[1], from[2] - t * reach];
        let bsp = self.owner(add(floor, [0.0, 0.0, SIDE]))?;
        Some(Spot { floor, bsp, face })
    }

    /// Whether a player fits at `floor`, with floor all round.
    fn fits(&self, floor: V3) -> bool {
        let foot = add(floor, [0.0, 0.0, 0.05]);
        if !self.clear(foot, [0.0, 0.0, HEAD]) {
            return false;
        }
        let waist = add(floor, [0.0, 0.0, 0.5]);
        [[SIDE, 0.0, 0.0], [-SIDE, 0.0, 0.0], [0.0, SIDE, 0.0], [0.0, -SIDE, 0.0]]
            .into_iter()
            .all(|step| {
                self.clear(waist, step)
                    && self
                        .first(add(waist, step), [0.0, 0.0, -1.0])
                        .is_some_and(|(_, face)| self.triangles[face].floor)
            })
    }

    /// `yaw` when the view that way is open, else the most open direction.
    fn view(&self, floor: V3, yaw: f32) -> f32 {
        let eye = add(floor, [0.0, 0.0, EYE]);
        let open = |yaw: f32| {
            let ray = [yaw.cos() * FAR, yaw.sin() * FAR, 0.0];
            self.first(eye, ray).map_or(FAR, |(t, _)| t * FAR)
        };
        let mut best = (yaw, open(yaw));
        if best.1 >= VIEW {
            return yaw;
        }
        for i in 1..16 {
            let turned = yaw + i as f32 * std::f32::consts::TAU / 16.0;
            let depth = open(turned);
            if depth > best.1 {
                best = (turned, depth);
            }
        }
        // Keep the angle in the range the source uses.
        let [x, y] = [best.0.cos(), best.0.sin()];
        y.atan2(x)
    }

    /// The connected floors, largest first, as triangle indices.
    fn floors(&self) -> Vec<Vec<usize>> {
        let mut parent: Vec<usize> = (0..self.triangles.len()).collect();
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        // Neighbours share a corner, to a hundredth of a world unit.
        let mut corners = HashMap::new();
        for (i, t) in self.triangles.iter().enumerate().filter(|(_, t)| t.floor) {
            for p in t.points {
                let corner = p.map(|v| (v * 100.0).round() as i64);
                let other = *corners.entry(corner).or_insert(i);
                let (a, b) = (root(&mut parent, i), root(&mut parent, other));
                parent[a.max(b)] = a.min(b);
            }
        }
        let mut found: HashMap<usize, (f32, Vec<usize>)> = HashMap::new();
        for i in (0..self.triangles.len()).filter(|&i| self.triangles[i].floor) {
            let floor = found.entry(root(&mut parent, i)).or_default();
            floor.0 += self.triangles[i].area();
            floor.1.push(i);
        }
        let mut floors: Vec<_> = found.into_values().collect();
        floors.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1[0].cmp(&b.1[0])));
        floors.into_iter().map(|(_, t)| t).collect()
    }

    /// The place on `floor` nearest its middle where a player fits.
    fn middle(&self, floor: &[usize]) -> Option<Spot> {
        let mut sum = [0.0f64; 3];
        let mut area = 0.0;
        for &i in floor {
            let t = &self.triangles[i];
            let (c, a) = (t.centre(), f64::from(t.area()));
            area += a;
            for k in 0..3 {
                sum[k] += f64::from(c[k]) * a;
            }
        }
        if area <= 0.0 {
            return None;
        }
        let centre = sum.map(|v| (v / area) as f32);
        let mut points: Vec<_> = floor.iter().map(|&i| self.triangles[i].centre()).collect();
        let distance = |p: &V3| dot(sub(*p, centre), sub(*p, centre));
        points.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        // A floor with no room at this many places has none worth finding.
        points
            .into_iter()
            .take(1024)
            .filter_map(|p| self.below(p, 1.0))
            .find(|spot| self.fits(spot.floor))
    }

    /// The place under a camera point or flag, on the largest floor that has
    /// one: a film also looks at ledges, props and far scenery. The source's
    /// order settles a tie.
    fn under<'s>(&self, floors: &[Vec<usize>], stands: &'s [Stand]) -> Option<(Spot, &'s Stand)> {
        let mut rank = vec![usize::MAX; self.triangles.len()];
        for (i, floor) in floors.iter().enumerate() {
            for &t in floor {
                rank[t] = i;
            }
        }
        stands
            .iter()
            .filter(|s| s.kind != StandKind::Start)
            .filter_map(|s| Some((self.below(s.position, DROP)?, s)))
            .filter(|(spot, _)| self.fits(spot.floor))
            .min_by_key(|(spot, _)| rank[spot.face])
    }

    /// Four starts, from the starting locations that stand on a floor, else
    /// a place under a camera point or flag, else the middle of the largest
    /// floor. Seats the source does not place go beside the first. `None`
    /// when no source structure is whole in this slot.
    pub fn place(&self, stands: &[Stand]) -> Option<Placed> {
        let mut starts: Vec<_> = stands
            .iter()
            .filter(|s| s.kind == StandKind::Start)
            .filter_map(|s| {
                let spot = self.below(s.position, DROP)?;
                Some(PlayerStart {
                    player_type: if matches!(s.player_type, 0 | 1 | 4) { s.player_type } else { 0 },
                    ..start(spot.floor, spot.bsp, s.facing)
                })
            })
            .take(4)
            .collect();
        let from = if starts.is_empty() {
            let floors = self.floors();
            let (spot, yaw, from) = if let Some((spot, s)) = self.under(&floors, stands) {
                let kind = if s.kind == StandKind::Flag { "flag" } else { "camera point" };
                (spot, s.facing[0], format!("the floor under the {kind} {:?}", s.name))
            } else if let Some(spot) = floors.iter().take(64).find_map(|f| self.middle(f)) {
                (spot, 0.0, "the middle of the largest floor".to_owned())
            } else {
                return self.adrift(stands);
            };
            starts.push(start(spot.floor, spot.bsp, [self.view(spot.floor, yaw), 0.0]));
            from
        } else {
            "the scenario's starting location".to_owned()
        };
        while starts.len() < 4 {
            let seat = self.beside(&starts);
            starts.push(seat);
        }
        Some(Placed {
            starts: starts.try_into().ok()?,
            from,
            on_floor: true,
        })
    }

    /// Room beside the first start that no other seat has taken, or the
    /// first start's own place when there is none.
    fn beside(&self, taken: &[PlayerStart]) -> PlayerStart {
        let first = &taken[0];
        let waist = add(first.position, [0.0, 0.0, 0.5]);
        for reach in [0.7, 1.2] {
            for i in 0..8 {
                // Left and right of the first player before ahead and behind.
                let turn = [2, 6, 3, 5, 1, 7, 4, 0][i] as f32 * std::f32::consts::FRAC_PI_4;
                let angle = first.facing[0] + turn;
                let step = [angle.cos() * reach, angle.sin() * reach, 0.0];
                let Some(spot) = self.below(add(waist, step), 1.0) else { continue };
                let near = |s: &PlayerStart| {
                    let d = sub(s.position, spot.floor);
                    d[0] * d[0] + d[1] * d[1] < 0.25
                };
                if self.clear(waist, step) && self.fits(spot.floor) && !taken.iter().any(near) {
                    return start(spot.floor, spot.bsp, first.facing);
                }
            }
        }
        PlayerStart {
            player_type: 0,
            bsp_index: first.bsp_index,
            flag_index: PlayerStart::NO_FLAG,
            position: first.position,
            facing: first.facing,
        }
    }

    /// No floor anywhere: the first place the scenario names, else the
    /// middle of the level's bounds. The level still opens.
    fn adrift(&self, stands: &[Stand]) -> Option<Placed> {
        let (bsp, _) = self.whole.first()?;
        let b = self.structure.bounds;
        let (position, facing) = stands.first().map_or(
            (std::array::from_fn(|i| (b[2 * i] + b[2 * i + 1]) * 0.5), [0.0; 2]),
            |s| (s.position, s.facing),
        );
        Some(Placed {
            starts: std::array::from_fn(|_| PlayerStart {
                player_type: 0,
                bsp_index: *bsp,
                flag_index: PlayerStart::NO_FLAG,
                position,
                facing,
            }),
            from: "no floor: the player falls".to_owned(),
            on_floor: false,
        })
    }
}

/// A place on a floor.
#[derive(Clone, Copy)]
struct Spot {
    floor: V3,
    /// The source structure it is in.
    bsp: usize,
    /// The triangle stood on.
    face: usize,
}

fn start(floor: V3, bsp_index: usize, facing: [f32; 2]) -> PlayerStart {
    PlayerStart {
        player_type: 0,
        bsp_index,
        flag_index: PlayerStart::NO_FLAG,
        position: add(floor, [0.0, 0.0, LIFT]),
        facing,
    }
}

/// The faces of `bsp` as triangles, moved by `point` and turned by `turn`.
fn read(bsp: &Bsp, point: impl Fn(V3) -> V3, turn: impl Fn(V3) -> V3, out: &mut Vec<Triangle>) {
    for i in 0..bsp.surfaces.len() {
        let Some(normal) = pathfind::generate::surface_normal(bsp, i) else { continue };
        let floor = turn(normal)[2] >= WALKABLE;
        let ring: Vec<_> = bsp
            .surface_ring(i)
            .into_iter()
            .filter_map(|v| bsp.vertices.get(v))
            .map(|v| point(v.point))
            .collect();
        for k in 1..ring.len().saturating_sub(1) {
            let points = [ring[0], ring[k], ring[k + 1]];
            if !points.iter().flatten().all(|v| v.is_finite()) {
                continue;
            }
            out.push(Triangle {
                points,
                low: std::array::from_fn(|a| points.iter().fold(f32::MAX, |m, p| m.min(p[a]))),
                high: std::array::from_fn(|a| points.iter().fold(f32::MIN, |m, p| m.max(p[a]))),
                floor,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{above_origin, invented};

    /// One structure: a floor ten across at height zero, and over its corner
    /// a ledge one across at height two.
    fn room() -> Converted {
        let mut c = invented(above_origin());
        for v in &mut c.collision.vertices {
            v.point = v.point.map(|x| x * 10.0);
        }
        c
    }

    fn stand(kind: StandKind, name: &str, position: V3) -> Stand {
        Stand {
            kind,
            name: name.into(),
            position,
            facing: [1.0, -0.5],
            bsp_index: None,
            player_type: 0,
        }
    }

    fn close(a: V3, b: V3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    #[test]
    fn a_starting_location_keeps_its_place_and_the_others_stand_beside_it() {
        let c = room();
        let mut authored = stand(StandKind::Start, "", [5.0, 5.0, 0.0]);
        authored.player_type = 1;
        let camera = stand(StandKind::CameraPoint, "wide", [2.0, 2.0, 1.0]);
        let placed = Ground::of_structure(&c, 3).place(&[authored, camera]).unwrap();
        let [first, rest @ ..] = &placed.starts;
        assert!(placed.on_floor);
        assert_eq!(placed.from, "the scenario's starting location");
        assert!(close(first.position, [5.0, 5.0, LIFT]));
        assert_eq!((first.facing, first.player_type, first.bsp_index), ([1.0, -0.5], 1, 3));
        for (i, s) in rest.iter().enumerate() {
            assert!((s.position[2] - LIFT).abs() < 1e-3 && s.bsp_index == 3 && s.player_type == 0);
            assert!(!close(s.position, first.position));
            assert!(rest[..i].iter().all(|o| !close(o.position, s.position)));
        }
    }

    #[test]
    fn a_start_off_the_floor_gives_way_to_a_camera_point_over_the_largest_one() {
        let c = room();
        let placed = Ground::of_structure(&c, 0)
            .place(&[
                stand(StandKind::Start, "", [50.0, 5.0, 0.0]),
                stand(StandKind::CameraPoint, "ledge", [0.5, 0.5, 3.0]),
                stand(StandKind::CameraPoint, "high", [6.0, 6.0, 30.0]),
                stand(StandKind::Flag, "floor", [8.0, 8.0, 1.5]),
            ])
            .unwrap();
        assert!(placed.on_floor && placed.from.contains("flag \"floor\""), "{}", placed.from);
        assert!(close(placed.starts[0].position, [8.0, 8.0, LIFT]));
        // The view that way is open, and a camera's tilt is not a player's.
        assert_eq!(placed.starts[0].facing, [1.0, 0.0]);
    }

    #[test]
    fn a_ledge_with_a_camera_point_is_used_when_no_larger_floor_has_one() {
        let c = room();
        let placed = Ground::of_structure(&c, 0)
            .place(&[stand(StandKind::CameraPoint, "ledge", [0.5, 0.5, 3.0])])
            .unwrap();
        assert!(close(placed.starts[0].position, [0.5, 0.5, 2.0 + LIFT]), "{placed:?}");
    }

    #[test]
    fn a_level_that_names_nothing_starts_near_the_middle_of_its_largest_floor() {
        let c = room();
        let placed = Ground::of_structure(&c, 0).place(&[]).unwrap();
        let [x, y, z] = placed.starts[0].position;
        assert_eq!(placed.from, "the middle of the largest floor");
        assert!((3.0..7.0).contains(&x) && (3.0..7.0).contains(&y) && (z - LIFT).abs() < 1e-3);
    }

    #[test]
    fn a_ceiling_and_a_structure_not_whole_here_are_no_floor() {
        let mut c = room();
        c.placements.clear();
        // Another structure's clusters.
        let ground = Ground::new(&c, vec![(2, 7..9)]);
        let placed = ground.place(&[stand(StandKind::Flag, "f", [5.0, 5.0, 1.0])]).unwrap();
        assert!(!placed.on_floor);
        assert_eq!((placed.starts[0].position, placed.starts[0].bsp_index), ([5.0, 5.0, 1.0], 2));
        assert!(Ground::new(&c, Vec::new()).place(&[]).is_none());
        for s in &mut c.collision.surfaces {
            s.plane ^= 0x8000;
        }
        assert!(!Ground::of_structure(&c, 0).place(&[]).unwrap().on_floor);
    }

    #[test]
    fn a_blocked_view_turns_to_the_open_side() {
        let mut c = room();
        // Stand the ledge's square up as a wall across x = 5.
        c.placements[0].basis = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
        c.placements[0].position = [5.0, 4.5, 0.0];
        let ground = Ground::of_structure(&c, 0);
        assert_eq!(ground.view([4.0, 5.0, 0.0], 0.5), 0.5);
        let turned = ground.view([4.0, 5.0, 0.0], 0.0);
        assert!(turned.abs() > 0.3, "{turned}");
    }
}
