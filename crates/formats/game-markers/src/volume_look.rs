//! A zone in each state (docs/formats/game-markers/gametype-marker-forms.md,
//! "Zone states"): what a trigger volume, a kill volume, a soft boundary,
//! a BSP switch or an invisible barrier draws at rest, filtered in,
//! hovered and selected. Studio's level view draws these meshes; the
//! drawer picks the state and supplies the zone's tint ([`Zone::tint`]).
//!
//! A zone is a thin outline of its edges and a glow on each face that
//! falls from the face's edges to nothing a band in, so a zone reads as a
//! lit shell, never as a solid block. A kill zone adds a faint diagonal
//! hatch on its top and sides; a BSP switch an arrow on its top.
use crate::kind::{Solid, Volume};
use crate::look;
use crate::mesh::{Line, Mesh, Place, Vec3};
use crate::shapes;

/// What a zone is, for its tint and its marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zone {
    Trigger,
    Kill,
    /// A soft kill or soft ceiling: a player past it is warned, then killed.
    Soft,
    BspSwitch,
    /// An invisible barrier: collision with nothing drawn over it.
    Barrier,
}

impl From<Volume> for Zone {
    fn from(v: Volume) -> Self {
        match v {
            Volume::Trigger => Self::Trigger,
            Volume::Kill => Self::Kill,
            Volume::Soft => Self::Soft,
            Volume::BspSwitch => Self::BspSwitch,
        }
    }
}

impl Zone {
    pub const ALL: [Zone; 5] = [
        Self::Trigger,
        Self::Kill,
        Self::Soft,
        Self::BspSwitch,
        Self::Barrier,
    ];

    /// The name a render's file and the docs use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Trigger => "trigger",
            Self::Kill => "kill",
            Self::Soft => "soft",
            Self::BspSwitch => "bsp_switch",
            Self::Barrier => "barrier",
        }
    }

    /// The kind a caption names: "Kill zone".
    pub const fn title(self) -> &'static str {
        match self {
            Self::Trigger => "Trigger",
            Self::Kill => "Kill zone",
            Self::Soft => "Soft kill",
            Self::BspSwitch => "BSP switch",
            Self::Barrier => "Barrier",
        }
    }

    /// The zone's tint from the shared colours ([`look`]): a trigger and a
    /// BSP switch information, a kill zone danger, a soft boundary a
    /// warning, a barrier a cool neutral.
    pub const fn tint(self) -> [f32; 3] {
        match self {
            Self::Trigger => look::TRIGGER,
            Self::Kill => look::KILL,
            Self::Soft => look::SOFT,
            Self::BspSwitch => look::BSP_SWITCH,
            Self::Barrier => look::BARRIER,
        }
    }

    /// The share of a state's alpha the zone draws its faces, hatch and
    /// unselected edges at: [`look::ZONE_KILL_MUTE`] for a kill zone, so
    /// danger reads without shouting; all of it for the rest.
    pub const fn strength(self) -> f32 {
        match self {
            Self::Kill => look::ZONE_KILL_MUTE,
            _ => 1.0,
        }
    }

    /// Whether its faces carry the diagonal hatch: a kill zone's alone.
    pub const fn hatched(self) -> bool {
        matches!(self, Self::Kill)
    }
}

/// Which look a zone takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZoneState {
    /// Seen across the level: a quiet outline and a faint rim on each face.
    Rest,
    /// Named by the outliner's filter: a firm outline.
    Filtered,
    /// Under the pointer: brighter edges and faces.
    Hover,
    /// Selected: white edges, faces still faint.
    Selected,
}

/// A zone's outline, face glow and hatch in one state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneLook {
    /// The outline's alpha.
    pub edge: f32,
    /// How far the outline's colour goes toward white (1: white).
    pub lift: f32,
    /// A face's alpha at its edges, falling to nothing [`ZoneLook::band`] in.
    pub face: f32,
    /// How far a face's glow reaches in from its edges, in world units,
    /// at most [`look::ZONE_BAND_MAX`] of the face's shorter side.
    pub band: f32,
    /// A hatched zone's hatch alpha.
    pub hatch: f32,
}

