//! What of the picture is shown, and the picture of it on the GPU.

use ::workspace::picture_output::smaller;
use bitmap_edit::{Canvas, LayerId, Rect, mip_levels};
use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;

use crate::app::App;
use crate::app::pixels::Alpha;
use crate::viewport::Gpu;

/// The squares a clear part is seen over.
const SQUARES: [u8; 2] = [0x50, 0x78];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum See {
    #[default]
    Colour,
    /// Over squares, which show where it is clear.
    Squares,
    Red,
    Green,
    Blue,
    Fourth,
}

impl See {
    pub(super) const ALL: [See; 6] = [See::Colour, See::Squares, See::Red, See::Green, See::Blue, See::Fourth];

    pub(super) fn words(self, alpha: Alpha) -> &'static str {
        match self {
            See::Colour => "Colour",
            See::Squares => "Over squares",
            See::Red => "Red",
            See::Green => "Green",
            See::Blue => "Blue",
            See::Fourth => alpha.label(),
        }
    }

    pub(super) fn does(self, alpha: Alpha) -> &'static str {
        match (self, alpha) {
            (See::Colour, _) => "Every pixel whole, as if none of it were clear",
            (See::Squares, _) => "Squares show through where it is clear",
            (See::Red, _) => "How much red there is, as grey",
            (See::Green, _) => "How much green there is, as grey",
            (See::Blue, _) => "How much blue there is, as grey",
            (See::Fourth, Alpha::Clear) => "White is whole and black is clear. Paint changes it",
            (See::Fourth, Alpha::Shine) => "White shines and black is dull. Paint changes it",
            (See::Fourth, Alpha::Team) => "White takes the player's colour. Paint changes it",
        }
    }

    /// Pixel (`x`, `y`) as it is shown, squares `side` pixels wide under it.
    fn pixel(self, [r, g, b, a]: [u8; 4], x: u32, y: u32, side: u32) -> [u8; 4] {
        let grey = |v: u8| [v, v, v, 255];
        match self {
            See::Colour => [r, g, b, 255],
            See::Red => grey(r),
            See::Green => grey(g),
            See::Blue => grey(b),
            See::Fourth => grey(a),
            See::Squares => {
                let under = u32::from(SQUARES[((x / side + y / side) % 2) as usize]);
                let a = u32::from(a);
                let over = |v: u8| ((u32::from(v) * a + under * (255 - a) + 127) / 255) as u8;
                [over(r), over(g), over(b), 255]
            }
        }
    }

    /// The pixels of `r`, a row after a row, as they are shown.
    fn apply(self, rgba: &mut [u8], r: Rect, side: u32) {
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            let (x, y) = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
            px.copy_from_slice(&self.pixel([px[0], px[1], px[2], px[3]], x, y, side));
        }
    }
}

/// How wide a square is for a picture of `size`.
fn square([w, h]: [u32; 2]) -> u32 {
    (w.min(h) / 32).clamp(1, 16)
}

/// Which picture is on the GPU, and what of it: its copy 0 is the picture,
/// and each after it is half as large.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    tag: String,
    at: LayerId,
    see: See,
    copy: u32,
}

struct Up {
    key: Key,
    /// What was put there last.
    canvas: Canvas,
    size: [u32; 2],
    texture: wgpu::Texture,
    id: ExternalTextureId,
}

/// The picture in front on the GPU. Only what changed since the frame
/// before is sent.
#[derive(Default)]
pub(super) struct Shown {
    up: Option<Up>,
}

impl Shown {
    /// The picture in front as `see` has it, or copy `copy` as it is made
    /// from that, and its size in pixels.
    pub(super) fn picture(&mut self, gpu: &mut Gpu<'_>, app: &App, see: See, copy: u32) -> Option<(TextureId, [u32; 2])> {
        let canvas = app.pixels.canvas()?;
        let key = Key { tag: app.pixels.tag.clone()?, at: app.pixels.at, see, copy: app.pixels.copy + copy };
        if let Some(up) = self.up.as_mut().filter(|up| up.key == key && up.canvas.bounds() == canvas.bounds()) {
            let r = canvas.changed_rect(&up.canvas);
            if r.is_empty() {
                return Some((up.id.texture_id(), up.size));
            }
            if copy == 0 {
                let (r, mut rgba) = canvas.read_rect(r);
                see.apply(&mut rgba, r, square(up.size));
                write(gpu, &up.texture, r, &rgba);
                up.canvas = canvas.clone();
                return Some((up.id.texture_id(), up.size));
            }
        }
        let (w, h, mut rgba) = if copy == 0 { (canvas.width(), canvas.height(), canvas.to_rgba()) } else { smaller(canvas, copy) };
        let whole = Rect::new(0, 0, w, h);
        see.apply(&mut rgba, whole, square([w, h]));
        self.forget(gpu);
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Dear ImGui takes texels as sRGB-encoded already, and they are.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        write(gpu, &texture, whole, &rgba);
        let id = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
        let up = self.up.insert(Up { key, canvas: canvas.clone(), size: [w, h], texture, id });
        Some((up.id.texture_id(), up.size))
    }

    /// Takes it off the GPU.
    pub(super) fn forget(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(old) = self.up.take() {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
    }
}

fn write(gpu: &Gpu<'_>, texture: &wgpu::Texture, r: Rect, rgba: &[u8]) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: r.x, y: r.y, z: 0 }, aspect: wgpu::TextureAspect::All },
        rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * r.w), rows_per_image: Some(r.h) },
        wgpu::Extent3d { width: r.w, height: r.h, depth_or_array_layers: 1 },
    );
}

/// How many copies a picture `w` by `h` can have, itself the first.
pub(super) fn copies(w: u32, h: u32) -> u32 {
    mip_levels(w, h).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pixel_is_shown_whole_by_channel_or_over_squares() {
        let p = [200, 100, 50, 128];
        assert_eq!(See::Colour.pixel(p, 0, 0, 1), [200, 100, 50, 255]);
        assert_eq!(See::Blue.pixel(p, 0, 0, 1), [50, 50, 50, 255]);
        assert_eq!(See::Fourth.pixel(p, 0, 0, 1), [128, 128, 128, 255]);
        let clear = |x, y| See::Squares.pixel([9, 9, 9, 0], x, y, 4)[0];
        assert_eq!([clear(0, 0), clear(3, 3), clear(4, 0), clear(4, 4)], [0x50, 0x50, 0x78, 0x50]);
        assert_eq!(See::Squares.pixel([9, 8, 7, 255], 0, 0, 4), [9, 8, 7, 255]);
    }

    #[test]
    fn a_part_shows_the_same_squares_as_the_whole() {
        let whole = Rect::new(0, 0, 8, 8);
        let mut all = vec![0; 8 * 8 * 4];
        See::Squares.apply(&mut all, whole, 2);
        let part = Rect::new(3, 5, 2, 2);
        let mut some = vec![0; 2 * 2 * 4];
        See::Squares.apply(&mut some, part, 2);
        for (i, px) in some.chunks_exact(4).enumerate() {
            let at = ((part.y as usize + i / 2) * 8 + part.x as usize + i % 2) * 4;
            assert_eq!(px, &all[at..at + 4]);
        }
    }

    #[test]
    fn the_fourth_channel_has_the_name_of_what_it_is_for() {
        assert_eq!(See::Fourth.words(Alpha::Shine), "Shine");
        assert_eq!(See::Fourth.words(Alpha::Clear), "See-through");
    }
}
