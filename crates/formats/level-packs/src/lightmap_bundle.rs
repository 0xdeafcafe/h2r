//! The lightmap bundle (`.h2lm`): the pages one BSP's lighting is drawn
//! from, in one of two bases (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The layout", "Install" and "The evaluator"; Halo 3's basis is
//! docs/games/h3/lighting.md).
//!
//! File: the magic [`MAGIC`], the version (u32 LE), the manifest's byte
//! length (u32 LE), the manifest as TOML, then every layer blob in the order
//! the manifest lists them. Each blob's SHA-256 is in the manifest and is
//! checked on [`Bundle::read`]. [`Bundle::write`] puts those bytes in a zstd
//! frame ([`crate::frame`]); the readers take a file in one or bare.
//!
//! Layers, per page and mip (`p<page>.m<mip>.<name>`), then per vertex
//! stream (`v<stream>.<name>`, one texel a vertex, no mips):
//!
//! | Basis | Layers |
//! |---|---|
//! | [`Basis::Halo2`] | `ambient` (`Rgb9e5Ufloat`), `red`, `green`, `blue` (`Rgba8Snorm`, a channel's linear SH over its ambient, tangent frame) and one `sun<n>` (`Rgba8Snorm`) for each sky light in the manifest: [`Level`] |
//! | [`Basis::Halo3`] | `sh0` to `sh3` (`Rgba16Float`): `rgb` the world-space linear SH coefficient `k` of red, green and blue; `w` of `sh0`, `sh1`, `sh2` the dominant light's red, green, blue, of `sh3` zero: [`ShLevel`] |
//!
//! A [`Basis::Halo2`] page may carry a `shade<n>` layer (`Rg8Unorm`) a sun
//! after its base mips, `p<page>.m<mip>.shade<n>` with mips of its own
//! (docs/engine/native-render/lighting/lighting-tiers.md, "Retail: the
//! shade layer"): the sun's edge as a signed distance and a penumbra
//! width, over the page's crop at the page's shade density ([`Shade`],
//! [`ShadeShape`]).
//!
//! Texels are row-major; mip `m` of a page is `max(1, size >> m)` on each
//! side. [`irradiance`] evaluates a texel of either basis, and
//! [`Bundle::drawn_shade`] rebuilds the shade the arm draws.
use hostfs as fs;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{relight::sun_directory};
use content_hash::Sha256;

pub mod irradiance;
pub mod measure;
pub mod packed;
pub use irradiance::{Frame, Sample, Texel, WorldSh, irradiance};
pub use packed::ChartRemap;

/// The first four bytes of a bundle.
pub const MAGIC: [u8; 4] = *b"H2LM";
/// The layout this code writes and reads. Version 3 added the `shade`
/// layers, version 4 the repacked charts ([`Manifest::packed`]); an older
/// file is refused by name ([`BundleError::Outdated`]).
pub const VERSION: u32 = 4;
/// `SPREAD`: the shade texels on each side of a sun's edge the `shade`
/// layer's distance spans. `d` is 0.5 on the edge and 0 and 1 this far
/// from it, and `p`, the penumbra's half width, is stored over it.
pub const SHADE_SPREAD: f32 = 4.0;
/// The shade densities a page may take: shade texels a page texel on each
/// axis.
pub const SHADE_DENSITIES: [u32; 4] = [1, 2, 4, 8];
/// The longest edge a layer may have.
pub const MAX_EDGE: u32 = 4096;
/// Bytes a `shade` texel holds (`Rg8Unorm`).
pub const SHADE_TEXEL_BYTES: u64 = 2;
/// The directory under the data root that holds the bundles.
pub const DIRECTORY: &str = "lightmaps";
/// A bundle's file extension.
pub const EXTENSION: &str = "h2lm";
/// [`Basis::Halo2`]'s vector scale `s`: a stored vector is the channel's
/// linear SH over its `ambient`, divided by `s`, so `Rgba8Snorm` holds
/// `|vector| <= s`. The bake writes with it (`light_bake::SH_SCALE`).
pub const HALO2_VECTOR_SCALE: f32 = 4.0;

const HEADER: usize = 12;
const MAX_MANIFEST: usize = 1 << 24;
const MAX_MIPS: usize = 16;

/// `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm`. The map's name is
/// reduced as [`sun_directory`] does, so no name leaves the directory.
pub fn path_for(data_root: &Path, map: &str, bsp: u16, state_hash: &Sha256) -> PathBuf {
    data_root
        .join(DIRECTORY)
        .join(sun_directory(map, bsp))
        .join(format!("{state_hash}.{EXTENSION}"))
}

/// The tier a game's own lighting carries when an importer converted it
/// (a Halo 3 level's SH, docs/games/h3/lighting.md): the bake the Lighting
/// row's Retail draws on that level. Our bakes carry a recipe tier.
pub const IMPORT_TIER: &str = "import";

/// The bundles of `basis` under `<data_root>/lightmaps/*-bsp<bsp>/` whose
/// manifest names structure checksum `structure_checksum`, newest first (a
/// tie in time by the path), with their manifests. A file whose manifest
/// does not read is skipped. The directory's map name is not read: a
/// converted level's import and our bake of its served map may name the
/// map differently.
pub fn of_structure(data_root: &Path, bsp: u16, structure_checksum: u32, basis: Basis) -> Vec<(PathBuf, Manifest)> {
    let suffix = format!("-bsp{bsp}");
    let mut found: Vec<(Option<std::time::SystemTime>, PathBuf)> = Vec::new();
    let Ok(dirs) = fs::read_dir(data_root.join(DIRECTORY)) else { return Vec::new() };
    for dir in dirs.flatten() {
        if !dir.file_name().to_string_lossy().ends_with(&suffix) {
            continue;
        }
        for f in fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            let path = f.path();
            if path.extension().is_some_and(|e| e == EXTENSION) {
                let modified = f.metadata().and_then(|m| m.modified()).ok();
                found.push((modified, path));
            }
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    found
        .into_iter()
        .filter_map(|(_, path)| {
            let m = Bundle::read_manifest(&path).ok()?;
            (m.basis == basis && m.bsp == bsp && m.structure_checksum == structure_checksum).then_some((path, m))
        })
        .collect()
}

/// The map checksum of the bake a Play copy of `map` is lit with:
/// `own`, the level's, if one of its bakes names that, else the one of the
/// newest bake. A bake counts when its structure is one of `structures`
/// (each BSP's structure checksum) and the game would read it
/// (`level_light::relight`). None: the level was never baked.
pub fn last_bake(data_root: &Path, map: &str, own: u32, structures: &BTreeMap<u16, u32>) -> Option<u32> {
    let mut newest: Option<(Option<std::time::SystemTime>, u32)> = None;
    for (&bsp, &structure) in structures {
        let dir = data_root.join(DIRECTORY).join(sun_directory(map, bsp));
        for f in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = f.path();
            if path.extension().is_none_or(|e| e != EXTENSION) {
                continue;
            }
            let Ok(m) = Bundle::read_manifest(&path) else { continue };
            let of_it = m.bsp == bsp && m.structure_checksum == structure && m.map.eq_ignore_ascii_case(map);
            if !of_it || m.basis != Basis::Halo2 || m.transfer.is_none() {
                continue;
            }
            if m.map_checksum == own {
                return Some(own);
            }
            let found = (f.metadata().and_then(|m| m.modified()).ok(), m.map_checksum);
            newest = newest.max(Some(found));
        }
    }
    newest.map(|(_, checksum)| checksum)
}

