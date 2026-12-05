//! A Halo 3 material as the store and a built map hold it: group `rmsh`,
//! a fixed root of our own that names its maps by key
//! (docs/tools/h3/materials.md, "The stored material").
//!
//! The maps are not tags of the map: the native family reads their pixels
//! from the level's texture pack (`content::texture_pack`), so a built map
//! carries no Halo 3 bitmap.
//!
//! `h3convert::shader` writes it from a Halo 3 `rmsh` whose option set a
//! native family covers; `native_render::h3` draws it. A material key of
//! this group is Halo 3's by its group alone
//! ([`crate::material::Drawn::Halo3`]).
//!
//! | Offset | Field |
//! |---|---|
//! | `0x00` | `u16` family ([`Family`]) |
//! | `0x02` | `u16` flags: bit 0 the bump map is drawn |
//! | `0x04` | `i32` lightmap page of the bundle, -1 for none (lit per vertex or unlit) |
//! | `0x08` | `albedo_color`, four `f32` |
//! | `0x18`, `0x28`, `0x38` | the base, detail and bump map transforms: scale x, y, offset x, y |
//! | `0x48` | `diffuse_coefficient` |
//! | `0x50`, `0x58`, `0x60` | `u64` keys of the base, detail and bump maps in the texture pack ([`map_key`]); 0 for none |
//!
//! Everything little-endian; `0x4c` and `0x68..0x80` are zero.

use map::FourCC;

/// The group of a stored Halo 3 shader.
pub const GROUP: FourCC = FourCC(*b"rmsh");
/// The root's size.
pub const ROOT: usize = 0x80;
/// The three maps' keys, in [`Map`] order.
pub const MAP_KEYS: [usize; 3] = [0x50, 0x58, 0x60];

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
const TRANSFORMS: [usize; 3] = [0x18, 0x28, 0x38];

/// The native family a stored material draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Family {
    /// `rmsh` with `albedo=default`, `bump_mapping=standard|off`, opaque,
    /// no alpha test, self-illumination or parallax: base times detail
    /// times `albedo_color`, lit by the SH lightmap's diffuse light.
    Standard = 1,
}

impl Family {
    pub fn from_raw(v: u16) -> Option<Self> {
        (v == Family::Standard as u16).then_some(Family::Standard)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Family::Standard => "standard",
        }
    }
}

/// A map of the material, by its role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Map {
    Base = 0,
    Detail = 1,
    Bump = 2,
}

/// A stored Halo 3 shader's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Halo3Shader {
    pub family: Family,
    /// The bump map is drawn (`bump_mapping=standard`).
    pub bump: bool,
    /// The lightmap bundle page the parts' lightmap coordinates address;
    /// `None` for parts lit per vertex or unlit.
    pub page: Option<u32>,
    pub albedo_color: [f32; 4],
    /// Per [`Map`]: scale x, y, offset x, y (`uv * scale + offset`).
    pub transforms: [[f32; 4]; 3],
    pub diffuse_coefficient: f32,
    /// Per [`Map`]: the map's key in the texture pack ([`map_key`]), when
    /// the material names one.
    pub maps: [Option<u64>; 3],
}

impl Default for Halo3Shader {
    fn default() -> Self {
        Self {
            family: Family::Standard,
            bump: false,
            page: None,
            albedo_color: [1.0; 4],
            transforms: [[1.0, 1.0, 0.0, 0.0]; 3],
            diffuse_coefficient: 1.0,
            maps: [None; 3],
        }
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

fn vec4_at(b: &[u8], at: usize) -> [f32; 4] {
    std::array::from_fn(|k| f32_at(b, at + 4 * k))
}

impl Halo3Shader {
    /// Reads a root of [`ROOT`] bytes; `None` for a short root or an
    /// unknown family.
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < ROOT {
            return None;
        }
        let family = Family::from_raw(u16::from_le_bytes([b[0], b[1]]))?;
        let flags = u16::from_le_bytes([b[2], b[3]]);
        let page = i32::from_le_bytes(b[4..8].try_into().ok()?);
        let maps = MAP_KEYS.map(|at| {
            let k = u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"));
            (k != 0).then_some(k)
        });
        Some(Self {
            family,
            bump: flags & 1 != 0,
            page: u32::try_from(page).ok(),
            albedo_color: vec4_at(b, 0x08),
            transforms: TRANSFORMS.map(|at| vec4_at(b, at)),
            diffuse_coefficient: f32_at(b, 0x48),
            maps,
        })
    }

    /// The root's bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![0u8; ROOT];
        b[0..2].copy_from_slice(&(self.family as u16).to_le_bytes());
        b[2..4].copy_from_slice(&u16::from(self.bump).to_le_bytes());
        let page = self.page.map_or(-1, |p| p as i32);
        b[4..8].copy_from_slice(&page.to_le_bytes());
        let mut put = |at: usize, v: [f32; 4]| {
            for (k, x) in v.iter().enumerate() {
                b[at + 4 * k..at + 4 * k + 4].copy_from_slice(&x.to_le_bytes());
            }
        };
        put(0x08, self.albedo_color);
        for (at, t) in TRANSFORMS.iter().zip(self.transforms) {
            put(*at, t);
        }
        b[0x48..0x4c].copy_from_slice(&self.diffuse_coefficient.to_le_bytes());
        for (at, k) in MAP_KEYS.iter().zip(self.maps) {
            b[*at..at + 8].copy_from_slice(&k.unwrap_or(0).to_le_bytes());
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_halo3_shader_reads_back() {
        let s = Halo3Shader {
            bump: true,
            page: Some(0),
            albedo_color: [0.5, 0.25, 1.0, 1.0],
            transforms: [[2.0, 3.0, 0.5, 0.25], [8.0, 8.0, 0.0, 0.0], [1.0, 1.0, 0.0, 0.0]],
            diffuse_coefficient: 0.75,
            ..Default::default()
        };
        let mut b = s.to_bytes();
        assert_eq!(b.len(), ROOT);
        assert_eq!(Halo3Shader::parse(&b), Some(s.clone()));
        let with = Halo3Shader { maps: [Some(map_key("levels\\a\\base")), None, Some(7)], ..s.clone() };
        assert_eq!(Halo3Shader::parse(&with.to_bytes()), Some(with.clone()));
        b[0x58..0x60].copy_from_slice(&9u64.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&b).unwrap().maps, [None, Some(9), None]);
        let none = Halo3Shader { page: None, ..s };
        assert_eq!(Halo3Shader::parse(&none.to_bytes()).unwrap().page, None);
        b[0..2].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&b), None, "an unknown family");
        assert_eq!(Halo3Shader::parse(&b[..ROOT - 1]), None);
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
