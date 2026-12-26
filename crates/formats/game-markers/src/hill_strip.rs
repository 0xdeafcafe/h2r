//! The King of the Hill boundary as Halo 2 draws it
//! (docs/formats/game-markers/gametype-marker-forms.md, "The retail hill
//! strip"): an upright strip [`HEIGHT`] tall round the hill's outline,
//! its texture tiled along the perimeter a whole number of times
//! ([`tiles`]) and scrolled with time ([`scroll`]), each column faded by
//! the eye's distance ([`eye_fade`], [`column_alpha`]).
//!
//! Every number here is the retail geometry callback's, `0x002be5d0`, and
//! the strip writer it calls, `0x0019f680`. Halo 2 first turns a hill's
//! flags into a ring of [`RING_POINTS`] points, a closed chain of cubic
//! Béziers through them ([`ring_points`], `0x002bdc70` and `0x002be050`);
//! [`crate::Area::of_hill`] makes that ring the hill's area, and the strip
//! stands on the area's outline. A drawer binds the hill's shader and
//! bitmap from the map and draws the strip's vertices with them; this
//! module knows nothing of either.
use crate::area::{Area, Shape};
use crate::area_look::AreaState;
use crate::mesh::{Place, Vec3};

/// The strip's height above the hill's floor, in world units: the float
/// `0x3f4ccccd` the geometry callback pushes (`0x002be613`).
pub const HEIGHT: f32 = 0.8;
/// A tile's width over the strip's height (the float at `0x0045dce8`,
/// read at `0x0019f8b9`): one tile is [`HEIGHT`] times this wide.
pub const TILE_ASPECT: f32 = 1.2;
/// The fewest tiles round a ring (`0x0019f8f4`).
pub const MIN_TILES: u32 = 2;
/// Seconds the texture takes to scroll one tile along the ring: the game
/// time's ticks modulo two seconds' (`0x0019f912` to `0x0019f941`).
pub const SCROLL_PERIOD: f64 = 2.0;
/// How far past the ring, in hill radii, the strip fades out
/// (the float at `0x0047ff94`, read at `0x0019f698`).
pub const FADE_REACH: f32 = 1.5;
/// How far past the radius, in radii, a column stays whole when the eye is
/// at or inside the ring (the float at `0x0045dc0c`, read at `0x0019f722`).
pub const NEAR_REACH: f32 = 2.0;
/// Taken off the radius before the column fade divides by it (the float
/// at `0x0045dbdc`), so a zero radius does not divide by zero.
pub const EDGE: f32 = 1e-4;

/// The points of a hill's ring (`0x002be050`'s loop writes 32 pairs at
/// `+0x64`; the perimeter loop at `0x002be138` stops at `0x20`).
pub const RING_POINTS: usize = 32;
/// The most flags a hill's ring is made of: the flag search
/// `0x0019ec40` is asked for at most 16 (`push 10h` at `0x002bdc88`).
pub const MAX_RING_FLAGS: usize = 16;
/// The fewest flags that make a ring (`cmp eax,4` at `0x002bdc9b`).
pub const MIN_RING_FLAGS: usize = 4;

/// A hill's ring across the floor from its flags' positions `points`, in
/// the order the scenario holds them, as Halo 2 builds it
/// (`0x002bdc70`, `0x002be050`): `None` for fewer than
/// [`MIN_RING_FLAGS`].
///
/// - Only the first [`MAX_RING_FLAGS`] count, and an odd last one is
///   dropped (`and ecx,1; sub eax,ecx` at `0x002bdca0`).
/// - The `n` flags make `n / 2` segments. Segment `k` is a cubic Bézier
///   from the middle of flags `2k - 1` and `2k` to the middle of flags
///   `2k + 1` and `2k + 2`, pulled by flags `2k` and `2k + 1`, wrapping
///   round the ring (`0x002bdd70`; the halves are the float `0.5` at
///   `0x0045dbbc`).
/// - Segment `k` takes `32(k + 1) / s - 32k / s` points of the
///   [`RING_POINTS`], in whole numbers, for `s` segments
///   (`0x002bdcc0` to `0x002bdce0`), at `t = j / count` for `j` from 0
///   (`0x002be0c4`).
/// - A point is the Bernstein sum `(1-t)³ a + 3t(1-t)² b + 3t²(1-t) c +
///   t³ d`, with the basis matrix of `0x002bde90` (the floats at
///   `0x0045dbc0` to `0x0045dbd4`).
pub fn ring_points(points: &[[f32; 2]]) -> Option<Vec<[f32; 2]>> {
    let n = points.len().min(MAX_RING_FLAGS) & !1;
    if n < MIN_RING_FLAGS {
        return None;
    }
    let p = &points[..n];
    let segments = n / 2;
    let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let mut out = Vec::with_capacity(RING_POINTS);
    for k in 0..segments {
        let i = 2 * k;
        let a = mid(p[i], p[(i + n - 1) % n]);
        let (b, c) = (p[i], p[i + 1]);
        let d = mid(p[(i + 2) % n], p[i + 1]);
        let count = RING_POINTS * (k + 1) / segments - RING_POINTS * k / segments;
        for j in 0..count {
            out.push(bezier([a, b, c, d], j as f32 / count as f32));
        }
    }
    Some(out)
}