/// What a texel holds, and the frame its normal is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// Our bake on Halo 2's charts: ambient irradiance on the flat normal,
    /// a linear SH vector a channel over it in the texel's tangent frame,
    /// and the suns apart. Pages are [`Page`]s.
    #[default]
    Halo2,
    /// A Halo 3 import: world-space linear SH a channel with the dominant
    /// light folded in, as `static_per_pixel` reads it. Pages are
    /// [`ShPage`]s; there are no suns.
    Halo3,
}

impl Basis {
    /// Bytes a texel in each of this basis's layers.
    pub fn texel_bytes(self) -> u64 {
        match self {
            Self::Halo2 => 4,
            Self::Halo3 => 8,
        }
    }

    /// The layer names of one page mip or stream, in file order.
    fn layer_names(self, suns: usize) -> Vec<String> {
        match self {
            Self::Halo2 => ["ambient", "red", "green", "blue"]
                .map(str::to_owned)
                .into_iter()
                .chain((0..suns).map(|s| format!("sun{s}")))
                .collect(),
            Self::Halo3 => (0..4).map(|k| format!("sh{k}")).collect(),
        }
    }
}

/// How a [`Basis::Halo2`] bake's light stands to the retail page it
/// replaces (gpu-lightmaps.md, "Units"). The light is linear and in page
/// units: a retail page value of 255 is 1. The arm draws `light(n)` where
/// the page's sample was, encoded by this transfer: the one the bake's fit
/// found between the retail page's stored value and linear light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transfer {
    /// The page holds linear light.
    Linear,
    /// The page holds linear light to the power 1 / 2.2.
    Gamma22,
}

impl Transfer {
    /// Linear light in page units as the page's value.
    pub fn encode(self, light: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Linear => light,
            Self::Gamma22 => light.map(|c| c.max(0.0).powf(1.0 / 2.2)),
        }
    }
}

/// A sky light the bake split out into its own layer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    /// The sky's index in the BSP.
    pub sky: u32,
    /// The light's index in that sky.
    pub light: u32,
    /// World-space unit vector from a receiver towards the sun.
    pub direction: [f32; 3],
    /// `k`: the sun's strength in the units of the bundle's `ambient`
    /// (page units, [`Transfer`]), which the layer-3 arm multiplies the
    /// sun's facing and shade by (gpu-lightmaps.md, "What layer 3 draws").
    /// The bake writes the fit's scale for the sun, the one it lit with;
    /// absent reads as black, no sun term.
    #[serde(default)]
    pub colour: [f32; 3],
}

/// A page's size at mip 0 and its mip count, and its shade layers'.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageShape {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub mips: u32,
    /// The page's `shade` layers, one a manifest sun; `None` for a page
    /// with none (a Halo 3 page, a page no sun reaches).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shade: Option<ShadeShape>,
}

/// Where a page's `shade` layers lie and their size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadeShape {
    /// The page texels the layers cover, `[x, y, width, height]` at the
    /// base layers' mip 0: the covered texels' bounding rectangle and the
    /// gutter.
    pub crop: [u32; 4],
    /// Mip 0's size: the crop times the page's shade density (one of
    /// [`SHADE_DENSITIES`]), or one texel for a page whose `V` is one value.
    pub width: u32,
    pub height: u32,
    pub mips: u32,
}

impl ShadeShape {
    /// Shade texels a page texel on each axis, 0 for a one-texel layer;
    /// `None` for a size that is neither.
    pub fn density(&self) -> Option<u32> {
        let [_, _, w, h] = self.crop;
        if (self.width, self.height) == (1, 1) && (w, h) != (1, 1) {
            return Some(0);
        }
        let d = self.width / w.max(1);
        (SHADE_DENSITIES.contains(&d) && self.width == w * d && self.height == h * d).then_some(d)
    }
}

/// A per-vertex stream's index and vertex count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamShape {
    pub index: u32,
    pub vertices: u32,
}

/// Texels a row of the stream atlas: the texture a renderer lays a
/// bundle's vertex streams out in ([`stream_atlas`]).
pub const STREAM_ATLAS_WIDTH: u32 = 1024;

/// The stream atlas of `streams`: its width and height, and each stream's
/// first texel. Streams are laid end to end in list order, one texel a
/// vertex, row-major in rows of [`STREAM_ATLAS_WIDTH`]; a vertex's texel
/// is [`atlas_texel`] of its stream's first texel plus its index.
pub fn stream_atlas(streams: &[StreamShape]) -> (u32, u32, Vec<u32>) {
    let mut firsts = Vec::with_capacity(streams.len());
    let mut at = 0u32;
    for s in streams {
        firsts.push(at);
        at += s.vertices;
    }
    (STREAM_ATLAS_WIDTH, at.div_ceil(STREAM_ATLAS_WIDTH).max(1), firsts)
}

/// The atlas column and row of atlas texel `t`.
pub fn atlas_texel(t: u32) -> [u32; 2] {
    [t % STREAM_ATLAS_WIDTH, t / STREAM_ATLAS_WIDTH]
}

/// A vertex lit per vertex carries its atlas texel in its lightmap
/// coordinates, column and row in units of `1 / ATLAS_UNIT`: a structure
/// section's lightmap stream (`0x1f`) is normalised `i16` (value times
/// 32767), so it holds both exactly up to 32767.
pub const ATLAS_UNIT: f32 = 32767.0;

/// The lightmap coordinates that address atlas texel `t`.
pub fn atlas_coordinates(t: u32) -> [f32; 2] {
    atlas_texel(t).map(|v| v as f32 / ATLAS_UNIT)
}

