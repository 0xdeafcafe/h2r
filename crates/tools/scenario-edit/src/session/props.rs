//! The Properties panel's commands on the selection
//! (docs/apps/studio/editor-scenario.md, "Properties"): snap to the ground
//! below and turn to face a point. Each is one undo step over every
//! selected placement. [`Session::carry`] is the ground's own
//! (docs/apps/studio/ground.md): it takes along whatever stands on it.
use super::*;
use crate::edit::Op;

/// How far above a placement the ground ray starts, in world units: a
/// placement sunk a little into the floor still finds that floor (the
/// viewport's `placing::DROP_LIFT`).
pub const GROUND_LIFT: f32 = 0.5;

/// How far over the ground, and how far sunk in it, a placement still stands
/// on it: a flag's 0.05, and a crate placed by its middle.
const STANDS: std::ops::RangeInclusive<f32> = -0.25..=1.0;

/// What a step of [`Session::carry`] is called.
pub const CARRIED: &str = "stand on the ground";

/// The height of some ground at a place; `None` where there is none.
pub type Heights<'a> = dyn Fn([f32; 2]) -> Option<f32> + 'a;

/// A placement by its block, its index and the field of its place, where it
/// is, and the height of the ground it stands on.
type Standing = (BlockKind, usize, &'static str, Vec3, f32);

impl Session {
    /// Put every netgame flag the game leaves out in play
    /// ([`Scenario::left_out_flags`](crate::Scenario::left_out_flags)), as
    /// one undo step. Returns the flags, by index: none, and no step, when
    /// every flag is in play.
    pub fn fix_left_out_flags(&mut self) -> Result<Vec<usize>> {
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        let flags = s.left_out_flags();
        let ops = s.left_out_flag_fixes();
        if !ops.is_empty() {
            self.apply(Command {
                label: format!("put {} netgame flags in play", flags.len()),
                ops,
                merge: None,
            })?;
        }
        Ok(flags)
    }

    /// The first level surface straight below `at` (from
    /// [`GROUND_LIFT`] above it), or `None` over nothing.
    pub fn ground_below(&self, at: Vec3) -> Option<Vec3> {
        let ray = Ray {
            origin: [at[0], at[1], at[2] + GROUND_LIFT],
            dir: [0.0, 0.0, -1.0],
        };
        self.surface_hit(&ray)
    }

    /// The first level surface straight below `at` and the way it faces.
    pub fn ground_hit_below(&self, at: Vec3) -> Option<(Vec3, Vec3)> {
        let ray = Ray {
            origin: [at[0], at[1], at[2] + GROUND_LIFT],
            dir: [0.0, 0.0, -1.0],
        };
        geometry::surface_with_normal(self.world().0, &ray)
    }

    /// The ground `at` is under: the first level surface straight above it,
    /// when that one faces up, away from `at`. `None` under a ceiling, whose
    /// face is down, and under the sky.
    pub fn ground_over(&self, at: Vec3) -> Option<Vec3> {
        let ray = Ray { origin: at, dir: [0.0, 0.0, 1.0] };
        let hits = self.world().0.iter().filter_map(|t| Some((ray.triangle(&t.p)?, t.n[2] > 0.0)));
        let (far, up) = hits.min_by(|a, b| a.0.total_cmp(&b.0))?;
        up.then(|| [at[0], at[1], at[2] + far])
    }

    /// Put every selected placement on the ground below it, as one undo
    /// step; with `align`, a placement with a full rotation also tilts
    /// (pitch and roll, the yaw stays) to the surface's normal, upright
    /// on a wall or ceiling. Returns the placements moved with their new
    /// positions; refused when none has ground below it (or nothing is
    /// selected).
    pub fn snap_to_ground(&mut self, align: bool) -> Result<Vec<(BlockKind, usize, Vec3)>> {
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        let mut ops = Vec::new();
        let mut moved = Vec::new();
        for (kind, index) in self.selection() {
            let def = crate::layout::block(kind);
            let Some(f) = def.role(Role::Position) else {
                continue;
            };
            let Some(at) = s.get(kind, index, f.name).ok().and_then(Value::as_vec3) else {
                continue;
            };
            let Some((ground, normal)) = self.ground_hit_below(at) else {
                continue;
            };
            if (ground[2] - at[2]).abs() > 1e-5 {
                ops.push(set_op(kind, index, f.name, Value::Vec3(ground)));
            }
            if align
                && let Some(r) = def.role(Role::Rotation)
                && let Some(mut ypr) = s.get(kind, index, r.name).ok().and_then(Value::as_vec3)
            {
                let tilt = geometry::tilt_to_normal(ypr[0], normal).unwrap_or([0.0; 2]);
                if (ypr[1], ypr[2]) != (tilt[0], tilt[1]) {
                    ypr[1] = tilt[0];
                    ypr[2] = tilt[1];
                    ops.push(set_op(kind, index, r.name, Value::Vec3(ypr)));
                }
            }
            moved.push((kind, index, ground));
        }
        if moved.is_empty() {
            return Err(Error::Refused("no selected placement has ground below it"));
        }
        if !ops.is_empty() {
            self.apply(Command {
                label: "snap to ground".into(),
                ops,
                merge: None,
            })?;
        }
        Ok(moved)
    }

    /// The ground went from `was` to `now`: everything that stood on it goes
    /// up or down with it and is as far over it as before, in one undo step.
    /// What stands on something else there (a floor over the ground) stays.
    /// Steps with one `merge` key ([`Self::new_key`]) in a row are one.
    /// Returns how many moved.
    pub fn carry(&mut self, was: &Heights, now: &Heights, merge: Option<u64>) -> Result<usize> {
        self.scenario().ok_or(Error::Save("no map is open"))?;
        // How far the ground goes there, where it goes at all.
        let by = |place: [f32; 2], old: f32| now(place).map(|new| new - old).filter(|by| by.abs() >= 1e-4);
        let op = |(kind, index, field, at, old): Standing| {
            let by = by([at[0], at[1]], old).unwrap_or(0.0);
            set_op(kind, index, field, Value::Vec3([at[0], at[1], at[2] + by]))
        };
        let ops: Vec<Op> = self.stands_on(was, &|place, old| by(place, old).is_some()).into_iter().map(op).collect();
        let moved = ops.len();
        if moved > 0 {
            self.apply(Command { label: CARRIED.into(), ops, merge })?;
        }
        Ok(moved)
    }

    /// How many placements stand on ground of these heights.
    pub fn standing(&self, ground: &Heights) -> usize {
        self.stands_on(ground, &|_, _| true).len()
    }

    /// The placements that stand on `ground` where `asked` says so of a place
    /// and the height there. One on a floor over the ground is on the floor.
    fn stands_on(&self, ground: &Heights, asked: &dyn Fn([f32; 2], f32) -> bool) -> Vec<Standing> {
        let Some(s) = self.scenario() else { return Vec::new() };
        let mut out = Vec::new();
        for def in crate::layout::BLOCKS {
            let Some(f) = def.role(Role::Position) else { continue };
            for index in 0..s.block(def.kind).len() {
                let Some(at) = s.get(def.kind, index, f.name).ok().and_then(Value::as_vec3) else { continue };
                let place = [at[0], at[1]];
                let Some(z) = ground(place).filter(|z| STANDS.contains(&(at[2] - z)) && asked(place, *z)) else { continue };
                let between = |over: f32| over > z + 0.1 && over <= at[2] + 0.02;
                if !self.ground_below(at).is_some_and(|hit| between(hit[2])) {
                    out.push((def.kind, index, f.name, at, z));
                }
            }
        }
        out
    }

    /// Turn every selected placement to face `point` on the level's plane
    /// (its yaw; pitch and roll stay), as one undo step. Returns how many
    /// turned; a placement standing on the point, or one with no facing,
    /// is left as it is.
    pub fn face_point(&mut self, point: Vec3) -> Result<usize> {
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        let mut ops: Vec<Op> = Vec::new();
        for (kind, index) in self.selection() {
            let def = crate::layout::block(kind);
            let Some(at) = def
                .role(Role::Position)
                .and_then(|f| s.get(kind, index, f.name).ok())
                .and_then(Value::as_vec3)
            else {
                continue;
            };
            let Some(yaw) = yaw_towards(at, point) else {
                continue;
            };
            if let Some(f) = def.role(Role::Rotation) {
                let Some(mut ypr) = s.get(kind, index, f.name).ok().and_then(Value::as_vec3) else {
                    continue;
                };
                ypr[0] = yaw;
                ops.push(set_op(kind, index, f.name, Value::Vec3(ypr)));
            } else if let Some(f) = def.role(Role::Facing) {
                ops.push(set_op(kind, index, f.name, Value::Float(yaw)));
            }
        }
        let n = ops.len();
        if n == 0 {
            return Err(Error::Refused("no selected placement can turn to face the point"));
        }
        self.apply(Command {
            label: "face point".into(),
            ops,
            merge: None,
        })?;
        Ok(n)
    }
}

/// The yaw, radians counter-clockwise from +x, that looks from `from`
/// to `to` across the level's plane; `None` when `to` is straight above
/// or below.
pub fn yaw_towards(from: Vec3, to: Vec3) -> Option<f32> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    (dx.hypot(dy) > 1e-4).then(|| dy.atan2(dx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::fixture;

    fn open(tag: &str) -> (std::path::PathBuf, Session) {
        let dir = std::env::temp_dir().join(format!("scenario-edit-props-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        (dir, ed)
    }

    fn floor(z: f32) -> Vec<Tri> {
        let c = |x: f32, y: f32| [x, y, z];
        let n = [0.0, 0.0, 1.0];
        vec![
            Tri { p: [c(-100.0, -100.0), c(100.0, -100.0), c(100.0, 100.0)], n },
            Tri { p: [c(-100.0, -100.0), c(100.0, 100.0), c(-100.0, 100.0)], n },
        ]
    }

    fn position(ed: &Session, (kind, index): (BlockKind, usize)) -> Vec3 {
        ed.scenario().unwrap().get(kind, index, "position").unwrap().as_vec3().unwrap()
    }

    #[test]
    fn snapping_drops_the_selection_onto_the_floor_in_one_undo_step() {
        let (dir, mut ed) = open("ground");
        ed.set_world_for_tests(floor(-20.0));
        let (w0, w1) = ((BlockKind::Weapons, 0), (BlockKind::Weapons, 1));
        ed.select_many(vec![w0, w1]);
        let before = [position(&ed, w0), position(&ed, w1)];
        let moved = ed.snap_to_ground(false).unwrap();
        assert_eq!(moved.len(), 2);
        for (entry, was) in [w0, w1].into_iter().zip(before) {
            let now = position(&ed, entry);
            assert_eq!([now[0], now[1]], [was[0], was[1]], "only the height changes");
            assert!((now[2] + 20.0).abs() < 1e-4, "{now:?}");
        }
        assert!(ed.undo());
        assert_eq!([position(&ed, w0), position(&ed, w1)], before, "one step");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn snapping_with_no_ground_below_is_refused_and_changes_nothing() {
        let (dir, mut ed) = open("no-ground");
        // The floor is above every placement: the ray down misses it.
        ed.set_world_for_tests(floor(500.0));
        ed.select(Some((BlockKind::Weapons, 0)));
        let before = position(&ed, (BlockKind::Weapons, 0));
        assert!(ed.snap_to_ground(false).is_err());
        assert_eq!(position(&ed, (BlockKind::Weapons, 0)), before);
        assert!(!ed.can_undo());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_ground_over_a_point_is_a_floor_seen_from_beneath() {
        let (dir, mut ed) = open("over");
        // A cellar under the ground, as a base has: a point between the two has
        // a floor below it, and is in the hill all the same.
        ed.set_world_for_tests([floor(-20.0), floor(4.0)].concat());
        let over = |ed: &Session, z: f32| ed.ground_over([1.0, 2.0, z]).map(|at| at[2]);
        assert_eq!(over(&ed, 1.0), Some(4.0));
        assert_eq!(over(&ed, 5.0), None, "the sky");
        // A ceiling over the floor faces down: a room, not a hill.
        let ceiling = floor(3.0).into_iter().map(|t| Tri { n: [0.0, 0.0, -1.0], ..t });
        ed.set_world_for_tests([floor(-20.0), ceiling.collect(), floor(4.0)].concat());
        assert_eq!(over(&ed, 1.0), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_stands_on_the_ground_goes_with_it_and_what_does_not_stays() {
        let (dir, mut ed) = open("carry");
        let (on, off) = ((BlockKind::Weapons, 0), (BlockKind::Weapons, 1));
        let (a, b) = (position(&ed, on), position(&ed, off));
        // The first stands 0.3 over the old ground, the second 5 over it.
        let near = |p: [f32; 2], q: Vec3| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-3;
        let was = move |p: [f32; 2]| Some(if near(p, a) { a[2] - 0.3 } else { b[2] - 5.0 });
        let up = move |p: [f32; 2]| was(p).map(|z| z + 4.0);
        ed.set_world_for_tests(floor(-500.0));
        let key = Some(ed.new_key());
        ed.carry(&was, &up, key).unwrap();
        assert!((position(&ed, on)[2] - (a[2] + 4.0)).abs() < 1e-4);
        assert_eq!(position(&ed, off), b, "it hung in the air");
        // The ground goes on to rise: the same undo step.
        let more = move |p: [f32; 2]| up(p).map(|z| z + 1.0);
        ed.carry(&up, &more, key).unwrap();
        assert!((position(&ed, on)[2] - (a[2] + 5.0)).abs() < 1e-4);
        assert!(ed.undo());
        assert_eq!(position(&ed, on), a, "one step");
        // On a floor of its own over the ground it stays.
        ed.set_world_for_tests(floor(a[2] - 0.05));
        ed.carry(&was, &up, None).unwrap();
        assert_eq!(position(&ed, on), a);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn facing_a_point_turns_a_flag_and_the_yaw_of_an_object() {
        let (dir, mut ed) = open("face");
        let flag = (BlockKind::NetgameFlags, 0);
        let weapon = (BlockKind::Weapons, 0);
        ed.select_many(vec![flag, weapon]);
        let target = [100.0, 3.0, 0.0];
        assert_eq!(ed.face_point(target).unwrap(), 2);
        let s = ed.scenario().unwrap();
        let facing = s.get(flag.0, flag.1, "facing").unwrap().as_f32().unwrap();
        let at = position(&ed, flag);
        assert!((facing - yaw_towards(at, target).unwrap()).abs() < 1e-5);
        let ypr = s.get(weapon.0, weapon.1, "rotation").unwrap().as_vec3().unwrap();
        let at = position(&ed, weapon);
        assert!((ypr[0] - yaw_towards(at, target).unwrap()).abs() < 1e-5);
        assert_eq!([ypr[1], ypr[2]], [0.0, 0.0], "pitch and roll stay");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn yaw_points_counter_clockwise_from_x() {
        let o = [0.0; 3];
        assert_eq!(yaw_towards(o, [1.0, 0.0, 0.0]), Some(0.0));
        assert!((yaw_towards(o, [0.0, 1.0, 0.0]).unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(yaw_towards(o, [0.0, 0.0, 5.0]), None);
    }
}
