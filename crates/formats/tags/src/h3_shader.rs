//! A Halo 3 material as the store and a built map hold it: group `rmsh`,
//! a fixed root of our own that names its maps by key
//! (docs/tools/h3/materials.md, "The stored material").
//!
//! The maps are not tags of the map: the native family reads their pixels
//! from the level's texture pack (`content::texture_pack`), so a built map
//! carries no Halo 3 bitmap.
//!
//! `h3convert::shader` writes it from a Halo 3 `rmsh` or `rmtr` whose
//! option set a native family covers; `native_render::h3` draws it. A
//! material key of this group is Halo 3's by its group alone
//! ([`crate::material::Drawn::Halo3`]).
//!
//! A material is up to [`LAYERS`] layers of base, detail and bump map: the
//! standard family (`rmsh`) has one, the terrain family (`rmtr`) one a
//! terrain material, mixed by the blend map.
//!
//! | Offset | Field |
//! |---|---|
//! | `0x00` | `u16` family ([`Family`]) |
//! | `0x02` | `u16` flags: bit `i` layer `i` draws its bump map, bit `4 + i` layer `i` is drawn (its `material_<i>` is not `off`); the layers run to the last drawn one |
//! | `0x04` | `i32` lightmap page of the bundle, -1 for none (lit per vertex or unlit) |
//! | `0x08` | `albedo_color` (`rmtr`: `global_albedo_tint.x` in red, green and blue, 1 in alpha), four `f32` |
//! | `0x18` | the blend map's transform: scale x, y, offset x, y |
//! | `0x28` | `u64` key of the blend map, 0 for none |
//! | `0x30 + 0x50 i` | layer `i`: the base, detail and bump transforms (3 x 16 bytes), the base, detail and bump keys (3 x `u64`, [`map_key`], 0 for none), `diffuse_coefficient` (`f32`), 4 zero bytes |
//! | `0x120` | self-illumination (flag bit 8; bit 9 `illum_detail`): `self_illum_color` (4 `f32`), the map's and the detail map's transforms, their keys (2 x `u64`), `self_illum_intensity` (`f32`), 12 zero bytes |
//!
//! Everything little-endian.

use map::FourCC;

/// The group of a stored Halo 3 shader.
pub const GROUP: FourCC = FourCC(*b"rmsh");
/// The root's size.
pub const ROOT: usize = 0x170;
/// The most layers a material has.
pub const LAYERS: usize = 3;
const LAYER: usize = 0x30;
const LAYER_SIZE: usize = 0x50;
const SELF_ILLUM: usize = 0x120;

/// The key of the Halo 3 bitmap at `path` (its Halo 3 tag path, no
/// `halo3\` prefix): FNV-1a, 64 bits, over the lower-cased path; never 0.
pub fn map_key(path: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.bytes().map(|b| b.to_ascii_lowercase()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h.max(1)
}

/// The native family a stored material draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Family {
    /// `rmsh` with `albedo=default`, opaque, no alpha test or
    /// self-illumination: base times detail times `albedo_color`, lit by
    /// the SH lightmap's diffuse light. One layer.
    Standard = 1,
    /// `rmtr`: up to three layers of base times detail, mixed by the blend
    /// map, times `global_albedo_tint`, lit the same way.
    Terrain = 2,
}

impl Family {
    pub fn from_raw(v: u16) -> Option<Self> {
        match v {
            1 => Some(Family::Standard),
            2 => Some(Family::Terrain),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Family::Standard => "standard",
            Family::Terrain => "terrain",
        }
    }
}

/// A map of a layer, by its role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Map {
    Base = 0,
    Detail = 1,
    Bump = 2,
}

/// One layer: a base, detail and bump map with their transforms.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// The layer draws: false for a terrain's `off` material, which keeps
    /// its place (its blend channel) and weighs nothing.
    pub drawn: bool,
    /// The bump map is drawn.
    pub bump: bool,
    /// Per [`Map`]: the map's key in the texture pack ([`map_key`]).
    pub maps: [Option<u64>; 3],
    /// Per [`Map`]: scale x, y, offset x, y (`uv * scale + offset`).
    pub transforms: [[f32; 4]; 3],
    pub diffuse_coefficient: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Self { drawn: true, bump: false, maps: [None; 3], transforms: [[1.0, 1.0, 0.0, 0.0]; 3], diffuse_coefficient: 1.0 }
    }
}

/// A standard material's self-illumination: the map times the colour
/// times the intensity, `illum_detail` also times the detail map (times
/// the detail multiplier), added to the lit colour.
#[derive(Clone, Debug, PartialEq)]
pub struct SelfIllum {
    /// `self_illumination=illum_detail`: the detail map is read.
    pub detail: bool,
    /// The self-illumination map's and detail map's keys ([`map_key`]).
    pub maps: [Option<u64>; 2],
    /// Their transforms: scale x, y, offset x, y.
    pub transforms: [[f32; 4]; 2],
    pub color: [f32; 4],
    pub intensity: f32,
}

