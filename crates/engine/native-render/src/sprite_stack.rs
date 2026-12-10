//! A sprite sheet spread over several images, drawn from one.
//!
//! Retail's particle draw binds one image of a sprites bitmap (the shader's,
//! `native_particle_systems::sprite_page`) and the callback never reads a
//! sprite's own image, so a sheet whose sprites sit on more than one image
//! samples every sprite from the bound one: a sprite on another image draws
//! whatever that image holds under its window, a hard-edged patch of other
//! sprites. A sheet like that (a converted Halo 1 bitmap: `smoke tank
//! cannon` holds 16 sprites on its 128 px image and 2 on a 64 px one) is
//! stacked here: its images are packed into one square image ([`stack`]),
//! each sprite's window and registration move onto it
//! ([`crate::particle_definition::Sheet::restack`]), and the pixels are
//! pasted ([`Stack::compose`]). The side is square because the callback
//! sizes a quad from its window's uv aspect alone.

use crate::gpu::Image;

/// The largest side a stacked sheet may have.
pub const MAX_SIDE: u32 = 4096;

/// Where each image of a sheet sits in the stacked image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    /// The stacked image's side (a power of two).
    pub side: u32,
    /// Each image's number, its size and where its first texel lies.
    pub places: Vec<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub page: u16,
    pub size: [u32; 2],
    pub at: [u32; 2],
}

/// The images `pages` (number and size) packed in rows into the smallest
/// square power-of-two image they fit; `None` for none, a zero size or
/// more than [`MAX_SIDE`].
pub fn stack(pages: &[(u16, [u32; 2])]) -> Option<Stack> {
    if pages.is_empty() || pages.iter().any(|(_, s)| s[0] == 0 || s[1] == 0) {
        return None;
    }
    let widest = pages.iter().map(|(_, s)| s[0].max(s[1])).max()?;
    let mut side = widest.next_power_of_two();
    // Rows fill left to right, tallest image first.
    let mut order: Vec<usize> = (0..pages.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(pages[i].1[1]));
    while side <= MAX_SIDE {
        let (mut x, mut y, mut row) = (0, 0, 0);
        let mut at = vec![[0; 2]; pages.len()];
        let mut fits = true;
        for &i in &order {
            let [w, h] = pages[i].1;
            if x + w > side {
                (x, y, row) = (0, y + row, 0);
            }
            if x + w > side || y + h > side {
                fits = false;
                break;
            }
            at[i] = [x, y];
            x += w;
            row = row.max(h);
        }
        if fits {
            let places = pages.iter().zip(at).map(|(&(page, size), at)| Place { page, size, at }).collect();
            return Some(Stack { side, places });
        }
        side *= 2;
    }
    None
}

impl Stack {
    fn place(&self, page: u16) -> Option<&Place> {
        self.places.iter().find(|p| p.page == page)
    }

    /// A sprite of image `page`'s window `(u0, u1, v0, v1)` and registration
    /// (both in that image's uv) as they are in the stacked image; `None`
    /// for an image not stacked.
    pub fn remap(&self, page: u16, window: [f32; 4], registration: [f32; 2]) -> Option<([f32; 4], [f32; 2])> {
        let p = self.place(page)?;
        let side = self.side as f32;
        let (sx, sy) = (p.size[0] as f32 / side, p.size[1] as f32 / side);
        let (ox, oy) = (p.at[0] as f32 / side, p.at[1] as f32 / side);
        let window = [ox + window[0] * sx, ox + window[1] * sx, oy + window[2] * sy, oy + window[3] * sy];
        Some((window, [registration[0] * sx, registration[1] * sy]))
    }

