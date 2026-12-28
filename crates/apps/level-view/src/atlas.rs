//! Plan view shared by the picker, its captures and the browser. The floor
//! rings decide both the scale of the whole picture and which parts a pixel
//! can select. Keep the masks separate even where floors coincide.

use scenario_edit::collision_view::{CollisionSurface, SurfaceClass};
use scenario_edit::encounters::{audit::zone_bsp, start_position};
use scenario_edit::geometry::{Bounds, LitWorld, Ray, Tri, Vec3, WorldPart, add, dot, scale, sub};
use scenario_edit::nav_view::{ON_SECTOR, inside_xy, ring_normal};
use scenario_edit::{BlockKind, Session};

pub const SIDE: usize = 360;
/// A structure fills its own backing texture at two pixels per panel point.
pub const PIXELS: usize = SIDE * 2;
mod frame;
pub use frame::Frame;
const PAD: f32 = 12.0;
const EYE_HEIGHT: f32 = 0.6;

#[derive(Clone, Debug, Default)]
pub struct Part {
    /// One byte per pixel, 255 on a floor. Row zero is north (+Y).
    pub mask: Vec<u8>,
    pub frame: Frame,
    /// View including floors in direct contact, computed once on the worker.
    pub neighbours: Frame,
    /// Preserve the source polygons for the worker's independent, finer cut.
    pub rings: Vec<Vec<Vec3>>,
    pub deck: f32,
    /// World Z of the street or room at each covered pixel, NaN elsewhere.
    pub floor: Vec<f32>,
    /// Coverage of visible walls crossing the cut at walking height.
    pub walls: Vec<u8>,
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

#[derive(Clone, Copy)]
struct Wall<'a> {
    ring: Ring<'a>,
    plane: [f32; 4],
}

impl<'a> Wall<'a> {
    fn drawn(s: &'a CollisionSurface) -> Option<Self> {
        (s.class == SurfaceClass::Drawn && s.ring.len() >= 3
            && s.plane[2].abs() < std::f32::consts::FRAC_1_SQRT_2)
            .then_some(Self { ring: &s.ring, plane: s.plane })
    }
}

/// The worker owns just the polygons it will slice, never the editor.
pub struct Survey {
    floors: Vec<Vec<Vec<Vec3>>>,
    walls: Vec<Vec<(Vec<Vec3>, [f32; 4])>>,
    starts: Vec<Option<Vec3>>,
}

