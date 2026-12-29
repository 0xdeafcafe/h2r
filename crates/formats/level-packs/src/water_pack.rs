//! The water pack (`.h2wp`): a BSP's water surfaces and the looks they
//! draw with, outside the built map (docs/engine/native-render/water.md,
//! "The water pack").
//!
//! A water surface is a triangle mesh whose vertices carry, beside a
//! world vertex's position, texture coordinates, frame and lightmap
//! coordinates, the water's own per-vertex values ([`Vertex::water`]:
//! Halo 3's water vertex stream, `POSITION1..3`). The renderer
//! tessellates and displaces it (`native_render::water`). Nothing here is
//! one game's: a look is the water shader's options, values and maps by
//! key in the BSP's texture pack (`crate::texture_pack`).
//!
//! File, little-endian: the magic [`MAGIC`], the version (u32), the
//! structure checksum of the BSP (u32), the look count (u32), the surface
//! count (u32), the underwater setting count (u32); per look its name (u16 length, UTF-8), [`Options`] (8
//! bytes), [`param::COUNT`] `f32`, and [`MAPS`] maps (key u64, [`Layout`]
//! u8, layers u8, clamp u8, a zero byte); per surface its look (u16), a
//! zero u16, its lightmap page (i32, -1 for none), its cluster (u32), the
//! vertex count (u32), the triangle count (u32), the vertices
//! ([`Vertex::FLOATS`] `f32` each) and the triangles (three u32 each); then
//! per underwater setting ([`Underwater`]) its name (u16 length, UTF-8), the
//! murkiness (`f32`), the fog colour (three `f32`) and its volume count (u32),
//! per volume ([`Volume`]) its flow (three `f32`), its plane count (u32) and
//! the planes (four `f32` each); a pack before version 7 has no volumes;
//! then a byte, 1 when the pack carries [`Ripples`]: the pattern map (as
//! a look's map), the definition count (u32), per definition its name
//! (u16 length, UTF-8), its header (u32), its entry count (u8) and the
//! entries (eight `f32` each), the material count (u32), per material its
//! name (u16 length, UTF-8) and three definition indices (i16, -1 none).

use hostfs as fs;
use std::{
    io,
    path::{Path, PathBuf},
};

use crate::relight::sun_directory;

/// The first four bytes of a pack.
pub const MAGIC: [u8; 4] = *b"H2WP";
/// The layout this code writes and reads.
pub const VERSION: u32 = 7;
/// The first layout whose underwater settings hold their volumes.
const VOLUMES_FROM: u32 = 7;
/// The oldest layout still read: its looks hold [`param::COUNT_V3`] values,
/// the slope layers none.
pub const OLDEST: u32 = 3;
/// A pack's file name in its BSP's directory (the texture pack's,
/// `crate::texture_pack::DIRECTORY`).
pub const FILE: &str = "water.h2wp";

/// The pack of `map`'s BSP `bsp`: `<data>/materials/<map>-bsp<N>/water.h2wp`.
pub fn path_for(data_root: &Path, map: &str, bsp: u16) -> PathBuf {
    data_root.join(crate::texture_pack::DIRECTORY).join(sun_directory(map, bsp)).join(FILE)
}

