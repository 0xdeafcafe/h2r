//! The Pixels preview's **Shaded** mode (docs/apps/studio/pixels.md,
//! "Mapping and Shaded"): the draft put in the slot of the material it
//! fills, lit by a studio key light, on the CPU.
//!
//! - **The slot.** A cache map keeps a shader's compiled bindings, not the
//!   template's parameter names, so the slot is read from the bitmap
//!   itself: its `image_usage` (`bitm +0x4`, tag-defs `bitm.txt`), then its
//!   name ([`native_render::load::is_base_map_name`], the rule the native
//!   renderer picks a base map by). [`role_of`] gives a [`Role`].
//! - **Base:** the draft is the colour. **Detail:** the material's base map
//!   times the draft times two (Halo 2's detail blend). **Bump:** the
//!   material's base map, its normal bent by the draft read as a
//!   tangent-space normal map ([`decode_normal`], [`bend`]), the tangent
//!   from the triangle's UV directions. **Other** slots (masks, change
//!   colour, self-illumination, light maps): not applied; the material's
//!   base map is drawn and [`Role::applied`] is false.
//! - **Light:** one key light from above left of the camera plus ambient
//!   ([`Light::studio`]); vertex normals interpolated per pixel, two-sided.
//!
//! This is not the game's material: no shader program, combiner, blend,
//! alpha, specular, environment map, fog or scenario lighting
//! ([`LIMITS`]). What the game's own object program draws of it is
//! `App::bitmap_in_game`'s.
use std::collections::HashMap;

use scenario_edit::geometry::{self, Camera, Vec3};
use serde_json::{Value, json};

use super::{BACKGROUND, Drawn, Mesh, Texels};
use crate::app::model_view::{self, raster::Canvas};

/// How the preview draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Where the bitmap lands: its colour on the faces that use it, lit
    /// from the eye. Fast; any slot shows as colour.
    #[default]
    Mapping,
    /// The draft in its slot, lit ([`render_shaded`]).
    Shaded,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Mapping, Mode::Shaded];

    pub fn id(self) -> &'static str {
        match self {
            Mode::Mapping => "mapping",
            Mode::Shaded => "shaded",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Mapping => "Mapping",
            Mode::Shaded => "Shaded",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    /// What the drawing leaves out.
    pub fn limits(self) -> &'static [&'static str] {
        match self {
            Mode::Mapping => &MAPPING_LIMITS,
            Mode::Shaded => &LIMITS,
        }
    }

    /// What the API calls the drawing.
    pub fn renderer(self) -> &'static str {
        match self {
            Mode::Mapping => "cpu-mapping",
            Mode::Shaded => "cpu-shaded",
        }
    }
}

/// What Mapping leaves out, for the tooltip and the API.
pub const MAPPING_LIMITS: [&str; 3] = [
    "the draft's colour on every face of a material that names it, whatever its slot: a bump or mask map shows as its raw colour",
    "lit from the eye, flat per face; no shader, blending, alpha, bump or scenario lighting",
    "a shader's bitmap scale is not applied: a detail map tiles once per UV unit",
];

/// What Shaded leaves out, for the tooltip and the API.
pub const LIMITS: [&str; 5] = [
    "no shader program: the slot is read from the bitmap's usage and name, and combined by a fixed rule",
    "a studio key light and ambient, not the scenario's lighting; no specular, environment map or self-illumination",
    "alpha is ignored: no blending, cut-out or masks",
    "a shader's bitmap scale is not applied: a detail map tiles once per UV unit",
    "a bump map is read as a tangent-space normal map, x from red (green for G8B8), y from green (blue), +v as the image's down, z rebuilt",
];

/// Which channels of a decoded bump map hold the normal's x and y.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NormalAxes {
    Rg,
    Gb,
}

/// The slot the bitmap fills in its materials.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Base,
    Detail,
    Bump(NormalAxes),
    /// A slot Shaded does not apply, by what it is.
    Other(String),
}

