//! Shared CE finishes for the kit. The mesh addresses these by Paint::ALL
//! index. Each paint has one repeating bitmap and one model shader.

use std::io::{Error, ErrorKind, Result};

use h1_assets::{
    bitmaps::{convert, mask},
    models::{Converted, SELF_ID, kit::Paint},
};
use h1_map::bitmap::{self, Bitmap, Image, ImageKind, PixelFormat};
use h1_store::{Built, Refs, key};
use map::FourCC;
use tags::{
    records::BitmapImage,
    repo::{TagKey, TagSource, Value},
    wire::BinaryRecord,
};

use crate::shad::{self, Bound, Extras, Fixed, Library, Role, StoreTemplates};

const TILE: usize = 64;
const BITM: FourCC = FourCC(*b"bitm");
const SHAD: FourCC = FourCC(*b"shad");
const CUBE: &str = r"objects\bitmaps\reflection_maps\monochrome_gunmetal";

#[derive(Clone, Copy)]
enum Finish {
    Matte,
    Light,
    // CE reflection brightness at normal incidence and at grazing angles.
    Metal(u8, u8),
}

fn finish(paint: Paint) -> (&'static str, Finish) {
    use Finish::*;
    match paint {
        Paint::Claret => ("claret", Metal(19, 86)),
        Paint::Iron => ("iron", Metal(31, 98)),
        Paint::Steel => ("steel", Metal(48, 144)),
        Paint::Obsidian => ("obsidian", Metal(10, 55)),
        Paint::Grip => ("grip", Matte),
        Paint::Amber => ("amber", Light),
        Paint::Gold => ("gold", Metal(65, 158)),
        Paint::Violet => ("violet", Metal(24, 110)),
        Paint::Edge => ("edge", Metal(76, 182)),
    }
}

