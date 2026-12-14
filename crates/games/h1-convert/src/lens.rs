//! Halo 1 lens flares (`lens`) as Halo 2 `lens` tags, written from the
//! `lens` definition (`crates/formats/tag-defs-data/defs/lens.txt`) with no retail
//! template read. Used by the sky (each sky light's flare) and by
//! `h1_objects` (lights' flares). Layouts and evidence:
//! docs/formats/tags/effects.md, "lens (lens flare)".
//!
//! Halo 1's `lens` (V, every lens of every map on the Halo 1 disc, 641
//! tags, `flares_disc.rs` `halo1_layout_survey`): a `0xf0` root, the
//! reflections at `+0xc4` (`0x80` each, the first at `+0xf0` on every
//! tag). `+0`/`+4` two angles in radians with their cosines at
//! `+8`/`+0xc`, `+0x10` a radius (0.001 to 50 world units), `+0x14` a
//! `u16` (0, 1 or 2), `+0x18`/`+0x1c` two distances (1 to 15, 4 to 250),
//! `+0x20` the bitmap, `+0x30` flags (one tag sets bit 0), `+0xa0`,
//! `+0xa4` two scales (0.1 to 8, 1 on most).

use tags::bytes::{f32_at, u16_at};
use h1_map::{H1Map, Tag, TagRef};
use map::build::{Block, FixupKind, TagSet};
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Record, StructDef, Val};

use crate::{Error, Result};

/// Halo 1 `lens` root size (V: the reflections start here on every tag).
pub const H1_ROOT: usize = 0xf0;
/// Halo 1 reflections block field and element size (V: tags tile as
/// `0xf0 + n * 0x80`).
pub const H1_REFLECTIONS: usize = 0xc4;
pub const H1_REFLECTION: usize = 0x80;

/// One Halo 1 reflection: the element's bytes, read by offset
/// ([`REFLECTION_WORDS`]).
#[derive(Clone, Debug, PartialEq)]
pub struct H1Reflection {
    pub bytes: Vec<u8>,
}

/// A Halo 1 lens flare, as read for conversion.
#[derive(Clone, Debug, PartialEq)]
pub struct H1Lens {
    /// `+0`, `+4`: radians.
    pub falloff_angle: f32,
    pub cutoff_angle: f32,
    /// `+0x10`: world units.
    pub occlusion_radius: f32,
    /// `+0x18`, `+0x1c`: world units.
    pub near_fade_distance: f32,
    pub far_fade_distance: f32,
    /// `+0x20`.
    pub bitmap: Option<h1_map::TagId>,
    /// `+0x30`.
    pub flags: u16,
    /// `+0x14` (0, 1 or 2).
    pub occlusion_offset_direction: u16,
    /// `+0xa0`, `+0xa4`.
    pub scales: [f32; 2],
    /// `+0x80`: 0 none, 1 to 4 the four turn modes (V, H1 `0x00060000`
    /// switches on 1 to 4 and returns nothing for 0), in the order of
    /// Halo 2's `rotation_function`.
    pub rotation_function: u16,
    /// `+0x84`: the turn's scale. The disc's lenses with a function carry
    /// 4 pi, pi, pi / 3 and 2 pi; retail Halo 2's `overcharge` lens carries
    /// pi with function 3, as three Halo 1 lenses do.
    pub rotation_scale: f32,
    pub reflections: Vec<H1Reflection>,
}

impl H1Lens {
    /// Reads the Halo 1 `lens` tag `tag` of `map`.
    pub fn read(map: &H1Map, tag: &Tag) -> Result<Self> {
        if tag.group != h1_map::Group::new(b"lens") {
            return Err(Error::Invalid("not a lens tag"));
        }
        let b = map.tag_data(tag)?;
        if b.len() < H1_ROOT {
            return Err(Error::Invalid("lens root truncated"));
        }
        // A bitmap reference that does not resolve is an error, not a
        // lens without one.
        let bitmap = TagRef::read(b, 0x20)
            .filter(|r| !r.id.is_none())
            .map(|r| map.tag(r.id).map(|t| t.id))
            .transpose()?;
        let blk = h1_map::Block::read(b, H1_REFLECTIONS).ok_or(Error::Invalid("lens reflections"))?;
        let reflections = map
            .block(blk, H1_REFLECTION)?
            .chunks_exact(H1_REFLECTION)
            .map(|e| H1Reflection { bytes: e.to_vec() })
            .collect();
        Ok(Self {
            falloff_angle: f32_at(b, 0),
            cutoff_angle: f32_at(b, 4),
            occlusion_radius: f32_at(b, 0x10),
            near_fade_distance: f32_at(b, 0x18),
            far_fade_distance: f32_at(b, 0x1c),
            bitmap,
            flags: u16_at(b, 0x30),
            occlusion_offset_direction: u16_at(b, 0x14),
            scales: [f32_at(b, 0xa0), f32_at(b, 0xa4)],
            rotation_function: u16_at(b, 0x80),
            rotation_scale: f32_at(b, 0x84),
            reflections,
        })
    }
}