impl Survey {
    pub fn read(session: &Session) -> Self {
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
        for part in &mut floors { playable(part); }
        let collision = session.collision();
        if let Some(level) = collision {
            let needs_ground: Vec<_> = floors.iter().map(Vec::is_empty).collect();
            for s in &level.surfaces {
                // The collision BSP includes invisible closing faces of the
                // sky and the level boundary. Neither is part of the picture.
                if s.bsp >= n || s.class != SurfaceClass::Drawn || s.ring.len() < 3 { continue; }
                if let Some(wall) = Wall::drawn(s) { walls[s.bsp].push(wall); }
                if needs_ground[s.bsp] && s.plane[2] >= std::f32::consts::FRAC_1_SQRT_2 && valid(&s.ring) {
                    floors[s.bsp].push(&s.ring);
                }
            }
            for (part, needs) in floors.iter_mut().zip(needs_ground) {
                if needs { playable(part); }
            }
        }

        // Some cinematic structures have only invisible collision. The
        // opaque triangles still carry their shape. Use exact mesh runs
        // where retained. With only a flattened world (e.g. the browser),
        // check the cluster on the open side of each triangle.
        let world = session.world().0;
        for i in 0..n {
            if !floors[i].is_empty() && !walls[i].is_empty() { continue; }
            let run = session.picker_geometry().and_then(|lit| opaque_run(world, lit, i));
            opaque_faces(run.unwrap_or(world), &mut floors[i], &mut walls[i], |p| {
                run.is_some() || n == 1 || collision.is_some_and(|c| c.cluster_in(i, p).is_some())
            });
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
        for (rings, &start) in floors.iter_mut().zip(&starts) {
            remove_roofs(rings, start);
        }
        Self {
            floors: floors.into_iter().map(|rings| rings.into_iter().map(<[_]>::to_vec).collect()).collect(),
            walls: walls.into_iter().map(|faces| faces.into_iter().map(|s| (s.ring.to_vec(), s.plane)).collect()).collect(),
            starts,
        }
    }

    pub fn build(self) -> Atlas {
        let floors: Vec<Vec<_>> = self.floors.iter().map(|rings| rings.iter().map(Vec::as_slice).collect()).collect();
        let mut atlas = Atlas::fit(&floors);
        for (i, rings) in floors.iter().enumerate() {
            let walls: Vec<_> = self.walls[i].iter().map(|(ring, plane)| Wall { ring, plane: *plane }).collect();
            let part = atlas.draw(rings, &walls, self.starts[i]);
            atlas.parts.push(part);
        }
        for (part, rings) in atlas.parts.iter_mut().zip(self.floors) { part.rings = rings; }
        for i in 0..atlas.parts.len() {
            atlas.parts[i].neighbours = atlas.neighbour_frame(i);
        }
        atlas
    }
}

impl Atlas {
    pub fn new(session: &Session) -> Self {
        Survey::read(session).build()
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

    fn draw(&self, floors: &[Ring<'_>], surfaces: &[Wall<'_>], start: Option<Vec3>) -> Part {
        let mut mask = vec![0; SIDE * SIDE];
        let mut floor = vec![f32::NAN; SIDE * SIDE];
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
        }
        // Keep the principal floors while cutting away roofs. Weight by
        // walkable area so a finely tessellated stairway cannot set the cut.
        heights.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut remaining = area * 0.8;
        let mut cut = feet[2];
        for &(z, weight) in &heights {
            remaining -= weight;
            if remaining <= 0. { cut = z; break; }
        }
        // At overlaps prefer the deck nearest a valid start, or the
        // median floor by face count. A roof need not be the largest face.
        let deck = start.map(|p| p[2]).unwrap_or_else(|| {
            heights.get(heights.len().saturating_sub(1) / 2).map_or(0., |&(z, _)| z)
        });
        for &ring in floors {
            self.fill(&mut floor, ring, deck, Frame::default(), SIDE);
        }
        for (m, z) in mask.iter_mut().zip(&floor) { if z.is_finite() { *m = 255; } }
        // A whole island narrower than a pixel still owns the pixel
        // containing its standing point, even when it misses the centre.
        if largest > 0. && !mask.contains(&255) && let Some(i) = pixel(self.project(feet)) {
            mask[i] = 255;
            floor[i] = feet[2];
        }
        let walls = self.slice(&nearby_floor(&floor), surfaces);
        let eye = add(start.unwrap_or(feet), [0., 0., EYE_HEIGHT]);
        let forward = self.long_view(eye, surfaces, &mask);
        let frame = Frame::fit(floors.iter().flat_map(|r| r.iter().map(|&p| self.project(p))));
        Part { mask, floor, walls, eye, forward, cut: cut + EYE_HEIGHT * 1.5, frame, neighbours: Frame::default(), deck, rings: Vec::new() }
    }