// Filter RGBA before block compression so the reflection mask and paint
// grain stay registered. The Xbox DXT chain ends at the first 4x4 block.
fn tile(paint: Paint) -> h1_assets::bitmaps::Result<Converted> {
    let mut rgba = paint.tile();
    if matches!(finish(paint).1, Finish::Metal(..)) {
        let brightness = |rgb: &[u8]| rgb[..3].iter().map(|&v| u32::from(v)).sum::<u32>();
        let mid = brightness(&paint.rgb());
        for px in rgba.chunks_exact_mut(4) {
            let sheen = (brightness(px) * 190 / mid).min(255) as u8;
            px[3] = mask::halo2_reflection_mask(sheen);
        }
    }
    let mut chain = Vec::new();
    let mut side = TILE;
    loop {
        let alpha: Vec<_> = rgba.chunks_exact(4).map(|p| p[3]).collect();
        chain.extend(mask::encode_dxt5(side as u32, side as u32, &rgba, &alpha));
        if side == 4 {
            break;
        }
        for y in 0..side / 2 {
            for x in 0..side / 2 {
                for c in 0..4 {
                    let i = 4 * (2 * y * side + 2 * x) + c;
                    let sum: u16 = [0, 4, side * 4, side * 4 + 4]
                        .into_iter()
                        .map(|d| u16::from(rgba[i + d]))
                        .sum();
                    rgba[4 * (y * (side / 2) + x) + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        side /= 2;
        rgba.truncate(side * side * 4);
    }
    let image = Image {
        width: TILE as u16,
        height: TILE as u16,
        depth: 1,
        kind: ImageKind::D2,
        format: PixelFormat::Dxt5,
        flags: bitmap::FLAG_POWER_OF_TWO | bitmap::FLAG_COMPRESSED,
        registration: [0; 2],
        mip_count: TILE.ilog2() as u16,
        pixel_offset: 0,
        pixel_size: chain.len() as u32,
        raw: [0; bitmap::IMAGE_LEN],
    };
    let bitmap = Bitmap {
        kind: 0,
        encoding: mask::INTERPOLATED_ALPHA,
        usage: 1,
        flags: 0,
        detail_fade: 0.,
        sharpen: 0.,
        bump_height: 0.,
        sprite_budget: [0; 2],
        color_plate: [0; 2],
        blur: 0.,
        alpha_bias: 0.,
        mipmap_count: image.mip_count,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: vec![],
        images: vec![image],
    };
    Ok(convert::convert_with(&bitmap, |_| Ok(std::mem::take(&mut chain)))?.0)
}

fn template_lod(repo: &mut dyn TagSource, path: &str, kind: ImageKind) -> Result<f32> {
    let key = TagKey::new(BITM, path);
    let tag = repo
        .read(&key)
        .map_err(Error::other)?
        .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("missing {key}")))?;
    let invalid = || {
        Error::new(
            ErrorKind::InvalidData,
            format!("expected a {kind:?} bitmap at {key}"),
        )
    };
    let tree = tag.tree().ok_or_else(invalid)?;
    let images = tree
        .nodes
        .first()
        .and_then(|root| {
            root.fields.iter().find_map(|(at, v)| match v {
                Value::Block(i) if *at == 0x44 => tree.nodes.get(*i as usize),
                _ => None,
            })
        })
        .filter(|n| n.count == 1 && n.size as usize == BitmapImage::SIZE)
        .ok_or_else(invalid)?;
    let image = BitmapImage::decode(&images.bytes).map_err(Error::other)?;
    if image.kind.0 != kind.raw() || image.width == 0 || image.height == 0 {
        return Err(invalid());
    }
    Ok(shad::lod_offset(image.width, image.height))
}

pub(super) fn build(repo: &mut dyn TagSource) -> Result<(Vec<TagKey>, Vec<Built>)> {
    let mut templates = StoreTemplates::default();
    for f in [
        Fixed::DefaultVector,
        Fixed::DefaultDetail,
        Fixed::CornerFade,
    ] {
        templates
            .fixed_lod
            .insert(f, template_lod(repo, f.path(), ImageKind::D2)?);
    }
    assemble(&templates, template_lod(repo, CUBE, ImageKind::Cube)?)
}

fn assemble(templates: &StoreTemplates, cube_lod: f32) -> Result<(Vec<TagKey>, Vec<Built>)> {
    let mut refs = Refs::new();
    let library = Library::for_store(&mut refs, templates);
    let cube = Bound {
        id: refs.id(&TagKey::new(BITM, CUBE)),
        scale: [1.; 2],
        lod_offset: cube_lod,
    };
    let mut keys = Vec::new();
    let mut assets = Vec::new();
    for paint in Paint::ALL {
        let (name, finish) = finish(paint);
        let path = format!(r"weapons\brute kit\{name}");
        let bitmap = key::key(BITM, &path).map_err(Error::other)?;
        let shader = key::key(SHAD, &path).map_err(Error::other)?;
        let base = Bound {
            id: refs.id(&bitmap),
            scale: [1.; 2],
            lod_offset: shad::lod_offset(TILE as u16, TILE as u16),
        };
        let texture = tile(paint).map_err(Error::other)?;
        assets.push(
            Built::new(
                bitmap,
                &texture.root,
                &texture.raw,
                Some(SELF_ID),
                &refs,
                None,
            )
            .map_err(Error::other)?,
        );
        let mut maps = std::collections::HashMap::from([(Role::Base, base)]);
        let mut extras = Extras::default();
        let layout = match finish {
            Finish::Light => &shad::ILLUM,
            Finish::Matte => &shad::TEX_BUMP,
            Finish::Metal(front, rim) => {
                maps.insert(Role::Cube, cube);
                // A little of the paint hue at the face, a white glint on
                // the silhouette. The cube is neutral across all finishes.
                let tint = paint.rgb().map(|v| v.midpoint(255));
                extras.colors = vec![
                    (1, u32::from_be_bytes([0, tint[0], tint[1], tint[2]])),
                    (2, 0x00ff_ffff),
                    (3, u32::from(front) << 24),
                    (4, u32::from(rim) << 24),
                ];
                &shad::TEX_BUMP_ENV
            }
        };
        let root = library
            .build_with(layout, &maps, &extras)
            .map_err(Error::other)?;
        assets
            .push(Built::new(shader.clone(), &root, &[], None, &refs, None).map_err(Error::other)?);
        keys.push(shader);
    }
    Ok((keys, assets))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_indices_bind_their_own_bitmap_and_ce_pass() -> Result<()> {
        let (keys, assets) = assemble(&StoreTemplates::default(), shad::lod_offset(64, 64))?;
        assert_eq!(keys.len(), Paint::ALL.len());
        assert_eq!(assets.len(), keys.len() * 2);
        let cube = TagKey::new(BITM, CUBE);
        let mut names = std::collections::BTreeSet::new();
        for (i, paint) in Paint::ALL.into_iter().enumerate() {
            let bitmap = &assets[2 * i];
            let shader = &assets[2 * i + 1];
            assert_eq!(keys[i], shader.tag.key);
            assert_eq!(keys[i].group, SHAD);
            assert_eq!(
                keys[i].path,
                format!(r"halo1\weapons\brute kit\{paint:?}").to_lowercase()
            );
            assert!(names.insert(&keys[i]));
            assert_eq!(bitmap.tag.key, TagKey::new(BITM, &keys[i].path));
            assert!(shader.tag.references().contains(&bitmap.tag.key));
            let layout = match paint {
                Paint::Grip => &shad::TEX_BUMP,
                Paint::Amber => &shad::ILLUM,
                _ => &shad::TEX_BUMP_ENV,
            };
            let stem = TagKey::new(FourCC(*b"stem"), layout.stem);
            assert!(shader.templates.contains(&stem));
            assert_eq!(
                shader.templates.contains(&cube),
                layout.stem == shad::TEX_BUMP_ENV.stem
            );
        }
        Ok(())
    }

    #[test]
    fn reflection_masks_survive_the_filtered_dxt_chain() -> Result<()> {
        for paint in Paint::ALL {
            let texture = tile(paint).map_err(Error::other)?;
            let raw = &texture.raw[0].0;
            // DXT5 stores one byte per texel for square levels down to
            // 4x4. The resource is then aligned to a 128-byte boundary.
            let size: usize = [64usize, 32, 16, 8, 4].into_iter().map(|n| n * n).sum();
            assert_eq!(raw.len(), size.next_multiple_of(128));
            let mut blocks = raw[..size].chunks_exact(16);
            if matches!(paint, Paint::Grip | Paint::Amber) {
                assert!(blocks.all(|b| b[..2] == [255, 255]));
            } else {
                assert!(blocks.clone().all(|b| b[0] <= 128 && b[1] > 0));
                assert!(blocks.any(|b| b[0] > b[1]));
            }
        }
        Ok(())
    }
}
