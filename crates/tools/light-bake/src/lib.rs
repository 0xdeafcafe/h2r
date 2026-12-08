//! The light bake's core (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! live-gi.md): the closest-hit BVH and its flattened form for the GPU, the
//! compute tracer with alpha tests, live GI's transport cache of one BSP
//! traced on the CPU, the converged solve per source group, the fit of the
//! groups' strengths to the retail lightmap and the fill.
//!
//! Nothing here knows the disc: it takes triangles, materials, coverage
//! masks and receivers, so its tests build invented rooms (`rooms`). The
//! CLI reads a BSP into those inputs (`h2 lighting bake`) and times the
//! tracer (`h2 lighting rays`). Nothing here draws or runs at play time.
pub mod accumulate;
pub mod bsp;
pub mod bvh;
pub mod cache;
pub mod coalesce;
pub mod denoise;
pub mod finish;
pub mod fit;
pub mod flat;
pub mod group;
pub mod gpu;
mod gpu_fold;
pub mod gpu_paths;
mod gpu_sums;
pub mod level;
pub mod live;
pub mod mask;
pub mod memory;
pub mod pace;
pub mod page_fill;
pub mod paths;
pub mod placed;
pub mod rays;
pub mod receivers;
pub mod receivers_cache;
pub mod repack;
pub mod rooms;
pub mod shade;
pub mod solve;
pub mod sun;
pub mod transport;
pub mod wide;

pub use bsp::{BAKE_VERSION, BspInput, LightBake, PageSpec, ReceiversPrep, SunBake, Tier, bake_bsp, bake_bsp_pages, bake_bsp_progressive, prepare_receivers};
pub use memory::Memory;
pub use pace::GpuShare;
/// The wgpu the bake runs on, for a caller that hands it the game's device.
pub use wgpu;

#[cfg(test)]
mod tests;

pub type V3 = [f32; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> Option<V3> {
    let l = length(a);
    (l.is_finite() && l > 0.0).then(|| scale(a, 1.0 / l))
}
pub fn mul(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
/// [`offset`]'s share of a coordinate's size: Bakery's scale-relative
/// bias ("Baking artifact-free lightmaps", ndotl.wordpress.com, 2018).
pub const RELATIVE_BIAS: f32 = 2e-7;

/// A ray origin off the surface at `p`: lifted `lift` along `n`, and each
/// coordinate moved a further `|p| * RELATIVE_BIAS` to `n`'s side, so the
/// lift stays above the float spacing far from the origin.
/// `gpu_paths.wgsl`'s `lift_off` is the same.
pub fn offset(p: V3, n: V3, lift: f32) -> V3 {
    std::array::from_fn(|i| {
        let side = if n[i] > 0.0 {
            1.0
        } else if n[i] < 0.0 {
            -1.0
        } else {
            0.0
        };
        p[i] + n[i] * lift + side * p[i].abs() * RELATIVE_BIAS
    })
}

/// Rec. 709 luminance, the report's measure.
pub fn luminance(c: V3) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// A static surface's look in the transport: its bounce colour, what it
/// emits at unit strength, and the emission group (one per glowing
/// material) that the fit scales.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Material {
    pub albedo: V3,
    pub emission: V3,
    pub glow: Option<u32>,
}

/// One render triangle of the level: positions, the material's own UV
/// (for its cutout) and the cluster it is drawn in.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [V3; 3],
    pub uv: [[f32; 2]; 3],
    pub material: u32,
    pub cluster: u32,
}

impl Tri {
    pub fn normal(&self) -> Option<V3> {
        unit(cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0])))
    }
    pub fn area(&self) -> f32 {
        0.5 * length(cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0])))
    }
}

/// A material's alpha test at a hit: rays pass where it does not cover.
pub trait Cutout: Sync {
    fn covers(&self, material: u32, uv: [f32; 2]) -> bool;

    /// What [`Cutout::covers`] says for `material` at every `uv`:
    /// `Some(true)` everywhere, `Some(false)` nowhere, `None` where it
    /// depends on the point (the default). The GPU transport traces the
    /// first two on the device and a hit on the third again on the CPU
    /// (`transport::build`).
    fn uniform(&self, _material: u32) -> Option<bool> {
        None
    }

    /// `material`'s coverage as the tracer's grid holds it
    /// ([`mask::Coverage`]), which the compute tracer tests at each hit
    /// itself (`transport::Device::new`). `None` (the default) leaves a
    /// material whose cutout varies to the CPU's [`Cutout::covers`] at each
    /// hit.
    fn sampled(&self, _material: u32) -> Option<mask::Coverage> {
        None
    }
}