    // Test pixel centres against the original ring, including any concavity.
    fn fill(&self, floor: &mut [f32], ring: Ring<'_>, deck: f32, frame: Frame, side: usize) {
        let n = ring_normal(ring);
        if n[2].abs() < 1e-5 { return; }
        let p = ring[0];
        let mut bounds = Bounds::EMPTY;
        for &p in ring { bounds.add(p); }
        let project = |point| frame.uv(self.project(point)).map(|u| u * side as f32);
        let [left, bottom] = project(bounds.min);
        let [right, top] = project(bounds.max);
        let unit = self.span / SIDE as f32;
        let world = |i: usize, k: usize| {
            (frame.min[k] + (i as f32 + 0.5) * frame.span / side as f32 - SIDE as f32 * 0.5) * unit
        };
        for y in top as usize..(bottom.ceil() as usize).min(side) {
            let wy = self.centre[1] - world(y, 1);
            for x in left as usize..(right.ceil() as usize).min(side) {
                let index = y * side + x;
                let wx = self.centre[0] + world(x, 0);
                if !inside_xy(ring, wx, wy) { continue; }
                let z = p[2] - ((wx - p[0]) * n[0] + (wy - p[1]) * n[1]) / n[2];
                if !floor[index].is_finite() || (z - deck).abs() < (floor[index] - deck).abs() {
                    floor[index] = z;
                }
            }
        }
    }

