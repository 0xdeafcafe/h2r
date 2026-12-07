//! An area's floor in each state (docs/formats/game-markers/gametype-marker-forms.md,
//! "Area states"): what a hill, a territory, a site, a flag return or a
//! plant zone draws at rest, filtered in, in the edit form and live in a
//! running game. Forge and Studio draw these meshes; the drawer picks the
//! state and the colour.
//!
//! The floor is an outline and a glow band inside it: a ribbon whose alpha
//! falls from the outline to nothing at its inner edge, so an area reads
//! as lit ground, not as a wire ring or a solid disc.
use crate::LIFT;
use crate::area::{Area, Shape};
use crate::look;
use crate::mesh::{Line, Mesh};
use crate::shapes;

/// Which look an area's floor takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AreaState {
    /// Seen across the level: a hairline outline and no faces.
    Rest,
    /// Named by the outliner's filter: a firm outline and a narrow band.
    Filtered,
    /// The edit form's floor (hover and selection): a full outline and a
    /// wider band, under the wall.
    Edit,
    /// Live in a running game (the current hill): a full outline and the
    /// widest, brightest band, under the wall ([`live`]).
    Active,
}

/// An area floor's outline alpha and its band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaLook {
    /// The outline's alpha.
    pub edge: f32,
    /// The band: its width in world units and its alpha at the outline.
    /// A zero width draws none.
    pub band: [f32; 2],
}

impl AreaState {
    pub const ALL: [AreaState; 4] = [Self::Rest, Self::Filtered, Self::Edit, Self::Active];

    /// The name a render's file and the docs use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Filtered => "filtered",
            Self::Edit => "edit",
            Self::Active => "active",
        }
    }

    /// The state's outline alpha and band ([`look::AREA_REST_EDGE`] and
    /// the `AREA_BAND_*` numbers).
    pub const fn look(self) -> AreaLook {
        match self {
            Self::Rest => AreaLook {
                edge: look::AREA_REST_EDGE,
                band: [0.0, 0.0],
            },
            Self::Filtered => AreaLook {
                edge: look::AREA_FIRM_EDGE,
                band: look::AREA_BAND_FILTERED,
            },
            Self::Edit => AreaLook {
                edge: crate::LINE_ALPHA,
                band: look::AREA_BAND_EDIT,
            },
            Self::Active => AreaLook {
                edge: crate::LINE_ALPHA,
                band: look::AREA_BAND_ACTIVE,
            },
        }
    }
}

/// The height of an area's floor in its centre marker's space: the
/// marker's floor, lifted by [`LIFT`], or a ball's equator.
pub fn floor_z(area: &Area) -> f32 {
    if matches!(area.shape, Shape::Sphere(_)) {
        0.0
    } else {
        LIFT
    }
}

/// The floor of `area` in `state`, in its centre marker's space, in `c`:
/// for an outline of k points, its k lines at the state's edge alpha and,
/// but at rest, the band's 2k faces.
pub fn floor(area: &Area, state: AreaState, c: [f32; 3]) -> Mesh {
    let mut m = Mesh::default();
    let look = state.look();
    let outline = area.outline();
    let z = floor_z(area);
    edge(&mut m, &outline, z, c, look.edge);
    band(&mut m, area, &outline, z, look.band, c);
    m
}

/// What a running game draws for a live area (the current hill, a zone a
/// script shows) in `c`: the boundary wall ([`shapes::wall`]), then the
/// active floor. A ball's wall has its own equator, so its floor adds the
/// band alone.
pub fn live(area: &Area, c: [f32; 3]) -> Mesh {
    let mut m = Mesh::default();
    shapes::wall(&mut m, area, c);
    let look = AreaState::Active.look();
    let outline = area.outline();
    let z = floor_z(area);
    if !matches!(area.shape, Shape::Sphere(_)) {
        edge(&mut m, &outline, z, c, look.edge);
    }
    band(&mut m, area, &outline, z, look.band, c);
    m
}

/// The closed outline at height `z` in `c` at `alpha`: one line a point.
pub fn edge(m: &mut Mesh, outline: &[[f32; 2]], z: f32, [r, g, b]: [f32; 3], alpha: f32) {
    let points = shapes::level(outline, z);
    let n = points.len();
    if n < 2 {
        return;
    }
    for i in 0..n {
        m.lines.push(Line {
            a: points[i],
            b: points[(i + 1) % n],
            colour: [r, g, b, alpha],
        });
    }
}

/// The glow band inside `outline` (the outline of `area`) at height `z`:
/// a ribbon from the outline at `alpha` to the outline moved `width` in
/// ([`inset`]) at nothing, two faces an edge. The width keeps to
/// [`look::AREA_BAND_MAX`] of the radius of the circle with the area's
/// floor, so a small area keeps an open middle. A zero width draws none.
pub fn band(
    m: &mut Mesh,
    area: &Area,
    outline: &[[f32; 2]],
    z: f32,
    [width, alpha]: [f32; 2],
    c: [f32; 3],
) {
    let reach = area.equal_floor_radius().unwrap_or(0.0) * look::AREA_BAND_MAX;
    let width = width.min(reach);
    if width.is_nan() || width <= 0.0 || outline.len() < 3 {
        return;
    }
    let inner = inset(outline, width);
    shapes::ribbon(
        m,
        &shapes::level(outline, z),
        &shapes::level(&inner, z),
        c,
        alpha,
        0.0,
    );
}

/// `outline`, counter-clockwise as [`Area::outline`] gives it, moved
/// `width` inward: each point along the mean of its two edges' inward
/// normals, mitred so the band keeps its width along both edges, the
/// mitre held to twice the width at a sharp corner.
pub fn inset(outline: &[[f32; 2]], width: f32) -> Vec<[f32; 2]> {
    let n = outline.len();
    // The inward normal of the edge from `a` to `b`: its left.
    let normal = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if length > 0.0 {
            [-dy / length, dx / length]
        } else {
            [0.0, 0.0]
        }
    };
    (0..n)
        .map(|i| {
            let p = outline[i];
            let before = normal(outline[(i + n - 1) % n], p);
            let after = normal(p, outline[(i + 1) % n]);
            let sum = [before[0] + after[0], before[1] + after[1]];
            let length = sum[0].hypot(sum[1]);
            let towards = if length > 1e-6 {
                [sum[0] / length, sum[1] / length]
            } else {
                after
            };
            let cos = (towards[0] * after[0] + towards[1] * after[1]).max(0.5);
            let d = width / cos;
            [p[0] + towards[0] * d, p[1] + towards[1] * d]
        })
        .collect()
}

#[cfg(test)]
#[path = "area_look_tests.rs"]
mod tests;
