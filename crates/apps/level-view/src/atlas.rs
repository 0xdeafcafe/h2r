//! Plan view shared by the picker, its captures and the browser. The floor
//! rings decide both the scale of the whole picture and which parts a pixel
//! can select. Keep the masks separate even where floors coincide.

use scenario_edit::collision_view::CollisionSurface;
use scenario_edit::encounters::{audit::zone_bsp, start_position};
use scenario_edit::geometry::{Bounds, Ray, Vec3, add, dot, scale, sub};
use scenario_edit::nav_view::{ON_SECTOR, inside_xy, ring_normal};
use scenario_edit::{BlockKind, Session};

pub const SIDE: usize = 360;
const PAD: f32 = 12.0;
const EYE_HEIGHT: f32 = 0.6;

#[derive(Clone, Debug, Default)]
pub struct Part {
    /// One byte per pixel, 255 on a floor. Row zero is north (+Y).
    pub mask: Vec<u8>,
    pub eye: Vec3,
    pub forward: Vec3,
    /// World Z above which to clip this structure in the plan view.
    pub cut: f32,
}

#[derive(Clone, Debug)]
pub struct Atlas {
    pub parts: Vec<Part>,
    pub centre: [f32; 2],
    /// World width and height including the margin.
    pub span: f32,
}

impl Default for Atlas {
    fn default() -> Self {
        Self { parts: Vec::new(), centre: [0.; 2], span: 1. }
    }
}

type Ring<'a> = &'a [Vec3];

impl Atlas {
    pub fn new(session: &Session) -> Self {
        let n = session.scenario().and_then(|s| s.structure_bsps().ok()).map_or(0, |ids| ids.len());
        let mut floors: Vec<Vec<Ring<'_>>> = vec![vec![]; n];
        let mut walls = vec![Vec::new(); n];
        if let Some(nav) = session.pathfinding() {
            for s in &nav.sectors {
                if s.floor() && valid(&s.ring) && let Some(part) = floors.get_mut(s.bsp) {
                    part.push(&s.ring);
                }
            }
        }
        let collision = session.collision();
        if let Some(level) = collision {
            let needs_ground: Vec<_> = floors.iter().map(Vec::is_empty).collect();
            for s in &level.surfaces {
                if s.bsp >= n || s.ring.len() < 3 { continue; }
                walls[s.bsp].push(s);
                if needs_ground[s.bsp] && s.plane[2] >= std::f32::consts::FRAC_1_SQRT_2 && valid(&s.ring) {
                    floors[s.bsp].push(&s.ring);
                }
            }
        }

        // A recorded structure breaks ties at overlapping starts. Keep
        // spawns in vehicles and high scripted entrances out of the picture.
        let mut starts = vec![None; n];
        let mut offer = |p: Vec3, recorded: Option<usize>| {
            let Some(bsp) = collision.and_then(|c| c.locate(p, recorded)).map(|l| l.bsp).or(recorded) else { return };
            if bsp < n && starts[bsp].is_none() && p.iter().all(|v| v.is_finite())
                && floors[bsp].iter().any(|r| {
                    inside_xy(r, p[0], p[1]) && dot(ring_normal(r), sub(p, r[0])).abs() <= ON_SECTOR
                })
            {
                starts[bsp] = Some(p);
            }
        };
        for m in session.markers().iter().filter(|m| m.block == BlockKind::StartingLocations) {
            let recorded = session.scenario().and_then(|s| s.get(m.block, m.index, "bsp index").ok())
                .and_then(|v| v.as_int()).and_then(|i| usize::try_from(i).ok());
            offer(m.position, recorded);
        }
        if let Some(state) = session.encounters() {
            for squad in &state.now.squads {
                let recorded = usize::try_from(squad.zone()).ok().and_then(|i| state.now.zones.get(i))
                    .and_then(|z| zone_bsp(&z.raw));
                for start in &squad.starts {
                    if start.get(0x10..0x12) == Some(&[255, 255][..]) {
                        offer(start_position(start), recorded);
                    }
                }
            }
        }
        let mut atlas = Self::fit(&floors);
        for (i, rings) in floors.iter().enumerate() {
            let part = atlas.draw(rings, &walls[i], starts[i]);
            atlas.parts.push(part);
        }
        atlas
    }

