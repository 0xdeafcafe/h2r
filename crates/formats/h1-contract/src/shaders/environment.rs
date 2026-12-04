//! `senv`, environment: every opaque level surface (the page's "The nine
//! groups"). One flat root, no block.

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, lens, named};

/// Root length (V: every `senv` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x344;

/// Flags (`u16`): bit 0 alpha-tested.
pub const FLAGS: usize = 0x28;
/// Type (`u16`): 0 normal, 1 blended (the base map's alpha blends the
/// primary and secondary detail maps), 2 blended with the base specular.
pub const KIND: usize = 0x2a;
/// Lens flare reference.
pub const LENS: usize = 0x30;
/// Base map.
pub const BASE: usize = 0x88;
/// Primary detail map; its scale is the `f32` before it.
pub const PRIMARY: usize = 0xb8;
/// Secondary detail map; scale before it.
pub const SECONDARY: usize = 0xcc;
/// Micro detail map; scale before it.
pub const MICRO: usize = 0xfc;
/// Bump map; scale before it.
pub const BUMP: usize = 0x128;
/// A map the textureless check names (null on most tags).
pub const ILLUMINATION: usize = 0x254;
/// Specular brightness (`f32`).
pub const SPECULAR: usize = 0x290;
/// Specular colour facing the eye (RGB `f32`).
pub const PERPENDICULAR_COLOR: usize = 0x2a8;
/// Specular colour at a grazing angle (RGB `f32`).
pub const PARALLEL_COLOR: usize = 0x2b4;
/// Reflection brightness facing the eye (`f32`).
pub const PERPENDICULAR_BRIGHTNESS: usize = 0x2f4;
/// Reflection brightness at a grazing angle (`f32`).
pub const PARALLEL_BRIGHTNESS: usize = 0x2f8;
/// Reflection cube map.
pub const CUBE: usize = 0x324;

/// Every reference of a `senv` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[
        lens(LENS),
        bitmap(BASE, "base"),
        bitmap(PRIMARY, "primary detail"),
        bitmap(SECONDARY, "secondary detail"),
        bitmap(MICRO, "micro detail"),
        bitmap(BUMP, "bump"),
        bitmap(ILLUMINATION, "illumination"),
        bitmap(CUBE, "reflection cube"),
    ],
    blocks: &[],
};

/// A `senv`'s fields as the converter and the renderer read them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    /// [`FLAGS`].
    pub flags: u16,
    /// [`KIND`].
    pub kind: u16,
    /// The base map.
    pub base: Option<Ref>,
    /// The primary detail map and its scale.
    pub primary: (Option<Ref>, f32),
    /// The secondary detail map and its scale.
    pub secondary: (Option<Ref>, f32),
    /// The micro detail map and its scale.
    pub micro: (Option<Ref>, f32),
    /// The bump map and its scale.
    pub bump: (Option<Ref>, f32),
    /// The reflection cube map.
    pub cube: Option<Ref>,
    /// [`SPECULAR`].
    pub specular: f32,
    /// [`PERPENDICULAR_COLOR`].
    pub perpendicular_color: [f32; 3],
    /// [`PARALLEL_COLOR`].
    pub parallel_color: [f32; 3],
    /// [`PERPENDICULAR_BRIGHTNESS`].
    pub perpendicular_brightness: f32,
    /// [`PARALLEL_BRIGHTNESS`].
    pub parallel_brightness: f32,
}

impl Environment {
    /// Reads a `senv` root.
    pub fn read(d: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Environment, d, ROOT_LEN)?;
        let map = |at: usize, role: &'static str| -> Result<Option<Ref>> {
            f.reference(bitmap(at, role)).map(named)
        };
        let scaled = |at: usize, role: &'static str| -> Result<(Option<Ref>, f32)> {
            Ok((map(at, role)?, f.f32(at - 4)))
        };
        Ok(Self {
            flags: f.u16(FLAGS),
            kind: f.u16(KIND),
            base: map(BASE, "base")?,
            primary: scaled(PRIMARY, "primary detail")?,
            secondary: scaled(SECONDARY, "secondary detail")?,
            micro: scaled(MICRO, "micro detail")?,
            bump: scaled(BUMP, "bump")?,
            cube: map(CUBE, "reflection cube")?,
            specular: f.f32(SPECULAR),
            perpendicular_color: f.rgb(PERPENDICULAR_COLOR),
            parallel_color: f.rgb(PARALLEL_COLOR),
            perpendicular_brightness: f.f32(PERPENDICULAR_BRIGHTNESS),
            parallel_brightness: f.f32(PARALLEL_BRIGHTNESS),
        })
    }

    /// Base, primary detail (else micro detail) and bump.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.base,
            detail: self.primary.0.or(self.micro.0),
            bump: self.bump.0,
        }
    }

    /// Whether bit 0 of the flags (alpha-tested) is set.
    pub fn alpha_tested(&self) -> bool {
        self.flags & 1 != 0
    }
}