/// The atlas texel lightmap coordinates `uv` address
/// ([`atlas_coordinates`]), rounded to the nearest.
pub fn atlas_texel_of(uv: [f32; 2]) -> [u32; 2] {
    uv.map(|v| (v * ATLAS_UNIT).round().max(0.0) as u32)
}

/// What a chart's geometry is in the source BSP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// A cluster's mesh.
    Cluster,
    /// An instanced geometry placement.
    Instance,
}

/// Where one cluster's or instance's lighting is: a page its lightmap
/// coordinates address, or a vertex stream (one texel per mesh vertex, in
/// the mesh's vertex order). Halo 3's keying (docs/games/h3/lighting.md,
/// "Charts"); a [`Basis::Halo2`] bundle keys pages by the retail charts
/// and lists none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chart {
    pub owner: Owner,
    /// The cluster or placement index.
    pub index: u32,
    /// The page, whose whole `[0, 1]` square the coordinates address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// The vertex stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<u32>,
}

/// One layer blob's name, byte length and digest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerDigest {
    pub name: String,
    pub bytes: u64,
    pub digest: Sha256,
}

/// The text at the head of a bundle. [`Bundle::to_bytes`] fills `version`,
/// `pages`, `streams` and `layers` from the bundle, so a caller sets the
/// rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub basis: Basis,
    pub map: String,
    pub map_checksum: u32,
    pub structure_checksum: u32,
    pub bsp: u16,
    /// The BSP's state (gpu-lightmaps.md, "Install"); the file's name.
    pub state_hash: Sha256,
    /// The bake's tier, as the recipe names it (`import` for Halo 3's).
    pub tier: String,
    /// Page size against the retail bitmap: 1, 2 or 4.
    pub scale: u8,
    /// The pages a bake of some pages only took from the bundle before it
    /// ([`Bundle::carry_pages_from`]), in page order: they hold the light of
    /// an earlier state, so what changed since does not bounce onto them.
    /// Empty for a whole bake.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<u32>,
    /// A [`Basis::Halo2`] bake's transfer to the retail page's value.
    /// `None` for Halo 3's, and for a Halo 2 bundle baked before its light
    /// was in page units, which the game refuses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<Transfer>,
    pub suns: Vec<Sun>,
    pub pages: Vec<PageShape>,
    #[serde(default)]
    pub streams: Vec<StreamShape>,
    #[serde(default)]
    pub charts: Vec<Chart>,
    /// A [`Basis::Halo2`] bake's repacked charts ([`packed`]): each retail
    /// chart's rectangle, its place on its bundle page and its scale. A
    /// page none names keeps retail's coordinates, scaled whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packed: Vec<ChartRemap>,
    pub layers: Vec<LayerDigest>,
    /// A [`Basis::Halo3`] level's camera exposure, which the lighting is
    /// drawn under; `None` for Halo 2's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<Exposure>,
    /// The weight map retail's luminance measure reads (`exposure_downsample`'s
    /// `weight_sampler`), for a [`Basis::Halo3`] level; `None` for Halo 2's
    /// and an import before it was carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_weights: Option<ExposureWeights>,
    /// A [`Basis::Halo3`] level's sun as its sky names it ([`SkySun`]);
    /// `None` for Halo 2's and for a level whose sky names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky_sun: Option<SkySun>,
    /// Authored local reflections. Bundles without probes retain their existing lighting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reflection_probes: Vec<ReflectionProbe>,
}

/// An environment cube in the level's texture pack and its world-space anchor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReflectionProbe {
    pub cluster: u32,
    pub position: [f32; 3],
    /// Full-width texture key. TOML integers alone cannot carry its high bit.
    #[serde(with = "reflection_key")]
    pub key: u64,
}

mod reflection_key {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(key: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("{key:016x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        let hex = String::deserialize(deserializer)?;
        u64::from_str_radix(&hex, 16).map_err(serde::de::Error::custom)
    }
}

/// A Halo 3 level's sun as its sky names it (docs/games/h3/dynamic-lighting.md,
/// "The sun"): the last `sky_lights` element of the sky object's render
/// model, which default.xex takes as the real sun (0x8216fbf8) and the
/// lightmaps were baked with. The renderer's live sun, the Sun Glare and
/// the clouds on the level take its direction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkySun {
    /// The scenario's `skies` element the sun is from.
    pub sky: u32,
    /// World-space unit vector from a receiver towards the sun.
    pub direction: [f32; 3],
    /// The light's `intensity` (radiance) times its `solid_angle`, as
    /// 0x8216fbf8 scales it before its own constant.
    pub colour: [f32; 3],
}

/// A Halo 3 level's camera exposure: the exposure fields of the
/// scenario's `camera_effects` (`cfxs`), in stops (docs/games/h3/materials.md,
/// "Exposure"). Retail draws with `g_exposure.x = 0.66943 * 2^stops`,
/// `stops` the target clamped to `[minimum, maximum]`: `exposure` when
/// `auto` is off, else the one its luminance feedback settles on, which
/// aims the frame's measured log2 luminance at `auto_target`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exposure {
    pub auto: bool,
    pub exposure: f32,
    pub minimum: f32,
    pub maximum: f32,
    pub auto_target: f32,
    /// The self-illumination's exposure settings; `None` in a bundle
    /// written before they were carried (`g_alt_exposure.x` is then 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<AltExposure>,
    /// How the stops move toward the target each frame; `None` in a
    /// bundle written before they were carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<Feedback>,
}

/// The `cfxs` fields of the luminance feedback's law (docs/games/h3/materials.md,
/// "Exposure"): default.xex 0x8216b4b8 moves the stops a fraction of the
/// way to the target each frame, and 0x82185b38 measures the frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    /// `cfxs + 0xc`: the largest fraction of the way the stops move in a
    /// frame.
    pub rate: f32,
    /// `cfxs + 0x1c`, in seconds: the stops move only past every target
    /// of this window.
    pub window: f32,
    /// `cfxs + 0x24` (its own setting, flags at `+0x20`): the measure's
    /// blend of the log of the mean luminance into the mean log
    /// luminance (`exposure_downsample`'s `scale`).
    pub blend: f32,
}

/// The weight map of retail's luminance measure: `rasterizer_globals`'
/// default bitmap 7, `auto_exposure_weight` (default.xex 0x82185ff0),
/// `width` by `height` bytes of its `y8` level 0, rows top first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExposureWeights {
    pub width: u32,
    pub height: u32,
    pub texels: Vec<u8>,
}

