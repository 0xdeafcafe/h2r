//! Sliding the selection along the ground
//! (docs/apps/studio/editor-scenario.md, "Move along the ground"): while
//! the pointer drags, each selected placement keeps its height above the
//! surface under it and follows the surface under the pointer (the level
//! and the other placements' boxes, never the selection's own), so a drag
//! over a slope or a step rides it. Every step of a drag is one undo
//! step, as a gizmo drag is.
use super::*;
use crate::edit::Op;

/// How a slide treats the surface: tilt to it, and round to the grid or
/// the angle step (the toolbar's snaps).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct SlideOpts {
    /// Pitch and roll follow the surface's normal (a placement with a
    /// full rotation; a wall or ceiling leaves it upright).
    pub align: bool,
    /// Round the pointer's x and y to this step.
    pub grid: Option<f32>,
    /// Round an aligned tilt to this step, in degrees.
    pub angle: Option<f32>,
}

/// One selected placement's height above the surface under it when the
/// drag began (0 over nothing).
pub type SlideOffsets = Vec<(BlockKind, usize, f32)>;

/// A surface the pointer found: where, and which way it faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideHit {
    pub point: Vec3,
    pub normal: Vec3,
}

/// Where `ray` first enters the box `local` of `marker`, and the way the
/// face it enters faces in the world; `None` when it misses (or starts
/// inside).
pub fn ray_marker_box(ray: &Ray, marker: &Marker, local: &Bounds) -> Option<(f32, Vec3)> {
    let s = marker.scale.max(1e-6);
    let project = |v: Vec3| marker.axes.map(|a| geometry::dot(v, a));
    let o = geometry::scale(project(geometry::sub(ray.origin, marker.position)), s.recip());
    let d = project(ray.dir);
    let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
    let mut face = (0usize, 1.0f32);
    for k in 0..3 {
        if d[k].abs() < 1e-9 {
            if o[k] < local.min[k] || o[k] > local.max[k] {
                return None;
            }
            continue;
        }
        let (mut t0, mut t1) = ((local.min[k] - o[k]) / d[k], (local.max[k] - o[k]) / d[k]);
        // The face a ray entering from below the min meets faces -axis.
        let mut sign = -1.0;
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
            sign = 1.0;
        }
        if t0 > near {
            near = t0;
            face = (k, sign);
        }
        far = far.min(t1);
        if near > far {
            return None;
        }
    }
    if near < 0.0 {
        return None;
    }
    let local_normal: Vec3 = std::array::from_fn(|k| if k == face.0 { face.1 } else { 0.0 });
    let normal = (0..3).fold([0.0; 3], |acc, k| {
        geometry::add(acc, geometry::scale(marker.axes[k], local_normal[k]))
    });
    // The local direction is not rescaled, so the local distance is the
    // world distance over the scale.
    Some((near * s, geometry::normalize(normal)))
}

impl Session {
    /// The first surface `ray` meets: the level's, or a placement's box
    /// that is not in `skip`.
    pub fn slide_hit(&self, ray: &Ray, skip: &[(BlockKind, usize)]) -> Option<SlideHit> {
        let mut best = geometry::surface_with_normal(self.world().0, ray).map(|(point, normal)| {
            let d = geometry::sub(point, ray.origin);
            (geometry::dot(d, ray.dir) / geometry::dot(ray.dir, ray.dir).max(1e-12), point, normal)
        });
        for m in self.markers() {
            if skip.contains(&(m.block, m.index)) {
                continue;
            }
            let Some(bounds) = self.placement_bounds(m) else {
                continue;
            };
            if let Some((t, normal)) = ray_marker_box(ray, m, &bounds)
                && best.is_none_or(|(b, _, _)| t < b)
            {
                let point = geometry::add(ray.origin, geometry::scale(ray.dir, t));
                best = Some((t, point, normal));
            }
        }
        best.map(|(_, point, normal)| SlideHit { point, normal })
    }