    fn fit(parts: &[Vec<Ring<'_>>]) -> Self {
        let mut bounds = Bounds::EMPTY;
        for ring in parts.iter().flatten() {
            for &p in *ring { bounds.add(p); }
        }
        if bounds.is_empty() { return Self::default(); }
        let [x, y, _] = bounds.center();
        let [w, h, _] = sub(bounds.max, bounds.min);
        let span = w.max(h).max(0.01) * SIDE as f32 / (SIDE as f32 - 2. * PAD);
        Self { centre: [x, y], span, parts: Vec::with_capacity(parts.len()) }
    }

    /// +X right, +Y up, in pixels from the top left.
    pub fn project(&self, p: Vec3) -> [f32; 2] {
        let k = SIDE as f32 / self.span;
        let mid = SIDE as f32 * 0.5;
        [mid + (p[0] - self.centre[0]) * k, mid - (p[1] - self.centre[1]) * k]
    }

    pub fn hits(&self, xy: [f32; 2]) -> Vec<u16> {
        let Some(pixel) = pixel(xy) else { return Vec::new() };
        self.parts.iter().enumerate()
            .filter(|(_, p)| p.mask.get(pixel).is_some_and(|&a| a != 0))
            .filter_map(|(i, _)| u16::try_from(i).ok()).collect()
    }

    /// A repeat click steps through the stack in scenario order.
    pub fn cycle(&self, xy: [f32; 2], current: Option<u16>) -> Option<u16> {
        let hits = self.hits(xy);
        let first = *hits.first()?;
        Some(hits.windows(2).find(|pair| Some(pair[0]) == current).map_or(first, |pair| pair[1]))
    }

    fn draw(&self, floors: &[Ring<'_>], surfaces: &[&CollisionSurface], start: Option<Vec3>) -> Part {
        let mut mask = vec![0; SIDE * SIDE];
        let mut heights = Vec::with_capacity(floors.len());
        let mut largest = 0.;
        let mut feet = [0.; 3];
        let mut area = 0.;
        for &ring in floors {
            let weight = area_xy(ring);
            let centre = scale(ring.iter().copied().fold([0.; 3], add), 1. / ring.len() as f32);
            area += weight;
            heights.push((centre[2], weight));
            if weight > largest {
                largest = weight;
                feet = interior(ring, centre);
            }
            self.fill(&mut mask, ring);
        }
        // Keep the principal floors while cutting away roofs. Weight by
        // walkable area so a finely tessellated stairway cannot set the cut.
        heights.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut remaining = area * 0.8;
        let mut cut = feet[2];
        for (z, weight) in heights {
            remaining -= weight;
            if remaining <= 0. { cut = z; break; }
        }
        // A whole island narrower than a pixel still owns the pixel
        // containing its standing point, even when it misses the centre.
        if largest > 0. && !mask.contains(&255) && let Some(i) = pixel(self.project(feet)) {
            mask[i] = 255;
        }
        let eye = add(start.unwrap_or(feet), [0., 0., EYE_HEIGHT]);
        let forward = self.long_view(eye, surfaces, &mask);
        Part { mask, eye, forward, cut: cut + EYE_HEIGHT * 1.5 }
    }

    // Test pixel centres against the original ring, including any concavity.
    fn fill(&self, mask: &mut [u8], ring: Ring<'_>) {
        let mut bounds = Bounds::EMPTY;
        for &p in ring { bounds.add(p); }
        let [left, bottom] = self.project(bounds.min);
        let [right, top] = self.project(bounds.max);
        let step = self.span / SIDE as f32;
        let world = |i: usize| (i as f32 + 0.5 - SIDE as f32 * 0.5) * step;
        for y in top as usize..(bottom.ceil() as usize).min(SIDE) {
            let wy = self.centre[1] - world(y);
            for x in left as usize..(right.ceil() as usize).min(SIDE) {
                let index = y * SIDE + x;
                if mask[index] == 0 && inside_xy(ring, self.centre[0] + world(x), wy) {
                    mask[index] = 255;
                }
            }
        }
    }

    fn long_view(&self, eye: Vec3, surfaces: &[&CollisionSurface], mask: &[u8]) -> Vec3 {
        // Only triangles crossing eye height can obscure a horizontal ray.
        let walls: Vec<_> = surfaces.iter()
            .filter(|s| s.ring.iter().any(|p| p[2] <= eye[2]) && s.ring.iter().any(|p| p[2] >= eye[2]))
            .flat_map(|s| s.triangles()).collect();
        let [x, y] = self.project(eye);
        let mut best = 0.;
        let mut forward = [1., 0., 0.];
        for i in 0..48 {
            let (sin, cos) = (i as f32 * std::f32::consts::TAU / 48.).sin_cos();
            let ray = Ray { origin: eye, dir: [cos, sin, 0.] };
            let clear = walls.iter().filter_map(|t| ray.triangle(t)).fold(self.span * 1.5, f32::min);
            // Prefer a long view across the floor to looking off a cliff.
            let mut seen = 0.;
            for step in 1..=(clear * SIDE as f32 / self.span) as usize {
                let d = step as f32;
                let Some(i) = pixel([x + d * cos, y - d * sin]) else { break };
                if mask[i] != 0 { seen += 1.; }
            }
            let score = seen + 0.05 * clear.min(self.span) * SIDE as f32 / self.span;
            if score > best {
                forward = ray.dir;
                best = score;
            }
        }
        forward
    }
}

fn pixel([x, y]: [f32; 2]) -> Option<usize> {
    let in_map = |v| (0.0..SIDE as f32).contains(&v);
    (in_map(x) && in_map(y)).then(|| y as usize * SIDE + x as usize)
}

fn valid(ring: Ring<'_>) -> bool {
    ring.len() >= 3 && ring.iter().flatten().all(|v| v.is_finite()) && area_xy(ring) > 0.
}

fn area_xy(ring: Ring<'_>) -> f32 {
    let p = ring[0];
    ring[1..].windows(2).map(|pair| {
        let [a, b] = [sub(pair[0], p), sub(pair[1], p)];
        a[0] * b[1] - b[0] * a[1]
    }).sum::<f32>().abs() * 0.5
}

fn interior(ring: Ring<'_>, centre: Vec3) -> Vec3 {
    if inside_xy(ring, centre[0], centre[1]) { return centre; }
    // A concave floor's average can be in a gap. Test its ears instead.
    (0..ring.len()).map(|i| {
        let p = add(ring[i], add(ring[(i + 1) % ring.len()], ring[(i + 2) % ring.len()]));
        scale(p, 1. / 3.)
    }).find(|&p| inside_xy(ring, p[0], p[1])).unwrap_or(ring[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::collision_view::SurfaceClass;

    fn atlas(parts: &[Vec<Ring<'_>>]) -> Atlas {
        let mut a = Atlas::fit(parts);
        for floors in parts {
            let part = a.draw(floors, &[], None);
            a.parts.push(part);
        }
        a
    }

    #[test]
    fn only_a_floor_pixel_selects_the_structure() {
        let l = [
            [0., 0., 4.], [8., 0., 4.], [8., 2., 4.],
            [2., 2., 4.], [2., 8., 4.], [0., 8., 4.],
        ];
        let a = atlas(&[vec![&l]]);
        let centre = a.project([4., 4., 4.]);
        assert_eq!(centre, [180., 180.]);
        assert!(a.hits(centre).is_empty());
        assert_eq!(a.cycle(centre, Some(0)), None);
        let north = a.project([1., 7., 4.]);
        assert!(north[0] < centre[0] && north[1] < centre[1]);
        assert_eq!(a.hits(north), [0]);
        assert_eq!(a.cycle(north, Some(0)), Some(0));
        assert!(inside_xy(&l, a.parts[0].eye[0], a.parts[0].eye[1]));
        assert!(a.hits([-0.5, 0.]).is_empty());
        assert!(a.hits([f32::NAN, 1.]).is_empty());
    }

    #[test]
    fn repeated_clicks_step_through_just_the_floors_under_the_pointer() {
        let low = [[0., 0., 0.], [6., 0., 0.], [0., 6., 0.]];
        let high = low.map(|p| add(p, [0., 0., 20.]));
        let away = low.map(|p| add(p, [10., 0., 0.]));
        let a = atlas(&[vec![&low], vec![&away], vec![&high]]);
        let xy = a.project([1., 1., 0.]);
        assert_eq!(a.hits(xy), [0, 2]);
        assert_eq!(a.cycle(xy, None), Some(0));
        assert_eq!(a.cycle(xy, Some(0)), Some(2));
        assert_eq!(a.cycle(xy, Some(2)), Some(0));
        assert_eq!(a.cycle(xy, Some(1)), Some(0));
        assert!(a.parts[0].cut > 0. && a.parts[0].cut < 1.);
        assert!(a.parts[2].cut > 20. && a.parts[2].cut < 21.);
    }

    #[test]
    fn standing_view_looks_down_the_open_end_of_the_corridor() {
        let floor = [[-8., -1., 0.], [8., -1., 0.], [8., 1., 0.], [-8., 1., 0.]];
        let wall = CollisionSurface {
            bsp: 0, surface: 0, instance: None, plane: [-1., 0., 0., -1.],
            flags: 0, breakable: 255, material: 0, class: SurfaceClass::Drawn, covered: 1.,
            ring: vec![[1., -1., 0.], [1., 1., 0.], [1., 1., 2.], [1., -1., 2.]],
        };
        let a = Atlas::fit(&[vec![&floor]]);
        let part = a.draw(&[&floor], &[&wall], Some([0.; 3]));
        assert_eq!(part.eye, [0., 0., EYE_HEIGHT]);
        assert!(part.forward[0] < -0.95);
    }
}