impl ZoneState {
    pub const ALL: [ZoneState; 4] = [Self::Rest, Self::Filtered, Self::Hover, Self::Selected];

    /// The name a render's file and the docs use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Filtered => "filtered",
            Self::Hover => "hover",
            Self::Selected => "selected",
        }
    }

    const fn slot(self) -> usize {
        match self {
            Self::Rest => 0,
            Self::Filtered => 1,
            Self::Hover => 2,
            Self::Selected => 3,
        }
    }

    /// The state's numbers (the `ZONE_*` arrays of [`look`]).
    pub const fn look(self) -> ZoneLook {
        let i = self.slot();
        ZoneLook {
            edge: look::ZONE_EDGE[i],
            lift: look::ZONE_LIFT[i],
            face: look::ZONE_FACE[i],
            band: look::ZONE_BAND[i],
            hatch: look::ZONE_HATCH[i],
        }
    }
}

/// A zone's pieces: a drawer draws the edges as its outline (and,
/// hidden behind the scene, dashed), the faces as translucent fills and
/// the hatch as faint lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZoneMesh {
    /// The outline: a box's twelve edges, a cylinder's rims and posts, a
    /// ball's rings, and a BSP switch's arrow. Lines only.
    pub edges: Mesh,
    /// The glow round each face's rim. Triangles only.
    pub faces: Mesh,
    /// A kill zone's hatch on its top and sides; empty for any other.
    /// Lines only.
    pub hatch: Mesh,
}

impl ZoneMesh {
    /// The same pieces at `place`.
    pub fn placed(&self, place: &Place) -> ZoneMesh {
        ZoneMesh {
            edges: self.edges.placed(place),
            faces: self.faces.placed(place),
            hatch: self.hatch.placed(place),
        }
    }

    /// Every piece in one mesh.
    pub fn mesh(&self) -> Mesh {
        let mut m = self.edges.clone();
        m.extend(self.faces.clone());
        m.extend(self.hatch.clone());
        m
    }
}

/// The height of the top of `solid` above its marker: where a caption
/// sits, at the top centre.
pub fn top(solid: Solid) -> f32 {
    match solid {
        Solid::Box { half } => half[2],
        Solid::Cylinder { height, .. } => height,
        Solid::Sphere { radius } => radius,
    }
}

/// The spacing of a hatch over a zone whose longest side is `longest`.
pub fn hatch_step(longest: f32) -> f32 {
    look::ZONE_HATCH_STEP.max(longest / look::ZONE_HATCH_MAX)
}

/// `c` moved `by` of the way to white; white itself at 1.
fn lift(c: [f32; 3], by: f32) -> [f32; 3] {
    if by >= 1.0 {
        return [1.0; 3];
    }
    c.map(|x| x + (1.0 - x) * by)
}