/// The look's values, by index into [`Look::params`]. A vector takes the
/// consecutive slots its comment gives.
pub mod param {
    /// The slope maps' range, x and y: a texel `s` is the slope
    /// `s * range - range / 2`.
    pub const SLOPE_RANGE: usize = 0;
    /// Paired normals use the full signed range. These two values hold
    /// the base normal's UV scroll per second, alongside SLOPE_SCROLL
    /// for the detail normal. The two transforms stay in their own slots.
    pub const NORMAL_SCROLL: usize = SLOPE_RANGE;
    /// The displacement array's transform (scale x, y, offset x, y): the
    /// main wave's coordinates.
    pub const DISPLACEMENT_XFORM: usize = 2;
    /// The slope array's transform (4): the aux wave's coordinates.
    pub const SLOPE_XFORM: usize = 6;
    /// The detail slope's scale of the main wave's coordinates (x, y) and
    /// of its slice (z).
    pub const DETAIL_SLOPE_SCALE: usize = 10;
    /// How much the detail slope adds.
    pub const DETAIL_SLOPE_STEEPNESS: usize = 13;
    /// The displacement array's range, x, y, z: as [`SLOPE_RANGE`].
    pub const DISPLACEMENT_RANGE: usize = 14;
    /// The main and aux waves' heights.
    pub const WAVE_HEIGHT: usize = 17;
    pub const WAVE_HEIGHT_AUX: usize = 18;
    /// The choppiness forward, backward and side (3).
    pub const CHOPPINESS: usize = 19;
    /// The distance over which the waves' slope fades.
    pub const WAVE_VISUAL_DAMPING_DISTANCE: usize = 22;
    /// The depth over which a depth-shaped water reaches full waves.
    pub const GLOBALSHAPE_INFLUENCE_DEPTH: usize = 23;
    pub const WATERCOLOR_COEFFICIENT: usize = 24;
    pub const REFLECTION_COEFFICIENT: usize = 25;
    pub const SUNSPOT_CUT: usize = 26;
    pub const SHADOW_INTENSITY_MARK: usize = 27;
    pub const REFRACTION_TEXCOORD_SHIFT: usize = 28;
    pub const WATER_MURKINESS: usize = 29;
    pub const REFRACTION_EXTINCT_DISTANCE: usize = 30;
    pub const MINIMAL_WAVE_DISTURBANCE: usize = 31;
    pub const REFRACTION_DEPTH_DOMINANT_RATIO: usize = 32;
    pub const BANKALPHA_INFLUENCE_DEPTH: usize = 33;
    pub const FRESNEL_COEFFICIENT: usize = 34;
    /// The diffuse colour (3).
    pub const WATER_DIFFUSE: usize = 35;
    /// The foam map's and its detail map's transforms (4 each).
    pub const FOAM_XFORM: usize = 38;
    pub const FOAM_DETAIL_XFORM: usize = 42;
    pub const FOAM_HEIGHT: usize = 46;
    pub const FOAM_POW: usize = 47;
    /// Seconds the main and aux waves take through their arrays' slices
    /// (0: still).
    pub const TIME_WARP_PERIOD: usize = 48;
    pub const TIME_WARP_AUX_PERIOD: usize = 49;
    /// How far the slope array's, the foam map's and the foam detail
    /// map's offsets move a second, x and y (2 each).
    pub const SLOPE_SCROLL: usize = 50;
    pub const FOAM_SCROLL: usize = 52;
    pub const FOAM_DETAIL_SCROLL: usize = 54;
    /// The flat water colour of a look without a colour map (3).
    pub const WATER_COLOR_PURE: usize = 56;
    /// The slope layers (up to [`LAYERS`]): each [`LAYER_FLOATS`] values, the
    /// transform (scale x, y, offset x, y), the scroll (x, y a second) and
    /// the weight of the layer's slope in the sum. A layer adds its slope
    /// to the aux wave's and the detail's; a layer of weight 0 draws
    /// nothing.
    pub const LAYER: usize = 59;
    /// The slope layers a look holds.
    pub const LAYERS: usize = 4;
    /// The values of one layer.
    pub const LAYER_FLOATS: usize = 7;
    /// The values a version 3 pack's look held.
    pub const COUNT_V3: usize = 59;
    pub const COUNT_V4: usize = LAYER + LAYERS * LAYER_FLOATS;
    /// Optional screen-space reflection tints and opacities (RGBA).
    /// Both opacities zero leave the ordinary Fresnel calculation in place.
    pub const FACING: usize = COUNT_V4;
    pub const GRAZING: usize = FACING + 4;
    /// Texture level bias for the slope array. Zero uses the pixel footprint.
    pub const SLOPE_LOD_BIAS: usize = GRAZING + 4;
    /// The values a version 5 pack's look held.
    pub const COUNT_V5: usize = SLOPE_LOD_BIAS + 1;
    /// How far the displacement array's offset (the main wave's
    /// coordinates) moves a second, x and y. Paired normals scroll the
    /// base normal by [`NORMAL_SCROLL`] instead.
    pub const DISPLACEMENT_SCROLL: usize = COUNT_V5;
    pub const COUNT: usize = DISPLACEMENT_SCROLL + 2;
}

/// A look's maps, by index into [`Look::maps`].
pub mod map {
    /// With two flat maps, the base normal (see [`Look::paired_normals`]).
    /// Otherwise the waves' displacement (an array: one slice per step of the wave).
    pub const DISPLACEMENT: usize = 0;
    /// With two flat maps, the detail normal.
    /// Otherwise the waves' slope (an array, signed values stored biased: a byte
    /// `b` is `(b - 128) / 127`).
    pub const SLOPE: usize = 1;
    /// The global shape: red the wave height, green the choppiness, blue
    /// painted foam.
    pub const SHAPE: usize = 2;
    pub const WATERCOLOR: usize = 3;
    /// The static reflection (a cube).
    pub const ENVIRONMENT: usize = 4;
    pub const FOAM: usize = 5;
    pub const FOAM_DETAIL: usize = 6;
}

/// The maps a look names.
pub const MAPS: usize = 7;

/// The water shader's options: each a small enumeration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// 0 none (full waves everywhere), 1 painted (the shape map), 2 by
    /// depth.
    pub global_shape: u8,
    /// 0 none, 1 by wave height, 2 painted, 3 both.
    pub foam: u8,
    /// 0 none, 1 the static cube.
    pub reflection: u8,
    /// 0 none, 1 the scene behind, bent by the slope (Halo 3's: the shift
    /// scaled by the water's thickness and distance), 2 the scene behind
    /// moved by a fixed bump-environment offset (Halo 2's `texbem`: no
    /// depth or distance term) with the Fresnel taken from the surface's
    /// own normal, as Halo 2's pass takes it from the view vector alone.
    pub refraction: u8,
    /// 0 none, 1 faded by depth at the bank, 2 painted (the colour map's
    /// alpha).
    pub bank_alpha: u8,
    /// 0 the flat colour, 1 the colour map.
    pub watercolor: u8,
    /// 1 when the look takes no dynamic lights (`no_dynamic_lights`).
    pub no_dynamic_lights: bool,
    /// 1 when the look reflects its cube, or the frame's live probe where
    /// the frame has one, and never the lake mirror or the march: the look
    /// of a game whose water has no planar mirror. Such a look is no mirror
    /// plane (`native_render::water::planes`) and Reflections Full takes
    /// the Planar row's for it.
    pub cube_reflection: bool,
}