    /// Cut each steep face at the height of the adjacent floor. In the
    /// face's own (along, Z) coordinates the horizontal cut is a line,
    /// even if the wall leans. Test its polygon before colouring a pixel
    /// so windows and gaps between disconnected walls remain open.
    fn slice(&self, floor: &[f32], surfaces: &[Wall<'_>]) -> Vec<u8> {
        let mut walls = vec![0u8; SIDE * SIDE];
        let step = self.span / SIDE as f32;
        let mut face = Vec::new();
        for s in surfaces {
            let [nx, ny, nz, d] = s.plane;
            let horizontal = nx.hypot(ny);
            if horizontal < 1e-5 { continue; }
            let along = |x, y| (ny * x - nx * y) / horizontal;
            let mut bounds = Bounds::EMPTY;
            face.clear();
            for &[x, y, z] in s.ring {
                bounds.add([x, y, z]);
                face.push([along(x, y), z, 0.]);
            }
            let [w, h, _] = sub(bounds.max, bounds.min);
            if w.max(h) > (self.span * 0.7).max(12.) { continue; }
            let [left, bottom] = self.project(bounds.min);
            let [right, top] = self.project(bounds.max);
            let pixels = |a: f32, b: f32| (a - 1.5) as usize..((b + 1.5).ceil() as usize).min(SIDE);
            for y in pixels(top, bottom) {
                let wy = self.centre[1] - (y as f32 + 0.5 - SIDE as f32 * 0.5) * step;
                for x in pixels(left, right) {
                    let i = y * SIDE + x;
                    let z = floor[i] + EYE_HEIGHT;
                    if !z.is_finite() || z < bounds.min[2] || z > bounds.max[2] { continue; }
                    let wx = self.centre[0] + (x as f32 + 0.5 - SIDE as f32 * 0.5) * step;
                    let pixels = (nx * wx + ny * wy + nz * z - d).abs() / (horizontal * step);
                    if pixels < 1.35 && inside_xy(&face, along(wx, wy), z) {
                        walls[i] = walls[i].max(((1.35 - pixels) * 255.) as u8);
                    }
                }
            }
        }
        walls
    }

    fn long_view(&self, eye: Vec3, surfaces: &[Wall<'_>], mask: &[u8]) -> Vec3 {
        // Only triangles crossing eye height can obscure a horizontal ray.
        let walls: Vec<_> = surfaces.iter()
            .filter(|s| s.ring.iter().any(|p| p[2] <= eye[2]) && s.ring.iter().any(|p| p[2] >= eye[2]))
            .flat_map(|s| s.ring[1..].windows(2).map(move |p| [s.ring[0], p[0], p[1]]))
            .collect();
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

/// Paths stop short of kerbs, door frames and the bases of walls. Use
/// the closest local floor within two pixels for both cuts, preserving
/// the original polygon mask for clicks. Never propagate across a gap.
impl Part {
    pub fn heights(&self, atlas: &Atlas) -> Vec<f32> {
        let mut floor = vec![f32::NAN; PIXELS * PIXELS];
        for ring in &self.rings {
            atlas.fill(&mut floor, ring, self.deck, self.frame, PIXELS);
        }
        extend_floor(&floor, PIXELS)
    }
}

fn nearby_floor(floor: &[f32]) -> Vec<f32> { extend_floor(floor, SIDE) }

fn extend_floor(floor: &[f32], side: usize) -> Vec<f32> {
    let mut out = floor.to_vec();
    let mut distance = vec![u8::MAX; floor.len()];
    for (i, &z) in floor.iter().enumerate() {
        if !z.is_finite() { continue; }
        let (x, y) = (i % side, i / side);
        for row in y.saturating_sub(2)..=(y + 2).min(side - 1) {
            for col in x.saturating_sub(2)..=(x + 2).min(side - 1) {
                let j = row * side + col;
                if floor[j].is_finite() { continue; }
                let d = (row.abs_diff(y).pow(2) + col.abs_diff(x).pow(2)) as u8;
                if d <= 4 && d < distance[j] {
                    distance[j] = d;
                    out[j] = z;
                }
            }
        }
    }
    out
}

/// Session::world is geometry::opaque_triangles over the same parts,
/// in order. A BSP that failed to read has no entry in bsp_parts.
fn opaque_run<'a>(world: &'a [Tri], lit: &LitWorld, bsp: usize) -> Option<&'a [Tri]> {
    let tag = lit.bsps.get(bsp)?.bsp;
    let (_, range) = lit.bsp_parts.iter().find(|(id, _)| *id == tag)?;
    let count = |parts: &[WorldPart]| {
        parts.iter().filter(|p| !p.transparent).map(|p| p.tris.len()).sum::<usize>()
    };
    let start = count(lit.parts.get(..range.start)?);
    let len = count(lit.parts.get(range.clone())?);
    world.get(start..start + len)
}

fn opaque_faces<'a>(
    world: &'a [Tri], floors: &mut Vec<Ring<'a>>, walls: &mut Vec<Wall<'a>>,
    belongs: impl Fn(Vec3) -> bool,
) {
    let need_floor = floors.is_empty();
    let need_walls = walls.is_empty();
    for t in world {
        let [nx, ny, nz] = t.n;
        let steep = nz.abs() < std::f32::consts::FRAC_1_SQRT_2;
        if (steep && !need_walls) || (!steep && !need_floor) { continue; }
        let [a, b, c] = t.p;
        let centre = scale(add(a, add(b, c)), 1. / 3.);
        // Winding varies between sections. Test above horizontal faces
        // and either side of walls, just clear of the boundary plane.
        if steep {
            let offset = scale(t.n, 0.05);
            if belongs(add(centre, offset)) || belongs(sub(centre, offset)) {
                walls.push(Wall { ring: &t.p, plane: [nx, ny, nz, dot(t.n, a)] });
            }
        } else if belongs(add(centre, [0., 0., 0.05])) && valid(&t.p) {
            floors.push(&t.p);
        }
    }
    if need_floor { playable(floors); }
}

/// A run of roofs or ceilings above an empty storey can survive the
/// size filter, even in many small pieces. Follow the floor elevations
/// continuously up from a grounded start, including sloping streets.
fn remove_roofs(rings: &mut Vec<Ring<'_>>, start: Option<Vec3>) {
    if rings.len() < 2 { return; }
    let low = |ring: Ring<'_>| ring.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
    rings.sort_unstable_by(|a, b| low(a).total_cmp(&low(b)));
    let mut ceiling = start.map_or_else(|| low(rings[(rings.len() - 1) / 2]), |p| p[2]);
    let mut keep = 0;
    for &ring in rings.iter() {
        if low(ring) > ceiling + 2. * ON_SECTOR { break; }
        for p in ring { ceiling = ceiling.max(p[2]); }
        keep += 1;
    }
    rings.truncate(keep);
}

/// Trim *before* fitting or choosing a standing point. A sector facing up
/// can still be the far side of the sealed level. A few such rings can
/// dwarf every street combined, especially on the cinematic structures.
fn playable(rings: &mut Vec<Ring<'_>>) {
    if rings.is_empty() { return; }
    let mut bounds = Bounds::EMPTY;
    for &p in rings.iter().flat_map(|r| r.iter()) { bounds.add(p); }
    let [w, h, _] = sub(bounds.max, bounds.min);
    // Keep an ordinary small room even when its floor is a single face.
    // 48 world units is roughly 146 metres across.
    let limit = (w.max(h) * 0.7).clamp(12., 48.);
    rings.retain(|ring| {
        let mut face = Bounds::EMPTY;
        for &p in *ring { face.add(p); }
        let [dx, dy, _] = sub(face.max, face.min);
        dx.max(dy) <= limit && area_xy(ring) <= (w * h * 0.25).clamp(64., 256.)
    });

    // A shell may be tessellated. Take the spread of *face centres* with
    // the outer 2% trimmed, then restore a margin for outlying streets.
    // A few distant triangles no longer set the scale of a whole level.
    if rings.len() >= 50 {
        let centre = |r: Ring<'_>| scale(r.iter().copied().fold([0.; 3], add), 1. / r.len() as f32);
        let points: Vec<_> = rings.iter().map(|r| centre(r)).collect();
        let mut core = scenario_edit::session::trimmed_bounds(&points, 0.02);
        let pad = sub(core.max, core.min).map(|d| (d * 0.1).max(4.));
        core.min = sub(core.min, pad);
        core.max = add(core.max, pad);
        rings.retain(|r| core.contains(centre(r)));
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
    fn both_cuts_use_the_nearest_street_at_a_doorway() {
        let i = SIDE * 10 + 20;
        let mut floor = vec![f32::NAN; SIDE * SIDE];
        floor[i - 2] = 2.;
        floor[i + 1] = 9.;
        let cut = nearby_floor(&floor);
        assert!(floor[i].is_nan());
        assert_eq!(cut[i], 9.);
        assert_eq!(cut[i - 1], 2.);
        assert!(cut[i + 4].is_nan());
    }

    #[test]
    fn closing_faces_cannot_set_the_scale_or_standing_point() {
        let slab = [[-400., -400., 25.], [400., -400., 25.], [400., 400., 25.], [-400., 400., 25.]];
        let room = [[0., 0., 0.], [4., 0., 0.], [4., 4., 0.], [0., 4., 0.]];
        let distant = room.map(|p| add(p, [0., 200., 20.]));
        let mut rings: Vec<Ring<'_>> = vec![&room; 60];
        rings.extend([slab.as_slice(), distant.as_slice()]);
        playable(&mut rings);
        let a = atlas(&[rings]);
        assert!(a.span < 5.);
        assert_eq!(a.parts[0].eye, [2., 2., EYE_HEIGHT]);
        assert!(a.parts[0].floor[0].is_nan());
    }

    #[test]
    fn wall_cut_follows_a_ramp_and_ignores_roofs_and_seals() {
        let ramp = [[0., 0., 0.], [6., 0., 3.], [6., 6., 3.], [0., 6., 0.]];
        let roof = ramp.map(|p| add(p, [0., 0., 5.]));
        let wall = CollisionSurface {
            bsp: 0, surface: 0, instance: None, plane: [0., 1., 0., 3.],
            flags: 0, breakable: 255, material: 0, class: SurfaceClass::Drawn, covered: 1.,
            ring: vec![[0., 3., 0.], [6., 3., 0.], [6., 3., 2.], [0., 3., 2.]],
        };
        let seal = CollisionSurface {
            plane: [0., 1., 0., 4.], class: SurfaceClass::CollisionOnly,
            ring: vec![[0., 4., 0.], [6., 4., 0.], [6., 4., 2.], [0., 4., 2.]],
            ..wall.clone()
        };
        let top = CollisionSurface { plane: [0., 0., 1., 5.], ring: roof.to_vec(), ..wall.clone() };
        let a = Atlas::fit(&[vec![&ramp]]);
        let walls: Vec<_> = [&wall, &seal, &top].into_iter().filter_map(Wall::drawn).collect();
        let part = a.draw(&[&ramp, &roof], &walls, Some([0.; 3]));
        let at = |x, y| pixel(a.project([x, y, 0.])).unwrap();
        assert!((part.floor[at(1., 3.)] - 0.5).abs() < 0.02);
        assert!(part.walls[at(1., 3.)] > 128, "the wall crosses the walking plane");
        assert_eq!(part.walls[at(4., 3.)], 0, "the ramp has climbed above the wall");
        assert_eq!(part.walls[at(1., 4.)], 0, "invisible closing face");
        assert!(part.walls.iter().filter(|&&w| w > 0).count() < SIDE * 2);
    }

    #[test]
    fn elevated_street_and_detached_roof() {
        let ramp = [[0., 0., 0.], [6., 0., 3.], [6., 6., 3.], [0., 6., 0.]];
        let upper = [[6., 0., 3.], [8., 0., 3.], [8., 6., 3.], [6., 6., 3.]];
        let roof = upper.map(|p| add(p, [0., 0., 3.]));
        let mut rings: Vec<Ring<'_>> = vec![&roof, &upper, &ramp];
        remove_roofs(&mut rings, Some([0.; 3]));
        assert_eq!(rings, vec![ramp.as_slice(), upper.as_slice()]);
    }

    #[test]
    fn opaque_runs_account_for_glass_and_unreadable_bsps() {
        use map::TagId;
        use scenario_edit::geometry::{BspLighting, BspLit};
        let mesh = |transparent| WorldPart {
            tris: vec![[0, 1, 2]], transparent, ..WorldPart::default()
        };
        let lit = LitWorld {
            bsps: (0..3).map(|id| BspLit { bsp: TagId(id), lighting: BspLighting::NoLightmap }).collect(),
            bsp_parts: vec![(TagId(0), 0..2), (TagId(2), 2..3)],
            parts: vec![mesh(false), mesh(true), mesh(false)],
            ..LitWorld::default()
        };
        let tri = Tri { p: [[0.; 3]; 3], n: [0., 0., 1.] };
        let world = [tri, Tri { n: [0., 1., 0.], ..tri }];
        assert!(opaque_run(&world, &lit, 1).is_none());
        assert_eq!(opaque_run(&world, &lit, 2), Some(&world[1..]));
    }

    #[test]
    fn opaque_faces_fill_only_missing_geometry_in_the_right_structure() {
        let floor = Tri { p: [[0., 0., 0.], [6., 0., 0.], [0., 6., 0.]], n: [0., 0., 1.] };
        let other = Tri { p: floor.p.map(|p| add(p, [12., 0., 0.])), ..floor };
        let wall = Tri { p: [[1., 0., 0.], [1., 4., 0.], [1., 0., 2.]], n: [1., 0., 0.] };
        let world = [floor, other, wall];
        let mut floors = Vec::new();
        let mut walls = Vec::new();
        opaque_faces(&world, &mut floors, &mut walls, |p| p[0] < 10.);
        assert_eq!(floors, vec![floor.p.as_slice()]);
        assert_eq!(walls.len(), 1);
        let a = Atlas::fit(&[floors.clone()]);
        let part = a.draw(&floors, &walls, None);
        let i = pixel(a.project([1., 1., 0.])).unwrap();
        assert_eq!(part.floor[i], 0.);
        assert!(part.walls[i] > 128);
        opaque_faces(&world, &mut floors, &mut walls, |_| true);
        assert_eq!(floors.len(), 1);
        assert_eq!(walls.len(), 1);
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
        let part = a.draw(&[&floor], &[Wall::drawn(&wall).unwrap()], Some([0.; 3]));
        assert_eq!(part.eye, [0., 0., EYE_HEIGHT]);
        assert!(part.forward[0] < -0.95);
    }
}