impl Default for SelfIllum {
    fn default() -> Self {
        Self { detail: false, maps: [None; 2], transforms: [[1.0, 1.0, 0.0, 0.0]; 2], color: [1.0; 4], intensity: 1.0 }
    }
}

/// A stored Halo 3 shader's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Halo3Shader {
    pub family: Family,
    /// The lightmap bundle page the parts' lightmap coordinates address;
    /// `None` for parts lit per vertex or unlit.
    pub page: Option<u32>,
    /// `albedo_color`, or the terrain's `global_albedo_tint`.
    pub albedo_color: [f32; 4],
    /// The layers, 1 to [`LAYERS`].
    pub layers: Vec<Layer>,
    /// The terrain's blend map key and transform.
    pub blend: Option<u64>,
    pub blend_transform: [f32; 4],
    /// The standard family's self-illumination.
    pub self_illum: Option<SelfIllum>,
}

impl Default for Halo3Shader {
    fn default() -> Self {
        Self {
            family: Family::Standard,
            page: None,
            albedo_color: [1.0; 4],
            layers: vec![Layer::default()],
            blend: None,
            blend_transform: [1.0, 1.0, 0.0, 0.0],
            self_illum: None,
        }
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

fn vec4_at(b: &[u8], at: usize) -> [f32; 4] {
    std::array::from_fn(|k| f32_at(b, at + 4 * k))
}

fn key_at(b: &[u8], at: usize) -> Option<u64> {
    let k = u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"));
    (k != 0).then_some(k)
}

impl Halo3Shader {
    /// Reads a root of [`ROOT`] bytes; `None` for a short root, an unknown
    /// family or no drawn layer.
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < ROOT {
            return None;
        }
        let family = Family::from_raw(u16::from_le_bytes([b[0], b[1]]))?;
        let flags = u16::from_le_bytes([b[2], b[3]]);
        let page = i32::from_le_bytes(b[4..8].try_into().ok()?);
        let count = (0..LAYERS).rev().find(|i| flags & (1 << (4 + i)) != 0).map_or(0, |i| i + 1);
        let layers: Vec<Layer> = (0..count)
            .map(|i| {
                let at = LAYER + LAYER_SIZE * i;
                Layer {
                    drawn: flags & (1 << (4 + i)) != 0,
                    bump: flags & (1 << i) != 0,
                    transforms: std::array::from_fn(|k| vec4_at(b, at + 16 * k)),
                    maps: std::array::from_fn(|k| key_at(b, at + 0x30 + 8 * k)),
                    diffuse_coefficient: f32_at(b, at + 0x48),
                }
            })
            .collect();
        if layers.is_empty() {
            return None;
        }
        Some(Self {
            family,
            page: u32::try_from(page).ok(),
            albedo_color: vec4_at(b, 0x08),
            layers,
            blend: key_at(b, 0x28),
            blend_transform: vec4_at(b, 0x18),
            self_illum: (flags & 1 << 8 != 0).then(|| SelfIllum {
                detail: flags & 1 << 9 != 0,
                color: vec4_at(b, SELF_ILLUM),
                transforms: [vec4_at(b, SELF_ILLUM + 0x10), vec4_at(b, SELF_ILLUM + 0x20)],
                maps: [key_at(b, SELF_ILLUM + 0x30), key_at(b, SELF_ILLUM + 0x38)],
                intensity: f32_at(b, SELF_ILLUM + 0x40),
            }),
        })
    }

    /// The root's bytes; layers past [`LAYERS`] are left out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![0u8; ROOT];
        b[0..2].copy_from_slice(&(self.family as u16).to_le_bytes());
        let mut flags = 0u16;
        for (i, l) in self.layers.iter().take(LAYERS).enumerate() {
            if l.drawn {
                flags |= 1 << (4 + i);
            }
            if l.bump {
                flags |= 1 << i;
            }
        }
        if let Some(s) = &self.self_illum {
            flags |= 1 << 8;
            if s.detail {
                flags |= 1 << 9;
            }
        }
        b[2..4].copy_from_slice(&flags.to_le_bytes());
        let page = self.page.map_or(-1, |p| p as i32);
        b[4..8].copy_from_slice(&page.to_le_bytes());
        let put = |b: &mut [u8], at: usize, v: [f32; 4]| {
            for (k, x) in v.iter().enumerate() {
                b[at + 4 * k..at + 4 * k + 4].copy_from_slice(&x.to_le_bytes());
            }
        };
        put(&mut b, 0x08, self.albedo_color);
        put(&mut b, 0x18, self.blend_transform);
        b[0x28..0x30].copy_from_slice(&self.blend.unwrap_or(0).to_le_bytes());
        for (i, l) in self.layers.iter().take(LAYERS).enumerate() {
            let at = LAYER + LAYER_SIZE * i;
            for (k, t) in l.transforms.iter().enumerate() {
                put(&mut b, at + 16 * k, *t);
            }
            for (k, m) in l.maps.iter().enumerate() {
                b[at + 0x30 + 8 * k..at + 0x38 + 8 * k].copy_from_slice(&m.unwrap_or(0).to_le_bytes());
            }
            b[at + 0x48..at + 0x4c].copy_from_slice(&l.diffuse_coefficient.to_le_bytes());
        }
        if let Some(s) = &self.self_illum {
            put(&mut b, SELF_ILLUM, s.color);
            put(&mut b, SELF_ILLUM + 0x10, s.transforms[0]);
            put(&mut b, SELF_ILLUM + 0x20, s.transforms[1]);
            for (k, m) in s.maps.iter().enumerate() {
                b[SELF_ILLUM + 0x30 + 8 * k..SELF_ILLUM + 0x38 + 8 * k].copy_from_slice(&m.unwrap_or(0).to_le_bytes());
            }
            b[SELF_ILLUM + 0x40..SELF_ILLUM + 0x44].copy_from_slice(&s.intensity.to_le_bytes());
        }
        b
    }