/// The cubic Bézier through `q` at `t`, weighted as `0x002bde90` weights
/// it: each weight a row of the basis matrix times `t³, t², t, 1`.
fn bezier(q: [[f32; 2]; 4], t: f32) -> [f32; 2] {
    const BASIS: [[f32; 4]; 4] = [
        [-1.0, 3.0, -3.0, 1.0],
        [3.0, -6.0, 3.0, 0.0],
        [-3.0, 3.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
    ];
    let (t2, t3) = (t * t, t * t * t);
    let w = BASIS.map(|r| r[0] * t3 + r[2] * t + r[1] * t2 + r[3]);
    let axis = |a: usize| q[3][a] * w[3] + q[2][a] * w[2] + q[1][a] * w[1] + q[0][a] * w[0];
    [axis(0), axis(1)]
}

/// One vertex of the strip: a world point, its texture coordinate and a
/// straight RGBA colour. `uv[0]` is the retail `u` less the scroll phase,
/// which the drawer adds each frame ([`scroll`]); `uv[1]` is 1 at the
/// floor and 0 at the top, as the strip writer sends them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StripVertex {
    pub position: Vec3,
    pub uv: [f32; 2],
    pub colour: [f32; 4],
}

/// A hill's ring in the world: its outline across the floor, the floor's
/// height, and the centre, radius and perimeter the strip writer reads
/// from the King of the Hill globals (`+0x164`, `+0x170`, `+0x17c`).
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub points: Vec<[f32; 2]>,
    /// The strip's lower edge: the hill's floor.
    pub base: f32,
    /// The mean of the points (`0x002be18a` to `0x002be216`).
    pub centre: [f32; 2],
    /// The farthest point from the centre across the floor
    /// (`0x002be225` to `0x002be298`).
    pub radius: f32,
    /// The closed outline's length (`0x002be11a` to `0x002be163`).
    pub perimeter: f32,
}

