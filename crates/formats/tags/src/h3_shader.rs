//! A Halo 3 material as the store and a built map hold it: group `rmsh`,
//! a fixed root of our own that names the converted bitmaps
//! (docs/tools/h3/materials.md, "The stored material").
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
//! | `0x50`, `0x58`, `0x60` | tag references (8 bytes) to the base, detail and bump `bitm`; null for none |
//!
//! Everything little-endian; `0x4c` and `0x68..0x80` are zero.

use map::{FourCC, TagId};

/// The group of a stored Halo 3 shader.
pub const GROUP: FourCC = FourCC(*b"rmsh");
/// The root's size.
pub const ROOT: usize = 0x80;
/// The three maps' tag references, in [`Map`] order.
pub const MAP_REFS: [usize; 3] = [0x50, 0x58, 0x60];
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
    /// Per [`Map`]: the bitmap, when the material names one.
    pub maps: [Option<TagId>; 3],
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
    /// unknown family. The datum of a reference is the word at `+4`.
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < ROOT {
            return None;
        }
        let family = Family::from_raw(u16::from_le_bytes([b[0], b[1]]))?;
        let flags = u16::from_le_bytes([b[2], b[3]]);
        let page = i32::from_le_bytes(b[4..8].try_into().ok()?);
        let maps = MAP_REFS.map(|at| {
            let id = u32::from_le_bytes(b[at + 4..at + 8].try_into().expect("4 bytes"));
            (id != u32::MAX && id != 0).then_some(TagId(id))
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

    /// The root's bytes with every reference null (`0xffffffff`); a
    /// writer puts its references at [`MAP_REFS`].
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
        for at in MAP_REFS {
            b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            b[at + 4..at + 8].copy_from_slice(&u32::MAX.to_le_bytes());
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
        b[0x54..0x58].copy_from_slice(&0xe123_0004u32.to_le_bytes());
        let back = Halo3Shader::parse(&b).unwrap();
        assert_eq!(back.maps, [Some(TagId(0xe123_0004)), None, None]);
        let none = Halo3Shader { page: None, ..s };
        assert_eq!(Halo3Shader::parse(&none.to_bytes()).unwrap().page, None);
        b[0..2].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(Halo3Shader::parse(&b), None, "an unknown family");
        assert_eq!(Halo3Shader::parse(&b[..ROOT - 1]), None);
    }
}
