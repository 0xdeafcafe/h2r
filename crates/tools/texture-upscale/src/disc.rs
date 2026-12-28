//! Read only the player's maps. Pixel pointers select bounded regions of
//! the disc, including the three shared caches, as in Studio's tag browser.
//! A walk for a space estimate need never open a bitmap's raw data.

use std::collections::{BTreeSet, HashSet};
use std::io::{Read, Seek};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use assets::{Region, ResourceFiles};
use editor_core::MapSource;
use map::{FourCC, Map, ResourceFile, TagId};
use tags::{Bitmap, DecodedTag, Image, PixelFormat, TagData, TextureKind};

use crate::{Kind, Source};

mod normal;
pub use normal::Normal;

#[cfg(test)]
mod tests;

type Faces = Vec<Vec<u8>>;

/// Visit each image separately, including each frame of an animation.
/// The reader returns level zero only, in the native renderer's stage RGBA
/// (before signed channel bias). Cube faces keep the decoder's order.
/// Entries with no local tag body are visited in their owning cache.
pub fn scan(
    disc: &Path,
    mut visit: impl FnMut(&Source, &mut dyn FnMut() -> Result<Faces>) -> Result<()>,
) -> Result<()> {
    let maps = disc.join("maps");
    let source = MapSource::open(if maps.is_dir() { &maps } else { disc })?;
    let mut names = source.map_names();
    ensure!(!names.is_empty(), "No maps on this disc");
    names.sort_unstable_by_key(|s| s.to_ascii_lowercase());
    let mut palette = None;
    for name in names {
        let mut map = source
            .open_map(&name)
            .with_context(|| format!("Reading {name}"))?;
        let mut raw = files(&source, &name)?;
        walk(
            &mut map,
            &name.to_ascii_lowercase(),
            &mut raw,
            &mut || {
                let result = palette.get_or_insert_with(|| {
                    scene_palette(&source)
                        .map_err(|why| format!("Cannot read bump directions: {why:#}"))
                });
                result.clone().map_err(anyhow::Error::msg)
            },
            &mut visit,
        )?;
    }
    Ok(())
}

fn files(source: &MapSource, local: &str) -> Result<ResourceFiles> {
    let mut files = ResourceFiles::new();
    for (selector, stem) in [
        (ResourceFile::Local, local),
        (ResourceFile::MainMenu, "mainmenu"),
        (ResourceFile::Shared, "shared"),
        (ResourceFile::SinglePlayerShared, "single_player_shared"),
    ] {
        let (path, range) = match source.location(stem) {
            Ok(found) => found,
            Err(_) if selector != ResourceFile::Local => continue,
            Err(e) => return Err(e),
        };
        let (base, length) = match range {
            Some(region) => region,
            None => (0, std::fs::metadata(&path)?.len()),
        };
        files.set_pinned(selector, Region { path, base, length })?;
    }
    Ok(files)
}

fn scene_palette(source: &MapSource) -> Result<[u32; 256]> {
    let bytes = match source {
        MapSource::Disc(disc) => disc.read_root_file("default.xbe", 64 << 20)?,
        _ => source.executable()?.1,
    };
    let xbe = xbe::Xbe::parse(&bytes)?;
    tags::lighting::scene_palette(|va, len| xbe.bytes_at(va, len).ok()).map_err(anyhow::Error::msg)
}