/// Every material covers everywhere.
pub struct Solid;
impl Cutout for Solid {
    fn covers(&self, _: u32, _: [f32; 2]) -> bool {
        true
    }
    fn uniform(&self, _: u32) -> Option<bool> {
        Some(true)
    }
}

/// A sky light: the sun's direction towards the sky and the sky (index
/// into the level's skies) whose clusters it lights.
#[derive(Clone, Copy, Debug)]
pub struct SunLight {
    pub direction: V3,
    pub sky: u32,
}

/// A placed light that may have been in the bake: a sphere with linear
/// radial falloff, or a frustum ([`Cone`]), both the split's hypotheses
/// (`solver::lamp`), grouped by their definition. A cone's `radius` is its
/// cutoff and only bounds the search; [`Cone::profile`] decides the share.
#[derive(Clone, Debug)]
pub struct PointLight {
    pub position: V3,
    pub radius: f32,
    pub definition: u32,
    pub cone: Option<Cone>,
}

/// A frustum light's volume, posed as retail poses it
/// (`engine::render::light_gather::volume`, `0x000c1a80`): from the light's
/// position along `axis`, out to `cutoff` depth, with a half extent at depth
/// `z` of `slopes * z + near_extent` along `right` and `up`. Inside it the
/// light is full to `falloff` and fades linearly to zero at `cutoff`; that
/// fade is the hypothesis (retail draws it from an attenuation volume),
/// the fit tests it.
#[derive(Clone, Debug)]
pub struct Cone {
    /// Unit vectors: where the light faces, and across it.
    pub axis: V3,
    pub right: V3,
    pub up: V3,
    /// Half extent per unit depth, along `right` and `up`.
    pub slopes: [f32; 2],
    /// Half extent at the light, along `right` and `up`.
    pub near_extent: [f32; 2],
    pub falloff: f32,
    pub cutoff: f32,
    /// The light's gel, multiplied in where the receiver projects onto it
    /// ([`Cone::gel_uv`]); `None` lights flat.
    pub gel: Option<std::sync::Arc<Gel>>,
}

/// A frustum light's gel as the bake reads it: image 0 of the light's
/// bitmap, level 0, as colours in `[0, 1]` (not gamma-converted: retail
/// multiplies the stored values, `lightaccum_frustum_*_gel_tex`).
#[derive(Clone, Debug, PartialEq)]
pub struct Gel {
    pub width: usize,
    pub height: usize,
    /// Row-major, `width * height` texels.
    pub rgb: Vec<V3>,
}

impl Gel {
    /// `None` for an empty image or one whose size and texels disagree.
    pub fn new(width: usize, height: usize, rgb: Vec<V3>) -> Option<Self> {
        (width > 0 && height > 0 && rgb.len() == width * height).then_some(Self { width, height, rgb })
    }

