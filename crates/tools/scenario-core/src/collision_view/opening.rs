//! The opaque prefix of the collision classifier's grid serves the opening
//! view. Glass joins it only after the view is chosen.
use super::{Grid, Ray, Tri, Vec3, add, scale, sub};
use crate::geometry::Camera;

pub struct RenderIndex {
    pub(super) grid: Grid,
    pub(super) leaves: Vec<tags::collision::StructureLeaves>,
    spent: [usize; 3],
}

impl RenderIndex {
    pub fn new(world: &[Tri], leaves: Vec<tags::collision::StructureLeaves>) -> Self {
        Self { grid: Grid::new(world, 4.0), leaves, spent: [0; 3] }
    }

    /// A saved camera can arrive with the document just after the shape.
    /// It spends the rest of the same allowance.
    pub fn pick(&mut self, world: &[Tri], views: impl IntoIterator<Item = Camera>) -> Option<Camera> {
        let mut probes = Opening::new(self, world);
        let picked = views.into_iter().find(|camera| probes.sees_level(camera));
        self.spent = [probes.rays, probes.tests, probes.visits];
        picked
    }

    /// Last resort for a broken map or a structure without any usable
    /// starts. The eye is above even the highest part of the shell.
    pub fn overview(&self, aspect: f32) -> Camera {
        let mut camera = Camera::fit_view(&self.grid.bounds, aspect, 0.8, 1.15, [0.9; 2]);
        let rise = self.grid.bounds.max[2] - camera.target[2] + 2.0;
        camera.distance = camera.distance.max(rise / camera.pitch.sin());
        camera
    }
}

const RAYS: usize = 48;
const TESTS: usize = 32_768;
const VISITS: usize = 131_072;

/// One allowance for the entire search, including rejected candidates.
/// A dense bucket or many coincident faces may exhaust it. An unfinished
/// probe never counts as clear.
struct Opening<'a> {
    index: &'a RenderIndex,
    world: &'a [Tri],
    rays: usize,
    tests: usize,
    visits: usize,
}

impl<'a> Opening<'a> {
    pub fn new(index: &'a RenderIndex, world: &'a [Tri]) -> Self {
        let [rays, tests, visits] = index.spent;
        Self { index, world, rays, tests, visits }
    }

    fn trace(&mut self, ray: Ray, length: f32) -> Result<Option<f32>, ()> {
        if self.rays == RAYS { return Err(()); }
        self.rays += 1;
        let grid = &self.index.grid;
        let end = add(ray.origin, scale(ray.dir, length));
        let (lo, hi) = grid.span(&[ray.origin, end], 0.0001);
        let mut closest = None;
        let mut test = |&i: &u32| {
            if self.visits == VISITS { return Err(()); }
            self.visits += 1;
            let t = &self.world[i as usize];
            // The common case is a short ray in a cell with many faces.
            // Cull faces outside the segment's box before the exact test.
            for k in 0..3 {
                let a = ray.origin[k].min(end[k]) - 0.0001;
                let b = ray.origin[k].max(end[k]) + 0.0001;
                if t.p.iter().all(|p| p[k] < a) || t.p.iter().all(|p| p[k] > b) {
                    return Ok(());
                }
            }
            if self.tests == TESTS { return Err(()); }
            self.tests += 1;
            if let Some(hit) = ray.triangle(&t.p)
                && hit <= closest.unwrap_or(length)
            {
                closest = Some(hit);
            }
            Ok(())
        };
        grid.large.iter().try_for_each(&mut test)?;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if let Some(cell) = grid.cells.get(&[x, y, z]) {
                        cell.iter().try_for_each(&mut test)?;
                    }
                }
            }
        }
        Ok(closest)
    }

    /// A margin round the eye, clear space ahead and real geometry in
    /// the picture. The lower ray also catches a floor under an open sky.
    pub fn sees_level(&mut self, camera: &Camera) -> bool {
        let eye = camera.eye();
        if !eye.into_iter().chain(camera.forward()).all(f32::is_finite) {
            return false;
        }
        if !self.index.leaves.is_empty() && !self.index.leaves.iter().any(|tree| tree.contains(eye)) {
            return false;
        }
        for axis in 0..3 {
            let mut dir = [0.; 3];
            dir[axis] = 1.;
            let across = Ray { origin: sub(eye, scale(dir, 0.12)), dir };
            if self.trace(across, 0.24) != Ok(None) { return false; }
        }
        // A start or walkable sector needs ground. With no leaf data
        // even an authored camera must show that it is above the floor.
        if (camera.exact.is_none() || self.index.leaves.is_empty())
            && !matches!(self.trace(Ray { origin: eye, dir: [0., 0., -1.] }, 12.), Ok(Some(_)))
        {
            return false;
        }
        let Ok(front) = self.trace(camera.ray(0.5, 0.5, 1.), 12.) else { return false };
        if let Some(hit) = front { return hit >= 1.5; }
        matches!(self.trace(camera.ray(0.5, 0.8, 1.), 24.), Ok(Some(hit)) if hit >= 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision_view::tests::room_render;

    #[test]
    fn opening_rejects_a_wall_at_the_eye_a_wall_ahead_and_a_buried_eye() {
        let world = room_render();
        let mut grid = RenderIndex::new(&world, vec![]);
        let view = |eye| {
            let mut camera = Camera { distance: 1., yaw: 0., pitch: 0., ..Camera::default() };
            camera.target = add(eye, camera.forward());
            camera
        };
        let good = view([5., 5., 0.6]);
        let bad = [[0.04, 5., 0.6], [1., 5., 0.6], [5., 5., -0.5]].map(view);
        assert_eq!(grid.pick(&world, bad.into_iter().chain([good])), Some(good));
        assert!(grid.pick(&world, bad).is_none());
    }

    #[test]
    fn opening_probes_are_bounded_even_for_coincident_faces() {
        let mut camera = Camera { distance: 1., yaw: 0., pitch: 0.2, ..Camera::default() };
        camera.target = add([5., 5., 0.6], camera.forward());
        for copies in [1, 100, 40_000] {
            let world = room_render().repeat(copies);
            let grid = RenderIndex::new(&world, vec![]);
            let mut p = Opening::new(&grid, &world);
            let clear = p.sees_level(&camera);
            if copies == 1 { assert!(clear); }
            if copies == 40_000 { assert!(!clear); }
            for _ in 0..100 { assert!(!p.sees_level(&Camera { target: [-0.95, 5., 0.5], pitch: 0., ..camera })); }
            assert!(p.rays <= 48 && p.tests <= 32_768 && p.visits <= 131_072);
        }
    }
}