impl Options {
    fn bytes(self) -> [u8; 8] {
        [self.global_shape, self.foam, self.reflection, self.refraction, self.bank_alpha, self.watercolor, u8::from(self.no_dynamic_lights), u8::from(self.cube_reflection)]
    }

    fn from_bytes(b: &[u8]) -> Result<Self, PackError> {
        let o = Self { global_shape: b[0], foam: b[1], reflection: b[2], refraction: b[3], bank_alpha: b[4], watercolor: b[5], no_dynamic_lights: b[6] == 1, cube_reflection: b[7] == 1 };
        let limits = [(o.global_shape, 2), (o.foam, 3), (o.reflection, 1), (o.refraction, 2), (o.bank_alpha, 2), (o.watercolor, 1)];
        if limits.iter().any(|&(v, max)| v > max) || b[6] > 1 || b[7] > 1 {
            return Err(invalid(format!("options {:?}", &b[..8])));
        }
        Ok(o)
    }
}

/// How a map's texture pack entry is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// The look names no map here.
    #[default]
    None = 0,
    /// A 2D texture.
    Flat = 1,
    /// An array of [`MapRef::layers`] square slices stacked down the
    /// pack texture, slice `k` at rows `k * width`.. (each level the same).
    Array = 2,
    /// A cube's six square faces stacked as an array, in +x, -x, +y, -y,
    /// +z, -z order.
    Cube = 3,
}

/// One map of a look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapRef {
    /// Its key in the texture pack (`h3_tags::shader::map_key`).
    pub key: u64,
    pub layout: Layout,
    /// Slices: 1 flat, 6 a cube; 0 an array, whose slices are its
    /// texture's height over its width.
    pub layers: u8,
    /// Clamped at its edges, else wrapped.
    pub clamp: bool,
}

/// One water look.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Where it came from (the source shader's path).
    pub name: String,
    pub options: Options,
    pub params: [f32; param::COUNT],
    pub maps: [MapRef; MAPS],
}

impl Look {
    /// A pair of independently scrolling 2D normal maps in place of the
    /// two time-sliced wave arrays. Neither contributes vertex displacement.
    pub fn paired_normals(&self) -> bool {
        self.maps[map::DISPLACEMENT].layout == Layout::Flat && self.maps[map::SLOPE].layout == Layout::Flat
    }

    /// An array of waves, which move the surface. Halo 3's water alone has
    /// one.
    pub fn has_waves(&self) -> bool {
        self.maps[map::DISPLACEMENT].layout == Layout::Array
    }
}

/// One water vertex.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub normal: [f32; 3],
    pub tangent: [f32; 3],
    pub binormal: [f32; 3],
    /// Lightmap coordinates on the surface's page.
    pub lightmap: [f32; 2],
    /// The water's own values (Halo 3's `POSITION1..3`): 0 the wave
    /// amplitude, 1 the depth below the surface, 6 and 7 the global
    /// shape's and colour map's coordinates; the rest as stored.
    pub water: [f32; 9],
}

impl Vertex {
    /// The floats a vertex takes in the file.
    pub const FLOATS: usize = 25;

    fn floats(&self) -> [f32; Self::FLOATS] {
        let mut f = [0.0; Self::FLOATS];
        let parts: [&[f32]; 7] = [&self.position, &self.uv, &self.normal, &self.tangent, &self.binormal, &self.lightmap, &self.water];
        let mut at = 0;
        for p in parts {
            f[at..at + p.len()].copy_from_slice(p);
            at += p.len();
        }
        f
    }

    fn from_floats(f: &[f32]) -> Self {
        let a = |at: usize, n: usize| &f[at..at + n];
        Self {
            position: a(0, 3).try_into().expect("3"),
            uv: a(3, 2).try_into().expect("2"),
            normal: a(5, 3).try_into().expect("3"),
            tangent: a(8, 3).try_into().expect("3"),
            binormal: a(11, 3).try_into().expect("3"),
            lightmap: a(14, 2).try_into().expect("2"),
            water: a(16, 9).try_into().expect("9"),
        }
    }
}

/// One water surface: a look's triangles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    /// Its look, an index into [`Pack::looks`].
    pub look: u16,
    /// The lightmap page its lightmap coordinates address; -1 none.
    pub page: i32,
    /// The cluster it came from.
    pub cluster: u32,
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u32; 3]>,
}

impl Surface {
    /// The lowest and highest corner of its vertices; `None` with none.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut it = self.vertices.iter().map(|v| v.position);
        let first = it.next()?;
        Some(it.fold((first, first), |(lo, hi), p| (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i])))))
    }
}

/// A convex volume of a level's water (Halo 3's `sddt` `water_instances`
/// element): what floats and what is under water is inside one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Volume {
    /// Its sides, each an outward normal and a distance: a point `p` is
    /// inside where `dot(normal, p) <= distance` for all of them. World space.
    pub planes: Vec<[f32; 4]>,
    /// How fast its water runs, world units a second.
    pub flow: [f32; 3],
}

