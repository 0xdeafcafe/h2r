//! The model sheet: one picture with the thing from four sides. The left
//! side is top left, the front top right, from above bottom left and the
//! back bottom right.

use std::collections::BTreeMap;

use crate::doc::{Asset, Sheet, UNITS_PER_METRE, View};

/// How far a pixel is from the paper's colour before it counts as drawn.
const DRAWN: i32 = 48;

/// What to ask for, after the concept's own words.
pub const WORDS: &str = "A model sheet of exactly this one thing on plain white paper, four views in a two by two grid, all at the same scale, no perspective, no shadows, no words, no lines between them, a wide white gap round each: top left its left side with the front to the left, top right the front, bottom left from straight above with the front to the left, bottom right the back.";

/// The tight box round what is drawn in each quarter of the picture. A
/// quarter with nothing in it has none.
pub fn views(width: u32, height: u32, rgba: &[u8]) -> BTreeMap<View, [u32; 4]> {
    let mut out = BTreeMap::new();
    if width < 4 || height < 4 || rgba.len() < (width as usize * height as usize * 4) {
        return out;
    }
    let at = |x: u32, y: u32| -> [i32; 4] {
        let i = (y as usize * width as usize + x as usize) * 4;
        std::array::from_fn(|n| i32::from(rgba[i + n]))
    };
    let paper = at(1, 1);
    let drawn = |x, y| {
        let p = at(x, y);
        p[3] > 32 && (paper[3] <= 32 || (0..3).map(|n| (p[n] - paper[n]).abs()).sum::<i32>() > DRAWN)
    };
    let (w, h) = (width / 2, height / 2);
    for (view, x0, y0) in [(View::Left, 0, 0), (View::Front, w, 0), (View::Top, 0, h), (View::Back, w, h)] {
        let (mut low, mut high) = ([u32::MAX; 2], [0; 2]);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                if drawn(x, y) {
                    low = [low[0].min(x), low[1].min(y)];
                    high = [high[0].max(x), high[1].max(y)];
                }
            }
        }
        if low[0] <= high[0] {
            out.insert(view, [low[0], low[1], high[0] - low[0] + 1, high[1] - low[1] + 1]);
        }
    }
    out
}

impl Sheet {
    /// The views that are not in it.
    pub fn missing(&self) -> Vec<View> {
        View::ALL.into_iter().filter(|v| !self.views.contains_key(v)).collect()
    }
}

impl Asset {
    /// Says the line from `from` to `to`, in pixels of the sheet, is `metres`
    /// long: that is the scale of every view, and the thing's length follows
    /// from its left side. False when there is no sheet or no line.
    pub fn known_length(&mut self, from: [f32; 2], to: [f32; 2], metres: f32) -> bool {
        let Some(sheet) = &mut self.concept.sheet else { return false };
        let pixels = (to[0] - from[0]).hypot(to[1] - from[1]);
        if !(pixels >= 4.0 && metres.is_finite() && metres > 0.0) {
            return false;
        }
        sheet.scale = metres * UNITS_PER_METRE / pixels;
        if let Some(side) = sheet.views.get(&View::Left).or_else(|| sheet.views.get(&View::Top)) {
            self.concept.length = Some(side[2] as f32 * sheet.scale);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Kind, Start};

    #[test]
    fn each_quarter_is_boxed_and_one_length_scales_them_all() {
        let (w, h) = (80u32, 40u32);
        let mut rgba = vec![255u8; (w * h * 4) as usize];
        let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    rgba[((y * w + x) * 4) as usize..][..3].copy_from_slice(&[20, 30, 40]);
                }
            }
        };
        fill(5, 5, 35, 15);
        fill(50, 5, 62, 15);
        fill(5, 25, 35, 37);
        let found = views(w, h, &rgba);
        assert_eq!(found.get(&View::Left), Some(&[5, 5, 30, 10]));
        assert_eq!(found.get(&View::Front), Some(&[50, 5, 12, 10]));
        let sheet = Sheet { picture: "s.png".into(), views: found, scale: 0.0 };
        assert_eq!(sheet.missing(), [View::Back]);

        let mut asset = Asset::new("truck", Kind::Vehicle, Start::Scratch).unwrap();
        assert!(!asset.known_length([0.0; 2], [10.0, 0.0], 1.0));
        asset.concept.sheet = Some(sheet);
        assert!(asset.known_length([5.0, 10.0], [20.0, 10.0], 3.048));
        assert!((asset.concept.length.unwrap() - 2.0).abs() < 1e-5);
        assert!(!asset.known_length([5.0, 10.0], [6.0, 10.0], 3.0));
    }
}