/// `zone` of `solid` in `state`, in its marker's space, tinted `c`.
pub fn zone(zone: Zone, solid: Solid, state: ZoneState, c: [f32; 3]) -> ZoneMesh {
    let look = state.look();
    let strength = zone.strength();
    let edge_alpha = if look.lift >= 1.0 {
        look.edge
    } else {
        look.edge * strength
    };
    let edge_colour = lift(c, look.lift);
    let face = look.face * strength;
    let hatch = if zone.hatched() {
        look.hatch * strength
    } else {
        0.0
    };
    let mut out = ZoneMesh::default();
    let top_z = top(solid);
    match solid {
        Solid::Box { half } => {
            box_edges(&mut out.edges, half, edge_colour, edge_alpha);
            let longest = 2.0 * half[0].max(half[1]).max(half[2]);
            for (i, f) in box_faces(half).iter().enumerate() {
                rim(&mut out.faces, f, look.band, c, face);
                // The bottom face (the second) carries no hatch: it is
                // seen from below, under the level.
                if hatch > 0.0 && i != 1 {
                    hatch_face(&mut out.hatch, f, hatch_step(longest), c, hatch);
                }
            }
        }
        Solid::Cylinder { radius, height } => {
            let outline = solid.outline();
            let rings = [shapes::level(&outline, 0.0), shapes::level(&outline, height)];
            for ring in &rings {
                closed(&mut out.edges, ring, edge_colour, edge_alpha);
            }
            for i in (0..outline.len()).step_by(look::ROUND_POST_STEP) {
                push(&mut out.edges, rings[0][i], rings[1][i], edge_colour, edge_alpha);
            }
            let side = look.band.min(look::ZONE_BAND_MAX * height);
            band_up(&mut out.faces, &outline, 0.0, side, c, face);
            band_up(&mut out.faces, &outline, height, -side, c, face);
            let cap = look.band.min(look::ZONE_BAND_MAX * 2.0 * radius);
            for z in [0.0, height] {
                cap_rim(&mut out.faces, &outline, z, cap, c, face);
            }
            if hatch > 0.0 {
                round_hatch(&mut out.hatch, &outline, height, c, hatch);
            }
        }
        Solid::Sphere { radius } => {
            let equator = solid.outline();
            closed(&mut out.edges, &shapes::level(&equator, 0.0), edge_colour, edge_alpha);
            let latitude = std::f32::consts::FRAC_PI_4;
            let (s, k) = latitude.sin_cos();
            for sign in [-1.0, 1.0] {
                let ring = shapes::level(&shapes::shrunk(&equator, k), sign * s * radius);
                closed(&mut out.edges, &ring, edge_colour, 0.5 * edge_alpha);
            }
            // The glow round the equator, up and down to the band's reach.
            let reach = (look.band / radius).min(look::ZONE_BAND_MAX * latitude);
            if reach.is_finite() && reach > 0.0 {
                let (s, k) = reach.sin_cos();
                for sign in [-1.0, 1.0] {
                    let ring = shapes::level(&shapes::shrunk(&equator, k), sign * s * radius);
                    shapes::ribbon(
                        &mut out.faces,
                        &shapes::level(&equator, 0.0),
                        &ring,
                        c,
                        face,
                        0.0,
                    );
                }
            }
            if hatch > 0.0 {
                round_hatch(&mut out.hatch, &equator, 0.0, c, hatch);
            }
        }
    }
    if zone == Zone::BspSwitch {
        // Told from a trigger without hue: an arrow across its top.
        let reach = 0.5
            * solid
                .outline()
                .iter()
                .fold(0.0_f32, |r, p| r.max(p[0].abs()));
        let mut arrow = Mesh::default();
        shapes::arrow(
            &mut arrow,
            [-reach, 0.0, top_z],
            [reach, 0.0, top_z],
            [0.0, 1.0, 0.0],
            edge_colour,
        );
        out.edges.extend(arrow.faded(edge_alpha));
    }
    out
}

fn push(m: &mut Mesh, a: Vec3, b: Vec3, [r, g, bl]: [f32; 3], alpha: f32) {
    m.lines.push(Line {
        a,
        b,
        colour: [r, g, bl, alpha],
    });
}

fn closed(m: &mut Mesh, ring: &[Vec3], c: [f32; 3], alpha: f32) {
    for (i, &a) in ring.iter().enumerate() {
        push(m, a, ring[(i + 1) % ring.len()], c, alpha);
    }
}

/// The twelve edges of the box of `half`: corner `i` takes the positive
/// half along axis `k` where bit `k` of `i` is set.
fn box_edges(m: &mut Mesh, half: Vec3, c: [f32; 3], alpha: f32) {
    let corner = |i: usize| -> Vec3 {
        std::array::from_fn(|k| if i & (1 << k) != 0 { half[k] } else { -half[k] })
    };
    for i in 0..8usize {
        for k in 0..3usize {
            if i & (1 << k) == 0 {
                push(m, corner(i), corner(i | (1 << k)), c, alpha);
            }
        }
    }
}

/// A flat rectangular face: its corner, its two unit sides and their lengths.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Face {
    origin: Vec3,
    u: Vec3,
    v: Vec3,
    size: [f32; 2],
}

impl Face {
    fn point(&self, u: f32, v: f32) -> Vec3 {
        std::array::from_fn(|i| self.origin[i] + u * self.u[i] + v * self.v[i])
    }
}