fn walk(
    map: &mut Map<impl Read + Seek>,
    name: &str,
    raw: &mut ResourceFiles,
    palette: &mut impl FnMut() -> Result<[u32; 256]>,
    visit: &mut impl FnMut(&Source, &mut dyn FnMut() -> Result<Faces>) -> Result<()>,
) -> Result<()> {
    let mut lightmaps = HashSet::<TagId>::new();
    let mut bitmaps = Vec::new();
    let mut lights = Vec::new();
    for tag in map.tags() {
        if !tag.location.is_some_and(|l| l.size > 0) {
            continue;
        }
        match &tag.group.0 {
            b"ltmp" => lights.push(tag.id),
            b"bitm" => {
                if let Some(path) = tag.name.as_ref().filter(|s| !s.is_empty()) {
                    bitmaps.push((tag.id, path.clone()));
                }
            }
            _ => {}
        }
    }
    // A reference wins even when the name and usage say "colour".
    for id in lights {
        let light = tags::structure::Lightmap::read(map, id)
            .with_context(|| format!("Reading light maps in {name}"))?;
        lightmaps.extend(light.groups.iter().filter_map(|g| g.bitmap));
    }
    for (id, tag) in bitmaps {
        let decoded =
            DecodedTag::read(map, id).with_context(|| format!("Reading {name}, {tag}"))?;
        let TagData::Bitmap(bitmap) = decoded.data else {
            continue;
        };
        for (index, image) in bitmap.images.iter().enumerate() {
            let entry = describe(name, &tag, &bitmap, index, image, lightmaps.contains(&id));
            visit(&entry, &mut || {
                ensure!(entry.kind != Kind::Skip, "This picture stays as it is");
                let mut decoded = assets::decode_image(image, raw)?;
                ensure!(decoded.lod == 0, "Missing full-size picture");
                let table = if image.format == PixelFormat::P8Bump {
                    Some(palette()?)
                } else {
                    None
                };
                decoded.levels.retain(|l| l.level == 0);
                decoded.levels.sort_unstable_by_key(|l| l.face);
                ensure!(
                    decoded.levels.len() == if entry.cube { 6 } else { 1 },
                    "Missing face"
                );
                let mut faces = Vec::with_capacity(decoded.levels.len());
                for mut level in decoded.levels {
                    ensure!(
                        level.face as usize == faces.len()
                            && level.depth == 1
                            && level.width == entry.width
                            && level.height == entry.height,
                        "Wrong face or size"
                    );
                    if let Some(p) = &table {
                        for texel in level.rgba.as_chunks_mut::<4>().0 {
                            *texel = tags::lighting::palette_rgba(p, texel[0]);
                        }
                    }
                    faces.push(level.rgba);
                }
                Ok(faces)
            })?;
        }
    }
    Ok(())
}

fn describe(
    name: &str,
    tag: &str,
    bitmap: &Bitmap,
    index: usize,
    image: &Image,
    lightmap: bool,
) -> Source {
    let [width, height, _] = image.dimensions.map(u32::from);
    let cube = image.kind == TextureKind::Cube;
    let layout = bitmap.header.kind.0;
    let usage = bitmap.header.usage.0;
    let cache = image.wire.cache_usage;
    let path = tag.to_ascii_lowercase().replace('/', "\\");
    let mut kind = classify(&path, layout, usage, cache, image.format);
    let mut rects = BTreeSet::new();
    for sprite in bitmap.sequences.iter().flat_map(|seq| &seq.sprites) {
        if usize::try_from(sprite.image_index) != Ok(index) {
            continue;
        }
        match rect(sprite.bounds, width, height) {
            Some(r) => {
                rects.insert(r);
            }
            None => kind = Kind::Skip,
        }
    }
    if lightmap
        || width == 0
        || height == 0
        || image.lods[0].is_none()
        || !matches!(image.kind, TextureKind::D2 | TextureKind::Cube)
        || (cube && (width != height || !rects.is_empty()))
        || (layout == 3 && rects.is_empty())
    {
        kind = Kind::Skip;
    }
    // The bitmap does not own the shader's address mode. Use periodic
    // neighbours for ordinary materials, clamp interface art and decals.
    let wrap = !cube
        && rects.is_empty()
        && layout == 0
        && !image.is_linear()
        && !matches!(kind, Kind::Hud | Kind::Font | Kind::Menu | Kind::Skip)
        && cache != 14
        && !path.contains("decal");
    Source {
        map: name.to_owned(),
        tag: tag.to_owned(),
        image: index as u32,
        width,
        height,
        kind,
        normal: if kind == Kind::Normal {
            Normal::of(usage, image.format)
        } else {
            Normal::Rgb
        },
        wrap,
        sprites: rects.into_iter().collect(),
        cube,
    }
}