/// A Halo 2 reflection's fields from Halo 1's reflection `b` (V by value
/// sets over both discs, docs/formats/tags/effects.md, "lens (lens flare)"):
/// flags `+0`, bitmap index `+4`, position `+0x1c`, rotation offset
/// `+0x20`, radius bounds `+0x28`, brightness bounds `+0x34`, the tint's
/// red, green and blue `+0x44`.
fn reflection(e: &StructDef, b: &[u8]) -> Result<Record> {
    let mut r = defs::default_record(e);
    let fs = |at: usize, n: usize| Val::floats(&(0..n).map(|i| f32_at(b, at + 4 * i)).collect::<Vec<_>>());
    set(&mut r, "flags", Val::Int(u16_at(b, 0).into()))?;
    set(&mut r, "bitmap_index", Val::Int(u16_at(b, 4).into()))?;
    set(&mut r, "position", Val::Float(f32_at(b, 0x1c)))?;
    set(&mut r, "rotation_offset", Val::Float(f32_at(b, 0x20)))?;
    set(&mut r, "radius_bounds", fs(0x28, 2))?;
    set(&mut r, "brightness_bounds", fs(0x34, 2))?;
    set(&mut r, "tint_colour", fs(0x44, 3))?;
    Ok(r)
}

fn def() -> Result<&'static StructDef> {
    Defs::builtin()
        .group(FourCC(*b"lens"))
        .ok_or(Error::Invalid("no lens definition"))
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|_| Error::Invalid("lens field"))
}

/// The Halo 2 `lens` root for Halo 1's `l`: its angles and their
/// cosines, occlusion radius, fade distances, bitmap, `+0x14` word and
/// two scales, and a reflection per Halo 1 reflection ([`reflection`]);
/// everything else the definition's default (no flags, no functions).
pub fn rebuild(l: &H1Lens, bitmap: Option<TagId>) -> Result<Block> {
    let d = def()?;
    let mut r = defs::default_record(d);
    set(&mut r, "falloff_angle", Val::Float(l.falloff_angle))?;
    set(&mut r, "cutoff_angle", Val::Float(l.cutoff_angle))?;
    set(&mut r, "falloff_cosine", Val::Float(l.falloff_angle.cos()))?;
    set(&mut r, "cutoff_cosine", Val::Float(l.cutoff_angle.cos()))?;
    set(&mut r, "occlusion_radius", Val::Float(l.occlusion_radius))?;
    set(&mut r, "near_fade_distance", Val::Float(l.near_fade_distance))?;
    set(&mut r, "far_fade_distance", Val::Float(l.far_fade_distance))?;
    set(
        &mut r,
        "bitmap",
        Val::tag(FourCC(*b"bitm"), bitmap.unwrap_or(TagId::NULL)),
    )?;
    let e = d.child("reflections").ok_or(Error::Invalid("lens reflections"))?;
    set(&mut r, "occlusion_offset_direction", Val::Enum(l.occlusion_offset_direction.into()))?;
    set(&mut r, "corona_scale", Val::floats(&l.scales))?;
    // Both engines turn the first reflection by this function of the flare's
    // direction and position, times the scale (H1 `0x000608b8`; Halo 2
    // `flare_pass::spin`). Halo 1 leaves the scale at 360 on a lens with
    // no function, where it is unread.
    if l.rotation_function != 0 {
        set(&mut r, "rotation_function", Val::Enum(l.rotation_function.into()))?;
        set(&mut r, "rotation_function_scale", Val::Float(l.rotation_scale))?;
    }
    let mut out = Vec::new();
    for x in &l.reflections {
        out.push(reflection(e, &x.bytes)?);
    }
    set(&mut r, "reflections", Val::Block(out))?;
    defs::to_built(d, &r, &mut |_| None).map_err(|_| Error::Invalid("lens record"))
}