/// The `cfxs` fields `g_alt_exposure` follows (docs/games/h3/materials.md,
/// "Exposure"): default.xex keeps `alt = stops + (exposure stops -
/// stops) * blend` and draws self-illumination at `2^(alt - exposure
/// stops)` times `g_exposure.x`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AltExposure {
    /// `cfxs + 0xc8`, in stops.
    pub stops: f32,
    /// `cfxs + 0xd8`: how far `alt` follows the exposure's stops.
    pub blend: f32,
}

impl Manifest {
    /// The game's own lighting as an importer converted it
    /// ([`IMPORT_TIER`]), not a bake of ours.
    pub fn is_import(&self) -> bool {
        self.tier == IMPORT_TIER
    }

    /// A [`Basis::Halo2`] manifest with no pages yet.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        map: &str,
        map_checksum: u32,
        structure_checksum: u32,
        bsp: u16,
        state_hash: Sha256,
        tier: &str,
        scale: u8,
        suns: Vec<Sun>,
    ) -> Self {
        Self {
            version: VERSION,
            basis: Basis::Halo2,
            map: map.to_owned(),
            map_checksum,
            structure_checksum,
            bsp,
            state_hash,
            tier: tier.to_owned(),
            scale,
            carried: Vec::new(),
            suns,
            pages: Vec::new(),
            streams: Vec::new(),
            charts: Vec::new(),
            packed: Vec::new(),
            layers: Vec::new(),
            exposure: None,
            exposure_weights: None,
            sky_sun: None,
            reflection_probes: Vec::new(),
            transfer: None,
        }
    }
}

/// One mip of a [`Basis::Halo2`] page (or a vertex stream), texel by texel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    /// `rgb9e5` irradiance ([`rgb9e5_pack`]).
    pub ambient: Vec<u32>,
    /// Red, green and blue linear SH in the tangent frame ([`snorm8_pack`]).
    pub sh: [Vec<[i8; 4]>; 3],
    /// One per manifest sun: `xyz` the direction in the tangent frame, `w`
    /// the baked visibility.
    pub suns: Vec<Vec<[i8; 4]>>,
}

/// One mip of a [`Basis::Halo3`] page (or a vertex stream): four
/// `Rgba16Float` layers ([`f16_pack`]), `sh[k]` = (coefficient `k` of red,
/// green, blue; the dominant light's red, green, blue, 0 for `k` = 0..3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShLevel {
    pub sh: [Vec<[u16; 4]>; 4],
}

impl ShLevel {
    fn len(&self) -> usize {
        self.sh[0].len()
    }
}

/// One [`Basis::Halo2`] lightmap page with its mips, largest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Level>,
    /// The page's `shade` layers; `None` for a page with none, which the
    /// arm draws from `sun.w`.
    pub shade: Option<Shade>,
}

/// A page's `shade` layers (lighting-tiers.md, "Retail: the shade layer"):
/// per sun, `Rg8Unorm` texels of `[d, p]` over the crop. `d` is the signed
/// distance to the sun's edge, lit side up: 0.5 on the edge, 0 and 1 at
/// [`SHADE_SPREAD`] shade texels. `p` is the penumbra's half width over
/// [`SHADE_SPREAD`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shade {
    pub crop: [u32; 4],
    /// Mip 0's size.
    pub width: u32,
    pub height: u32,
    /// Per mip, largest first; per sun, row-major texels.
    pub mips: Vec<Vec<Vec<[u8; 2]>>>,
}

impl Shade {
    pub fn shape(&self) -> ShadeShape {
        ShadeShape {
            crop: self.crop,
            width: self.width,
            height: self.height,
            mips: self.mips.len() as u32,
        }
    }

    /// The bytes its layers hold, every sun and mip.
    pub fn bytes(&self) -> u64 {
        self.mips
            .iter()
            .flatten()
            .map(|l| l.len() as u64 * SHADE_TEXEL_BYTES)
            .sum()
    }
}

/// One [`Basis::Halo3`] lightmap page with its mips, largest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShPage {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<ShLevel>,
}

/// A vertex stream's texels, in its bundle's basis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamData {
    Halo2(Level),
    Halo3(ShLevel),
}

/// Lighting per vertex for geometry lit per vertex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub index: u32,
    pub data: StreamData,
}

impl Stream {
    fn vertices(&self) -> usize {
        match &self.data {
            StreamData::Halo2(l) => l.ambient.len(),
            StreamData::Halo3(l) => l.len(),
        }
    }
}

/// A whole bundle. Pages are in `pages` for [`Basis::Halo2`] and in
/// `sh_pages` for [`Basis::Halo3`]; the other list is empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    pub manifest: Manifest,
    pub pages: Vec<Page>,
    pub sh_pages: Vec<ShPage>,
    pub streams: Vec<Stream>,
}

/// Why a bundle was not written or read.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("lightmap bundle {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("not a lightmap bundle (wrong magic)")]
    BadMagic,
    #[error("lightmap bundle version {found}, this build reads {}", VERSION)]
    BadVersion { found: u32 },
    /// A bundle of an older layout (version 2 has no `shade` layers): the
    /// BSP draws retail until it is baked again.
    #[error("lightmap bundle version {found} is an older layout than this build's {}: bake it again", VERSION)]
    Outdated { found: u32 },
    #[error("lightmap bundle layer {layer} fails its digest")]
    BadDigest { layer: String },
    #[error("lightmap bundle size: {0}")]
    BadSize(String),
    #[error("lightmap bundle manifest: {0}")]
    BadManifest(String),
}

fn mip_dim(size: u32, mip: usize) -> u32 {
    (size >> mip.min(31)).max(1)
}

fn texels(page: &PageShape, mip: usize) -> u64 {
    u64::from(mip_dim(page.width, mip)) * u64::from(mip_dim(page.height, mip))
}

/// The layers a manifest's pages, streams and suns imply: name and byte
/// length, in file order. A page's `shade` layers follow its base mips.
fn expected_layers(m: &Manifest) -> Vec<(String, u64)> {
    let names = m.basis.layer_names(m.suns.len());
    let per = m.basis.texel_bytes();
    let mut out = Vec::new();
    let push = |out: &mut Vec<(String, u64)>, base: String, n: u64| {
        for l in &names {
            out.push((format!("{base}.{l}"), n * per));
        }
    };
    for p in &m.pages {
        for mip in 0..p.mips as usize {
            push(&mut out, format!("p{}.m{mip}", p.index), texels(p, mip));
        }
        if let Some(s) = &p.shade {
            for mip in 0..s.mips as usize {
                let n = u64::from(mip_dim(s.width, mip)) * u64::from(mip_dim(s.height, mip));
                for sun in 0..m.suns.len() {
                    out.push((format!("p{}.m{mip}.shade{sun}", p.index), n * SHADE_TEXEL_BYTES));
                }
            }
        }
    }
    for s in &m.streams {
        push(&mut out, format!("v{}", s.index), u64::from(s.vertices));
    }
    out
}

