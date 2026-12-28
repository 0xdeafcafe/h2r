//! Skull pictures for the set editor and mission rows. The model stays on
//! the GPU. Its 21 views share one mesh and the game's own engraving pass.
//! The kit's painted bases also carry the correct mark while a disc loads.

use std::sync::{Arc, OnceLock};

use content::skull_about::{ABOUT, SkullTier};
use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use font::strokes;
use native_render::gpu::Image;
use native_render::showcase::Look;
use native_render::showcase_gpu::{FORMAT, Showcase, ShowcaseMesh};

use crate::app::App;
use crate::app::art_reads::Again;
use crate::app::game_setup::LevelsFrom;
use crate::app::kept_read::Kept;
use crate::app::map_pack::Picture;
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

pub(crate) struct Model {
    pub mesh: ShowcaseMesh,
    pub bases: Vec<(u16, Image)>,
}

const SIDE: u32 = 256;

#[derive(Default)]
pub(crate) struct Art {
    source: Option<LevelsFrom>,
    read: Again<Model>,
    finished: bool,
    seen: Option<usize>,
    drawn: Option<usize>,
    renderer: Option<Showcase>,
    coins: [Option<ExternalTextureId>; strokes::TOTAL],
    marks: Kept<(), Vec<Mark>>,
}

/// What of a skull is made without the disc, on a thread: drawing them all
/// takes a fifth of a second.
struct Mark {
    paint: Option<Arc<Picture>>,
    /// How far each point of its glyph is from a stroke.
    field: Option<Vec<f32>>,
}

fn marks() -> Vec<Mark> {
    let field = |n| Some(strokes::distance_field(strokes::glyph(n)?, strokes::FIELD));
    (0..strokes::TOTAL).map(|n| Mark { paint: painted(n).map(Arc::new), field: field(n) }).collect()
}

impl Art {
    pub(crate) fn get(&mut self, cx: &mut Cx<'_, '_>, index: usize) -> Option<TextureId> {
        let tier = ABOUT.get(index)?.tier;
        let frame = cx.ui.frame_count();
        if self.seen != Some(frame) {
            let from = cx.app.campaign_levels_from();
            if self.source.as_ref() != Some(&from) {
                for slot in &mut self.coins {
                    if let Some(texture) = slot.take() {
                        let _ = cx.gpu.renderer.unregister_external_texture(texture);
                    }
                }
                self.source = Some(from);
                self.read = Again::default();
                self.renderer = None;
                self.finished = false;
            }
            self.seen = Some(frame);
            if !self.finished {
                if let Some((_, model)) = self.read.poll(cx.app, 0, true, || cx.app.read_skull()) {
                    self.finished = true;
                    if let Ok(model) = model {
                        let model = model.lock().unwrap_or_else(|e| e.into_inner());
                        let mut renderer = Showcase::new(cx.gpu.device, cx.gpu.queue);
                        renderer.set_mesh(cx.gpu.device, cx.gpu.queue, &model.mesh, &model.bases);
                        if renderer.placement().is_some() {
                            self.renderer = Some(renderer);
                        }
                    }
                } else {
                    crate::perf::keep_drawing("reading the campaign skull");
                }
            }
        }
        let marks = self.marks.get(&(), cx.app.reads_kept_aside(), || marks).map(|(_, marks)| Arc::clone(marks));
        let Some(marks) = marks else {
            crate::perf::keep_drawing("drawing the skulls' marks");
            return None;
        };
        let mark = marks.get(index)?;
        // Upload at most one engraving per frame. A mission and the open
        // set may both ask for the same skull many times within a frame.
        if self.coins[index].is_none() && let Some(renderer) = &mut self.renderer {
            if self.drawn != Some(frame) {
                self.drawn = Some(frame);
                self.coins[index] = mark.field.as_ref().and_then(|field| engrave(renderer, cx.gpu, field, tier));
            } else {
                crate::perf::keep_drawing("engraving skulls");
            }
        }
        if let Some(id) = self.coins[index] {
            return Some(id.texture_id());
        }
        cx.studio.map_list.picture(cx.gpu, &format!("skull-paint-{index}"), mark.paint.as_ref()?)
    }
}

/// Keep each result in its own texture before the next skull reuses the
/// pass's multisampled target. No readback and no pixels on disk.
fn engrave(renderer: &mut Showcase, gpu: &mut Gpu<'_>, field: &[f32], tier: SkullTier) -> Option<ExternalTextureId> {
    renderer.set_glyph(gpu.device, gpu.queue, strokes::FIELD, field);
    let look = Look { yaw: 0.0, tint: App::skull_tint(tier), silhouette: false, glyph: true };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    if !renderer.draw(gpu.device, &mut encoder, SIDE, SIDE, &look) {
        return None;
    }
    let size = wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 };
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("skull coin"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    encoder.copy_texture_to_texture(renderer.picture()?.as_image_copy(), target.as_image_copy(), size);
    gpu.queue.submit([encoder.finish()]);
    gpu.renderer.register_external_texture(&target.create_view(&Default::default())).ok()
}

/// A disc is optional. On the two painted bases the brow runs between the
/// temples, just below the crown. Each groove has a lit lower edge.
fn painted(index: usize) -> Option<Picture> {
    let tier = ABOUT.get(index)?.tier;
    static GOLD: OnceLock<Option<image::RgbaImage>> = OnceLock::new();
    static SILVER: OnceLock<Option<image::RgbaImage>> = OnceLock::new();
    let (cache, art): (_, &[u8]) = match tier {
        SkullTier::Gold => (&GOLD, include_bytes!("../../../../../../content/ui/art/skull-base-gold.png")),
        SkullTier::Silver => (&SILVER, include_bytes!("../../../../../../content/ui/art/skull-base-silver.png")),
    };
    let mut base = cache.get_or_init(|| image::load_from_memory(art).ok().map(|img| img.into_rgba8())).clone()?;
    let (width, height) = base.dimensions();
    let side = (width.min(height) / 4).max(1);
    let mask = strokes::rasterise(strokes::glyph(index)?, side);
    for y in 0..side {
        for x in 0..side {
            let off = (y * side + x) as usize;
            let cut = f32::from(mask[off]) / 255.0;
            let edge = if y > 1 { f32::from(mask[off - 2 * side as usize]) / 255.0 } else { 0.0 };
            let pixel = base.get_pixel_mut((width - side) / 2 + x, height * 17 / 100 + y);
            for (v, tint) in pixel.0[..3].iter_mut().zip(App::skull_tint(tier)) {
                let light = f32::from(*v) + edge * 86.0 * tint;
                *v = (light * (1.0 - cut) + 32.0 * tint * cut).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Some(Picture { width, height, rgba: base.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_skull_has_a_distinct_mark_without_a_disc() {
        let mut brow = std::collections::HashSet::new();
        for n in 0..ABOUT.len() {
            let picture = painted(n).expect("a marked skull");
            assert!(brow.insert(picture.rgba), "repeated skull at {n}");
        }
        assert!(painted(ABOUT.len()).is_none());
    }

    #[test]
    fn the_materials_match_the_approved_bone_colours() {
        assert_eq!(App::skull_tint(SkullTier::Gold), [1.0, 0.85, 0.42]);
        assert_eq!(App::skull_tint(SkullTier::Silver), [0.82, 0.86, 0.93]);
    }
}
