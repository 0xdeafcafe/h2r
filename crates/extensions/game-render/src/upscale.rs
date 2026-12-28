//! Display-only replacements for the mounted map. The original, including
//! any package and live edits, is decoded first. Only the matching image
//! can take its place. See docs/apps/studio/design/upscale-render.md.

use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use map::{Map, TagId};
use native_render::gpu::Image;
use native_render::light_gpu::{LayeredImage, TextureDim};
use native_render::stage_images::{LayeredImages, StageImages};
use texture_pack::{Pack, Texture};

struct Mounted {
    root: PathBuf,
    generation: u64,
    pack: Option<Arc<Pack>>,
}

/// Hold the index for a map load. Never keep a second copy of the pixels
/// beside the renderer's own upload caches.
fn current() -> Option<Arc<Pack>> {
    static INDEX: Mutex<Option<Mounted>> = Mutex::new(None);
    let root = crate::native_map::data_root()?;
    let generation = render_bridge::native_map_work::generation();
    let mut slot = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = &*slot
        && m.generation == generation
        && m.root == root
    {
        return m.pack.clone();
    }
    let pack = match Pack::open(&root) {
        Ok(Some(pack)) => Some(Arc::new(pack)),
        Ok(None) => None,
        Err(e) => {
            logging::warn!(target: "upscale", "Using the original pictures. The texture pack cannot open ({e})");
            None
        }
    };
    *slot = Some(Mounted {
        root,
        generation,
        pack: pack.clone(),
    });
    pack
}

// Pick image keys outside the world GPU lock, as the decodes do.
pub(crate) fn selected<R: Read + Seek>(map: &Map<R>, edits: &[(TagId, u32)]) -> Vec<(TagId, u32)> {
    let Some(pack) = current() else {
        return Vec::new();
    };
    edits
        .iter()
        .copied()
        .filter(|&(id, index)| {
            name(map, id).is_some_and(|tag| pack.contains(&map.header().name, tag, index))
        })
        .collect()
}

fn fits(width: u32, height: u32, out: (u32, u32)) -> bool {
    let limit = crate::native_world_glue::texture_limit();
    width > 0
        && height > 0
        && out.0.max(out.1) <= limit
        && [2, 4]
            .into_iter()
            .any(|s| width.checked_mul(s) == Some(out.0) && height.checked_mul(s) == Some(out.1))
}

fn read(
    map: &str,
    tag: &str,
    image: u32,
    width: u32,
    height: u32,
    faces: &[&[u8]],
) -> Option<Texture> {
    let pack = current()?;
    if !pack.contains(map, tag, image) {
        return None;
    }
    let hash = texture_pack::pixel_hash(faces);
    let t = match pack.lookup_checked(map, tag, image, &hash) {
        Ok(t) => t?,
        Err(e) => {
            logging::warn!(target: "upscale", "{map} {tag} {image} keeps its own picture ({e})");
            return None;
        }
    };
    (t.faces.len() == faces.len() && fits(width, height, (t.width, t.height))).then_some(t)
}

fn flat(t: Texture) -> Option<Image> {
    let mut levels = Vec::new();
    for mip in 0..t.faces.first()?.len() {
        let w = (t.width >> mip).max(1);
        let h = (t.height >> mip).max(1);
        levels.push((w, h, t.rgba(0, mip).ok()?));
    }
    let image = Image::from_levels(levels)?;
    Some(if t.bc3 {
        image.with_blocks(
            wgpu::TextureFormat::Bc3RgbaUnorm,
            t.faces.into_iter().next()?,
        )
    } else {
        image
    })
}

/// The flat-image callback for the renderer. The original has its stage
/// palette applied, and the pass still applies its own signed bias later.
pub fn picture(map: &str, tag: &str, image: u32, base: &Image) -> Option<Image> {
    flat(read(
        map,
        tag,
        image,
        base.width,
        base.height,
        &[&base.rgba],
    )?)
}