fn bad(s: String) -> BundleError {
    BundleError::BadSize(s)
}

fn check_shape(m: &Manifest) -> Result<(), BundleError> {
    if !matches!(m.scale, 1 | 2 | 4) {
        return Err(bad(format!("scale {} is not 1, 2 or 4", m.scale)));
    }
    if m.basis == Basis::Halo3 && !m.suns.is_empty() {
        return Err(BundleError::BadManifest(
            "a Halo 3 bundle has its suns folded in and lists none".into(),
        ));
    }
    for p in &m.pages {
        if p.width == 0 || p.height == 0 || p.mips == 0 || p.mips as usize > MAX_MIPS {
            return Err(bad(format!(
                "page {} is {}x{} with {} mips",
                p.index, p.width, p.height, p.mips
            )));
        }
        if let Some(s) = &p.shade {
            if m.basis != Basis::Halo2 {
                return Err(BundleError::BadManifest(format!(
                    "page {} of a Halo 3 bundle has shade layers",
                    p.index
                )));
            }
            let [x, y, w, h] = s.crop;
            let inside = w > 0
                && h > 0
                && u64::from(x) + u64::from(w) <= u64::from(p.width)
                && u64::from(y) + u64::from(h) <= u64::from(p.height);
            if !inside
                || s.density().is_none()
                || s.width > MAX_EDGE
                || s.height > MAX_EDGE
                || s.mips == 0
                || s.mips as usize > MAX_MIPS
            {
                return Err(bad(format!(
                    "page {} shade is {}x{} with {} mips over the crop {:?} of a {}x{} page",
                    p.index, s.width, s.height, s.mips, s.crop, p.width, p.height
                )));
            }
        }
    }
    let unique = |v: Vec<u32>| {
        let mut s = v.clone();
        s.sort_unstable();
        s.dedup();
        s.len() == v.len()
    };
    if !unique(m.pages.iter().map(|p| p.index).collect()) {
        return Err(bad("two pages share an index".into()));
    }
    if !unique(m.streams.iter().map(|s| s.index).collect()) {
        return Err(bad("two vertex streams share an index".into()));
    }
    for c in &m.packed {
        let page = m.pages.iter().find(|p| p.index == c.page);
        let fits = page.is_some_and(|p| {
            let retail = [p.width, p.height].map(|v| v / u32::from(m.scale));
            let [x0, y0, x1, y1] = c.rect;
            let [_, _, px1, py1] = c.placed();
            x0 < x1 && y0 < y1 && x1 <= retail[0] && y1 <= retail[1] && px1 <= p.width && py1 <= p.height
        });
        if m.basis != Basis::Halo2 || !(c.scale.is_finite() && c.scale > 0.0) || !fits {
            return Err(BundleError::BadManifest(format!(
                "packed chart {:?} at {:?} scale {} is not a Halo 2 chart inside page {}",
                c.rect, c.at, c.scale, c.page
            )));
        }
    }
    for c in &m.charts {
        let ok = match (c.page, c.stream) {
            (Some(p), None) => m.pages.iter().any(|s| s.index == p),
            (None, Some(v)) => m.streams.iter().any(|s| s.index == v),
            _ => false,
        };
        if !ok {
            return Err(BundleError::BadManifest(format!(
                "chart {:?} {} names {:?} {:?}: want one page or one stream of the bundle",
                c.owner, c.index, c.page, c.stream
            )));
        }
    }
    Ok(())
}

fn push_texels(out: &mut Vec<u8>, v: &[[i8; 4]]) {
    for t in v {
        out.extend(t.map(|b| b as u8));
    }
}

fn unpack_texels(b: &[u8]) -> Vec<[i8; 4]> {
    b.chunks_exact(4)
        .map(|c| [c[0] as i8, c[1] as i8, c[2] as i8, c[3] as i8])
        .collect()
}

fn push_halves(out: &mut Vec<u8>, v: &[[u16; 4]]) {
    for t in v {
        for h in t {
            out.extend_from_slice(&h.to_le_bytes());
        }
    }
}

fn unpack_halves(b: &[u8]) -> Vec<[u16; 4]> {
    b.chunks_exact(8)
        .map(|c| std::array::from_fn(|i| u16::from_le_bytes([c[2 * i], c[2 * i + 1]])))
        .collect()
}

fn shade_blobs(s: &Shade, suns: usize, index: u32) -> Result<Vec<Vec<u8>>, BundleError> {
    let mut out = Vec::new();
    for (mip, level) in s.mips.iter().enumerate() {
        if level.len() != suns {
            return Err(bad(format!(
                "page {index} shade mip {mip} has {} sun layers, the manifest {suns} suns",
                level.len()
            )));
        }
        for layer in level {
            out.push(layer.iter().flatten().copied().collect());
        }
    }
    Ok(out)
}

fn read_shade<'a>(it: &mut impl Iterator<Item = &'a [u8]>, shape: &ShadeShape, suns: usize) -> Shade {
    Shade {
        crop: shape.crop,
        width: shape.width,
        height: shape.height,
        mips: (0..shape.mips)
            .map(|_| {
                (0..suns)
                    .map(|_| next_blob(it).chunks_exact(2).map(|c| [c[0], c[1]]).collect())
                    .collect()
            })
            .collect(),
    }
}

fn halo2_blobs(l: &Level, suns: usize, what: &str) -> Result<Vec<Vec<u8>>, BundleError> {
    if l.suns.len() != suns {
        return Err(bad(format!(
            "{what} has {} sun layers, the manifest {suns} suns",
            l.suns.len()
        )));
    }
    let mut out = Vec::with_capacity(4 + suns);
    let mut b = Vec::with_capacity(l.ambient.len() * 4);
    for x in &l.ambient {
        b.extend_from_slice(&x.to_le_bytes());
    }
    out.push(b);
    for c in l.sh.iter().chain(&l.suns) {
        let mut b = Vec::with_capacity(c.len() * 4);
        push_texels(&mut b, c);
        out.push(b);
    }
    Ok(out)
}