impl Ring {
    /// The ring through `points` at height `base`; none for fewer than
    /// three points, a number that is not finite or a zero perimeter.
    pub fn new(points: Vec<[f32; 2]>, base: f32) -> Option<Ring> {
        let n = points.len();
        if n < 3 || !base.is_finite() || points.iter().flatten().any(|c| !c.is_finite()) {
            return None;
        }
        let sum = points
            .iter()
            .fold([0.0f32; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
        let centre = [sum[0] / n as f32, sum[1] / n as f32];
        let radius = points
            .iter()
            .map(|p| (p[0] - centre[0]).hypot(p[1] - centre[1]))
            .fold(0.0, f32::max);
        let perimeter = (0..n).map(|i| edge(&points, (i + n - 1) % n, i)).sum::<f32>();
        (perimeter > 0.0).then_some(Ring {
            points,
            base,
            centre,
            radius,
            perimeter,
        })
    }

    /// The ring of `area` placed at `place`: its outline put in the world,
    /// on the floor of the centre marker. A path keeps its own order, so a
    /// hill's ring ([`crate::Area::of_hill`]) runs the way its flags do and
    /// the texture scrolls the way the game's does. None for a ball, which
    /// has no floor to stand a strip on.
    pub fn of(area: &Area, place: &Place) -> Option<Ring> {
        let outline = match &area.shape {
            Shape::Sphere(_) => return None,
            Shape::Path(points) => points.clone(),
            _ => area.outline(),
        };
        let points = outline
            .iter()
            .map(|p| {
                let w = place.point([p[0], p[1], 0.0]);
                [w[0], w[1]]
            })
            .collect();
        Ring::new(points, place.at[2])
    }
}

/// The length of the edge from point `a` to point `b` of `points`.
fn edge(points: &[[f32; 2]], a: usize, b: usize) -> f32 {
    (points[b][0] - points[a][0]).hypot(points[b][1] - points[a][1])
}

/// [`tiles_of`] a hill's strip, [`HEIGHT`] tall.
pub fn tiles(perimeter: f32) -> u32 {
    tiles_of(perimeter, HEIGHT)
}

/// How many times the texture repeats round a ring of `perimeter` for a
/// strip `height` tall: the perimeter over a tile's width (`height` times
/// [`TILE_ASPECT`]), rounded to the nearest whole number, ties to even (the x87's `fistp`),
/// and at least [`MIN_TILES`].
pub fn tiles_of(perimeter: f32, height: f32) -> u32 {
    let n = (perimeter / (height * TILE_ASPECT)).round_ties_even();
    if n.is_nan() || n < MIN_TILES as f32 {
        MIN_TILES
    } else {
        n.min(u32::MAX as f32) as u32
    }
}

/// The texture's scroll at `seconds` of game time: how far through
/// [`SCROLL_PERIOD`] it is, 0 to 1. The drawer adds it to every vertex's
/// `u`.
pub fn scroll(seconds: f64) -> f32 {
    (seconds.rem_euclid(SCROLL_PERIOD) / SCROLL_PERIOD) as f32
}

/// The whole strip's fade for an eye at `eye` across the floor: 1 at or
/// inside the ring, falling to 0 [`FADE_REACH`] radii past it. At 0 the
/// strip is not drawn (`0x0019f718`).
pub fn eye_fade(ring: &Ring, eye: [f32; 2]) -> f32 {
    let reach = FADE_REACH * ring.radius;
    if reach <= 0.0 {
        return 0.0;
    }
    let past = (eye[0] - ring.centre[0]).hypot(eye[1] - ring.centre[1]) - ring.radius;
    let past = if past < 0.0 { 0.0 } else { past.min(reach) };
    1.0 - past / reach
}

/// A column's alpha at `point` for an eye at `eye` and the strip's
/// `fade` ([`eye_fade`]): whole within [`NEAR_REACH`] radii times the
/// fade of the eye, falling to nothing over one radius (less [`EDGE`])
/// more (`0x0019f970` to `0x0019f9c3`).
pub fn column_alpha(ring: &Ring, fade: f32, eye: [f32; 2], point: [f32; 2]) -> f32 {
    let span = ring.radius - EDGE;
    let top = NEAR_REACH * ring.radius * fade + span;
    let d = (point[0] - eye[0]).hypot(point[1] - eye[1]);
    let a = (top - d) / span;
    if a.is_nan() || a < 0.0 {
        0.0
    } else {
        a.min(1.0)
    }
}

/// How bright a strip draws in each area state
/// (docs/formats/game-markers/gametype-marker-forms.md, "Area states"):
/// its vertices' alpha is multiplied by it, and the retail shader scales
/// its colour by that alpha. Active is the retail strip.
pub const fn intensity(state: AreaState) -> f32 {
    match state {
        AreaState::Rest => crate::look::HILL_STRIP_REST,
        AreaState::Filtered => crate::look::HILL_STRIP_FILTERED,
        AreaState::Edit => crate::look::HILL_STRIP_EDIT,
        AreaState::Active => 1.0,
    }
}

/// [`strip_of`] a hill, [`HEIGHT`] tall.
pub fn strip(ring: &Ring, eye: Option<[f32; 2]>, colour: [f32; 3], intensity: f32) -> Vec<StripVertex> {
    strip_of(ring, eye, colour, intensity, HEIGHT)
}

/// The strip `height` tall round `ring` as a triangle strip: for each of the ring's
/// points and then the first again, the floor vertex then the top one, in
/// `colour` at the column's alpha times `intensity`. With `eye` (a point
/// across the floor) the columns fade as the game fades them
/// ([`eye_fade`], [`column_alpha`]) and a strip faded out is empty; with
/// none (an author's view) every column is whole.
///
/// `u` starts at 0 and falls along the ring by the edge before each
/// column, times [`tiles_of`] over the perimeter: the strip writer steps it
/// after writing a column by the edge from the point before to that
/// column's point, the first column's by the closing edge
/// (`0x0019fbd3` to `0x0019fc08`). The last column, the first point
/// again, ends at minus the whole number of tiles, so the seam matches.
pub fn strip_of(
    ring: &Ring,
    eye: Option<[f32; 2]>,
    colour: [f32; 3],
    intensity: f32,
    height: f32,
) -> Vec<StripVertex> {
    let fade = eye.map_or(1.0, |e| eye_fade(ring, e));
    if fade <= 0.0 {
        return Vec::new();
    }
    let n = ring.points.len();
    let per_unit = tiles_of(ring.perimeter, height) as f32 / ring.perimeter;
    let top = ring.base + height;
    let [r, g, b] = colour;
    let mut u = 0.0f32;
    let mut out = Vec::with_capacity(2 * (n + 1));
    for column in 0..=n {
        let i = if column == n { 0 } else { column };
        let p = ring.points[i];
        let alpha = eye.map_or(1.0, |e| column_alpha(ring, fade, e, p)) * intensity;
        let c = [r, g, b, alpha];
        out.push(StripVertex {
            position: [p[0], p[1], ring.base],
            uv: [u, 1.0],
            colour: c,
        });
        out.push(StripVertex {
            position: [p[0], p[1], top],
            uv: [u, 0.0],
            colour: c,
        });
        let before = if i == 0 { n - 1 } else { i - 1 };
        u -= edge(&ring.points, before, i) * per_unit;
    }
    out
}

/// A triangle strip's triangles as a list, three vertices each: a
/// drawer with no strip topology draws these.
pub fn triangles(strip: &[StripVertex]) -> Vec<StripVertex> {
    strip
        .windows(3)
        .flat_map(|w| [w[0], w[1], w[2]])
        .collect()
}

/// The colour of strip vertex `v` in a drawer that was sent the strip and
/// has no hill look for it: the upright glow of `Boundary::wall`, brightest
/// at the floor and gone at the top.
pub fn glow_colour(v: &StripVertex) -> [f32; 4] {
    let [r, g, b, alpha] = v.colour;
    [r, g, b, alpha * v.uv[1].clamp(0.0, 1.0) * crate::look::BOUNDARY_WALL_OF_STRIP]
}

#[cfg(test)]
#[path = "hill_strip_tests.rs"]
mod tests;
