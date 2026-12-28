//! The two ways bumps are kept, on two balls beside each other
//! (docs/apps/studio/design/picture.md, "How it is kept"): as numbers into
//! the game's list of 256 directions, and whole. Both are lit and turned the
//! same, and shine, for steps in a slope show in a shine first.

use std::collections::HashMap;
use std::sync::Arc;

use ::workspace::stored_picture::is_even;

use super::shading::{NormalAxes, Role, render_lit};
use super::{App, Canvas, Picture, Shape, Texels, shape_mesh};
use crate::app::textures::BumpTable;

/// What the two were drawn of: how often the picture changed, how its
/// directions are read, the camera and the size.
type Seen = (u64, Role, [u32; 3], [u32; 2]);

/// What the page keeps of them (`BitmapPreview::ways_kept`).
#[derive(Default)]
pub(super) struct Kept {
    /// The picture as its numbers show it, and at which change.
    numbers: Option<(u64, Vec<u8>)>,
    drawn: Option<(Seen, Arc<Picture>)>,
}

/// Whether the two balls of a picture of `size` are beside each other, the
/// numbers first; they are one above the other where it is tall.
pub(crate) fn is_across([w, h]: [u32; 2]) -> bool {
    w >= h
}

/// `first` and `second`, of one size, as one picture.
fn joined(first: Canvas, second: Canvas, across: bool) -> Picture {
    let (width, height) = (first.width, first.height);
    if !across {
        let rgba = [first.rgba, second.rgba].concat();
        return Picture {
            width,
            height: height * 2,
            rgba,
        };
    }
    let row = width as usize * 4;
    let rows = first
        .rgba
        .chunks_exact(row)
        .zip(second.rgba.chunks_exact(row));
    let rgba = rows.flat_map(|(a, b)| a.iter().chain(b)).copied().collect();
    Picture {
        width: width * 2,
        height,
        rgba,
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The game's list of directions, when the picture in front is of bumps
    /// that can be kept by it; why they can't be; none for any other.
    pub(crate) fn bumps_by_number(&self) -> Option<Result<BumpTable, &'static str>> {
        let px = &self.pixels;
        let id = px.live.map(|(id, _)| id);
        if !self.are_bumps(px.tag.as_deref()?, id, px.at.image as usize) {
            return None;
        }
        let (w, h) = self.picture_whole()?;
        if !is_even([w, h]) {
            return Some(Err("The game's list is for sides of 4, 8, 16 and on"));
        }
        let table = self.bump_table();
        Some(table.ok_or("The game's list of directions is on its disc, and no disc is open"))
    }

    /// The bumps in front kept as numbers and kept whole, each on a ball in
    /// its half of `size` ([`is_across`]).
    pub fn bitmap_both_ways(&mut self, size: [u32; 2]) -> Result<Arc<Picture>, String> {
        let table = self
            .bumps_by_number()
            .ok_or("only bumps are kept in two ways")??;
        let size = size.map(|n| n.clamp(16, 2048));
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let role = match self.bitmap_role(&tag).0 {
            bump @ Role::Bump(_) => bump,
            _ => Role::Bump(NormalAxes::Rg),
        };
        let now = self.pixels.canvas().ok_or("no picture is open")?;
        let kept = &mut self.bitmap_preview;
        kept.follow(now);
        let (at, o) = (kept.changes, kept.orbit);
        let seen = (
            at,
            role.clone(),
            [o.yaw, o.pitch, o.zoom].map(f32::to_bits),
            size,
        );
        if let Some((_, picture)) = kept.ways_kept.drawn.as_ref().filter(|(s, _)| *s == seen) {
            return Ok(picture.clone());
        }
        let (flat, whole) = kept.flat.as_ref().ok_or("no picture is open")?;
        let (width, height) = (flat.width(), flat.height());
        let numbers = &mut kept.ways_kept.numbers;
        if numbers.as_ref().is_none_or(|(was, _)| *was != at) {
            *numbers = Some((at, assets::encode::through_numbers(&table, whole)));
        }
        let numbers = numbers
            .as_ref()
            .map_or(whole.as_slice(), |(_, n)| n.as_slice());
        let across = is_across(size);
        let each = if across {
            [size[0] / 2, size[1]]
        } else {
            [size[0], size[1] / 2]
        };
        let ball = shape_mesh(Shape::Sphere);
        // Framed by itself, whatever part of what wears it was looked at.
        let orbit = crate::app::model_view::Orbit { on: None, ..o };
        let camera = ball.bounds().map(|b| orbit.camera(b, each));
        let draw = |rgba: &[u8]| {
            let texels = Texels {
                width,
                height,
                rgba,
            };
            render_lit(
                &ball,
                &[],
                &role,
                texels,
                &HashMap::new(),
                camera,
                each,
                true,
                1.0,
            )
            .canvas
        };
        let picture = Arc::new(joined(draw(numbers), draw(whole), across));
        kept.ways_kept.drawn = Some((seen, picture.clone()));
        Ok(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_are_joined_beside_each_other_or_one_above_the_other() {
        let one = |c: f64| Canvas::new([2, 1], [c; 3]);
        let across = joined(one(0.0), one(1.0), true);
        assert_eq!((across.width, across.height), (4, 1));
        let first = |p: &Picture| p.rgba.chunks_exact(4).map(|p| p[0]).collect::<Vec<_>>();
        assert_eq!(first(&across), [0, 0, 255, 255]);
        let down = joined(one(0.0), one(1.0), false);
        assert_eq!(
            ((down.width, down.height), first(&down)),
            ((2, 2), vec![0, 0, 255, 255])
        );
        assert!(is_across([300, 300]) && !is_across([200, 300]));
    }
}