/// The matching cube callback. Volumes never take a substitute. Faces are
/// consecutive within a level on the GPU and level chains within a face
/// in the pack.
pub fn cube(map: &str, tag: &str, image: u32, base: &LayeredImage) -> Option<LayeredImage> {
    if base.dim != TextureDim::Cube || base.rgba.is_empty() || !base.rgba.len().is_multiple_of(6) {
        return None;
    }
    let faces = base
        .rgba
        .chunks_exact(base.rgba.len() / 6)
        .collect::<Vec<_>>();
    let t = read(map, tag, image, base.width, base.height, &faces)?;
    cube_image(t)
}

fn cube_image(t: Texture) -> Option<LayeredImage> {
    let mut top = Vec::new();
    let mut mips = Vec::new();
    for f in 0..6 {
        top.push((f as u32, t.width, t.height, t.rgba(f, 0).ok()?));
    }
    for mip in 1..t.faces.first()?.len() {
        let mut pixels = Vec::new();
        for f in 0..6 {
            pixels.extend(t.rgba(f, mip).ok()?);
        }
        mips.push(pixels);
    }
    Some(LayeredImage::cube(top)?.with_mips(mips))
}

fn name<R: Read + Seek>(map: &Map<R>, id: TagId) -> Option<&str> {
    map.tag(id).ok()?.name.as_deref()
}

pub(crate) fn stages<R: Read + Seek>(
    map: &Map<R>,
    images: &mut StageImages,
    layered: &mut LayeredImages,
) {
    if current().is_none() {
        return;
    }
    let mut used = 0;
    // stage_images::palette_variant stores the stage in the high nibble.
    // Check each expansion against the disc palette through its pixels.
    for (&(id, index), base) in images {
        if let Some(tag) = name(map, id)
            && let Some(big) = picture(&map.header().name, tag, index & 0x0fff_ffff, base)
        {
            *base = big;
            used += 1;
        }
    }
    for (&(id, index), base) in layered {
        if let Some(tag) = name(map, id)
            && let Some(big) = cube(&map.header().name, tag, index, base)
        {
            *base = big;
            used += 1;
        }
    }
    logging::info!(target: "upscale", "{}: {used} larger world pictures", map.header().name);
}

pub(crate) fn overlay<R: Read + Seek>(
    map: &Map<R>,
    id: TagId,
    index: u16,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Option<native_render::overlay::OverlayImage> {
    let t = read(
        &map.header().name,
        name(map, id)?,
        index.into(),
        width,
        height,
        &[rgba],
    )?;
    Some(native_render::overlay::OverlayImage {
        width: t.width,
        height: t.height,
        rgba: t.rgba(0, 0).ok()?.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_image_holds_a_complete_fallback_for_the_same_bc3_chain() {
        let levels: Vec<Vec<u8>> = (0..3).map(|i| vec![i; 16]).collect();
        let texture = Texture {
            width: 4,
            height: 4,
            bc3: true,
            faces: vec![levels.clone()],
        };
        let image = flat(texture).unwrap();
        assert_eq!((image.width, image.height, image.rgba.len()), (4, 4, 64));
        assert_eq!(image.mips.iter().map(Vec::len).collect::<Vec<_>>(), [16, 4]);
        let blocks = image.blocks.as_ref().unwrap();
        assert_eq!(blocks.format, wgpu::TextureFormat::Bc3RgbaUnorm);
        assert_eq!(blocks.levels, levels);
    }

    #[test]
    fn a_cube_upload_keeps_each_face_in_its_slot_at_every_level() {
        let faces = (0..6).map(|n| vec![vec![n; 16], vec![n + 10; 4]]).collect();
        let texture = Texture {
            width: 2,
            height: 2,
            bc3: false,
            faces,
        };
        let image = cube_image(texture).unwrap();
        assert_eq!(
            (image.dim, image.layers, image.mips.len()),
            (TextureDim::Cube, 6, 1)
        );
        for n in 0..6 {
            assert_eq!(image.rgba[n * 16..(n + 1) * 16], [n as u8; 16]);
            assert_eq!(image.mips[0][n * 4..(n + 1) * 4], [n as u8 + 10; 4]);
        }
    }
}