fn halo3_blobs(l: &ShLevel) -> Vec<Vec<u8>> {
    l.sh.iter()
        .map(|c| {
            let mut b = Vec::with_capacity(c.len() * 8);
            push_halves(&mut b, c);
            b
        })
        .collect()
}

fn next_blob<'a>(it: &mut impl Iterator<Item = &'a [u8]>) -> &'a [u8] {
    it.next().expect("layer list length was checked")
}

fn read_halo2<'a>(it: &mut impl Iterator<Item = &'a [u8]>, suns: usize) -> Level {
    let ambient = next_blob(it)
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    let sh = std::array::from_fn(|_| unpack_texels(next_blob(it)));
    let suns = (0..suns).map(|_| unpack_texels(next_blob(it))).collect();
    Level { ambient, sh, suns }
}

fn read_halo3<'a>(it: &mut impl Iterator<Item = &'a [u8]>) -> ShLevel {
    ShLevel {
        sh: std::array::from_fn(|_| unpack_halves(next_blob(it))),
    }
}

impl Bundle {
    /// A [`Basis::Halo2`] bundle of `pages` and no vertex streams.
    pub fn halo2(manifest: Manifest, pages: Vec<Page>) -> Self {
        Self {
            manifest,
            pages,
            sh_pages: Vec::new(),
            streams: Vec::new(),
        }
    }

    /// Why `previous`'s pages cannot stand in for the pages of a bake of
    /// some pages only, judged from its manifest alone: it is another
    /// basis, density or tier of density, or has other suns (each page
    /// carries a layer a sun), or the map or BSP is another's.
    /// `suns` and `scale` are the new bake's.
    pub fn carry_refusal(previous: &Manifest, bsp: u16, suns: usize, scale: u8) -> Option<String> {
        if previous.basis != Basis::Halo2 {
            return Some("the bundle before it is not a Halo 2 bundle".into());
        }
        if previous.bsp != bsp {
            return Some(format!("the bundle before it is BSP {}'s", previous.bsp));
        }
        if previous.suns.len() != suns {
            return Some(format!("the bundle before it has {} suns, this bake {suns}", previous.suns.len()));
        }
        if previous.scale != scale {
            return Some(format!("the bundle before it has pages at {}x, this bake {scale}x", previous.scale));
        }
        None
    }

    /// Fills this bundle, which holds the pages of a bake of some pages
    /// only, with `previous`'s pages for every index in `all` it lacks, in
    /// page order. Returns how many were carried, which the manifest then
    /// names ([`Manifest::carried`]). An error names the page
    /// that is not in `previous` or is another size: the bake is then
    /// whole.
    pub fn carry_pages_from(&mut self, previous: &Bundle, all: &[(u32, [u32; 2])]) -> Result<usize, String> {
        // A carried page's charts lie where this bake put them, or its
        // texels answer other coordinates.
        let charts = |m: &Manifest, page: u32| -> Vec<ChartRemap> { m.packed.iter().filter(|c| c.page == page).copied().collect() };
        for &(index, _) in all {
            if !self.pages.iter().any(|p| p.index == index) && charts(&previous.manifest, index) != charts(&self.manifest, index) {
                return Err(format!("page {index}'s charts lie elsewhere in the bundle before it"));
            }
        }
        let mut carried = Vec::new();
        let mut pages = Vec::with_capacity(all.len());
        for &(index, size) in all {
            if let Some(i) = self.pages.iter().position(|p| p.index == index) {
                pages.push(self.pages.swap_remove(i));
                continue;
            }
            let old = previous
                .pages
                .iter()
                .find(|p| p.index == index)
                .ok_or_else(|| format!("page {index} is not in the bundle before it"))?;
            if [old.width, old.height] != size {
                return Err(format!(
                    "page {index} is {}x{} in the bundle before it, {}x{} now",
                    old.width, old.height, size[0], size[1]
                ));
            }
            pages.push(old.clone());
            carried.push(index);
        }
        self.pages = pages;
        self.manifest.carried = carried;
        Ok(self.manifest.carried.len())
    }

    /// Coordinates `uv` of retail lightmap page `page`, on the bundle's
    /// page of that number: its chart's remap ([`packed::page_uv`]), or `uv`
    /// where the bundle keeps retail's coordinates there. `None` where the
    /// bundle has no such page.
    pub fn page_uv(&self, page: u32, uv: [f32; 2]) -> Option<[f32; 2]> {
        let p = self.pages.iter().find(|p| p.index == page)?;
        let scale = u32::from(self.manifest.scale.max(1));
        let bundle = [p.width, p.height];
        Some(packed::page_uv(&self.manifest.packed, page, uv, bundle.map(|v| (v / scale).max(1)), bundle))
    }

    /// The manifest's page list, from whichever page list the basis uses.
    fn page_shapes(&self) -> Vec<PageShape> {
        match self.manifest.basis {
            Basis::Halo2 => self
                .pages
                .iter()
                .map(|p| PageShape {
                    index: p.index,
                    width: p.width,
                    height: p.height,
                    mips: p.mips.len() as u32,
                    shade: p.shade.as_ref().map(Shade::shape),
                })
                .collect(),
            Basis::Halo3 => self
                .sh_pages
                .iter()
                .map(|p| PageShape {
                    index: p.index,
                    width: p.width,
                    height: p.height,
                    mips: p.mips.len() as u32,
                    shade: None,
                })
                .collect(),
        }
    }