    /// The surface straight below `at` (from [`GROUND_LIFT`] above it)
    /// for a slide: the level or a placement outside the selection.
    pub fn slide_below(&self, at: Vec3) -> Option<SlideHit> {
        let ray = Ray { origin: [at[0], at[1], at[2] + GROUND_LIFT], dir: [0.0, 0.0, -1.0] };
        self.slide_hit(&ray, &self.selection())
    }

    /// Each selected placement's height above the surface under it, to
    /// keep through a slide.
    pub fn slide_offsets(&self) -> SlideOffsets {
        let Some(s) = self.scenario() else {
            return Vec::new();
        };
        self.selection()
            .into_iter()
            .filter_map(|(kind, index)| {
                let f = crate::layout::block(kind).role(Role::Position)?;
                let at = s.get(kind, index, f.name).ok()?.as_vec3()?;
                let up = self.slide_below(at).map_or(0.0, |g| (at[2] - g.point[2]).max(0.0));
                Some((kind, index, up))
            })
            .collect()
    }

    /// Slide the selection so its primary stands over the pointer's
    /// `ray`: the primary's x and y go to the surface point (less `grab`,
    /// where on the object the drag took hold), the rest of the
    /// selection moves by the same x and y and each rests on the surface
    /// below it, every one at its `offsets` height. Edits merge into the
    /// gesture, so a drag is one undo step ([`Self::end_gesture`] ends
    /// it). Returns the primary's new position; `None` when the ray meets
    /// nothing (nothing moves).
    pub fn slide_selection(
        &mut self,
        ray: &Ray,
        grab: [f32; 2],
        offsets: &SlideOffsets,
        opts: SlideOpts,
    ) -> Result<Option<Vec3>> {
        let selection = self.selection();
        let Some(&primary) = selection.first() else {
            return Err(Error::Refused("nothing is selected"));
        };
        let Some(mut hit) = self.slide_hit(ray, &selection) else {
            return Ok(None);
        };
        let target = [hit.point[0] - grab[0], hit.point[1] - grab[1]];
        let target = match opts.grid {
            Some(step) if step > 0.0 => [(target[0] / step).round() * step, (target[1] / step).round() * step],
            _ => target,
        };
        if target != [hit.point[0] - grab[0], hit.point[1] - grab[1]] {
            // Rounded off the pointer's ray: take the surface under the
            // rounded spot, from just over where the pointer met it.
            let down = Ray { origin: [target[0], target[1], hit.point[2] + GROUND_LIFT], dir: [0.0, 0.0, -1.0] };
            if let Some(h) = self.slide_hit(&down, &selection) {
                hit = h;
            } else {
                hit.point = [target[0], target[1], hit.point[2]];
            }
        } else {
            hit.point = [target[0], target[1], hit.point[2]];
        }
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        let read = |kind: BlockKind, index: usize| -> Option<Vec3> {
            let f = crate::layout::block(kind).role(Role::Position)?;
            s.get(kind, index, f.name).ok()?.as_vec3()
        };
        let height = |kind: BlockKind, index: usize| {
            offsets.iter().find(|o| o.0 == kind && o.1 == index).map_or(0.0, |o| o.2)
        };
        let Some(old) = read(primary.0, primary.1) else {
            return Err(Error::Refused("the selection has no position"));
        };
        let new = [hit.point[0], hit.point[1], hit.point[2] + height(primary.0, primary.1)];
        let rise = new[2] - old[2];
        let mut ops: Vec<Op> = Vec::new();
        let mut put = |kind: BlockKind, index: usize, at: Vec3, normal: Vec3| {
            let def = crate::layout::block(kind);
            if let Some(f) = def.role(Role::Position)
                && read(kind, index).is_none_or(|p| p != at)
            {
                ops.push(set_op(kind, index, f.name, Value::Vec3(at)));
            }
            if opts.align
                && let Some(f) = def.role(Role::Rotation)
                && let Some(mut ypr) = s.get(kind, index, f.name).ok().and_then(Value::as_vec3)
            {
                let mut tilt = geometry::tilt_to_normal(ypr[0], normal).unwrap_or([0.0; 2]);
                if let Some(step) = opts.angle.filter(|a| *a > 0.0) {
                    let r = step.to_radians();
                    tilt = tilt.map(|a| (a / r).round() * r);
                }
                if (ypr[1], ypr[2]) != (tilt[0], tilt[1]) {
                    ypr[1] = tilt[0];
                    ypr[2] = tilt[1];
                    ops.push(set_op(kind, index, f.name, Value::Vec3(ypr)));
                }
            }
        };
        put(primary.0, primary.1, new, hit.normal);
        for &(kind, index) in &selection[1..] {
            let Some(p) = read(kind, index) else { continue };
            let (x, y) = (p[0] + new[0] - old[0], p[1] + new[1] - old[1]);
            // Rest on what is below, from where the rise would put it.
            let from = [x, y, p[2] + rise];
            let (z, normal) = match self.slide_below(from) {
                Some(g) => (g.point[2] + height(kind, index), g.normal),
                None => (from[2], [0.0, 0.0, 1.0]),
            };
            put(kind, index, [x, y, z], normal);
        }
        if ops.is_empty() {
            return Ok(Some(new));
        }
        self.begin_gesture();
        let key = self.gesture.expect("just begun");
        self.apply(Command { label: "slide".into(), ops, merge: Some(key) })?;
        Ok(Some(new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::fixture;

    fn open(tag: &str) -> (std::path::PathBuf, Session) {
        let dir = std::env::temp_dir().join(format!("scenario-edit-slide-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        (dir, ed)
    }

    fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> Vec<Tri> {
        let n = geometry::normalize(geometry::cross(geometry::sub(b, a), geometry::sub(c, a)));
        let n = if n[2] < 0.0 { geometry::scale(n, -1.0) } else { n };
        vec![Tri { p: [a, b, c], n }, Tri { p: [a, c, d], n }]
    }

    /// z = x / 2 - 1000 over the whole level.
    fn slope() -> Vec<Tri> {
        quad(
            [-1000.0, -1000.0, -1500.0],
            [1000.0, -1000.0, -500.0],
            [1000.0, 1000.0, -500.0],
            [-1000.0, 1000.0, -1500.0],
        )
    }

    /// A floor at z = -100 with a plate 3 higher from x = 20.
    fn step() -> Vec<Tri> {
        let mut t = quad([-1000.0, -1000.0, -100.0], [1000.0, -1000.0, -100.0], [1000.0, 1000.0, -100.0], [-1000.0, 1000.0, -100.0]);
        t.extend(quad([20.0, -1000.0, -97.0], [1000.0, -1000.0, -97.0], [1000.0, 1000.0, -97.0], [20.0, 1000.0, -97.0]));
        t
    }

    fn down(x: f32, y: f32) -> Ray {
        Ray { origin: [x, y, 500.0], dir: [0.0, 0.0, -1.0] }
    }

    fn position(ed: &Session, (kind, index): (BlockKind, usize)) -> Vec3 {
        ed.scenario().unwrap().get(kind, index, "position").unwrap().as_vec3().unwrap()
    }

    fn ypr(ed: &Session, (kind, index): (BlockKind, usize)) -> Vec3 {
        ed.scenario().unwrap().get(kind, index, "rotation").unwrap().as_vec3().unwrap()
    }

    #[test]
    fn a_slide_follows_a_slope_keeping_its_height_in_one_undo_step() {
        let (dir, mut ed) = open("slope");
        ed.set_world_for_tests(slope());
        let w = (BlockKind::Weapons, 0);
        ed.select(Some(w));
        let before = position(&ed, w);
        let offsets = ed.slide_offsets();
        let up = offsets[0].2;
        assert!(up > 0.0, "{offsets:?}");
        for x in [0.0, 10.0, 25.0, 40.0] {
            let at = ed.slide_selection(&down(x, 3.0), [0.0; 2], &offsets, SlideOpts::default()).unwrap().unwrap();
            assert_eq!(position(&ed, w), at);
            assert!((at[2] - (x / 2.0 - 1000.0 + up)).abs() < 1e-3, "{x}: {at:?}");
        }
        ed.end_gesture();
        assert!(ed.undo());
        assert_eq!(position(&ed, w), before, "the whole drag is one step");
        assert!(!ed.can_undo() || ed.undo(), "nothing else was recorded before it");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_slide_steps_up_and_down_a_ledge_without_sinking() {
        let (dir, mut ed) = open("step");
        ed.set_world_for_tests(step());
        let w = (BlockKind::Weapons, 0);
        ed.select(Some(w));
        let offsets = ed.slide_offsets();
        let up = offsets[0].2;
        for (x, floor) in [(10.0, -100.0), (30.0, -97.0), (19.9, -100.0), (60.0, -97.0)] {
            let at = ed.slide_selection(&down(x, 0.0), [0.0; 2], &offsets, SlideOpts::default()).unwrap().unwrap();
            assert!((at[2] - (floor + up)).abs() < 1e-4, "{x}: {at:?}");
            assert!(at[2] >= floor + up - 1e-4, "never below the surface");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_slide_tilts_to_the_surface_only_when_asked_and_rounds_to_the_grid() {
        let (dir, mut ed) = open("align");
        ed.set_world_for_tests(slope());
        let w = (BlockKind::Weapons, 0);
        ed.select(Some(w));
        let offsets = ed.slide_offsets();
        let flat = ypr(&ed, w);
        ed.slide_selection(&down(10.0, 0.0), [0.0; 2], &offsets, SlideOpts::default()).unwrap();
        assert_eq!(ypr(&ed, w), flat, "not tilted unless asked");
        let opts = SlideOpts { align: true, grid: Some(0.5), angle: None };
        let at = ed.slide_selection(&down(10.13, 0.31), [0.0; 2], &offsets, opts).unwrap().unwrap();
        assert_eq!([at[0], at[1]], [10.0, 0.5], "rounded to the grid");
        let now = ypr(&ed, w);
        assert_eq!(now[0], flat[0], "the yaw stays");
        // The slope rises 0.5 a unit along x: 26.6 degrees.
        assert!((now[1].abs().max(now[2].abs()).to_degrees() - 26.565).abs() < 0.1, "{now:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_slide_rides_over_another_placement_but_never_its_own_selection() {
        let (dir, mut ed) = open("others");
        ed.set_world_for_tests(step());
        let a = (BlockKind::Weapons, 0);
        ed.select(Some(a));
        // The ray down onto the selection's own spot meets the floor, not
        // its own box.
        let own = position(&ed, a);
        let hit = ed.slide_hit(&down(own[0], own[1]), &ed.selection()).unwrap();
        assert_eq!(hit.point[2], if own[0] > 20.0 { -97.0 } else { -100.0 });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_ray_meets_the_top_of_a_marker_box() {
        let marker = Marker {
            block: BlockKind::Weapons,
            index: 0,
            position: [10.0, 0.0, 0.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale: 2.0,
            object: None,
        };
        let local = Bounds { min: [-1.0, -1.0, 0.0], max: [1.0, 1.0, 1.0] };
        let (t, n) = ray_marker_box(&down(10.5, 0.5), &marker, &local).unwrap();
        // The top is 1 * scale 2 above the marker: 498 below the ray's start.
        assert!((t - 498.0).abs() < 1e-3, "{t}");
        assert_eq!(n, [0.0, 0.0, 1.0]);
        assert!(ray_marker_box(&down(15.0, 0.0), &marker, &local).is_none());
    }
}