/// The box's six faces: its top, its bottom, then its sides round it
/// counter-clockwise from the one facing -y, each side's u along the floor
/// and v up.
fn box_faces([x, y, z]: Vec3) -> [Face; 6] {
    let (ex, ey, ez) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let (nx, ny) = ([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]);
    let face = |origin, u, v, size| Face { origin, u, v, size };
    [
        face([-x, -y, z], ex, ey, [2.0 * x, 2.0 * y]),
        face([-x, -y, -z], ex, ey, [2.0 * x, 2.0 * y]),
        face([-x, -y, -z], ex, ez, [2.0 * x, 2.0 * z]),
        face([x, -y, -z], ey, ez, [2.0 * y, 2.0 * z]),
        face([x, y, -z], nx, ez, [2.0 * x, 2.0 * z]),
        face([-x, y, -z], ny, ez, [2.0 * y, 2.0 * z]),
    ]
}

/// The glow round `f`'s rim: a ribbon from its edges at `alpha` to the
/// face moved `width` in at nothing, the width held to
/// [`look::ZONE_BAND_MAX`] of its shorter side. Eight triangles.
fn rim(m: &mut Mesh, f: &Face, width: f32, c: [f32; 3], alpha: f32) {
    let [lu, lv] = f.size;
    let w = width.min(look::ZONE_BAND_MAX * lu.min(lv));
    if w.is_nan() || w <= 0.0 || alpha.is_nan() || alpha <= 0.0 {
        return;
    }
    let outer = [f.point(0.0, 0.0), f.point(lu, 0.0), f.point(lu, lv), f.point(0.0, lv)];
    let inner = [
        f.point(w, w),
        f.point(lu - w, w),
        f.point(lu - w, lv - w),
        f.point(w, lv - w),
    ];
    shapes::ribbon(m, &outer, &inner, c, alpha, 0.0);
}

/// Diagonal lines across `f`, `step` apart: each where u - v is a
/// multiple of `step`, clipped to the face.
fn hatch_face(m: &mut Mesh, f: &Face, step: f32, c: [f32; 3], alpha: f32) {
    let [lu, lv] = f.size;
    if [step, lu, lv].iter().any(|x| x.is_nan() || *x <= 0.0) {
        return;
    }
    let first = (-lv / step).floor() as i32;
    let last = (lu / step).ceil() as i32;
    for k in first..=last {
        let d = k as f32 * step;
        let (u0, u1) = (d.max(0.0), lu.min(lv + d));
        if u1 - u0 > 1e-4 {
            push(m, f.point(u0, u0 - d), f.point(u1, u1 - d), c, alpha);
        }
    }
}

/// A round side's glow from the rim at height `z` to `width` along z
/// (down for a negative width).
fn band_up(m: &mut Mesh, outline: &[[f32; 2]], z: f32, width: f32, c: [f32; 3], alpha: f32) {
    if width == 0.0 || !width.is_finite() || alpha.is_nan() || alpha <= 0.0 {
        return;
    }
    shapes::ribbon(
        m,
        &shapes::level(outline, z),
        &shapes::level(outline, z + width),
        c,
        alpha,
        0.0,
    );
}

/// A flat cap's glow inside `outline` at height `z`.
fn cap_rim(m: &mut Mesh, outline: &[[f32; 2]], z: f32, width: f32, c: [f32; 3], alpha: f32) {
    if width.is_nan() || width <= 0.0 || alpha.is_nan() || alpha <= 0.0 || outline.len() < 3 {
        return;
    }
    let inner = crate::area_look::inset(outline, width);
    shapes::ribbon(
        m,
        &shapes::level(outline, z),
        &shapes::level(&inner, z),
        c,
        alpha,
        0.0,
    );
}

/// The hatch across a round zone's flat `outline` at height `z`.
fn round_hatch(m: &mut Mesh, outline: &[[f32; 2]], z: f32, c: [f32; 3], alpha: f32) {
    let mut lines = Mesh::default();
    shapes::hatch(&mut lines, outline, z, c);
    for mut l in lines.lines {
        l.colour[3] = alpha;
        m.lines.push(l);
    }
}

#[cfg(test)]
#[path = "volume_look_tests.rs"]
mod tests;
