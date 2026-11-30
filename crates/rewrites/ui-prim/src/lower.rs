//! Shapes to overlay items (docs/rewrites/ui-prim/ui-primitives.md, "Base ops", the
//! Overlay item column): no op adds a pipeline, a WGSL file or a pass. A
//! fill is a `Fill`, a bitmap a `Quad` of `OverlayTexture::Bitmap` under
//! `Combiner::Texture`, a text a `TextRun` of the host's glyphs, a model a
//! `ModelView`, an effect what its engine stage appends. What the host
//! cannot give (a bitmap not loaded, a font with no page) is a gap: logged
//! once by the host, nothing drawn.

use frame_scene::{
    ClipRect, Combiner, Overlay, OverlayBlend, OverlayError, OverlayGlyph, OverlayMaterial, OverlayModelView,
    OverlayTexture, OverlayVertex, Program, Sampler,
};
use serde_yaml_ng::Value;

use crate::doc::Justify;
use crate::layout::{Bounds, Shape};

/// What the engine side gives the lowering: tags by name, glyphs, model
/// views and the effects it draws.
pub trait Host {
    /// The datum of bitmap tag `tag`, loaded, or `None`.
    fn bitmap(&mut self, tag: &str) -> Option<u32>;
    /// `text`'s glyphs in engine font `font`, placed in `rect`.
    fn glyphs(&mut self, font: u16, text: &str, rect: Bounds, justify: Justify) -> Option<Vec<OverlayGlyph>>;
    /// The size in texels of image `image` of bitmap tag `tag`, for a
    /// `nine-slice`; `None` when it is not loaded (a gap).
    fn bitmap_size(&mut self, _tag: &str, _image: u16) -> Option<[f32; 2]> {
        None
    }
    /// The objects and camera a feature registers under `view`.
    fn model(&mut self, view: &str) -> Option<OverlayModelView>;
    /// Draws engine effect `name` with the package's `params` into `list`.
    /// `Ok(false)`: the host has no such effect (a gap).
    fn effect(&mut self, name: &str, params: &Value, rect: Bounds, list: &mut Overlay) -> Result<bool, OverlayError>;
    /// Logs a gap once by its text.
    fn gap(&mut self, what: &str);
}

/// `b` as whole target pixels: the pixels it touches.
pub fn clip_rect(b: Bounds) -> ClipRect {
    let x0 = b.x0.max(0.0).floor();
    let y0 = b.y0.max(0.0).floor();
    let x1 = b.x1.max(0.0).ceil();
    let y1 = b.y1.max(0.0).ceil();
    ClipRect { x: x0 as u32, y: y0 as u32, width: (x1 - x0).max(0.0) as u32, height: (y1 - y0).max(0.0) as u32 }
}

/// The material a `bitmap` op draws with.
pub fn bitmap_material(datum: u32, image: u16, wrap: bool) -> OverlayMaterial {
    OverlayMaterial {
        program: Program::Fixed(Combiner::Texture),
        texture: OverlayTexture::Bitmap { tag: datum, image },
        sampler: Sampler { wrap, point: false },
        blend: OverlayBlend::ALPHA,
    }
}

/// One axis of a nine-slice: the four screen stops and four texture stops
/// of `[start, start + low, end - high, end]`, `low` and `high` texels at
/// one pixel to a texel, shrunk together when they overrun the span.
pub(crate) fn slice_axis(start: f32, end: f32, low: f32, high: f32, texels: f32) -> ([f32; 4], [f32; 4]) {
    let (low, high) = (low.max(0.0), high.max(0.0));
    let span = (end - start).max(0.0);
    let fit = if low + high > span && low + high > 0.0 { span / (low + high) } else { 1.0 };
    let (l, h) = (low * fit, high * fit);
    ([start, start + l, end - h, end], [0.0, low / texels, 1.0 - high / texels, 1.0])
}