    /// The file's bytes. The manifest's `version`, `pages`, `streams` and
    /// `layers` are set from the bundle; a layer of the wrong size, or
    /// pages or streams of the other basis, are refused.
    pub fn to_bytes(&self) -> Result<Vec<u8>, BundleError> {
        let mut m = self.manifest.clone();
        m.version = VERSION;
        m.pages = self.page_shapes();
        m.streams = self
            .streams
            .iter()
            .map(|s| StreamShape {
                index: s.index,
                vertices: s.vertices() as u32,
            })
            .collect();
        let other = match m.basis {
            Basis::Halo2 => !self.sh_pages.is_empty(),
            Basis::Halo3 => !self.pages.is_empty(),
        };
        if other {
            return Err(BundleError::BadManifest(format!(
                "a {:?} bundle holds pages of the other basis",
                m.basis
            )));
        }
        check_shape(&m)?;
        let want = expected_layers(&m);
        let mut blobs: Vec<Vec<u8>> = Vec::with_capacity(want.len());
        for p in &self.pages {
            for l in &p.mips {
                blobs.extend(halo2_blobs(l, m.suns.len(), &format!("page {}", p.index))?);
            }
            if let Some(s) = &p.shade {
                blobs.extend(shade_blobs(s, m.suns.len(), p.index)?);
            }
        }
        for p in &self.sh_pages {
            for l in &p.mips {
                blobs.extend(halo3_blobs(l));
            }
        }
        for s in &self.streams {
            match (&s.data, m.basis) {
                (StreamData::Halo2(l), Basis::Halo2) => blobs.extend(halo2_blobs(
                    l,
                    m.suns.len(),
                    &format!("stream {}", s.index),
                )?),
                (StreamData::Halo3(l), Basis::Halo3) => blobs.extend(halo3_blobs(l)),
                _ => {
                    return Err(BundleError::BadManifest(format!(
                        "stream {} is not in the bundle's basis {:?}",
                        s.index, m.basis
                    )));
                }
            }
        }
        if blobs.len() != want.len() {
            return Err(bad(format!(
                "{} layers, the pages and streams imply {}",
                blobs.len(),
                want.len()
            )));
        }
        m.layers = Vec::with_capacity(want.len());
        for ((name, bytes), blob) in want.into_iter().zip(&blobs) {
            if blob.len() as u64 != bytes {
                return Err(bad(format!(
                    "layer {name} is {} bytes, its page implies {bytes}",
                    blob.len()
                )));
            }
            m.layers.push(LayerDigest {
                name,
                bytes,
                digest: Sha256::of(blob),
            });
        }
        let text = toml::to_string(&m).map_err(|e| BundleError::BadManifest(e.to_string()))?;
        let body: usize = blobs.iter().map(Vec::len).sum();
        let mut out = Vec::with_capacity(HEADER + text.len() + body);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
        for b in &blobs {
            out.extend_from_slice(b);
        }
        Ok(out)
    }

    /// Parses and verifies a file's bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, BundleError> {
        if bytes.len() < HEADER || bytes[..4] != MAGIC {
            return Err(BundleError::BadMagic);
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        check_version(version)?;
        let mlen = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        if mlen > MAX_MANIFEST || HEADER + mlen > bytes.len() {
            return Err(bad(format!("manifest of {mlen} bytes")));
        }
        let text = std::str::from_utf8(&bytes[HEADER..HEADER + mlen])
            .map_err(|e| BundleError::BadManifest(e.to_string()))?;
        let manifest: Manifest =
            toml::from_str(text).map_err(|e| BundleError::BadManifest(e.to_string()))?;
        if manifest.version != version {
            return Err(BundleError::BadVersion {
                found: manifest.version,
            });
        }
        check_shape(&manifest)?;
        let want = expected_layers(&manifest);
        let listed_ok = manifest.layers.len() == want.len()
            && manifest
                .layers
                .iter()
                .zip(&want)
                .all(|(l, (n, b))| &l.name == n && l.bytes == *b);
        if !listed_ok {
            return Err(bad("layer list does not match the pages".into()));
        }
        let total: u64 = want.iter().map(|(_, b)| b).sum();
        let body = &bytes[HEADER + mlen..];
        if body.len() as u64 != total {
            return Err(bad(format!(
                "{} bytes of layers, the manifest lists {total}",
                body.len()
            )));
        }
        let mut blobs = Vec::with_capacity(want.len());
        let mut at = 0usize;
        for l in &manifest.layers {
            let blob = &body[at..at + l.bytes as usize];
            at += blob.len();
            if Sha256::of(blob) != l.digest {
                return Err(BundleError::BadDigest {
                    layer: l.name.clone(),
                });
            }
            blobs.push(blob);
        }
        let mut blobs = blobs.into_iter();
        let suns = manifest.suns.len();
        let (mut pages, mut sh_pages, mut streams) = (Vec::new(), Vec::new(), Vec::new());
        for shape in &manifest.pages {
            match manifest.basis {
                Basis::Halo2 => pages.push(Page {
                    index: shape.index,
                    width: shape.width,
                    height: shape.height,
                    mips: (0..shape.mips)
                        .map(|_| read_halo2(&mut blobs, suns))
                        .collect(),
                    shade: shape.shade.as_ref().map(|s| read_shade(&mut blobs, s, suns)),
                }),
                Basis::Halo3 => sh_pages.push(ShPage {
                    index: shape.index,
                    width: shape.width,
                    height: shape.height,
                    mips: (0..shape.mips).map(|_| read_halo3(&mut blobs)).collect(),
                }),
            }
        }
        for shape in &manifest.streams {
            let data = match manifest.basis {
                Basis::Halo2 => StreamData::Halo2(read_halo2(&mut blobs, suns)),
                Basis::Halo3 => StreamData::Halo3(read_halo3(&mut blobs)),
            };
            streams.push(Stream {
                index: shape.index,
                data,
            });
        }
        Ok(Self {
            manifest,
            pages,
            sh_pages,
            streams,
        })
    }

    /// Writes the bundle in a zstd frame ([`crate::frame`]), making the
    /// directory and replacing the file whole.
    pub fn write(&self, path: &Path) -> Result<(), BundleError> {
        let bytes = self.to_bytes()?;
        let io = |source| BundleError::Io {
            path: path.to_owned(),
            source,
        };
        let bytes = crate::frame::pack(&bytes).map_err(io)?;
        crate::write_whole(path, "h2lm.tmp", &bytes).map_err(io)
    }

