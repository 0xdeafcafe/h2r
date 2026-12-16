//! Disc text and solid fills over the final game view.
use super::{Arc, Fonts, Overlay};
use frame_scene::{ClipRect, OverlayBlend, OverlayGlyph, OverlayMaterial};
pub(super) type Colour = [f32; 4];
pub(super) const TEXT: Colour = [0.96, 0.99, 1., 1.];
pub(super) const ICE: Colour = [0.68, 0.86, 1., 1.];
pub(super) const FONT: i16 = 1;
pub(super) struct Canvas<'a> {
    pub(super) fonts: &'a Fonts,
    pub(super) overlay: Overlay,
    pub(super) clip: ClipRect,
}

impl Canvas<'_> {
    pub(super) fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, colour: Colour) {
        if width > 0. && height > 0. {
            let _ = self.overlay.push_fill(
                self.clip,
                [x, y, x + width, y + height],
                colour,
                OverlayBlend::ALPHA,
            );
        }
    }
    pub(super) fn text(
        &mut self,
        text: &str,
        [x, y]: [f32; 2],
        room: f32,
        height: f32,
        colour: Colour,
        right: bool,
    ) -> f32 {
        let Some((laid, line)) = self.fonts.layout(FONT, text) else {
            return 0.;
        };
        let scale = (height / line.max(1) as f32).min(room / laid.width.max(1) as f32);
        let width = laid.width as f32 * scale;
        let x = if right { x - width } else { x };
        let y = y + (height - line as f32 * scale) / 2.;
        let glyphs = glyphs(&laid, [x, y], scale);
        if !glyphs.is_empty() {
            let _ = self.overlay.push_text_run(
                OverlayMaterial::text(FONT as u16),
                self.clip,
                colour,
                &glyphs,
            );
        }
        width
    }
}

pub(super) fn glyphs(laid: &font::Layout, [x, y]: [f32; 2], scale: f32) -> Vec<OverlayGlyph> {
    laid.glyphs
        .iter()
        .filter(|g| g.width != 0 && g.height != 0)
        .map(|g| OverlayGlyph {
            index: g.index,
            rect: [
                x + g.x as f32 * scale,
                y + g.y as f32 * scale,
                x + (g.x + i64::from(g.width)) as f32 * scale,
                y + (g.y + i64::from(g.height)) as f32 * scale,
            ],
        })
        .collect()
}

pub(super) fn submit(picture: Arc<Overlay>, fonts: &Fonts, output: (u32, u32), name: &str) {
    let assets = super::SLOT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .assets
        .clone();
    let (scale, side) = super::atlas_for(output);
    {
        let mut a = assets.lock().unwrap_or_else(|e| e.into_inner());
        super::fit_glyph_pages(&mut a, scale, side);
        if let Err(why) = super::fill_glyphs(&mut a.glyphs, &picture, fonts, scale) {
            render_bridge::gap::once(format_args!("{name} overlay glyph missing: {why:?}"));
        }
    }
    let (colour, depth) = native_render::frame_graph::FRAME_TARGETS;
    native_render::frame_builder().push(native_render::FrameOp::Bind { colour, depth });
    native_render::frame_builder().push(super::screen_stage(picture, assets));
}
