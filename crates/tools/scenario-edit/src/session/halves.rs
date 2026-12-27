//! One half of the level's things on the other (docs/apps/studio/ground.md,
//! "Mirror"): what stands on the left of a line is stood on the rest as well,
//! as a mirror on the line shows it or turned half round, with red and blue
//! changed over.
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::PI;

use game_markers::{Area, Shape};

use super::props::Heights;
use super::*;
use crate::edit::Op;
use crate::layout::{BlockDef, FieldDef};

/// What is this near its own copy, in world units, stands on the line and is
/// in both halves.
const SAME: f32 = 0.5;
/// The types of netgame flag that are numbered another way than by their
/// identifier: a hill by its type, a checkpoint by its team.
const HILLS: std::ops::RangeInclusive<i64> = 11..=18;
const CHECKPOINT: i64 = 6;

/// How one half of a level becomes the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HalfCopy {
    /// Two places on the line. What is on its left, going from the first to
    /// the second, is kept.
    pub line: [[f32; 2]; 2],
    /// Turned half round about the middle of the line, else as in a mirror.
    pub turned: bool,
    /// What is red's on the one half is blue's on the other.
    pub swap_teams: bool,
}

/// What [`Session::copy_half`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Halved {
    /// Taken off the half that is made anew.
    pub taken: usize,
    /// Stood on it.
    pub copied: usize,
    /// The flags of hills past the eighth, which no game type counts.
    pub left_out: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Copied,
    /// On the line.
    Stays,
    Gone,
}

struct Plane {
    from: [f32; 2],
    along: [f32; 2],
    middle: [f32; 2],
    turned: bool,
}

impl Plane {
    fn of(half: &HalfCopy) -> Result<Self> {
        let [from, to] = half.line;
        let d = [to[0] - from[0], to[1] - from[1]];
        let long = d[0].hypot(d[1]);
        if !(long.is_finite() && long > 1e-3) {
            return Err(Error::Declined("the line needs two places apart from each other".into()));
        }
        let middle = [0, 1].map(|a| (from[a] + to[a]) / 2.0);
        Ok(Self { from, along: d.map(|v| v / long), middle, turned: half.turned })
    }

    /// `way` across the level, on the other half.
    fn way(&self, way: [f32; 2]) -> [f32; 2] {
        if self.turned {
            return way.map(|v| -v);
        }
        let [x, y] = self.along;
        let left = way[1] * x - way[0] * y;
        [way[0] + 2.0 * left * y, way[1] - 2.0 * left * x]
    }

    fn partner(&self, at: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.way([0, 1].map(|a| at[a] - self.middle[a]));
        [self.middle[0] + x, self.middle[1] + y]
    }

    fn side(&self, at: [f32; 2]) -> Side {
        let q = self.partner(at);
        if (q[0] - at[0]).hypot(q[1] - at[1]) < SAME {
            return Side::Stays;
        }
        let [x, y] = self.along;
        let left = (at[1] - self.from[1]) * x - (at[0] - self.from[0]) * y;
        let ahead = (at[0] - self.middle[0]) * x + (at[1] - self.middle[1]) * y;
        // Turned round, one end of the line itself is the other's copy.
        if left > 1e-3 || (left > -1e-3 && ahead > 0.0) { Side::Copied } else { Side::Gone }
    }

    fn yaw(&self, yaw: f32) -> f32 {
        let next = if self.turned { yaw + PI } else { 2.0 * self.along[1].atan2(self.along[0]) - yaw };
        next.sin().atan2(next.cos())
    }
}

fn floats<const N: usize>(entry: &[u8], f: &FieldDef) -> [f32; N] {
    std::array::from_fn(|k| tags::bytes::f32_at(entry, f.offset as usize + 4 * k))
}

