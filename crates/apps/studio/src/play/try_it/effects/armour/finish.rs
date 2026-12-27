//! A dark ceramic finish in the model's own UV space. Keep the bright
//! side of strong texture boundaries. The mesh supplies the plate edges.
//! No light source, halo texture or postprocessing.

use content_kit::stage::map::child;
use content_kit::stage::texture::Image;
use skybox::Picture;
use tags::repo::{TagKey, TagSource, Tree};

use super::{BITM, reference};
use crate::app::pose_background::Background;

pub(super) const SIDE: usize = 512;

pub(super) fn paint(src: &mut dyn TagSource, shader: &Tree, key: &TagKey) -> Image {
    // shad.parameters[0].base_map. Some materials have only a cube or
    // use a default colour, and a shared bitmap may have no local mip.
    let base = child(shader, 0, 0xc)
        .and_then(|n| shader.nodes.get(n as usize))
        .and_then(|params| reference(params, 4))
        .filter(|k| k.group == BITM);
    let visor = |tag: &TagKey| {
        let leaf = tag.path.rsplit('\\').next().unwrap_or_default();
        leaf.to_ascii_lowercase().contains("visor")
    };
    if visor(key) || base.is_some_and(visor) {
        return glass();
    }
    let picture = base
        .filter(|k| !k.path.contains(r"\default_bitmaps\"))
        .and_then(|k| Picture::read(src, k).ok());
    plates(picture.as_ref())
}

fn glass() -> Image {
    let mut image = Image::new(128, 128, [0; 4]);
    let colour = Background::grid_colours().floor;
    for y in 0..image.height {
        let v = (y as f32 + 0.5) / image.height as f32;
        // A broad, soft reflection, fading to the same tint at both edges.
        let band = (1.0 - ((v - 0.42) / 0.38).powi(2)).max(0.0).powi(3);
        let rgb = colour.map(|c| (c * (58.0 + 74.0 * band) + 10.0 * band) as u8);
        for x in 0..image.width {
            image.set(x, y, [rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    image
}

fn plates(source: Option<&Picture>) -> Image {
    // Bound the DXT work per material. Sample at texel centres, so the
    // normalised UVs still address the same places on a non-square atlas.
    let mut grey = vec![64u8; SIDE * SIDE];
    if let Some(pic) = source.filter(|p| p.width > 0 && p.height > 0) {
        let sample = |i: usize, n: u32| (2 * i + 1) * n as usize / (2 * SIDE);
        for (i, luma) in grey.iter_mut().enumerate() {
            let x = sample(i % SIDE, pic.width);
            let y = sample(i / SIDE, pic.height);
            let p = &pic.rgba[(y * pic.width as usize + x) * 4..];
            *luma = ((u16::from(p[0]) + 2 * u16::from(p[1]) + u16::from(p[2])) / 4) as u8;
        }
    }
    let colour = Background::grid_colours().floor;
    let mut image = Image::new(SIDE as u32, SIDE as u32, [0; 4]);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let i = y * SIDE + x;
            // A one-sided difference lights just one texel of a step.
            let low = grey[y * SIDE + x.saturating_sub(1)]
                .min(grey[y * SIDE + (x + 1).min(SIDE - 1)])
                .min(grey[y.saturating_sub(1) * SIDE + x])
                .min(grey[(y + 1).min(SIDE - 1) * SIDE + x]);
            let edge = grey[i].saturating_sub(low).saturating_sub(22);
            let line = (f32::from(edge) * 1.3).min(112.0);
            let dark = 6 + grey[i] / 24;
            let [r, g, b] = colour.map(|c| (line * c) as u8);
            image.set(x as u32, y as u32, [dark + r, dark + 3 + g, dark + 7 + b, 255]);
        }
    }
    image
}
