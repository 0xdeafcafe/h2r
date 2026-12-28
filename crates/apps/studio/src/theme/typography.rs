//! Text at the physical resolution of each Studio window and capture.
//! ImGui 1.92 bakes at DisplayFramebufferScale when RendererHasTextures
//! is set. Its default horizontal prefilter and whole-point start positions
//! are for subpixel sampling. Here each glyph texel gets one display pixel.

use dear_imgui_rs::render::{PendingFrame, SnapshotError, SynchronousRendererConsumer};
use dear_imgui_rs::{Context, FontConfig, Ui, sys};

/// Leave advances fractional. PixelSnapH rounds each advance in *points*,
/// accumulating spacing errors across a line, even on a 2x display.
pub(super) fn text() -> FontConfig {
    FontConfig::new()
        .oversample_h(1)
        .oversample_v(1)
        .rasterizer_multiply(coverage(super::is_light(), true))
}

/// On sRGB attachments the hardware blends in linear light. At half
/// coverage, black on white comes out at 188 and white on black also at
/// 188. Give dark strokes more ink, and temper light strokes slightly.
/// A plain unorm canvas already blends the encoded values directly.
fn coverage(light: bool, srgb: bool) -> f32 {
    match (light, srgb) {
        (true, true) => 1.30,
        (false, true) => 0.96,
        (true, false) => 1.08,
        (false, false) => 1.0,
    }
}

/// Begin after the platform and appearance updates. Fit the projection to
/// the actual attachment, including the last pixel of an odd-sized capture.
pub fn frame(ctx: &mut Context, pixels: [u32; 2], format: wgpu::TextureFormat) -> &mut Ui {
    let io = ctx.io_mut();
    let [sx, sy] = io.display_framebuffer_scale();
    io.set_display_size([pixels[0] as f32 / sx, pixels[1] as f32 / sy]);

    let multiply = coverage(super::is_light(), format.is_srgb());
    let atlas = ctx.font_atlas();
    let mut changed = false;
    // SAFETY: this window owns the atlas. Between frames, before any
    // renderer or UI borrows its texture, only edit the source setting
    // read when baking glyphs. No source, font or FontId is replaced.
    unsafe {
        let sources = &(*atlas.raw()).Sources;
        for i in 0..sources.Size {
            let src = &mut *sources.Data.add(i as usize);
            // Only text() requests 1x1 explicitly. Icons, images and the
            // atlas's built-in line and shape coverage stay untouched.
            if src.OversampleH == 1 && src.OversampleV == 1 && src.RasterizerMultiply != multiply {
                src.RasterizerMultiply = multiply;
                changed = true;
            }
        }
    }
    if changed {
        atlas.discard_bakes(0);
    }

    let ui = ctx.frame();
    // SAFETY: NewFrame reset the shared defaults. Preserve fractional
    // origins in this frame's draw lists until the final device snap.
    unsafe {
        (*sys::igGetDrawListSharedData()).InitialDrawFlags |= sys::ImDrawFlags_TextNoPixelSnap;
    }
    ui
}

/// Finish after ImGui has merged all table channels, before the renderer
/// copies vertices. This includes native widgets, menus and input fields.
pub fn finish<'a>(
    ctx: &'a mut Context,
    consumer: &SynchronousRendererConsumer,
) -> Result<PendingFrame<'a>, SnapshotError> {
    let atlas = ctx.font_atlas().raw();
    let pending = ctx.try_render(consumer)?;
    // SAFETY: pending holds the exclusive current context. Render has
    // finished, so these lists and their buffers are stable and no one
    // else reads them until we hand pending to wgpu. Only positions change.
    unsafe {
        let data = &*sys::igGetDrawData();
        let textures = &(*atlas).TexList;
        for i in 0..data.CmdLists.Size {
            let list = &*(*data.CmdLists.Data.add(i as usize));
            if list.IdxBuffer.Size == 0 || list.VtxBuffer.Size == 0 {
                continue;
            }
            let indices = std::slice::from_raw_parts(list.IdxBuffer.Data, list.IdxBuffer.Size as usize);
            let vertices = std::slice::from_raw_parts_mut(list.VtxBuffer.Data, list.VtxBuffer.Size as usize);
            for j in 0..list.CmdBuffer.Size {
                let cmd = &*list.CmdBuffer.Data.add(j as usize);
                let tex = cmd.TexRef._TexData;
                // Atlas growth can leave earlier commands on its old texture.
                if tex.is_null()
                    || cmd.UserCallback.is_some()
                    || !(0..textures.Size).any(|k| *textures.Data.add(k as usize) == tex)
                {
                    continue;
                }
                let start = cmd.IdxOffset as usize;
                snap_glyphs(
                    &mut vertices[cmd.VtxOffset as usize..],
                    &indices[start..start + cmd.ElemCount as usize],
                    data.DisplayPos,
                    data.FramebufferScale,
                    [(*tex).Width as f32, (*tex).Height as f32],
                );
            }
        }
    }
    Ok(pending)
}

