//! A frame halved on the GPU until it is just wide enough for the picture
//! it is for, and read back then. A device's own frame can be a television's
//! 3840 x 2160: read back whole, one picture of it would be 33 MB copied and
//! scaled on the CPU the game runs on.

use gfx::GfxContext;

use crate::frame::{Compositor, Filter, SLOT_FORMAT, ShownFrame};
use crate::scale::Viewport;

/// The sizes `from` goes through, each half the one before, the last still
/// `width` or more on its longer side.
fn halves(from: (u32, u32), width: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let (mut w, mut h) = from;
    while w.max(h) / 2 >= width.max(1) && w.min(h) >= 2 {
        (w, h) = (w / 2, h / 2);
        out.push((w, h));
    }
    out
}

struct Step {
    size: (u32, u32),
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

pub(super) struct Small {
    draws: Compositor,
    steps: Vec<Step>,
}

impl Small {
    pub(super) fn new(ctx: &GfxContext) -> Self {
        Self {
            draws: Compositor::new(&ctx.device),
            steps: Vec::new(),
        }
    }

    /// The texture to read `frame` from for a picture `width` wide, and its
    /// size: the frame's own where it is no more than twice too wide.
    pub(super) fn of(
        &mut self,
        ctx: &GfxContext,
        frame: &ShownFrame,
        width: u32,
    ) -> (wgpu::Texture, (u32, u32)) {
        let sizes = halves(frame.size, width);
        if !self.steps.iter().map(|s| s.size).eq(sizes.iter().copied()) {
            self.steps = sizes.iter().map(|size| step(&ctx.device, *size)).collect();
        }
        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("small picture"),
            });
        let mut from = &frame.view;
        for to in &self.steps {
            // A linear sample at the middle of four pixels is their mean.
            self.draws.draw(
                &ctx.device,
                &mut enc,
                Some(from),
                &to.view,
                SLOT_FORMAT,
                Viewport {
                    x: 0,
                    y: 0,
                    width: to.size.0,
                    height: to.size.1,
                },
                Filter::Linear,
                wgpu::Color::BLACK,
            );
            from = &to.view;
        }
        match self.steps.last() {
            Some(last) => {
                ctx.queue.submit([enc.finish()]);
                (last.texture.clone(), last.size)
            }
            None => (frame.texture.clone(), frame.size),
        }
    }
}

fn step(device: &wgpu::Device, size: (u32, u32)) -> Step {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("small picture"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SLOT_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    Step {
        size,
        view: texture.create_view(&Default::default()),
        texture,
    }
}

#[cfg(test)]
mod tests {
    use super::halves;

    #[test]
    fn a_frame_is_halved_while_it_stays_wide_enough() {
        assert_eq!(halves((3840, 2160), 640), [(1920, 1080), (960, 540)]);
        assert_eq!(halves((1280, 720), 640), [(640, 360)]);
        assert_eq!(halves((1279, 720), 640), []);
        assert_eq!(halves((1000, 2600), 640), [(500, 1300), (250, 650)]);
        assert_eq!(halves((640, 480), u32::MAX), []);
        assert_eq!(halves((4096, 1), 16), [], "never to nothing");
    }
}