    /// Every map key the material names: the blend map, each layer's, then
    /// the self-illumination's.
    pub fn map_keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.blend
            .into_iter()
            .chain(self.layers.iter().flat_map(|l| l.maps.into_iter().flatten()))
            .chain(self.self_illum.iter().flat_map(|s| s.maps.into_iter().flatten()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_halo3_shader_reads_back() {
        let s = Halo3Shader {
            page: Some(0),
            albedo_color: [0.5, 0.25, 1.0, 1.0],
            layers: vec![Layer {
                drawn: true,
                bump: true,
                maps: [Some(map_key("levels\\a\\base")), None, Some(7)],
                transforms: [[2.0, 3.0, 0.5, 0.25], [8.0, 8.0, 0.0, 0.0], [1.0, 1.0, 0.0, 0.0]],
                diffuse_coefficient: 0.75,
            }],
            ..Default::default()
        };
        let b = s.to_bytes();
        assert_eq!(b.len(), ROOT);
        assert_eq!(Halo3Shader::parse(&b), Some(s.clone()));
        let none = Halo3Shader { page: None, ..s.clone() };
        assert_eq!(Halo3Shader::parse(&none.to_bytes()).unwrap().page, None);
        let mut bad = b.clone();
        bad[0..2].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&bad), None, "an unknown family");
        assert_eq!(Halo3Shader::parse(&b[..ROOT - 1]), None);
        let mut empty = b;
        empty[2..4].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&empty), None, "no layer");
    }

    #[test]
    fn a_terrain_keeps_its_layers_and_blend_map() {
        let layer = |k: u64, bump| Layer { drawn: true, bump, maps: [Some(k), Some(k + 1), bump.then_some(k + 2)], transforms: [[k as f32, 1.0, 0.0, 0.0]; 3], diffuse_coefficient: 1.0 };
        let t = Halo3Shader {
            family: Family::Terrain,
            page: Some(0),
            layers: vec![layer(10, true), layer(20, false), layer(30, true)],
            blend: Some(5),
            blend_transform: [1.0, 1.0, 0.0, 0.0],
            ..Default::default()
        };
        let back = Halo3Shader::parse(&t.to_bytes()).unwrap();
        assert_eq!(back, t);
        assert_eq!(back.map_keys().collect::<Vec<_>>(), [5, 10, 11, 12, 20, 21, 30, 31, 32]);
        // An off layer between drawn ones keeps its place.
        let mut gap = t.clone();
        gap.layers[1] = Layer { drawn: false, ..Default::default() };
        assert_eq!(Halo3Shader::parse(&gap.to_bytes()), Some(gap.clone()));
        // Off layers at the end are not kept.
        let mut tail = t;
        tail.layers[2] = Layer { drawn: false, ..Default::default() };
        assert_eq!(Halo3Shader::parse(&tail.to_bytes()).unwrap().layers.len(), 2);
    }

    #[test]
    fn a_self_illumination_reads_back() {
        for detail in [false, true] {
            let s = Halo3Shader {
                self_illum: Some(SelfIllum {
                    detail,
                    maps: [Some(40), detail.then_some(41)],
                    transforms: [[2.0, 2.0, 0.0, 0.5], [8.0, 8.0, 0.25, 0.0]],
                    color: [1.0, 0.5, 0.25, 1.0],
                    intensity: 3.0,
                }),
                ..Default::default()
            };
            let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
            assert_eq!(back, s);
            assert_eq!(back.map_keys().collect::<Vec<_>>(), if detail { vec![40, 41] } else { vec![40] });
        }
        assert_eq!(Halo3Shader::parse(&Halo3Shader::default().to_bytes()).unwrap().self_illum, None);
    }

    #[test]
    fn a_map_key_folds_case_and_is_never_zero() {
        assert_eq!(map_key("Levels\\Multi\\Base"), map_key("levels\\multi\\base"));
        assert_ne!(map_key("a"), map_key("b"));
        // FNV-1a's published value for "a".
        assert_eq!(map_key("a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(map_key(""), 0);
    }
}