/// One underwater setting: how murky the water is and the colour the
/// view fogs to when the eye is under the surface (Halo 3's `skya`
/// `underwater_settings` element, docs/engine/native-render/water.md,
/// "Underwater").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Underwater {
    /// The setting's name (`water_physicsNN`).
    pub name: String,
    /// The extinction per world unit of the view ray: `T = exp(-murkiness
    /// * distance)`.
    pub murkiness: f32,
    /// The fog colour, linear and unexposed.
    pub fog_color: [f32; 3],
    /// The volumes of water it is the setting of, by its name.
    pub volumes: Vec<Volume>,
}

/// One water ripple definition (`rwrd`), as the tag holds it: a header word
/// and entries of eight floats whose roles the disc evidence does not name
/// (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md, "Particles").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RippleDefinition {
    /// The tag's path.
    pub name: String,
    /// The word before the entries (1 on every tag read; unread).
    pub header: u32,
    /// The entries' eight floats each, in tag order: `unknown_0` to
    /// `unknown_7`.
    pub entries: Vec<[f32; 8]>,
}

/// A global material's three ripples: the definitions (small, medium, large)
/// its `water_ripple_*` slots name, by index into [`Ripples::definitions`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RippleMaterial {
    pub name: String,
    pub sizes: [Option<u16>; 3],
}

/// What the ripple pass reads of a map: the pattern array and the ripple
/// definitions its liquid materials name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ripples {
    /// The pattern bitmap (`water_ripples`): an array of square slices, red
    /// the centred pattern, alpha its window.
    pub pattern: MapRef,
    pub definitions: Vec<RippleDefinition>,
    pub materials: Vec<RippleMaterial>,
}

/// A BSP's water.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pack {
    /// The structure checksum of the BSP it belongs to.
    pub structure_checksum: u32,
    pub looks: Vec<Look>,
    pub surfaces: Vec<Surface>,
    /// The level's underwater settings, in the sky's order.
    pub underwater: Vec<Underwater>,
    /// The ripple pass's data; `None` for a map that gives none.
    pub ripples: Option<Ripples>,
}

fn layout_of(code: u8, what: &str) -> Result<Layout, PackError> {
    Ok(match code {
        0 => Layout::None,
        1 => Layout::Flat,
        2 => Layout::Array,
        3 => Layout::Cube,
        l => return Err(invalid(format!("{what}: map layout {l}"))),
    })
}

/// Why a pack does not read.
#[derive(Debug)]
pub enum PackError {
    Io(io::Error),
    BadMagic,
    Version(u32),
    Invalid(String),
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::BadMagic => f.write_str("not a water pack"),
            Self::Version(v) => write!(f, "water pack version {v}, this build reads {VERSION}"),
            Self::Invalid(why) => write!(f, "water pack: {why}"),
        }
    }
}

impl std::error::Error for PackError {}

impl From<io::Error> for PackError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

fn invalid(why: impl Into<String>) -> PackError {
    PackError::Invalid(why.into())
}