    /// The other bundles in `kept`'s directory of `kept`'s basis, origin
    /// (an import or a bake of ours, [`Manifest::is_import`]), map, BSP and
    /// structure checksum: the ones writing `kept` replaces. An import never
    /// removes our bake of the same level, nor our bake the import. A writer
    /// removes them so no reader finds a stale one first (a bundle's name
    /// is its state hash, so a changed import is a new file beside the
    /// old). A file of an older layout ([`BundleError::Outdated`]) is named
    /// too; another whose manifest does not read is not.
    pub fn superseded(kept: &Path) -> Result<Vec<PathBuf>, BundleError> {
        let mine = Self::read_manifest(kept)?;
        let Some(dir) = kept.parent() else { return Ok(Vec::new()) };
        let entries = fs::read_dir(dir).map_err(|source| BundleError::Io { path: dir.to_owned(), source })?;
        let mut stale: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p != kept && p.extension().is_some_and(|e| e == EXTENSION))
            .filter(|p| match Self::read_manifest(p) {
                Ok(m) => {
                    m.basis == mine.basis
                        && m.is_import() == mine.is_import()
                        && m.bsp == mine.bsp
                        && m.map.eq_ignore_ascii_case(&mine.map)
                        && m.structure_checksum == mine.structure_checksum
                }
                // An older layout no build reads again; the directory is
                // the map's and the BSP's.
                Err(BundleError::Outdated { .. }) => true,
                Err(_) => false,
            })
            .collect();
        stale.sort();
        Ok(stale)
    }

    /// Files the bundle at `from` under state `state`, at `to`: for a BSP
    /// whose lighting a change left alone, though the change is in the state
    /// (every BSP's hash takes every light of the scenario). The file at
    /// `from` goes once `to` is written. A bundle already at `to` stands.
    pub fn refile(from: &Path, to: &Path, state: &Sha256) -> Result<(), BundleError> {
        if !to.is_file() {
            let mut bundle = Self::read(from)?;
            bundle.manifest.state_hash = *state;
            bundle.write(to)?;
        }
        if from != to {
            fs::remove_file(from).map_err(|source| BundleError::Io { path: from.to_owned(), source })?;
        }
        Ok(())
    }

    /// The manifest at the head of a bundle file, without reading or
    /// checking its layers: what a loader picks a bundle by before
    /// [`Self::read`].
    pub fn read_manifest(path: &Path) -> Result<Manifest, BundleError> {
        use std::io::Read;
        let io = |source| BundleError::Io {
            path: path.to_owned(),
            source,
        };
        let mut f = crate::frame::reader(fs::File::open(path).map_err(io)?).map_err(io)?;
        let mut head = [0u8; HEADER];
        f.read_exact(&mut head).map_err(|_| BundleError::BadMagic)?;
        if head[..4] != MAGIC {
            return Err(BundleError::BadMagic);
        }
        let version = u32::from_le_bytes(head[4..8].try_into().unwrap());
        check_version(version)?;
        let mlen = u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize;
        if mlen > MAX_MANIFEST {
            return Err(bad(format!("manifest of {mlen} bytes")));
        }
        let mut text = vec![0u8; mlen];
        f.read_exact(&mut text).map_err(io)?;
        let text = std::str::from_utf8(&text).map_err(|e| BundleError::BadManifest(e.to_string()))?;
        toml::from_str(text).map_err(|e| BundleError::BadManifest(e.to_string()))
    }

    /// Reads and verifies a bundle, in a zstd frame or bare.
    pub fn read(path: &Path) -> Result<Self, BundleError> {
        let io = |source| BundleError::Io {
            path: path.to_owned(),
            source,
        };
        let bytes = crate::frame::unpack(fs::read(path).map_err(io)?).map_err(io)?;
        Self::from_bytes(&bytes)
    }
}

/// A file's version: [`VERSION`], else refused, by [`BundleError::Outdated`]
/// for an older layout.
fn check_version(found: u32) -> Result<(), BundleError> {
    match found {
        VERSION => Ok(()),
        _ if found < VERSION => Err(BundleError::Outdated { found }),
        _ => Err(BundleError::BadVersion { found }),
    }
}

const E5_BIAS: i32 = 15;
const E5_MANT: i32 = 9;
const E5_MAX_EXP: i32 = 31;
/// The largest value `rgb9e5` holds: `(511 / 512) * 2^16`.
pub const RGB9E5_MAX: f32 = 65408.0;

/// Packs linear RGB into a shared-exponent 9/9/9/5 word (red in the low
/// bits). Negative and NaN components become 0 and large ones clamp to
/// [`RGB9E5_MAX`]. Rounds to nearest.
pub fn rgb9e5_pack(rgb: [f32; 3]) -> u32 {
    let c = rgb.map(|v| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(0.0, RGB9E5_MAX)
        }
    });
    let max = c[0].max(c[1]).max(c[2]);
    // floor(log2(max)) from the float's exponent; anything under 2^-16 is
    // raised to the smallest exponent the format has
    let log2 = if max > 0.0 {
        ((max.to_bits() >> 23) & 0xff) as i32 - 127
    } else {
        i32::MIN
    };
    let denom = |e: i32| 2f32.powi(e - E5_BIAS - E5_MANT);
    let mut exp = log2.max(-E5_BIAS - 1) + 1 + E5_BIAS;
    if ((max / denom(exp)) + 0.5).floor() as i32 == 1 << E5_MANT {
        exp += 1;
    }
    let exp = exp.clamp(0, E5_MAX_EXP);
    let d = denom(exp);
    let m = c.map(|v| (((v / d) + 0.5).floor() as u32).min(511));
    m[0] | m[1] << 9 | m[2] << 18 | (exp as u32) << 27
}

/// The linear RGB an `rgb9e5` word holds.
pub fn rgb9e5_unpack(w: u32) -> [f32; 3] {
    let d = 2f32.powi((w >> 27) as i32 - E5_BIAS - E5_MANT);
    [w & 511, (w >> 9) & 511, (w >> 18) & 511].map(|m| m as f32 * d)
}

/// A value in -1..=1 as `Rgba8Snorm` stores it: the nearest of 127 steps;
/// out of range clamps and NaN is 0.
pub fn snorm8_pack(v: f32) -> i8 {
    if v.is_nan() {
        0
    } else {
        (v.clamp(-1.0, 1.0) * 127.0).round() as i8
    }
}

/// The value an `Rgba8Snorm` byte holds (-128 reads as -1, as the GPU does).
pub fn snorm8_unpack(b: i8) -> f32 {
    (f32::from(b) / 127.0).max(-1.0)
}

/// The largest finite half float.
pub const F16_MAX: f32 = 65504.0;

/// A value as an IEEE half float (`Rgba16Float`'s components), rounded to
/// nearest even. Out of range clamps to [`F16_MAX`] and NaN is 0.
pub fn f16_pack(v: f32) -> u16 {
    if v.is_nan() {
        return 0;
    }
    let v = v.clamp(-F16_MAX, F16_MAX);
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let a = v.abs();
    if a < 2f32.powi(-14) {
        // subnormal (or zero): steps of 2^-24; 1024 steps is the smallest
        // normal, which the same bits encode
        return sign | (a * 2f32.powi(24)).round_ties_even() as u16;
    }
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mant = bits & 0x7f_ffff;
    let mut h = ((exp as u32) << 10) | (mant >> 13);
    let rest = mant & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && h & 1 == 1) {
        // a carry out of the mantissa steps the exponent, which is right
        h += 1;
    }
    sign | h as u16
}

/// The value a half float holds.
pub fn f16_unpack(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let mant = f32::from(h & 0x3ff);
    sign * match exp {
        0 => mant * 2f32.powi(-24),
        31 if mant == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + mant / 1024.0) * 2f32.powi(e - 15),
    }
}

#[cfg(test)]
mod tests;