impl Role {
    pub fn id(&self) -> &'static str {
        match self {
            Role::Base => "base",
            Role::Detail => "detail",
            Role::Bump(_) => "bump",
            Role::Other(_) => "other",
        }
    }

    /// Whether Shaded draws the draft in this slot.
    pub fn applied(&self) -> bool {
        !matches!(self, Role::Other(_))
    }

    /// One line: the slot and what Shaded does with it.
    pub fn describe(&self) -> String {
        match self {
            Role::Base => "Base map: the colour".to_owned(),
            Role::Detail => "Detail map: base x detail x 2".to_owned(),
            Role::Bump(NormalAxes::Rg) => "Bump map: lit normals (RG)".to_owned(),
            Role::Bump(NormalAxes::Gb) => "Bump map: lit normals (GB)".to_owned(),
            Role::Other(what) => format!("{what}: not applied in Shaded"),
        }
    }
}

/// `bitm +0x4` `image_usage`, by value (tag-defs `bitm.txt`).
pub const USAGES: [&str; 11] = [
    "alpha_blend",
    "default",
    "height_map",
    "detail_map",
    "light_map",
    "vector_map",
    "height_map_blue_255",
    "embm",
    "height_map_a8l8",
    "height_map_g8b8",
    "height_map_g8b8_w_alpha",
];

/// The name of a usage value, if it is one.
pub fn usage_name(usage: u16) -> Option<&'static str> {
    USAGES.get(usize::from(usage)).copied()
}

/// The slot a bitmap of `usage` (`None`: not read) and tag path `path`
/// fills: the usage when it says, else the name.
pub fn role_of(usage: Option<u16>, path: &str) -> Role {
    match usage {
        Some(2 | 6 | 7) => return Role::Bump(NormalAxes::Rg),
        Some(9 | 10) => return Role::Bump(NormalAxes::Gb),
        Some(8) => return Role::Other("A8L8 height map (channels not decoded)".to_owned()),
        Some(3) => return Role::Detail,
        Some(4) => return Role::Other("Light map".to_owned()),
        Some(5) => return Role::Other("Vector map".to_owned()),
        _ => {}
    }
    let last = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    if ::workspace::stored_picture::is_bumps(path) {
        Role::Bump(NormalAxes::Rg)
    } else if last.contains("detail") || path.to_ascii_lowercase().contains("detail_maps") {
        Role::Detail
    } else if native_render::load::is_base_map_name(path) {
        Role::Base
    } else {
        Role::Other("Mask, change colour, self-illumination, specular or reflection map".to_owned())
    }
}

/// The slot as the API answers it.
pub fn role_json(role: &Role, usage: Option<u16>) -> Value {
    json!({
        "role": role.id(),
        "usage": usage.map(|u| usage_name(u).map_or_else(|| format!("{u}"), str::to_owned)),
        "applied": role.applied(),
        "how": role.describe(),
    })
}

/// A decoded bump texel as a unit tangent-space normal.
pub fn decode_normal(c: [u8; 3], axes: NormalAxes) -> Vec3 {
    let (a, b) = match axes {
        NormalAxes::Rg => (c[0], c[1]),
        NormalAxes::Gb => (c[1], c[2]),
    };
    let x = f32::from(a) / 255.0 * 2.0 - 1.0;
    let y = f32::from(b) / 255.0 * 2.0 - 1.0;
    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
    geometry::normalize([x, y, z])
}

/// A triangle's tangent and bitangent: the directions of +u and +v on it.
/// `None` when its UVs are degenerate.
pub fn tangents(p: [Vec3; 3], uv: [[f32; 2]; 3]) -> Option<(Vec3, Vec3)> {
    let e1 = geometry::sub(p[1], p[0]);
    let e2 = geometry::sub(p[2], p[0]);
    let (du1, dv1) = (uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]);
    let (du2, dv2) = (uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]);
    let det = du1 * dv2 - du2 * dv1;
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let r = 1.0 / det;
    let t = geometry::scale(
        geometry::sub(geometry::scale(e1, dv2), geometry::scale(e2, dv1)),
        r,
    );
    let b = geometry::scale(
        geometry::sub(geometry::scale(e2, du1), geometry::scale(e1, du2)),
        r,
    );
    Some((t, b))
}