impl Pack {
    /// Checks every surface: a look of the pack, finite vertices,
    /// triangles within its vertices.
    fn check(&self) -> Result<(), PackError> {
        for (i, s) in self.surfaces.iter().enumerate() {
            if usize::from(s.look) >= self.looks.len() {
                return Err(invalid(format!("surface {i} names look {} of {}", s.look, self.looks.len())));
            }
            if s.vertices.iter().flat_map(|v| v.floats()).any(|f| !f.is_finite()) {
                return Err(invalid(format!("surface {i} has a vertex value that is not finite")));
            }
            let n = s.vertices.len() as u32;
            if let Some(t) = s.triangles.iter().find(|t| t.iter().any(|&k| k >= n)) {
                return Err(invalid(format!("surface {i}: triangle {t:?} past its {n} vertices")));
            }
        }
        if let Some((i, _)) = self.underwater.iter().enumerate().find(|(_, u)| !u.murkiness.is_finite() || u.fog_color.iter().any(|c| !c.is_finite())) {
            return Err(invalid(format!("underwater setting {i} has a value that is not finite")));
        }
        if self.underwater.iter().flat_map(|u| &u.volumes).any(|v| v.flow.iter().chain(v.planes.iter().flatten()).any(|f| !f.is_finite())) {
            return Err(invalid("a volume of water has a value that is not finite"));
        }
        if let Some(r) = &self.ripples {
            if r.definitions.iter().flat_map(|d| d.entries.iter().flatten()).any(|f| !f.is_finite()) {
                return Err(invalid("a ripple definition value that is not finite"));
            }
            if r.definitions.iter().any(|d| d.entries.len() > usize::from(u8::MAX)) {
                return Err(invalid("a ripple definition with more than 255 entries"));
            }
            for m in &r.materials {
                if m.sizes.iter().flatten().any(|&k| usize::from(k) >= r.definitions.len()) {
                    return Err(invalid(format!("ripple material {}: a definition past the {}", m.name, r.definitions.len())));
                }
            }
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, PackError> {
        self.check()?;
        let mut b = Vec::new();
        b.extend_from_slice(&MAGIC);
        for v in [VERSION, self.structure_checksum, self.looks.len() as u32, self.surfaces.len() as u32, self.underwater.len() as u32] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for l in &self.looks {
            let name = l.name.as_bytes();
            let len = u16::try_from(name.len()).map_err(|_| invalid("a look name past 65535 bytes"))?;
            b.extend_from_slice(&len.to_le_bytes());
            b.extend_from_slice(name);
            b.extend_from_slice(&l.options.bytes());
            for f in l.params {
                b.extend_from_slice(&f.to_le_bytes());
            }
            for m in &l.maps {
                b.extend_from_slice(&m.key.to_le_bytes());
                b.extend_from_slice(&[m.layout as u8, m.layers, u8::from(m.clamp), 0]);
            }
        }
        for s in &self.surfaces {
            b.extend_from_slice(&s.look.to_le_bytes());
            b.extend_from_slice(&0u16.to_le_bytes());
            b.extend_from_slice(&s.page.to_le_bytes());
            for v in [s.cluster, s.vertices.len() as u32, s.triangles.len() as u32] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            for f in s.vertices.iter().flat_map(|v| v.floats()) {
                b.extend_from_slice(&f.to_le_bytes());
            }
            for k in s.triangles.iter().flatten() {
                b.extend_from_slice(&k.to_le_bytes());
            }
        }
        for u in &self.underwater {
            let name = u.name.as_bytes();
            let len = u16::try_from(name.len()).map_err(|_| invalid("an underwater name past 65535 bytes"))?;
            b.extend_from_slice(&len.to_le_bytes());
            b.extend_from_slice(name);
            for f in [u.murkiness, u.fog_color[0], u.fog_color[1], u.fog_color[2]] {
                b.extend_from_slice(&f.to_le_bytes());
            }
            b.extend_from_slice(&(u.volumes.len() as u32).to_le_bytes());
            for v in &u.volumes {
                for f in v.flow {
                    b.extend_from_slice(&f.to_le_bytes());
                }
                b.extend_from_slice(&(v.planes.len() as u32).to_le_bytes());
                for f in v.planes.iter().flatten() {
                    b.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
        let Some(r) = &self.ripples else {
            b.push(0);
            return Ok(b);
        };
        b.push(1);
        b.extend_from_slice(&r.pattern.key.to_le_bytes());
        b.extend_from_slice(&[r.pattern.layout as u8, r.pattern.layers, u8::from(r.pattern.clamp), 0]);
        fn name(b: &mut Vec<u8>, n: &str) -> Result<(), PackError> {
            let len = u16::try_from(n.len()).map_err(|_| invalid("a name past 65535 bytes"))?;
            b.extend_from_slice(&len.to_le_bytes());
            b.extend_from_slice(n.as_bytes());
            Ok(())
        }
        b.extend_from_slice(&(r.definitions.len() as u32).to_le_bytes());
        for d in &r.definitions {
            name(&mut b, &d.name)?;
            b.extend_from_slice(&d.header.to_le_bytes());
            b.push(d.entries.len() as u8);
            for f in d.entries.iter().flatten() {
                b.extend_from_slice(&f.to_le_bytes());
            }
        }
        b.extend_from_slice(&(r.materials.len() as u32).to_le_bytes());
        for m in &r.materials {
            name(&mut b, &m.name)?;
            for k in m.sizes {
                b.extend_from_slice(&k.map_or(-1i16, |k| k as i16).to_le_bytes());
            }
        }
        Ok(b)
    }

    pub fn parse(b: &[u8]) -> Result<Self, PackError> {
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<&[u8], PackError> {
            let s = b.get(at..at.checked_add(n).ok_or_else(|| invalid("short file"))?).ok_or_else(|| invalid("short file"))?;
            at += n;
            Ok(s)
        };
        let u32_of = |s: &[u8]| u32::from_le_bytes(s.try_into().expect("4 bytes"));
        let f32_of = |s: &[u8]| f32::from_le_bytes(s.try_into().expect("4 bytes"));
        if take(4)? != MAGIC {
            return Err(PackError::BadMagic);
        }
        let version = u32_of(take(4)?);
        if !(OLDEST..=VERSION).contains(&version) {
            return Err(PackError::Version(version));
        }
        let structure_checksum = u32_of(take(4)?);
        let looks_n = u32_of(take(4)?) as usize;
        let surfaces_n = u32_of(take(4)?) as usize;
        let underwater_n = u32_of(take(4)?) as usize;
        let mut looks = Vec::with_capacity(looks_n.min(256));
        for _ in 0..looks_n {
            let len = usize::from(u16::from_le_bytes(take(2)?.try_into().expect("2 bytes")));
            let name = String::from_utf8(take(len)?.to_vec()).map_err(|_| invalid("a look name that is not UTF-8"))?;
            let options = Options::from_bytes(take(8)?)?;
            let mut params = [0.0; param::COUNT];
            let held = match version { 3 => param::COUNT_V3, 4 => param::COUNT_V4, 5 => param::COUNT_V5, _ => param::COUNT };
            for p in &mut params[..held] {
                *p = f32_of(take(4)?);
            }
            let mut maps = [MapRef::default(); MAPS];
            for m in &mut maps {
                let key = u64::from_le_bytes(take(8)?.try_into().expect("8 bytes"));
                let h = take(4)?;
                let layout = layout_of(h[0], &name)?;
                *m = MapRef { key, layout, layers: h[1], clamp: h[2] != 0 };
            }
            looks.push(Look { name, options, params, maps });
        }
        let mut surfaces = Vec::with_capacity(surfaces_n.min(4096));
        for _ in 0..surfaces_n {
            let h = take(20)?;
            let look = u16::from_le_bytes([h[0], h[1]]);
            let page = i32::from_le_bytes(h[4..8].try_into().expect("4 bytes"));
            let cluster = u32_of(&h[8..12]);
            let (nv, nt) = (u32_of(&h[12..16]) as usize, u32_of(&h[16..20]) as usize);
            let vb = take(nv.checked_mul(4 * Vertex::FLOATS).ok_or_else(|| invalid("vertex count"))?)?;
            let floats: Vec<f32> = vb.chunks_exact(4).map(f32_of).collect();
            let vertices = floats.chunks_exact(Vertex::FLOATS).map(Vertex::from_floats).collect();
            let tb = take(nt.checked_mul(12).ok_or_else(|| invalid("triangle count"))?)?;
            let triangles = tb.chunks_exact(12).map(|t| [u32_of(&t[0..4]), u32_of(&t[4..8]), u32_of(&t[8..12])]).collect();
            surfaces.push(Surface { look, page, cluster, vertices, triangles });
        }
        let mut underwater = Vec::with_capacity(underwater_n.min(256));
        for _ in 0..underwater_n {
            let len = usize::from(u16::from_le_bytes(take(2)?.try_into().expect("2 bytes")));
            let name = String::from_utf8(take(len)?.to_vec()).map_err(|_| invalid("an underwater name that is not UTF-8"))?;
            let f: Vec<f32> = take(16)?.chunks_exact(4).map(f32_of).collect();
            let held = if version < VOLUMES_FROM { 0 } else { u32_of(take(4)?) as usize };
            let mut volumes = Vec::with_capacity(held.min(256));
            for _ in 0..held {
                let flow: Vec<f32> = take(12)?.chunks_exact(4).map(f32_of).collect();
                let sides = u32_of(take(4)?) as usize;
                let planes: Vec<f32> = take(sides.checked_mul(16).ok_or_else(|| invalid("plane count"))?)?.chunks_exact(4).map(f32_of).collect();
                volumes.push(Volume {
                    planes: planes.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect(),
                    flow: [flow[0], flow[1], flow[2]],
                });
            }
            underwater.push(Underwater { name, murkiness: f[0], fog_color: [f[1], f[2], f[3]], volumes });
        }
        let ripples = if take(1)?[0] == 0 {
            None
        } else {
            let key = u64::from_le_bytes(take(8)?.try_into().expect("8 bytes"));
            let h = take(4)?;
            let pattern = MapRef { key, layout: layout_of(h[0], "ripple pattern")?, layers: h[1], clamp: h[2] != 0 };
            let defs_n = u32_of(take(4)?) as usize;
            let mut definitions = Vec::with_capacity(defs_n.min(256));
            for _ in 0..defs_n {
                let len = usize::from(u16::from_le_bytes(take(2)?.try_into().expect("2 bytes")));
                let name = String::from_utf8(take(len)?.to_vec()).map_err(|_| invalid("a ripple name that is not UTF-8"))?;
                let header = u32_of(take(4)?);
                let count = usize::from(take(1)?[0]);
                let floats: Vec<f32> = take(count * 32)?.chunks_exact(4).map(f32_of).collect();
                let entries: Vec<[f32; 8]> = floats.chunks_exact(8).map(|c| <[f32; 8]>::try_from(c).expect("8 floats")).collect();
                definitions.push(RippleDefinition { name, header, entries });
            }
            let mats_n = u32_of(take(4)?) as usize;
            let mut materials = Vec::with_capacity(mats_n.min(256));
            for _ in 0..mats_n {
                let len = usize::from(u16::from_le_bytes(take(2)?.try_into().expect("2 bytes")));
                let name = String::from_utf8(take(len)?.to_vec()).map_err(|_| invalid("a ripple name that is not UTF-8"))?;
                let mut sizes = [None; 3];
                for s in &mut sizes {
                    let k = i16::from_le_bytes(take(2)?.try_into().expect("2 bytes"));
                    *s = u16::try_from(k).ok();
                }
                materials.push(RippleMaterial { name, sizes });
            }
            Some(Ripples { pattern, definitions, materials })
        };
        if at != b.len() {
            return Err(invalid(format!("{} bytes past the last ripple", b.len() - at)));
        }
        let pack = Self { structure_checksum, looks, surfaces, underwater, ripples };
        pack.check()?;
        Ok(pack)
    }

    /// Writes the pack to `path`, making its directory.
    pub fn write(&self, path: &Path) -> Result<(), PackError> {
        let bytes = self.to_bytes()?;
        crate::write_whole(path, "h2wp.tmp", &bytes)?;
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self, PackError> {
        Self::parse(&fs::read(path)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The fog colours are a retail level's values as stored, not 1/pi.
    #[allow(clippy::approx_constant)]
    fn sample() -> Pack {
        let mut params = [0.0; param::COUNT];
        params[param::WAVE_HEIGHT] = 0.5;
        params[param::FRESNEL_COEFFICIENT] = 0.1;
        let mut maps = [MapRef::default(); MAPS];
        maps[map::SLOPE] = MapRef { key: 7, layout: Layout::Array, layers: 0, clamp: false };
        maps[map::ENVIRONMENT] = MapRef { key: 9, layout: Layout::Cube, layers: 6, clamp: true };
        let v = |x: f32| Vertex { position: [x, 1.0, 2.0], water: [3.178, 0.4, 0.0, 0.0, 0.0, 0.0, 0.25, 0.75, 0.0], ..Default::default() };
        Pack {
            structure_checksum: 0xdead_beef,
            looks: vec![Look { name: "levels\\water".into(), options: Options { global_shape: 1, foam: 3, reflection: 1, refraction: 1, bank_alpha: 1, watercolor: 1, no_dynamic_lights: false, cube_reflection: false }, params, maps }],
            surfaces: vec![Surface { look: 0, page: 3, cluster: 12, vertices: vec![v(0.0), v(1.0), v(2.0)], triangles: vec![[0, 1, 2]] }],
            underwater: vec![Underwater { name: "water_physics00".into(), murkiness: 1.0, fog_color: [0.318, 0.459, 0.659], ..Default::default() }, Underwater { name: "water_physics01".into(), murkiness: 0.5, fog_color: [0.345, 0.58, 0.596], ..Default::default() }],
            ripples: None,
        }
    }

    /// The bytes of `p` as a pack before [`VOLUMES_FROM`] had them: with no
    /// volume counts.
    fn before_volumes(p: &Pack) -> Vec<u8> {
        let mut b = p.to_bytes().unwrap();
        let mut end = b.len() - 1;
        for u in p.underwater.iter().rev() {
            b.drain(end - 4..end);
            end -= 4 + 2 + u.name.len() + 16;
        }
        b
    }

    /// A setting's volumes read back as written, their flow with them; one
    /// with a plane that is not finite is refused.
    #[test]
    fn a_setting_s_volumes_round_trip() {
        let mut p = sample();
        p.underwater[1].volumes = vec![
            Volume { planes: vec![[0.0, 0.0, 1.0, -2.5], [0.0, 0.0, -1.0, 6.5]], flow: [0.25, -0.5, 0.0] },
            Volume { planes: vec![[1.0, 0.0, 0.0, 4.0]], flow: [0.0; 3] },
        ];
        assert_eq!(Pack::parse(&p.to_bytes().unwrap()).unwrap(), p);
        p.underwater[1].volumes[0].planes[1][3] = f32::NAN;
        assert!(p.to_bytes().is_err());
    }

    fn with_ripples() -> Pack {
        let mut p = sample();
        p.ripples = Some(Ripples {
            pattern: MapRef { key: 11, layout: Layout::Array, layers: 0, clamp: false },
            definitions: vec![
                RippleDefinition { name: "fx\\water\\default_small".into(), header: 1, entries: vec![[0.05, 0.01, 0.3, 1.0, 0.01, 0.2, 0.1, 0.1], [0.15, 0.06, 0.6, 1.0, 0.15, 1.3, 0.4, 0.1]] },
                RippleDefinition { name: "fx\\water\\default_large".into(), header: 1, entries: vec![] },
            ],
            materials: vec![RippleMaterial { name: "liquid_shallow".into(), sizes: [Some(0), None, Some(1)] }],
        });
        p
    }

    /// A pack with ripples reads back as written; one with a material naming
    /// a definition it lacks is refused.
    #[test]
    fn a_water_pack_s_ripples_round_trip() {
        let p = with_ripples();
        assert_eq!(Pack::parse(&p.to_bytes().unwrap()).unwrap(), p);
        let mut bad = with_ripples();
        bad.ripples.as_mut().unwrap().materials[0].sizes[1] = Some(2);
        assert!(bad.to_bytes().is_err());
    }

    #[test]
    fn two_flat_maps_preserve_both_normal_scrolls() {
        let mut p = sample();
        let l = &mut p.looks[0];
        l.maps[map::DISPLACEMENT] = MapRef { key: 5, layout: Layout::Flat, layers: 1, clamp: false };
        assert!(!l.paired_normals());
        l.maps[map::SLOPE] = MapRef { key: 6, layout: Layout::Flat, layers: 1, clamp: false };
        l.params[param::NORMAL_SCROLL] = 0.25;
        l.params[param::SLOPE_SCROLL + 1] = -0.125;
        let back = Pack::parse(&p.to_bytes().unwrap()).unwrap();
        assert!(back.looks[0].paired_normals());
        assert_eq!(back, p);
    }

    /// A pack reads back as written.
    #[test]
    fn a_water_pack_round_trips() {
        let p = sample();
        let b = p.to_bytes().unwrap();
        assert_eq!(&b[..4], b"H2WP");
        assert_eq!(Pack::parse(&b).unwrap(), p);
    }

    /// A look's `no_dynamic_lights` pick is stored and read back; a byte
    /// past 1 is refused.
    #[test]
    fn a_look_s_no_dynamic_lights_round_trips() {
        let mut p = sample();
        p.looks[0].options.no_dynamic_lights = true;
        let b = p.to_bytes().unwrap();
        assert!(Pack::parse(&b).unwrap().looks[0].options.no_dynamic_lights);
        assert!(!Pack::parse(&sample().to_bytes().unwrap()).unwrap().looks[0].options.no_dynamic_lights);
        assert!(Options::from_bytes(&[0, 0, 0, 0, 0, 0, 2, 0]).is_err());
    }

    /// A look's cube-reflection pick and its slope layers are stored and
    /// read back; a byte past 1 is refused.
    #[test]
    fn a_look_s_cube_reflection_and_layers_round_trip() {
        let mut p = sample();
        p.looks[0].options.cube_reflection = true;
        p.looks[0].params[param::LAYER + param::LAYER_FLOATS * 3 + 6] = 0.25;
        let back = Pack::parse(&p.to_bytes().unwrap()).unwrap();
        assert!(back.looks[0].options.cube_reflection);
        assert_eq!(back.looks[0].params[param::COUNT_V4 - 1], 0.25);
        assert!(!Pack::parse(&sample().to_bytes().unwrap()).unwrap().looks[0].options.cube_reflection);
        assert!(Options::from_bytes(&[0, 0, 0, 0, 0, 0, 0, 2]).is_err());
    }

    #[test]
    fn version_four_preserves_layers_without_a_reflection_ramp() {
        let mut p = sample();
        p.looks[0].params[param::COUNT_V4 - 1] = 0.75;
        let mut b = before_volumes(&p);
        b[4..8].copy_from_slice(&4u32.to_le_bytes());
        let from = 24 + 2 + p.looks[0].name.len() + 8 + param::COUNT_V4 * 4;
        b.drain(from..from + (param::COUNT - param::COUNT_V4) * 4);
        assert_eq!(Pack::parse(&b).unwrap(), p);
    }

    /// A version 5 pack is read with the displacement scroll at zero.
    #[test]
    fn a_version_5_pack_reads_with_a_still_displacement() {
        let mut p = sample();
        p.looks[0].params[param::SLOPE_LOD_BIAS] = 0.5;
        let mut b = before_volumes(&p);
        b[4..8].copy_from_slice(&5u32.to_le_bytes());
        let from = 24 + 2 + p.looks[0].name.len() + 8 + param::COUNT_V5 * 4;
        b.drain(from..from + (param::COUNT - param::COUNT_V5) * 4);
        let back = Pack::parse(&b).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.looks[0].params[param::DISPLACEMENT_SCROLL..], [0.0, 0.0]);
    }

    /// A version 3 pack (59 values a look) is read with its slope layers
    /// at zero.
    #[test]
    fn a_version_3_pack_reads_with_no_layers() {
        let p = sample();
        let mut b = before_volumes(&p);
        let name = p.looks[0].name.len();
        let from = 24 + 2 + name + 8 + param::COUNT_V3 * 4;
        b.drain(from..from + (param::COUNT - param::COUNT_V3) * 4);
        b[4..8].copy_from_slice(&3u32.to_le_bytes());
        let back = Pack::parse(&b).unwrap();
        assert_eq!(back, p);
        assert!(back.looks[0].params[param::LAYER..].iter().all(|v| *v == 0.0));
    }

    /// Refraction 2 (Halo 2's fixed bump offset) is stored and read back;
    /// 3 is refused.
    #[test]
    fn a_fixed_offset_refraction_round_trips() {
        let mut p = sample();
        p.looks[0].options.refraction = 2;
        assert_eq!(Pack::parse(&p.to_bytes().unwrap()).unwrap().looks[0].options.refraction, 2);
        assert!(Options::from_bytes(&[0, 0, 0, 2, 0, 0, 0, 0]).is_ok());
        assert!(Options::from_bytes(&[0, 0, 0, 3, 0, 0, 0, 0]).is_err());
    }

    /// A surface's bounds span its vertices.
    #[test]
    fn a_surface_s_bounds_span_its_vertices() {
        assert_eq!(sample().surfaces[0].bounds(), Some(([0.0, 1.0, 2.0], [2.0, 1.0, 2.0])));
        assert_eq!(Surface::default().bounds(), None);
    }

    /// A triangle past its vertices, a look past the pack's, a value that
    /// is not finite, a short file and another magic are refused.
    #[test]
    fn a_bad_water_pack_is_refused() {
        let mut p = sample();
        p.surfaces[0].triangles[0][2] = 3;
        assert!(p.to_bytes().is_err());
        let mut p = sample();
        p.underwater[1].murkiness = f32::INFINITY;
        assert!(p.to_bytes().is_err());
        let mut p = sample();
        p.surfaces[0].look = 1;
        assert!(p.to_bytes().is_err());
        let mut p = sample();
        p.surfaces[0].vertices[0].water[0] = f32::NAN;
        assert!(p.to_bytes().is_err());
        let b = sample().to_bytes().unwrap();
        assert!(Pack::parse(&b[..b.len() - 1]).is_err());
        let mut other = b.clone();
        other[0] = b'X';
        assert!(matches!(Pack::parse(&other), Err(PackError::BadMagic)));
    }
}