/// What of Halo 1's `l` has no Halo 2 home here, for reports.
pub fn left_out(l: &H1Lens) -> Vec<String> {
    let mut v = Vec::new();
    if l.flags != 0 {
        v.push(format!("lens flags {:#x}: not carried", l.flags));
    }
    // `+0x30` (radius scaled by) is never read by Halo 1's flare draw (V:
    // no read in `0x000606b0`'s reflection loop), so it needs no home.
    // `+0x3c` (brightness scaled by) picks one of three per-reflection
    // fades by the flare's angles (index 0 is 1.0); Halo 2 fades the whole
    // flare by the lens angles instead, with no per-reflection source.
    for (i, x) in l.reflections.iter().enumerate() {
        let source = u16_at(&x.bytes, 0x3c);
        if source != 0 {
            v.push(format!(
                "reflection {i} brightness scaled by source {source}: not carried (Halo 2 has no per-reflection source)"
            ));
        }
    }
    v
}

/// A Halo 1 lens flare ready to add to a set: the lens, and its bitmap
/// converted (`h1bitmaps`) with the bitmap's path.
#[derive(Clone, Debug)]
pub struct Flare {
    pub name: String,
    pub lens: H1Lens,
    pub bitmap: Option<(String, h1_assets::models::Converted)>,
}

impl Flare {
    /// Reads Halo 1's lens `id` of `map` and converts its bitmap.
    pub fn read(map: &H1Map, id: h1_map::TagId) -> Result<Self> {
        let tag = map.tag(id)?;
        let lens = H1Lens::read(map, tag)?;
        let bitmap = match lens.bitmap {
            Some(b) => {
                let t = map.tag(b)?;
                Some((t.name.clone(), h1_assets::bitmaps::convert_bitmap(map, t)?.1))
            }
            None => None,
        };
        Ok(Self {
            name: tag.name.clone(),
            lens,
            bitmap,
        })
    }

    /// Adds the bitmap (unless the set has one of its path) and the lens
    /// (unless the set has a lens of its path); returns the lens's datum.
    pub fn install(&self, set: &mut TagSet) -> Result<TagId> {
        if let Some(id) = set.converted(FourCC(*b"lens"), &self.name) {
            return Ok(id);
        }
        let bitmap = match &self.bitmap {
            Some((n, c)) => Some(match set.converted(c.group, n) {
                Some(id) => id,
                None => c.clone().install(set, n)?,
            }),
            None => None,
        };
        let root = rebuild(&self.lens, bitmap)?;
        Ok(h1_assets::models::Converted {
            group: FourCC(*b"lens"),
            root,
            raw: Vec::new(),
        }
        .install(set, &self.name)?)
    }
}