/// A clipped-out item draws nothing; any other refusal is the caller's.
fn placed(r: Result<u32, OverlayError>) -> Result<(), OverlayError> {
    match r {
        Ok(_) | Err(OverlayError::Clip) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Appends `shapes` to `list`, in order.
pub fn lower(shapes: &[Shape], host: &mut dyn Host, list: &mut Overlay) -> Result<(), OverlayError> {
    for s in shapes {
        match s {
            Shape::Fill { rect, colour, clip, .. } => {
                placed(list.push_fill(clip_rect(*clip), [rect.x0, rect.y0, rect.x1, rect.y1], *colour, OverlayBlend::ALPHA))?;
            }
            Shape::Quad { corners, colour, clip, .. } => {
                let vertices = std::array::from_fn(|n| OverlayVertex { position: corners[n], uv: [0.0; 2], color: *colour });
                placed(list.push_quad(OverlayMaterial::fill(OverlayBlend::ALPHA), clip_rect(*clip), vertices))?;
            }
            Shape::NineSlice { tag, image, rect, edges, colour, clip, .. } => {
                let Some(datum) = host.bitmap(tag) else {
                    host.gap(&format!("ui primitive: bitmap `{tag}` is not loaded"));
                    continue;
                };
                let Some(size) = host.bitmap_size(tag, *image).filter(|s| s[0] > 0.0 && s[1] > 0.0) else {
                    host.gap(&format!("ui primitive: bitmap `{tag}` has no size for a nine-slice"));
                    continue;
                };
                let material = bitmap_material(datum, *image, false);
                let xs = slice_axis(rect.x0, rect.x1, edges[0], edges[2], size[0]);
                let ys = slice_axis(rect.y0, rect.y1, edges[1], edges[3], size[1]);
                for row in 0..3 {
                    for col in 0..3 {
                        let (x, u) = (xs.0[col], xs.1[col]);
                        let (y, v) = (ys.0[row], ys.1[row]);
                        let (x_end, u_end) = (xs.0[col + 1], xs.1[col + 1]);
                        let (y_end, v_end) = (ys.0[row + 1], ys.1[row + 1]);
                        if x_end <= x || y_end <= y {
                            continue;
                        }
                        let at = [[x, y], [x_end, y], [x_end, y_end], [x, y_end]];
                        let uv = [[u, v], [u_end, v], [u_end, v_end], [u, v_end]];
                        let vertices = std::array::from_fn(|n| OverlayVertex { position: at[n], uv: uv[n], color: *colour });
                        placed(list.push_quad(material, clip_rect(*clip), vertices))?;
                    }
                }
            }
            Shape::Bitmap { tag, image, corners, uv, colour, wrap, clip, .. } => {
                let Some(datum) = host.bitmap(tag) else {
                    host.gap(&format!("ui primitive: bitmap `{tag}` is not loaded"));
                    continue;
                };
                let vertices = std::array::from_fn(|n| OverlayVertex { position: corners[n], uv: uv[n], color: *colour });
                placed(list.push_quad(bitmap_material(datum, *image, *wrap), clip_rect(*clip), vertices))?;
            }
            Shape::Text { text, font, colour, justify, rect, clip, .. } => {
                if text.is_empty() {
                    continue;
                }
                let Some(glyphs) = host.glyphs(*font, text, *rect, *justify) else {
                    host.gap(&format!("ui primitive: font {font} has no glyphs for `{text}`"));
                    continue;
                };
                if glyphs.is_empty() {
                    continue;
                }
                placed(list.push_text_run(OverlayMaterial::text(*font), clip_rect(*clip), *colour, &glyphs))?;
            }
            Shape::Model { view, rect, clip, .. } => {
                let Some(model) = host.model(view) else {
                    host.gap(&format!("ui primitive: no model view `{view}`"));
                    continue;
                };
                placed(list.push_model_view(clip_rect(rect.intersect(clip)), model))?;
            }
            Shape::Effect { name, params, rect, .. } => {
                if !host.effect(name, params, *rect, list)? {
                    host.gap(&format!("ui primitive: no engine effect `{name}`"));
                }
            }
        }
    }
    Ok(())
}