/// Sprite records store the two horizontal edges, then the vertical ones,
/// as fractions. Round each shared edge identically on both sides.
fn rect(bounds: [f32; 4], width: u32, height: u32) -> Option<[u32; 4]> {
    let edge = |f: f32, limit: u32| {
        let n = (f * limit as f32).round();
        (0.0..=limit as f32).contains(&n).then_some(n as u32)
    };
    let [l, r, t, b] = bounds;
    let (x, y) = (edge(l, width)?, edge(t, height)?);
    let (w, h) = (
        edge(r, width)?.checked_sub(x)?,
        edge(b, height)?.checked_sub(y)?,
    );
    (w > 0 && h > 0).then_some([x, y, w, h])
}

// The numeric fields are image_usage, texture_layout and cache_policy
// in crates/formats/tag-defs-data/defs/bitm.txt. Names disambiguate the
// default usage, in particular colour versus several unrelated masks.
fn classify(path: &str, layout: u16, usage: u16, cache: u8, format: PixelFormat) -> Kind {
    use PixelFormat as F;
    let leaf = path.rsplit('\\').next().unwrap_or(path);
    let has = |words: &[&str]| words.iter().any(|w| path.contains(w));
    if layout > 4
        || usage == 4
        || usage > 10
        || matches!(cache, 3 | 19)
        || matches!(
            format,
            F::P8 | F::ArgbF32 | F::RgbF32 | F::RgbF16 | F::Unknown(_)
        )
        || has(&[
            "lightmap",
            "light_map",
            "light map",
            "shadow",
            "lookup",
            "look_up",
            "look up",
            "rasterizer\\",
            "normalization",
            "normalisation",
            "falloff",
            "fall_off",
            "attenuation",
            "colour_ramp",
            "color_ramp",
            "gradient_table",
        ])
        || path.split(['\\', ' ', '_', '-']).any(|s| s == "lut")
    {
        return Kind::Skip;
    }
    if matches!(format, F::P8Bump | F::V8U8 | F::G8B8)
        || matches!(usage, 2 | 5..=10)
        || matches!(cache, 2 | 5 | 7 | 9 | 11 | 13)
    {
        return Kind::Normal;
    }
    if has(&["font", "glyph"]) {
        return Kind::Font;
    }
    if cache == 15 || has(&["hud", "reticle", "crosshair"]) {
        return Kind::Hud;
    }
    if cache == 16 || layout == 4 || path.starts_with("ui\\") || path.starts_with("interface\\") {
        return Kind::Menu;
    }
    if matches!(format, F::A8 | F::Y8 | F::Ay8 | F::A8Y8)
        || leaf.contains("multi")
        || has(&[
            "mask",
            "change_color",
            "change_colour",
            "color_change",
            "colour_change",
            "_cc",
            "specular",
            "gloss",
            "illum",
            "metalness",
            "roughness",
            "opacity",
        ])
    {
        return Kind::Mask;
    }
    if ["bump", "_bmp", "normal"].iter().any(|w| leaf.contains(w)) {
        return Kind::Normal;
    }
    if usage == 0
        || layout == 3
        || cache == 14
        || matches!(format, F::Dxt1 | F::Argb1555)
        || has(&["decal", "cutout", "foliage", "leaves", "fence", "grate"])
    {
        return Kind::Cutout;
    }
    Kind::Colour
}

/// A candidate for the Settings colour sample. The caller still checks
/// that the decoded RGB has enough contrast to compare.
pub fn diffuse_sample(path: &str, bitmap: &Bitmap) -> bool {
    let path = path.to_ascii_lowercase().replace('/', "\\");
    let Some(image) = bitmap.images.first() else { return false };
    let layout = bitmap.header.kind.0;
    let usage = bitmap.header.usage.0;
    let cache = image.wire.cache_usage;
    layout == 0 && usage == 1 && image.kind == TextureKind::D2 && image.lods[0].is_some()
        && matches!(cache, 0 | 1 | 4 | 6 | 8 | 10 | 12 | 18)
        && !path.contains("additive") && !path.contains("cube")
        && !path.split('\\').any(|part| part.starts_with("default_"))
        && matches!(classify(&path, layout, usage, cache, image.format), Kind::Colour | Kind::Cutout)
}
