//! The four viewport fans issued by the loading draw, in submission order.
//! Targets 1 and 3 survive a target switch. Texture selector 0 at 0x14fa7
//! is the current back buffer: 0x12b82 rebuilds the buffer textures on an
//! odd present count with 0x509354 over the back buffer, so the buffer at
//! count `n` is `[0x509354 + 4 * ((n - 1) % 2)]`. The feedback fan reads
//! the back buffer as the frame left it before the loading draw, which a
//! hold at the head of the list keeps ([`BACK_BUFFER`]).

use super::{pack_argb, CANVAS, PSDEF_WORDS};
use frame_scene::{
    ClipRect, Overlay, OverlayBlend, OverlayError, OverlayItem, OverlayMaterial, OverlayTexture,
    OverlayVertex, Program, Sampler,
};

const ACCUMULATION: u32 = 1;
const SCRATCH: u32 = 3;
/// The hold that keeps the back buffer for the feedback fan (selector 0).
pub const BACK_BUFFER: u32 = 0x0001_4fa7;

#[derive(Clone, Copy)]
enum Pass {
    Feedback,
    Copy,
    ZoomCopy,
    Blur,
}

impl Pass {
    fn texture(self) -> OverlayTexture {
        match self {
            Self::Feedback => OverlayTexture::Held { hold: BACK_BUFFER },
            Self::Copy | Self::ZoomCopy => OverlayTexture::Offscreen { target: ACCUMULATION },
            Self::Blur => OverlayTexture::Offscreen { target: SCRATCH },
        }
    }

    fn zoom(self) -> f32 {
        match self {
            Self::Feedback | Self::Copy => 0.0,
            Self::ZoomCopy => 1.0,
            Self::Blur => 2.0,
        }
    }

    fn words(self, tint: [f32; 3]) -> [u32; PSDEF_WORDS] {
        if matches!(self, Self::Blur) {
            return blur_words();
        }
        let mut ps = [0; PSDEF_WORDS];
        ps[53] = 0x0001_1001;
        ps[54] = 1;
        match self {
            Self::Feedback => {
                // 0x29308, the path with [4b99b1] clear. The final
                // combiner multiplies the back buffer by the RGB tint.
                ps[8] = 0x0801_0000;
                ps[43] = pack_argb(0.0, tint);
            }
            _ => ps[8] = 8, // 0x29898: sample t0.
        }
        ps
    }
}

/// 0x29605..0x29667. Three combiner stages average the four samples
/// from target 3, pairing t0/t1 and t2/t3 before the final average.
pub(super) fn blur_words() -> [u32; PSDEF_WORDS] {
    let mut ps = [0; PSDEF_WORDS];
    ps[53] = 0x0001_1003;
    ps[54] = 0x8421;
    ps[34] = 0x0820_0920;
    ps[35] = 0x0a20_0b20;
    ps[36] = 0x0c20_0d20;
    ps[45] = 0x0003_0c00;
    ps[46] = 0x0003_0d00;
    ps[47] = 0x0003_0d00;
    ps[8] = 0x0d;
    ps
}

/// 0x298f0, attributes 1 through 4. The Xbox samples linear render
/// targets in texels. Only the conversion at the end is for wgpu.
fn stage_uv(position: [f32; 2], extent: [f32; 2], tap: usize, zoom: f32) -> [f32; 2] {
    if zoom == 0.0 && tap != 0 {
        return [0.0; 2]; // This attribute is absent from the push buffer.
    }
    let weight = (4 - tap) as f32 * 0.25;
    let scale = 1.0 / (1.0 + 0.05 * zoom * weight);
    std::array::from_fn(|axis| {
        let texel = extent[axis] * (1.0 - scale) * 0.5 + position[axis] * scale;
        texel / CANVAS[axis] as f32
    })
}