/// Normal `n` bent by tangent-space normal `m` in the frame of `t` and `b`
/// (Gram-Schmidt on `n`, handedness from `b`).
pub fn bend(n: Vec3, t: Vec3, b: Vec3, m: Vec3) -> Vec3 {
    let t = geometry::sub(t, geometry::scale(n, geometry::dot(n, t)));
    if geometry::dot(t, t) < 1e-12 {
        return n;
    }
    let t = geometry::normalize(t);
    let side = if geometry::dot(geometry::cross(n, t), b) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let b = geometry::scale(geometry::cross(n, t), side);
    geometry::normalize(geometry::add(
        geometry::add(geometry::scale(t, m[0]), geometry::scale(b, m[1])),
        geometry::scale(n, m[2]),
    ))
}

/// The light Shaded draws by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Towards the light, unit.
    pub dir: Vec3,
    pub ambient: f32,
}

impl Light {
    /// A key light above and left of the camera `basis` (forward, right,
    /// up), with ambient: it turns with the orbit, so a relief reads from
    /// every side.
    pub fn studio(basis: [Vec3; 3]) -> Self {
        let [f, r, u] = basis;
        let dir = geometry::normalize(geometry::add(
            geometry::add(geometry::scale(f, -0.55), geometry::scale(u, 0.65)),
            geometry::scale(r, -0.5),
        ));
        Light { dir, ambient: 0.3 }
    }

    pub fn shade(&self, n: Vec3) -> f32 {
        self.ambient + (1.0 - self.ambient) * geometry::dot(n, self.dir).max(0.0)
    }
}

const GREY: [u8; 3] = [150, 150, 150];

fn unit(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| f32::from(v) / 255.0)
}

/// `mesh` drawn from `orbit` with the draft `bitmap` in slot `role` of the
/// materials in `painted` (a shape's faces, material `None`, are such a
/// material with no base map); every face's colour is its material's base
/// map in `others`, else grey, and every face is lit by [`Light::studio`].
pub fn render_shaded(
    mesh: &Mesh,
    painted: &[u16],
    role: &Role,
    bitmap: Texels<'_>,
    others: &HashMap<u16, Texels<'_>>,
    camera: Option<Camera>,
    size: [u32; 2],
) -> Drawn {
    render_lit(mesh, painted, role, bitmap, others, camera, size, false, 1.0)
}

/// How narrow the shine of [`render_lit`] is, and how bright.
const SHINE: (f32, f32) = (32.0, 0.7);