    /// The stacked image: each of `images` (by number, level 0 as it is
    /// and one box-filtered level below, as a Halo 1 sheet's two) pasted
    /// where it lies, the rest transparent. `None` when an image is not
    /// stacked or is not the size it was stacked at.
    pub fn compose(&self, images: &[(u16, &Image)]) -> Option<Image> {
        let side = self.side as usize;
        let mut rgba = vec![0u8; side * side * 4];
        for (page, image) in images {
            let p = self.place(*page)?;
            if [image.width, image.height] != p.size || image.rgba.len() != (p.size[0] * p.size[1] * 4) as usize {
                return None;
            }
            let (w, h) = (p.size[0] as usize, p.size[1] as usize);
            for row in 0..h {
                let to = ((p.at[1] as usize + row) * side + p.at[0] as usize) * 4;
                rgba[to..to + w * 4].copy_from_slice(&image.rgba[row * w * 4..(row + 1) * w * 4]);
            }
        }
        let half = (side / 2).max(1);
        let mut mip = vec![0u8; half * half * 4];
        for y in 0..half {
            for x in 0..half {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| {
                        let (sx, sy) = ((2 * x + dx).min(side - 1), (2 * y + dy).min(side - 1));
                        u32::from(rgba[(sy * side + sx) * 4 + c])
                    };
                    mip[(y * half + x) * 4 + c] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                }
            }
        }
        Image::from_levels(vec![(self.side, self.side, rgba), (half as u32, half as u32, mip)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `smoke tank cannon`: a 128 px image and a 64 px one.
    #[test]
    fn two_images_pack_into_a_square_power_of_two() {
        let s = stack(&[(0, [128, 128]), (1, [64, 64])]).unwrap();
        assert_eq!(s.side, 256);
        assert_eq!(s.places[0].at, [0, 0]);
        assert_eq!(s.places[1].at, [128, 0]);
        assert_eq!(stack(&[(0, [128, 128])]).unwrap().side, 128);
        assert!(stack(&[]).is_none());
        assert!(stack(&[(0, [0, 8])]).is_none());
        assert!(stack(&[(0, [4096, 4096]), (1, [4096, 4096])]).is_none());
    }

    #[test]
    fn a_sprite_keeps_its_texels_and_its_registration_share_on_the_stack() {
        let s = stack(&[(0, [128, 128]), (1, [64, 64])]).unwrap();
        // Image 1's left half, top quarter, at 64 px on a 256 px stack.
        let (w, r) = s.remap(1, [0.0, 0.5, 0.0, 0.25], [0.2, 0.4]).unwrap();
        assert_eq!(w, [0.5, 0.625, 0.0, 0.0625]);
        assert_eq!(r, [0.05, 0.1]);
        // Image 0 only shrinks.
        let (w, r) = s.remap(0, [0.5, 1.0, 0.0, 1.0], [0.1, 0.1]).unwrap();
        assert_eq!(w, [0.25, 0.5, 0.0, 0.5]);
        assert_eq!(r, [0.05, 0.05]);
        assert!(s.remap(2, [0.0; 4], [0.0; 2]).is_none());
    }

    #[test]
    fn the_pasted_texels_and_their_alpha_land_where_the_window_says() {
        let s = stack(&[(0, [4, 4]), (1, [2, 2])]).unwrap();
        assert_eq!(s.side, 8);
        let a = Image::from_rgba(4, 4, [10, 20, 30, 40].repeat(16), Vec::new());
        let b = Image::from_rgba(2, 2, [1, 2, 3, 4].repeat(4), Vec::new());
        let out = s.compose(&[(0, &a), (1, &b)]).unwrap();
        let px = |x: usize, y: usize| out.rgba[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4].to_vec();
        assert_eq!(px(0, 0), [10, 20, 30, 40]);
        assert_eq!(px(3, 3), [10, 20, 30, 40]);
        assert_eq!(px(4, 0), [1, 2, 3, 4]);
        assert_eq!(px(5, 1), [1, 2, 3, 4]);
        assert_eq!(px(6, 0), [0, 0, 0, 0], "outside every image: transparent");
        assert_eq!(out.mips.len(), 1);
        // A size that is not the stacked one is refused.
        let wrong = Image::from_rgba(2, 2, [0; 16].to_vec(), Vec::new());
        assert!(s.compose(&[(0, &wrong)]).is_none());
    }
}