fn put(entry: &mut [u8], f: &FieldDef, values: &[f32]) {
    for (k, v) in values.iter().enumerate() {
        let o = f.offset as usize + 4 * k;
        entry[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// Turns a copied row the way its place was turned.
fn turn(def: &BlockDef, plane: &Plane, over: &dyn Fn(Vec3) -> Vec3, entry: &mut [u8]) {
    if let Some(f) = def.role(Role::Rotation) {
        let [yaw, pitch, roll] = floats(entry, f);
        put(entry, f, &[plane.yaw(yaw), pitch, if plane.turned { roll } else { -roll }]);
    }
    if let Some(f) = def.role(Role::Facing) {
        let [yaw] = floats(entry, f);
        put(entry, f, &[plane.yaw(yaw)]);
    }
    if let Some(f) = def.field("target point") {
        let at = over(floats(entry, f));
        put(entry, f, &at);
    }
    if let Some(f) = def.field("name index") {
        let o = f.offset as usize;
        entry[o..o + 2].copy_from_slice(&(-1i16).to_le_bytes());
    }
    if def.kind == BlockKind::Decals {
        // A signed byte, 127 half a turn (`tags::decal_rows`).
        let yaw = plane.yaw(f32::from(entry[2] as i8) * PI / 127.0);
        entry[2] = (yaw * 127.0 / PI).round().clamp(-127.0, 127.0) as i8 as u8;
    }
}

/// An area's own outline, turned as its flag was.
fn turned_area(plane: &Plane, area: &Area) -> Area {
    let shape = match &area.shape {
        Shape::Path(points) => {
            let mut points: Vec<_> = points.iter().map(|p| plane.way(*p)).collect();
            if !plane.turned {
                points.reverse();
            }
            Shape::Path(points)
        }
        shape => shape.clone(),
    };
    Area { shape, ..area.clone() }
}

/// What a flag counts among: its hill, its territory or its teleporter's
/// channel. None for a flag whose number says something else.
fn group(ty: i64, identifier: i64) -> Option<(i64, i64)> {
    match ty {
        ty if HILLS.contains(&ty) => Some((*HILLS.start(), ty)),
        7 | 8 => Some((7, identifier)),
        10 => Some((10, identifier)),
        _ => None,
    }
}

/// The field a copied flag is numbered by and its new number, by the flag it
/// is a copy of; `None` for a hill there is no number for. A hill, a territory
/// or a teleporter all on the one half has another number on the other; one
/// that is on both is still one. The checkpoints of a lap go on where the
/// kept half's end.
fn numbers(s: &Scenario, sides: &[Side], turned: bool) -> BTreeMap<usize, Option<(&'static str, i64)>> {
    let of = |i: usize, field| s.get(BlockKind::NetgameFlags, i, field).ok().and_then(Value::as_int).unwrap_or(-1);
    let flags: Vec<(i64, i64, i64)> = (0..sides.len()).map(|i| (of(i, "type"), of(i, "identifier"), of(i, "team"))).collect();
    let on = |side: Side| (0..sides.len()).filter(move |&i| sides[i] == side);
    let flags = &flags[..];
    let key = |i: usize| group(flags[i].0, flags[i].1);
    let mut taken: BTreeSet<(i64, i64)> = on(Side::Copied).chain(on(Side::Stays)).filter_map(key).collect();
    let mut given = BTreeMap::new();
    let mut out = BTreeMap::new();
    for i in on(Side::Copied) {
        let Some(mine) = key(i) else { continue };
        if on(Side::Stays).chain(on(Side::Gone)).any(|k| key(k) == Some(mine)) {
            continue;
        }
        let hill = mine.0 == *HILLS.start();
        let next = *given.entry(mine).or_insert_with(|| {
            let mut all = if hill { HILLS } else { 0..=i64::from(i16::MAX) };
            let free = all.find(|n| !taken.contains(&(mine.0, *n)))?;
            taken.insert((mine.0, free));
            Some(free)
        });
        out.insert(i, next.map(|n| (if hill { "type" } else { "identifier" }, n)));
    }
    let lap = |side: Side| on(side).filter(move |&i| flags[i].0 == CHECKPOINT).map(move |i| flags[i].2);
    if let (Some(low), Some(top)) = (lap(Side::Copied).min(), lap(Side::Copied).chain(lap(Side::Stays)).max()) {
        let shared = lap(Side::Stays).any(|n| n == top);
        for i in on(Side::Copied).filter(|&i| flags[i].0 == CHECKPOINT) {
            let n = flags[i].2;
            // In a mirror the lap comes back the other way round.
            let next = if turned { n - low + top + 1 } else { 2 * top + i64::from(!shared) - n };
            out.insert(i, Some(("team", next)));
        }
    }
    out
}

impl Session {
    /// Makes one half of the level's things the other's, as one undo step:
    /// what is on the right of the line goes, and what is on its left is there
    /// as well, facing the way it then does and as far over `ground` as it is
    /// here. What stands on the line stays, and so does what has no `ground`
    /// where it would be on the other half. Placements, spawns, goals and
    /// their areas, lights, decals and plants go; trigger volumes, squads and
    /// flocks stay, for scripts and one another name them by number.
    pub fn copy_half(&mut self, half: &HalfCopy, ground: &Heights) -> Result<Halved> {
        let plane = Plane::of(half)?;
        let s = self.scenario_or_closed()?;
        let over = |at: Vec3| -> Vec3 {
            let [x, y] = plane.partner([at[0], at[1]]);
            let lift = ground([at[0], at[1]]).zip(ground([x, y])).map_or(0.0, |(here, there)| there - here);
            [x, y, at[2] + lift]
        };
        // Past the end of the ground there is no other half: what would come
        // from there, or go there, stays.
        let side = |at: Vec3| {
            let here = [at[0], at[1]];
            if ground(here).is_some() == ground(plane.partner(here)).is_some() { plane.side(here) } else { Side::Stays }
        };
        let mut done = Halved::default();
        let mut ops = Vec::new();
        let mut ids = s.object_ids();
        for def in crate::layout::BLOCKS {
            let kind = def.kind;
            let Some(at) = def.role(Role::Position) else { continue };
            if def.remove_refusal.is_some() || def.add_refusal.is_some() {
                continue;
            }
            let place = |i: usize| s.get(kind, i, at.name).ok().and_then(Value::as_vec3);
            let sides: Vec<Side> = (0..s.block(kind).len()).map(|i| place(i).map_or(Side::Stays, side)).collect();
            let goes = (0..sides.len()).rev().filter(|&i| sides[i] == Side::Gone);
            // The highest first, so that no row is moved before it goes.
            let before = ops.len();
            ops.extend(goes.map(|index| Op::Remove { block: kind, index }));
            let gone = ops.len() - before;
            let numbers = if kind == BlockKind::NetgameFlags { numbers(s, &sides, plane.turned) } else { BTreeMap::new() };
            let first = sides.len() - gone;
            let mut index = first;
            for i in (0..sides.len()).filter(|&i| sides[i] == Side::Copied) {
                let number = numbers.get(&i).copied();
                if number == Some(None) {
                    done.left_out += 1;
                    continue;
                }
                let mut entry = s.new_entry(kind, Some(i), place(i).map(over))?;
                turn(def, &plane, &over, &mut entry);
                if def.object_type.is_some() {
                    ids.give(&mut entry)?;
                }
                ops.push(Op::Add { block: kind, entry });
                // Set, not written in the row: a flag's own rules follow its
                // type and its team.
                if let Some(Some((field, n))) = number {
                    ops.push(set_op(kind, index, field, Value::Int(n)));
                }
                let lap = kind == BlockKind::NetgameFlags && s.get(kind, i, "type").ok().and_then(Value::as_int) == Some(CHECKPOINT);
                if half.swap_teams
                    && !lap
                    && let Some(team @ (0 | 1)) = s.get(kind, i, "team").ok().and_then(Value::as_int)
                {
                    ops.push(set_op(kind, index, "team", Value::Int(1 - team)));
                }
                if kind == BlockKind::NetgameFlags {
                    if let Some(area) = s.area(i) {
                        ops.push(Op::Area { index, area: Some(turned_area(&plane, area)) });
                    }
                    if let Some(label) = s.flag_label(i) {
                        ops.push(Op::Label { index, label: Some(label) });
                    }
                }
                index += 1;
            }
            let copied = index - first;
            if copied > 0 {
                if let Some(why) = self.kind_growth_refusal(kind, index) {
                    return Err(Error::Refused(why));
                }
                if def.max_count.is_some_and(|m| index > m) {
                    return Err(Error::Refused("the block is at the engine's entry limit"));
                }
            }
            done.taken += gone;
            done.copied += copied;
        }
        let was = s.plants();
        let mut plants = was.without(|_, at| side(at) == Side::Gone);
        let kept = plants.count();
        for stand in &was.0 {
            let rows: Vec<_> = stand.plants.iter().filter(|p| side(p.at) == Side::Copied).map(|p| {
                let [i, j] = plane.way([p.up[0], p.up[1]]);
                let turn = if plane.turned { p.turn } else { -p.turn };
                content::plants_doc::PlantRow { at: over(p.at), up: [i, j, p.up[2]], turn, ..*p }
            }).collect();
            if !rows.is_empty() {
                plants = plants.with(&stand.set, &rows);
            }
        }
        done.taken += was.count() - kept;
        done.copied += plants.count() - kept;
        if plants != *was {
            ops.push(Op::Plants(plants));
        }
        if !ops.is_empty() {
            self.apply(Command { label: "copy half the level".into(), ops, merge: None })?;
            // The rows that were selected may be others now.
            self.select(None);
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use content::plants_doc::PlantRow;

    use super::*;
    use crate::fixture::fixture;

    const FLAGS: BlockKind = BlockKind::NetgameFlags;

    /// The invented map: weapons at x 0 and 10, a flag at x 3, starting places
    /// at x 0 and -1.
    fn open(tag: &str) -> (PathBuf, Session) {
        let dir = std::env::temp_dir().join(format!("scenario-edit-halves-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        (dir, ed)
    }

    fn int(ed: &Session, kind: BlockKind, i: usize, field: &str) -> i64 {
        ed.scenario().unwrap().get(kind, i, field).unwrap().as_int().unwrap()
    }

    fn place(ed: &Session, kind: BlockKind, i: usize) -> Vec3 {
        ed.scenario().unwrap().get(kind, i, "position").unwrap().as_vec3().unwrap()
    }

    fn near(a: &[f32], b: &[f32]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    /// The line up x = `x`; what is east of it is kept.
    fn east_of(x: f32, turned: bool) -> HalfCopy {
        HalfCopy { line: [[x, 20.0], [x, -20.0]], turned, swap_teams: true }
    }

    #[test]
    fn a_mirror_and_a_half_turn_take_places_and_ways_along() {
        let mirror = Plane::of(&HalfCopy { line: [[0.0, 0.0], [4.0, 4.0]], turned: false, swap_teams: false }).unwrap();
        assert!(near(&mirror.partner([0.0, 3.0]), &[3.0, 0.0]));
        assert!((mirror.yaw(0.0) - PI / 2.0).abs() < 1e-5);
        assert_eq!((mirror.side([0.0, 3.0]), mirror.side([3.0, 0.0]), mirror.side([1.0, 1.2])), (Side::Copied, Side::Gone, Side::Stays));
        let half = Plane::of(&HalfCopy { line: [[0.0, 0.0], [4.0, 0.0]], turned: true, swap_teams: false }).unwrap();
        assert!(near(&half.partner([1.0, 3.0]), &[3.0, -3.0]));
        assert_eq!((half.side([4.0, 0.0]), half.side([0.0, 0.0]), half.side([2.1, 0.0])), (Side::Copied, Side::Gone, Side::Stays));
        assert!(Plane::of(&HalfCopy { line: [[1.0; 2]; 2], turned: true, swap_teams: false }).is_err());
    }

    #[test]
    fn one_half_is_the_other_with_its_teams_changed_over_and_that_is_one_step() {
        let (dir, mut ed) = open("whole");
        ed.apply(Command::area(0, Some(Area { shape: Shape::Path(vec![[0.0, 0.0], [2.0, 0.0], [0.0, 1.0]]), below: 1.0, above: 2.0 }))).unwrap();
        let plants = ed.plants().unwrap().with("DECR:reeds", &[
            PlantRow { at: [8.0, 1.0, 0.0], up: [0.6, 0.0, 0.8], turn: 0.5, size: 0.0, tint: 0.0 },
            PlantRow { at: [-8.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], turn: 0.0, size: 0.0, tint: 0.0 },
        ]);
        ed.apply(Command { label: "Plants".into(), ops: vec![Op::Plants(plants)], merge: None }).unwrap();
        let step = ed.step_serial();
        // West of the line the ground is one lower.
        let done = ed.copy_half(&east_of(2.0, false), &|[x, _]| Some(if x < 2.0 { -1.0 } else { 0.0 })).unwrap();
        assert_eq!(done.left_out, 0);

        assert_eq!(ed.scenario().unwrap().block(BlockKind::Weapons).len(), 2);
        assert_eq!((place(&ed, BlockKind::Weapons, 0), place(&ed, BlockKind::Weapons, 1)), ([10.0, 11.0, 12.0], [-6.0, 11.0, 11.0]));
        assert_eq!(int(&ed, BlockKind::Weapons, 1, "name index"), -1);
        assert_eq!(ed.scenario().unwrap().block(BlockKind::StartingLocations).len(), 0, "none was in the half that is kept");

        assert_eq!((int(&ed, FLAGS, 0, "team"), int(&ed, FLAGS, 1, "team")), (1, 0));
        assert!(near(&place(&ed, FLAGS, 1), &[1.0, 3.0, 2.0]));
        let facing = ed.scenario().unwrap().get(FLAGS, 1, "facing").unwrap();
        assert!(matches!(facing, Value::Float(yaw) if (yaw - (PI - 3.0)).abs() < 1e-4), "{facing:?}");
        let Shape::Path(points) = &ed.scenario().unwrap().area(1).unwrap().shape else { panic!() };
        assert!(near(&points[1], &[-2.0, 0.0]), "{points:?}");

        let laid = &ed.plants().unwrap().0[0].plants;
        assert_eq!(laid.len(), 2);
        assert!(near(&laid[1].at, &[-4.0, 1.0, -1.0]) && near(&laid[1].up, &[-0.6, 0.0, 0.8]), "{:?}", laid[1]);

        assert!(ed.undo());
        assert_eq!(ed.step_serial(), step);
        assert_eq!(ed.scenario().unwrap().block(BlockKind::StartingLocations).len(), 2);
        assert_eq!(ed.scenario().unwrap().block(FLAGS).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_has_no_ground_on_the_other_half_stays_where_it_is() {
        let (dir, mut ed) = open("edge");
        // The ground ends at x = -5: the weapon at 10 has none to go to, and
        // the one at 0 is on the half that goes, with ground on both.
        let ground = |[x, _]: [f32; 2]| (x > -5.0).then_some(0.0);
        ed.copy_half(&east_of(1.0, false), &ground).unwrap();
        assert_eq!(ed.scenario().unwrap().block(BlockKind::Weapons).len(), 1);
        assert_eq!(place(&ed, BlockKind::Weapons, 0), [10.0, 11.0, 12.0]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_teleporter_and_a_hill_on_one_half_are_others_on_the_other() {
        let (dir, mut ed) = open("numbers");
        let mut add = |x: f32, ty: i64, identifier: i64| {
            let entry = ed.scenario().unwrap().new_entry(FLAGS, Some(0), Some([x, 5.0, 0.0])).unwrap();
            let i = ed.scenario().unwrap().block(FLAGS).len();
            ed.apply(Command::add(FLAGS, entry)).unwrap();
            ed.apply(Command::set(FLAGS, i, "type", Value::Int(ty))).unwrap();
            ed.apply(Command::set(FLAGS, i, "identifier", Value::Int(identifier))).unwrap();
        };
        // A teleporter and hill 1 east, hill 2 west, territory 0 on both.
        for (x, ty, identifier) in [(4.0, 7, 0), (6.0, 8, 0), (8.0, 11, 0), (-8.0, 12, 0), (5.0, 10, 0), (-5.0, 10, 0)] {
            add(x, ty, identifier);
        }
        ed.copy_half(&east_of(0.0, true), &|_| None).unwrap();
        let s = ed.scenario().unwrap();
        let mut west: Vec<(i64, i64)> = (0..s.block(FLAGS).len())
            .filter(|&i| place(&ed, FLAGS, i)[0] < 0.0)
            .map(|i| (int(&ed, FLAGS, i, "type"), int(&ed, FLAGS, i, "identifier")))
            .filter(|flag| flag.0 != 2)
            .collect();
        west.sort_unstable();
        assert_eq!(west, [(7, 1), (8, 1), (10, 0), (12, 0)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_lap_goes_on_where_the_kept_half_ends() {
        let (dir, mut ed) = open("lap");
        ed.apply(Command::set(FLAGS, 0, "type", Value::Int(CHECKPOINT))).unwrap();
        ed.apply(Command::set(FLAGS, 0, "team", Value::Int(0))).unwrap();
        let entry = ed.scenario().unwrap().new_entry(FLAGS, Some(0), Some([5.0, 9.0, 0.0])).unwrap();
        ed.apply(Command::add(FLAGS, entry)).unwrap();
        ed.apply(Command::set(FLAGS, 1, "team", Value::Int(1))).unwrap();
        let laps = |ed: &Session| (0..4).map(|i| int(ed, FLAGS, i, "team")).collect::<Vec<_>>();
        ed.copy_half(&east_of(0.0, true), &|_| None).unwrap();
        assert_eq!(laps(&ed), [0, 1, 2, 3]);
        assert!(ed.undo());
        ed.copy_half(&east_of(0.0, false), &|_| None).unwrap();
        assert_eq!(laps(&ed), [0, 1, 3, 2]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