/// [`render_shaded`], with a highlight of the light on every face where it
/// `shines`. Picture AI holds the same auto exposure for every finish.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_lit(
    mesh: &Mesh,
    painted: &[u16],
    role: &Role,
    bitmap: Texels<'_>,
    others: &HashMap<u16, Texels<'_>>,
    camera: Option<Camera>,
    size: [u32; 2],
    shines: bool,
    gain: f32,
) -> Drawn {
    let mut canvas = Canvas::new(size, BACKGROUND);
    let Some(camera) = camera else {
        return Drawn {
            canvas,
            triangles: 0,
            painted: 0,
        };
    };
    let basis = camera.basis();
    let light = Light::studio(basis);
    let to_eye = geometry::scale(basis[0], -1.0);
    let half = geometry::normalize(geometry::add(light.dir, to_eye));
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let aspect = w / h;
    let screen: Vec<Option<[f32; 3]>> = mesh
        .positions
        .iter()
        .map(|&p| model_view::project(&camera, aspect, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d]))
        .collect();
    let (mut triangles, mut shown) = (0, 0);
    let left_out = mesh.left_out(painted);
    for &(t, material) in &mesh.triangles {
        if material.is_some_and(|m| left_out.contains(&m)) {
            continue;
        }
        let [a, b, c] = t.map(|i| i as usize);
        let (Some(Some(pa)), Some(Some(pb)), Some(Some(pc))) =
            (screen.get(a), screen.get(b), screen.get(c))
        else {
            continue;
        };
        let (Some(&ua), Some(&ub), Some(&uc)) = (mesh.uvs.get(a), mesh.uvs.get(b), mesh.uvs.get(c))
        else {
            continue;
        };
        triangles += 1;
        let p = [mesh.positions[a], mesh.positions[b], mesh.positions[c]];
        let face = geometry::normalize(geometry::cross(
            geometry::sub(p[1], p[0]),
            geometry::sub(p[2], p[0]),
        ));
        let normal = |i: usize| {
            mesh.normals
                .get(i)
                .copied()
                .filter(|n| geometry::dot(*n, *n) > 1e-12)
                .unwrap_or(face)
        };
        let ns = [normal(a), normal(b), normal(c)];
        let frame = tangents(p, [ua, ub, uc]);
        let ours = material.is_none_or(|m| painted.contains(&m));
        if ours {
            shown += 1;
        }
        let base = material.and_then(|m| others.get(&m).copied());
        canvas.triangle_with([*pa, *pb, *pc], |wt| {
            let uv = [
                wt[0] * ua[0] + wt[1] * ub[0] + wt[2] * uc[0],
                wt[0] * ua[1] + wt[1] * ub[1] + wt[2] * uc[1],
            ];
            let mut n = geometry::normalize(std::array::from_fn(|k| {
                wt[0] * ns[0][k] + wt[1] * ns[1][k] + wt[2] * ns[2][k]
            }));
            if geometry::dot(n, to_eye) < 0.0 {
                n = geometry::scale(n, -1.0);
            }
            let under = unit(base.map_or(GREY, |t| t.sample(uv)));
            let colour = match (ours, role) {
                (true, Role::Base) => unit(bitmap.sample(uv)),
                (true, Role::Detail) => {
                    let d = unit(bitmap.sample(uv));
                    std::array::from_fn(|k| under[k] * d[k] * 2.0)
                }
                (true, Role::Bump(axes)) => {
                    if let Some((tu, tv)) = frame {
                        n = bend(n, tu, tv, decode_normal(bitmap.sample(uv), *axes));
                    }
                    under
                }
                _ => under,
            };
            let s = light.shade(n);
            let shine = if shines {
                geometry::dot(n, half).max(0.0).powf(SHINE.0) * SHINE.1
            } else {
                0.0
            };
            let lit = colour.map(|v| v * s + shine);
            let lit = if gain == 1.0 { lit } else { crate::app::object_light::brighten(lit, gain) };
            lit.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8)
        });
    }
    Drawn {
        canvas,
        triangles,
        painted: shown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model_view::Orbit;

    #[test]
    fn the_slot_comes_from_the_usage_then_the_name() {
        assert_eq!(
            role_of(Some(2), "x\\tire"),
            Role::Bump(NormalAxes::Rg),
            "height map"
        );
        assert_eq!(
            role_of(Some(9), "x\\tire"),
            Role::Bump(NormalAxes::Gb),
            "g8b8"
        );
        assert_eq!(role_of(Some(3), "x\\tire"), Role::Detail);
        assert!(
            !role_of(Some(8), "x\\tire").applied(),
            "a8l8 is not guessed"
        );
        assert!(!role_of(Some(4), "x\\lm").applied(), "light map");
        assert_eq!(
            role_of(Some(1), "objects\\warthog\\bitmaps\\tires_bump"),
            Role::Bump(NormalAxes::Rg)
        );
        assert_eq!(
            role_of(None, "objects\\warthog\\bitmaps\\warthog"),
            Role::Base
        );
        assert_eq!(
            role_of(Some(1), "shaders\\detail_maps\\metal"),
            Role::Detail
        );
        assert!(
            !role_of(Some(1), "objects\\warthog\\bitmaps\\warthog_cc").applied(),
            "change colour"
        );
        assert_eq!(usage_name(2), Some("height_map"));
        assert_eq!(usage_name(99), None);
        let j = role_json(&Role::Bump(NormalAxes::Rg), Some(2));
        assert_eq!(
            (
                j["role"].as_str(),
                j["usage"].as_str(),
                j["applied"].as_bool()
            ),
            (Some("bump"), Some("height_map"), Some(true))
        );
    }

    #[test]
    fn a_flat_normal_is_the_surface_and_a_tilt_follows_the_tangent() {
        let flat = decode_normal([128, 128, 255], NormalAxes::Rg);
        assert!(flat[2] > 0.999, "{flat:?}");
        let n = [0.0, 0.0, 1.0];
        let (t, b) = tangents(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        )
        .unwrap();
        assert_eq!((t, b), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        let bent = bend(n, t, b, flat);
        assert!(geometry::dot(bent, n) > 0.999);
        let right = bend(n, t, b, decode_normal([255, 128, 128], NormalAxes::Rg));
        assert!(right[0] > 0.9, "x leans along +u: {right:?}");
        let up = bend(n, t, b, decode_normal([0, 128, 255], NormalAxes::Gb));
        assert!(up[1] > 0.9, "G8B8 reads y from blue: {up:?}");
        // A mirrored UV (u running the other way) flips the tangent, not the result's side of the surface.
        let (tm, bm) = tangents(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[1.0, 0.0], [0.0, 0.0], [1.0, 1.0]],
        )
        .unwrap();
        assert!(tm[0] < -0.9 && bm[1] > 0.9);
        assert!(bend(n, tm, bm, decode_normal([255, 128, 128], NormalAxes::Rg))[0] < -0.9);
        assert!(
            tangents([[0.0; 3]; 3], [[0.5, 0.5]; 3]).is_none(),
            "degenerate UVs"
        );
    }

    /// A square facing the default front camera (yaw 0 looks along -x),
    /// material 0, u along +y and v along -z.
    fn square() -> Mesh {
        Mesh {
            positions: vec![
                [0.0, -1.0, -1.0],
                [0.0, 1.0, -1.0],
                [0.0, 1.0, 1.0],
                [0.0, -1.0, 1.0],
            ],
            uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            normals: vec![[1.0, 0.0, 0.0]; 4],
            triangles: vec![([0, 1, 2], Some(0)), ([0, 2, 3], Some(0))],
            ..Mesh::default()
        }
    }

    const FRONT: Orbit = Orbit {
        yaw: 0.0,
        pitch: 0.0,
        zoom: 1.0,
        on: None,
        moved: [0.0; 3],
        held: None,
    };

    /// The pixels the square covers.
    fn covered(d: &Drawn) -> Vec<[u8; 3]> {
        let bg = BACKGROUND.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        let px: Vec<[u8; 3]> = d
            .canvas
            .rgba
            .chunks_exact(4)
            .map(|p| [p[0], p[1], p[2]])
            .filter(|p| *p != bg)
            .collect();
        assert!(px.len() > 400, "the square fills the picture: {}", px.len());
        px
    }

    fn mean(d: &Drawn) -> [f32; 3] {
        let px = covered(d);
        std::array::from_fn(|k| px.iter().map(|p| f32::from(p[k])).sum::<f32>() / px.len() as f32)
    }

    fn brightness(d: &Drawn) -> f32 {
        mean(d).iter().sum()
    }

    /// The square with draft texel `texel` in slot `role` over base map texel `base`.
    fn shaded(role: &Role, texel: [u8; 4], base: [u8; 4]) -> Drawn {
        let draft = Texels {
            width: 1,
            height: 1,
            rgba: &texel,
        };
        let mut others = HashMap::new();
        others.insert(
            0u16,
            Texels {
                width: 1,
                height: 1,
                rgba: &base,
            },
        );
        let (mesh, size) = (square(), [64, 64]);
        let camera = mesh.bounds().map(|b| FRONT.camera(b, size));
        render_shaded(&mesh, &[0], role, draft, &others, camera, size)
    }

    #[test]
    fn a_bump_draft_lights_the_base_and_a_tilt_turns_it_to_or_from_the_light() {
        let bump = Role::Bump(NormalAxes::Rg);
        let green = [20, 200, 20, 255];
        let flat = shaded(&bump, [128, 128, 255, 255], green);
        let m = mean(&flat);
        assert!(
            m[1] > 2.0 * m[0] && m[1] > 2.0 * m[2],
            "the colour is the base map's, not the normal map's blue: {m:?}"
        );
        assert_eq!(flat.painted, 2);
        // The key light is up and to the left of the camera: here -y. u runs
        // along +y, so +x in the normal map leans away from it. Half a
        // tilt either way: the flat face is already half turned to it.
        let away = brightness(&shaded(&bump, [191, 128, 128, 255], green));
        let toward = brightness(&shaded(&bump, [64, 128, 128, 255], green));
        let level = brightness(&flat);
        assert!(
            toward > level + 10.0 && level > away + 10.0,
            "toward {toward}, flat {level}, away {away}"
        );
        // A flat normal map shades like the surface with no bump at all.
        let plain = brightness(&shaded(&Role::Other("mask".into()), [9, 9, 9, 255], green));
        assert!((plain - level).abs() < 3.0, "plain {plain}, flat {level}");
    }

    #[test]
    fn a_shine_is_added_to_the_light_and_follows_the_bumps() {
        let lit = |texel: [u8; 4], shines: bool| {
            let draft = Texels {
                width: 1,
                height: 1,
                rgba: &texel,
            };
            let (mesh, size) = (square(), [64, 64]);
            let camera = mesh.bounds().map(|b| FRONT.camera(b, size));
            let role = Role::Bump(NormalAxes::Rg);
            brightness(&render_lit(
                &mesh,
                &[0],
                &role,
                draft,
                &HashMap::new(),
                camera,
                size,
                shines,
                1.0,
            ))
        };
        let added = |[x, y]: [u8; 2]| {
            let texel = [x, y, 255, 255];
            lit(texel, true) - lit(texel, false)
        };
        let flat = added([128, 128]);
        // One of the four leans the way the light is.
        let leaning = [[90, 90], [90, 165], [165, 90], [165, 165]].map(added);
        let most = leaning.into_iter().fold(0.0, f32::max);
        assert!(flat >= 0.0 && most > flat + 10.0, "{flat} {leaning:?}");
    }

    #[test]
    fn base_takes_the_draft_detail_multiplies_and_other_slots_leave_it_out() {
        let base = shaded(&Role::Base, [200, 20, 20, 255], [20, 200, 20, 255]);
        let m = mean(&base);
        assert!(m[0] > 2.0 * m[1], "the draft is the colour: {m:?}");
        let grey = [128, 128, 128, 255];
        let half = brightness(&shaded(&Role::Detail, [128, 128, 128, 255], grey));
        let full = brightness(&shaded(&Role::Detail, [255, 255, 255, 255], grey));
        let none = brightness(&shaded(&Role::Other("mask".into()), [0, 0, 0, 255], grey));
        assert!(
            (half - none).abs() < 4.0,
            "a mid-grey detail keeps the base: {half} {none}"
        );
        assert!(
            full > half * 1.5,
            "a white detail brightens twice: {full} {half}"
        );
        let a = shaded(&Role::Other("mask".into()), [255, 0, 0, 255], grey);
        let b = shaded(&Role::Other("mask".into()), [0, 0, 255, 255], grey);
        assert_eq!(
            a.canvas.rgba, b.canvas.rgba,
            "a slot Shaded does not apply never shows the draft"
        );
        assert!(!Role::Other(String::new()).applied() && Role::Detail.applied());
    }

    #[test]
    fn modes_parse_and_name_their_renderer() {
        for m in Mode::ALL {
            assert_eq!(Mode::parse(m.id()), Some(m));
        }
        assert_eq!(
            Mode::default(),
            Mode::Mapping,
            "Mapping stays the fast default"
        );
        assert_eq!(Mode::Shaded.renderer(), "cpu-shaded");
        assert_eq!(Mode::parse("rendered"), None);
    }
}