fn snap_glyphs(
    vertices: &mut [sys::ImDrawVert],
    mut indices: &[sys::ImDrawIdx],
    origin: sys::ImVec2_c,
    scale: sys::ImVec2_c,
    texture: [f32; 2],
) {
    // ImFont::RenderText emits two triangles per glyph. Solid rectangles
    // use one white texel. Strokes and rounded corners have different UVs.
    while let [a, b, c, d, e, f, ..] = indices {
        let i = *a as usize;
        if a != d || c != e || *b as usize != i + 1 || *c as usize != i + 2 || *f as usize != i + 3 {
            indices = &indices[3..];
            continue;
        }
        indices = &indices[6..];
        let quad = &mut vertices[i..i + 4];
        let [tl, tr, br, bl] = &*quad else { unreachable!() };
        if tl.uv.x >= br.uv.x
            || tl.uv.y >= br.uv.y
            || tl.uv.y != tr.uv.y
            || tr.uv.x != br.uv.x
            || br.uv.y != bl.uv.y
            || bl.uv.x != tl.uv.x
            || tl.pos.y != tr.pos.y
            || tr.pos.x != br.pos.x
            || br.pos.y != bl.pos.y
            || bl.pos.x != tl.pos.x
        {
            continue;
        }
        let [w, h] = texture;
        if ((br.pos.x - tl.pos.x) * scale.x - (br.uv.x - tl.uv.x) * w).abs() > 0.01
            || ((br.pos.y - tl.pos.y) * scale.y - (br.uv.y - tl.uv.y) * h).abs() > 0.01
        {
            continue;
        }
        // Snap the mapping, preserving both the size and any fractional
        // UVs from CPU fine clipping. Pixel centres land on texel centres.
        let dx = shift(tl.pos.x - origin.x, scale.x, tl.uv.x * w);
        let dy = shift(tl.pos.y - origin.y, scale.y, tl.uv.y * h);
        for v in quad {
            v.pos.x += dx;
            v.pos.y += dy;
        }
    }
}

fn shift(pos: f32, scale: f32, texel: f32) -> f32 {
    let pixel = pos * scale - texel.fract();
    // The reciprocal of 1.5 is inexact. Resolve half-pixel ties the same
    // way along the entire baseline, regardless of each glyph's bearing.
    ((pixel + 0.501).floor() - pixel) / scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use sys::ImVec2_c as V;

    #[test]
    fn only_native_resolution_glyphs_snap_even_when_clipped() {
        let origin = V { x: 10.25, y: 7.5 };
        let scale = V { x: 1.5, y: 1.5 };
        // Fine clipping removed the left quarter of the first texel.
        let mut glyph = [(0.25, 0.0), (6.0, 0.0), (6.0, 9.0), (0.25, 9.0)].map(|(x, y)| sys::ImDrawVert {
            pos: V {
                x: origin.x + (x + 0.4) / scale.x,
                y: origin.y + (y + 0.7) / scale.y,
            },
            uv: V {
                x: (x + 8.0) / 64.0,
                y: (y + 16.0) / 64.0,
            },
            col: u32::MAX,
        });
        let indices = [0, 1, 2, 0, 2, 3];
        let untouched = glyph;
        snap_glyphs(&mut glyph, &indices, origin, scale, [128.0, 64.0]);
        assert_eq!(glyph, untouched);
        snap_glyphs(&mut glyph, &indices, origin, scale, [64.0, 64.0]);
        for (v, before) in glyph.iter().zip(untouched) {
            assert_eq!(v.uv, before.uv);
            assert!(((v.pos.x - origin.x) * scale.x - (v.uv.x * 64.0 - 8.0)).abs() < 0.001);
            assert!(((v.pos.y - origin.y) * scale.y - (v.uv.y * 64.0 - 15.0)).abs() < 0.001);
        }
    }
}