/// Converts the Halo 1 `lens` `tag` and puts it as `halo1\<path>.lens`,
/// its bitmap `halo1\<bitmap path>.bitm`.
pub fn to_store(
    ctx: &mut h1_assets::store::Ctx<'_>,
    tag: &Tag,
) -> h1_assets::store::Result<h1_assets::store::Stored> {
    let key = ctx.key(tag, b"lens")?;
    let l = H1Lens::read(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    let mut refs = h1_store::Refs::new();
    let bitmap = match l.bitmap {
        Some(b) => {
            let t = ctx.map.tag(b).map_err(|e| ctx.fail(tag, e))?;
            Some(refs.id(&ctx.key(t, b"bitm")?))
        }
        None => None,
    };
    let root = rebuild(&l, bitmap).map_err(|e| ctx.fail(tag, e))?;
    let c = h1_assets::models::Converted {
        group: FourCC(*b"lens"),
        root,
        raw: Vec::new(),
    };
    ctx.put_converted(tag, key, &c, &refs, None)
}

/// The lens flare datum `flare` names in a converted tree's tag
/// reference fixup at `at` of `b`, for tests.
pub fn tag_ref_at(b: &Block, at: u32) -> Option<TagId> {
    b.fixups.iter().find_map(|f| match f.kind {
        FixupKind::TagRef(id) if f.offset == at => Some(id),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens(reflections: usize) -> H1Lens {
        H1Lens {
            falloff_angle: 0.5,
            cutoff_angle: 1.5,
            occlusion_radius: 0.25,
            near_fade_distance: 3.0,
            far_fade_distance: 40.0,
            bitmap: None,
            flags: 1,
            occlusion_offset_direction: 2,
            scales: [1.0, 2.0],
            rotation_function: 0,
            rotation_scale: 360.0,
            reflections: vec![
                H1Reflection {
                    bytes: vec![0; H1_REFLECTION]
                };
                reflections
            ],
        }
    }

    #[test]
    fn rebuilt_lens_keeps_halo_1s_angles_distances_and_reflections() {
        let d = def().unwrap();
        let bitmap = TagId(0xe000_0007);
        let b = rebuild(&lens(3), Some(bitmap)).unwrap();
        let r = defs::from_built(d, &b).unwrap();
        assert_eq!(r.at("falloff_angle"), Some(&Val::Float(0.5)));
        assert_eq!(r.at("cutoff_cosine"), Some(&Val::Float(1.5f32.cos())));
        assert_eq!(r.at("occlusion_radius"), Some(&Val::Float(0.25)));
        assert_eq!(r.at("near_fade_distance"), Some(&Val::Float(3.0)));
        assert_eq!(r.at("far_fade_distance"), Some(&Val::Float(40.0)));
        assert!(matches!(r.at("bitmap"), Some(Val::Ref { target: defs::Target::Id(x), .. }) if *x == bitmap));
        match r.at("reflections") {
            Some(Val::Block(e)) => assert_eq!(e.len(), 3),
            x => panic!("{x:?}"),
        }
        assert_eq!(r.at("occlusion_offset_direction"), Some(&Val::Enum(2)));
        assert_eq!(r.at("corona_scale"), Some(&Val::floats(&[1.0, 2.0])));
        // No flags: Halo 2's bits 2 and 3 drop the flare (module docs).
        assert_eq!(r.at("flags"), Some(&Val::Int(0)));
        assert!(left_out(&lens(0)).iter().any(|n| n.contains("flags")));
        // No function: Halo 2's default (none, scale 0), not Halo 1's unread 360.
        assert_eq!(r.at("rotation_function"), Some(&Val::Enum(0)));
        assert_eq!(r.at("rotation_function_scale"), Some(&Val::Float(0.0)));
    }

    #[test]
    fn a_lens_with_a_turn_function_carries_it_and_a_brightness_source_is_named() {
        let mut l = lens(2);
        l.rotation_function = 3;
        l.rotation_scale = std::f32::consts::PI;
        l.reflections[1].bytes[0x3c..0x3e].copy_from_slice(&2u16.to_le_bytes());
        let r = defs::from_built(def().unwrap(), &rebuild(&l, None).unwrap()).unwrap();
        assert_eq!(r.at("rotation_function"), Some(&Val::Enum(3)));
        assert_eq!(r.at("rotation_function_scale"), Some(&Val::Float(std::f32::consts::PI)));
        let notes = left_out(&l);
        assert!(notes.iter().any(|n| n.contains("reflection 1 brightness scaled by source 2")), "{notes:?}");
        assert!(!notes.iter().any(|n| n.contains("reflection 0")), "{notes:?}");
    }

    #[test]
    fn a_reflection_keeps_halo_1s_position_radii_brightness_and_tint() {
        let mut l = lens(1);
        let b = &mut l.reflections[0].bytes;
        b[0..2].copy_from_slice(&4u16.to_le_bytes());
        b[4..6].copy_from_slice(&3u16.to_le_bytes());
        for (at, v) in [(0x1c, 0.3f32), (0x20, 20.0), (0x28, 0.1), (0x2c, 0.2), (0x34, 0.5), (0x38, 1.0), (0x40, 1.0), (0x44, 0.25), (0x48, 0.5), (0x4c, 0.75)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        let r = defs::from_built(def().unwrap(), &rebuild(&l, None).unwrap()).unwrap();
        let Some(Val::Block(e)) = r.at("reflections") else { panic!() };
        let x = &e[0];
        assert_eq!(x.at("flags"), Some(&Val::Int(4)));
        assert_eq!(x.at("bitmap_index"), Some(&Val::Int(3)));
        assert_eq!(x.at("position"), Some(&Val::Float(0.3)));
        assert_eq!(x.at("rotation_offset"), Some(&Val::Float(20.0)));
        assert_eq!(x.at("radius_bounds"), Some(&Val::floats(&[0.1, 0.2])));
        assert_eq!(x.at("brightness_bounds"), Some(&Val::floats(&[0.5, 1.0])));
        assert_eq!(x.at("tint_colour"), Some(&Val::floats(&[0.25, 0.5, 0.75])));
    }

    #[test]
    fn a_lens_with_no_bitmap_names_none() {
        let b = rebuild(&lens(0), None).unwrap();
        let r = defs::from_built(def().unwrap(), &b).unwrap();
        assert!(matches!(r.at("bitmap"), Some(Val::Ref { target: defs::Target::Null, .. })));
    }
}
