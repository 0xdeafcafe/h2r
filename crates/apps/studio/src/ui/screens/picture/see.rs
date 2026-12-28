//! What of the picture is shown, and the picture of it on the GPU.

use ::workspace::picture_output::smaller;
use bitmap_edit::{Canvas, LayerId, Rect, mip_levels};
use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;

use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::picture_material::{Material, PaintOn};
use crate::app::pixels::Alpha;
use crate::viewport::Gpu;

/// The squares a clear part is seen over.
const SQUARES: [u8; 2] = [0x50, 0x78];
/// How much of the colour picture is left under its glow, of 255.
const DIM: u32 = 82;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum See {
    #[default]
    Colour,
    /// A glow in its own colour, over the colour picture of the same
    /// material ([`Over`]).
    Over,
    /// Over squares, which show where it is clear.
    Squares,
    Red,
    Green,
    Blue,
    Fourth,
}

impl See {
    pub(super) const ALL: [See; 7] = [See::Colour, See::Over, See::Squares, See::Red, See::Green, See::Blue, See::Fourth];

    pub(super) fn words(self, alpha: Alpha) -> &'static str {
        match self {
            See::Colour => "Colour",
            See::Over => "Over the colour",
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
            (See::Over, _) => "The glow in its own colour, over the colour picture, dimmed",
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
    pub(super) fn pixel(self, [r, g, b, a]: [u8; 4], x: u32, y: u32, side: u32) -> [u8; 4] {
        let grey = |v: u8| [v, v, v, 255];
        match self {
            See::Colour | See::Over => [r, g, b, 255],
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

    /// The pixels of `r` of a picture of `size`, a row after a row, as they
    /// are shown.
    fn apply(self, rgba: &mut [u8], r: Rect, size: [u32; 2], over: Option<&Over>) {
        let side = square(size);
        let over = over.filter(|_| self == See::Over);
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            let (x, y) = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
            let own = [px[0], px[1], px[2], px[3]];
            let seen = over.and_then(|o| o.pixel(own, [x, y], size));
            px.copy_from_slice(&seen.unwrap_or_else(|| self.pixel(own, x, y, side)));
        }
    }
}

/// The picture under a glow and its paint, and the level it was read in.
type Of = (TagId, usize, u64, u64);

/// What a glow is seen over: the colour picture of its material. The glow
/// picture is only grey, so alone it says neither where on the thing it is
/// nor what it looks like.
pub(super) struct Over {
    of: Of,
    /// Nothing when it did not read.
    under: Option<Picture>,
    /// The colour the glow has at its brightest.
    tint: [u8; 3],
}

impl Over {
    /// What the glow of `made` is seen over, `was` when that still is.
    pub(super) fn of(app: &App, made: &Material, was: Option<Self>) -> Option<Self> {
        let colour = made.picture(PaintOn::Colour)?;
        let id = colour.bitmap?;
        let of = (id, colour.image, app.paint_rev(id), app.session.world_rev());
        let tint = brightest(made.glow.as_ref().map_or(&[][..], |g| &g.colours));
        Some(match was.filter(|w| w.of == of) {
            Some(was) => Self { tint, ..was },
            None => Self { of, under: app.worn_picture(id, colour.image).ok(), tint },
        })
    }

    pub(super) fn is_there(&self) -> bool {
        self.under.is_some()
    }

    /// Pixel `at` of a glow picture of `size`, over the one at its place.
    fn pixel(&self, glow: [u8; 4], at: [u32; 2], size: [u32; 2]) -> Option<[u8; 4]> {
        let under = self.under.as_ref()?;
        let [x, y] = [(0, under.width), (1, under.height)].map(|(i, all)| (u64::from(at[i]) * u64::from(all) / u64::from(size[i].max(1))) as usize);
        let from = (y * under.width as usize + x) * 4;
        let below = under.rgba.get(from..from + 3)?;
        let part = |i: usize| ((u32::from(below[i]) * DIM + u32::from(glow[i]) * u32::from(self.tint[i]) + 127) / 255).min(255) as u8;
        Some([part(0), part(1), part(2), 255])
    }
}

/// The lightest of `colours`, `0xaarrggbb`. White for a glow that is seen in
/// the picture's own.
fn brightest(colours: &[u32]) -> [u8; 3] {
    let parts = |c: u32| [16, 8, 0].map(|by| (c >> by) as u8);
    let light = |c: &u32| {
        let [r, g, b] = parts(*c).map(u32::from);
        299 * r + 587 * g + 114 * b
    };
    colours.iter().copied().max_by_key(light).map_or([255; 3], parts)
}

/// How wide a square is for a picture of `size`.
pub(super) fn square([w, h]: [u32; 2]) -> u32 {
    (w.min(h) / 32).clamp(1, 16)
}

/// Which picture is on the GPU, and what of it: its copy 0 is the picture,
/// and each after it is half as large.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    tag: String,
    at: LayerId,
    see: See,
    /// What it is seen over, and in which colour.
    over: Option<(Of, [u8; 3])>,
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
    pub(super) fn picture(&mut self, gpu: &mut Gpu<'_>, app: &App, see: See, over: Option<&Over>, copy: u32) -> Option<(TextureId, [u32; 2])> {
        let canvas = app.pixels.canvas()?;
        let over_key = over.filter(|_| see == See::Over).map(|o| (o.of, o.tint));
        let key = Key { tag: app.pixels.tag.clone()?, at: app.pixels.at, see, over: over_key, copy: app.pixels.copy + copy };
        if let Some(up) = self.up.as_mut().filter(|up| up.key == key && up.canvas.bounds() == canvas.bounds()) {
            let r = canvas.changed_rect(&up.canvas);
            if r.is_empty() {
                return Some((up.id.texture_id(), up.size));
            }
            if copy == 0 {
                let (r, mut rgba) = canvas.read_rect(r);
                see.apply(&mut rgba, r, up.size, over);
                write(gpu, &up.texture, r, &rgba);
                up.canvas = canvas.clone();
                return Some((up.id.texture_id(), up.size));
            }
        }
        let (w, h, mut rgba) = if copy == 0 { (canvas.width(), canvas.height(), canvas.to_rgba()) } else { smaller(canvas, copy) };
        let whole = Rect::new(0, 0, w, h);
        see.apply(&mut rgba, whole, [w, h], over);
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
        let whole = Rect::new(0, 0, 64, 64);
        let mut all = vec![0; 64 * 64 * 4];
        See::Squares.apply(&mut all, whole, [64, 64], None);
        let part = Rect::new(3, 5, 2, 2);
        let mut some = vec![0; 2 * 2 * 4];
        See::Squares.apply(&mut some, part, [64, 64], None);
        for (i, px) in some.chunks_exact(4).enumerate() {
            let at = ((part.y as usize + i / 2) * 64 + part.x as usize + i % 2) * 4;
            assert_eq!(px, &all[at..at + 4]);
        }
    }

    #[test]
    fn a_glow_is_in_its_colour_over_the_colour_picture_dimmed() {
        let under = Picture { width: 2, height: 1, rgba: vec![255, 0, 0, 0, 0, 255, 0, 255] };
        let over = Over { of: (TagId(1), 0, 0, 0), under: Some(under), tint: [0, 0, 200] };
        // Twice the size of what is under it, and black but for one pixel.
        let mut rgba = [0, 0, 0, 255].repeat(8);
        rgba[4..7].fill(255);
        See::Over.apply(&mut rgba, Rect::new(0, 0, 4, 2), [4, 2], Some(&over));
        let is = |x: usize, y: usize| <[u8; 4]>::try_from(&rgba[(y * 4 + x) * 4..][..4]).unwrap();
        let dim = DIM as u8;
        assert_eq!([is(0, 0), is(1, 0), is(2, 0), is(3, 1)], [[dim, 0, 0, 255], [dim, 0, 200, 255], [0, dim, 0, 255], [0, dim, 0, 255]]);
        // Alone when that did not read.
        let none = Over { under: None, ..over };
        let mut rgba = [9, 9, 9, 0].repeat(8);
        See::Over.apply(&mut rgba, Rect::new(0, 0, 4, 2), [4, 2], Some(&none));
        assert_eq!(rgba[..4], [9, 9, 9, 255]);
    }

    #[test]
    fn a_glow_is_seen_at_its_brightest() {
        assert_eq!(brightest(&[0x0000_3C77, 0x0084_C1FF]), [0x84, 0xc1, 0xff]);
        assert_eq!(brightest(&[0xffff_a63c, 0xff5a_1400]), [0xff, 0xa6, 0x3c]);
        assert_eq!(brightest(&[]), [255; 3]);
    }

    #[test]
    fn the_fourth_channel_has_the_name_of_what_it_is_for() {
        assert_eq!(See::Fourth.words(Alpha::Shine), "Shine");
        assert_eq!(See::Fourth.words(Alpha::Clear), "See-through");
    }
}