fn fan(list: &mut Overlay, pass: Pass, tint: [f32; 3], rect: [f32; 4]) -> Result<(), OverlayError> {
    let [l, r, t, b] = rect;
    let extent = [r - l, b - t];
    // 0x34552..0x3457c emits (0,0), (0,1), (1,1), (1,0).
    let positions = engine::planar_fog::CORNER_UV.map(|[u, v]| {
        [l + extent[0] * f32::from(u8::from(u)), t + extent[1] * f32::from(u8::from(v))]
    });
    let uv: [[[f32; 2]; 4]; 4] = positions.map(|position| {
        std::array::from_fn(|tap| stage_uv(position, extent, tap, pass.zoom()))
    });
    let texture = pass.texture();
    let blended = matches!(pass, Pass::Feedback | Pass::Blur);
    let blend = if blended {
        OverlayBlend::On { source: 1, dest: 0x8001, equation: 0x8006 }
    } else {
        OverlayBlend::Off
    };
    let blur = matches!(pass, Pass::Blur);
    let material = OverlayMaterial {
        program: Program::Shader { tag: 0 },
        texture,
        sampler: Sampler { wrap: false, point: !blur },
        blend,
    };
    let corners = std::array::from_fn(|n| OverlayVertex {
        position: positions[n],
        uv: uv[n][0],
        color: [1.0; 4],
    });
    let n = list.push_quad(material, ClipRect::full(list.size), corners)?;
    let item = &mut list.items[n as usize];
    item.color_write = OverlayItem::RGB_WRITE;
    item.shader_words = Some(Box::new(pass.words(tint)));
    item.shader_stages = if blur { [Some(texture); 4] } else { [Some(texture), None, None, None] };
    item.stage_uv = Some(Box::new(uv));
    if blended {
        // Both setups pack the 0.7f32 triple at 0x4b99c0 to RGB8
        // (x87 round-to-nearest at 0x131ed0). Alpha stays zero.
        let k = f32::from((pack_argb(0.0, [0.7; 3]) & 0xff) as u8) / 255.0;
        item.blend_constant = [k, k, k, 0.0];
    }
    Ok(())
}

pub(super) fn plan(
    mut background: Overlay,
    foreground: Overlay,
    first_frame: bool,
    tint: [f32; 3],
    rect: [f32; 4],
) -> Result<Overlay, OverlayError> {
    let mut list = Overlay::new(CANVAS);
    let [left, right, top, bottom] = rect;
    let x = (left as u32).min(CANVAS[0]);
    let y = (top as u32).min(CANVAS[1]);
    let clip = ClipRect {
        x, y,
        width: (right as u32).min(CANVAS[0]).saturating_sub(x),
        height: (bottom as u32).min(CANVAS[1]).saturating_sub(y),
    };
    if clip.is_empty() {
        return Ok(list);
    }
    // 0x29080 then blends the back buffer onto target 1 at one and the
    // target at 0.7 (0x2920f..0x29248).
    fan(&mut background, Pass::Feedback, tint, rect)?;
    list.push_hold(BACK_BUFFER)?;
    let full = clip == ClipRect::full(CANVAS);
    // Clear with no rectangles (0x3fa1a0) uses the current viewport.
    // A load-op clear covers the whole attachment; the partial clear
    // uses the overlay's unblended fill and writes all four channels.
    let mut accumulation = if first_frame && !full {
        let mut target = Overlay::new(CANVAS);
        let index = target.push_fill(clip, [left, top, right, bottom], [0.0; 4], OverlayBlend::Off)?;
        target.items[index as usize].color_write = OverlayItem::RGB_WRITE | (1 << 24);
        target.append(&background)?;
        target
    } else {
        background
    };
    for item in &mut accumulation.items {
        item.clip = clip;
    }
    list.push_offscreen(ACCUMULATION, (first_frame && full).then_some([0.0; 4]), accumulation)?;
    fan(&mut list, Pass::Copy, tint, rect)?;
    list.append(&foreground)?;
    // The hold and the target 1 pass keep their own extents.
    for item in &mut list.items[2..] {
        item.clip = clip;
    }

    let mut scratch = Overlay::new(CANVAS);
    fan(&mut scratch, Pass::ZoomCopy, tint, rect)?;
    list.push_offscreen(SCRATCH, None, scratch)?;
    let mut history = Overlay::new(CANVAS);
    fan(&mut history, Pass::Blur, tint, rect)?;
    list.push_offscreen(ACCUMULATION, None, history)?;
    Ok(list)
}