    /// Bilinear fetch, clamped at the edges, `u` and `v` in `[0, 1]` across
    /// the image (`v` down).
    pub fn sample(&self, u: f32, v: f32) -> V3 {
        let x = (u * self.width as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = (v * self.height as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.rgb[y * self.width + x];
        let top = add(scale(at(x0, y0), 1.0 - fx), scale(at(x1, y0), fx));
        let bottom = add(scale(at(x0, y1), 1.0 - fx), scale(at(x1, y1), fx));
        add(scale(top, 1.0 - fy), scale(bottom, fy))
    }
}

impl Cone {
    /// Where `offset` (the receiver less the light) lands on the gel: the
    /// frustum's cross-section at its depth mapped to `[0, 1]` each way,
    /// `u` along `right`, `v` against `up`. Retail's frame block
    /// (`0x000497a0`) holds each projection row as `(axis cross / extent +
    /// forward) * half` over `forward` (`q`), which is `0.5 + 0.5 * x /
    /// extent`; the signs of the two axes are not traced (**S**).
    pub fn gel_uv(&self, offset: V3) -> [f32; 2] {
        let z = dot(offset, self.axis);
        let across = |v: V3, i: usize| {
            let extent = self.slopes[i] * z + self.near_extent[i];
            if extent > 0.0 { (dot(offset, v) / extent).clamp(-1.0, 1.0) } else { 0.0 }
        };
        [0.5 + 0.5 * across(self.right, 0), 0.5 - 0.5 * across(self.up, 1)]
    }

    /// The share of unit strength at `offset`, the receiver's position less
    /// the light's: `None` behind the light, past the cutoff or outside the
    /// frustum's sides. With a gel, times its luminance where `offset`
    /// projects onto it (a group is one scale per channel, so the tint is
    /// not carried).
    pub fn profile(&self, offset: V3) -> Option<f32> {
        let fade = self.fade(offset)?;
        Some(match &self.gel {
            Some(gel) => {
                let [u, v] = self.gel_uv(offset);
                fade * luminance(gel.sample(u, v))
            }
            None => fade,
        })
    }

    /// [`Cone::profile`] without the gel.
    fn fade(&self, offset: V3) -> Option<f32> {
        let z = dot(offset, self.axis);
        if !(z > 0.0 && z < self.cutoff) {
            return None;
        }
        let side = |v: V3, i: usize| dot(offset, v).abs() <= self.slopes[i] * z + self.near_extent[i];
        if !(side(self.right, 0) && side(self.up, 1)) {
            return None;
        }
        Some(if z <= self.falloff {
            1.0
        } else {
            (self.cutoff - z) / (self.cutoff - self.falloff)
        })
    }
}

/// What the level is lit by, before the fit gives each group a strength.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub suns: Vec<SunLight>,
    /// Sky of each cluster (`None`: its rays that leave are dark).
    pub cluster_sky: Vec<Option<u32>>,
    pub skies: u32,
    pub lights: Vec<PointLight>,
    /// Glow groups (`Material::glow` indexes these).
    pub glows: u32,
    /// Light definitions (`PointLight::definition` indexes these).
    pub definitions: u32,
    /// Each light definition's colour: its `ligh` tag's diffuse colour at
    /// the upper intensity bound (`ligh +0x64`), what retail colours a
    /// placement of it with. The fit scales a definition by one strength
    /// over this hue ([`Sources::tint`]); a definition past the end, or
    /// with a black colour, is white.
    pub light_colours: Vec<V3>,
}

impl Sources {
    /// The hue group `g`'s fitted strength is held to
    /// (docs/engine/native-render/lighting/fit-tints.md): a placed light
    /// definition's colour, its brightest channel 1; white for a glow,
    /// whose emission carries its material's colour already; `None` for a
    /// sun or a sky, fitted per channel.
    pub fn tint(&self, g: Group) -> Option<V3> {
        match g {
            Group::Sun(_) | Group::Sky(_) => None,
            Group::Glow(_) => Some([1.0; 3]),
            Group::Light(k) => Some(hue(self.light_colours.get(k as usize).copied().unwrap_or([1.0; 3]))),
        }
    }
}

/// `c` with its brightest channel 1; white when it has no light or does
/// not read.
pub fn hue(c: V3) -> V3 {
    let top = c.iter().copied().fold(0.0f32, f32::max);
    if !(top > 0.0 && top.is_finite()) || c.iter().any(|x| !x.is_finite()) {
        return [1.0; 3];
    }
    c.map(|x| x.max(0.0) / top)
}

/// The static level the bake traces.
pub struct World<'a> {
    pub tris: Vec<Tri>,
    pub materials: Vec<Material>,
    pub cutout: &'a dyn Cutout,
    pub bvh: bvh::Bvh,
    /// The level's water surfaces: not in `tris`, so no ray meets them (the
    /// bed under water is lit and seen through it); the live light's
    /// water senders ([`live`], docs/engine/native-render/lighting/live-bounce.md,
    /// "Water"). Empty unless the loader fills it.
    pub water: Vec<Tri>,
}

impl<'a> World<'a> {
    pub fn new(tris: Vec<Tri>, materials: Vec<Material>, cutout: &'a dyn Cutout) -> Self {
        let bvh = bvh::Bvh::new(&tris);
        Self {
            tris,
            materials,
            cutout,
            bvh,
            water: Vec::new(),
        }
    }

    pub fn closest(&self, origin: V3, dir: V3, limit: f32) -> Option<bvh::Hit> {
        self.bvh
            .closest(&self.tris, self.cutout, origin, dir, limit)
    }

    pub fn blocked(&self, origin: V3, dir: V3, limit: f32) -> bool {
        self.closest(origin, dir, limit).is_some()
    }

    /// Whether `material` is a card: a cutout whose coverage depends on the
    /// point (tree leaves, grates; [`Cutout::uniform`] is `None`). A card
    /// is a sheet with no inside, drawn from both sides, so a ray that
    /// meets its back face has not leaked out of a solid: it lights and
    /// bounces off the side it met (`paths::path`, `transport`). A solid
    /// material's back face is a leak.
    pub fn is_card(&self, material: u32) -> bool {
        self.cutout.uniform(material).is_none()
    }
}

/// One source group the fit scales: the solve is linear in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub enum Group {
    Sun(u32),
    Sky(u32),
    Glow(u32),
    Light(u32),
}

impl Group {
    pub fn all(s: &Sources) -> Vec<Group> {
        let mut g: Vec<Group> = (0..s.suns.len() as u32).map(Group::Sun).collect();
        g.extend((0..s.skies).map(Group::Sky));
        g.extend((0..s.glows).map(Group::Glow));
        g.extend((0..s.definitions).map(Group::Light));
        g
    }
}
