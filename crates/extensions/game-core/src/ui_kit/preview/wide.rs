//! A menu's art on a canvas wider than the game's 640: what a wide window
//! does with it (docs/engine/native-render/ui/native-menus-overlay.md,
//! "Widescreen menus"). The renderer has the rules
//! (`native_render::ui_fit`, `game::hud_overlay::widen`); this is the
//! same reading of them for a picture drawn without a renderer. Text and
//! everything away from the edges stay where the game has them, centred.

use super::{Canvas, Image};

/// Half the game's canvas, and its width.
const HALF: i32 = 320;
const CANVAS: i32 = 640;
/// How far a piece may stand from the canvas's side and still reach it.
const EDGE: i32 = 1;
/// A bar's shape, and how near a side it starts or ends.
const BAR: (i32, i32, i32) = (384, 96, 24);
/// A corner mark's largest side, and how far inside a side it stands.
const MARK: (i32, i32) = (96, 16);

/// How a piece `w` by `h` at `x` stands on a wide canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    /// Where the game has it.
    Fitted,
    /// Background art, over the whole width.
    Whole,
    /// Fitted, with its edge column carried to the window's side: left,
    /// right.
    Strips(bool, bool),
    /// Moved out with the window's side: by this many half widths.
    Mark(i32),
}

fn stands(x: i32, w: i32, h: i32) -> Stands {
    let (left, right) = (x <= -HALF + EDGE, x + w >= HALF - EDGE);
    if (left || right) && w >= CANVAS - 2 * EDGE {
        return Stands::Whole;
    }
    let (wide, tall, near) = BAR;
    if w >= wide && h <= tall && (x <= -HALF + near || x + w >= HALF - near) {
        return Stands::Strips(true, true);
    }
    if left || right {
        return Stands::Strips(left, right);
    }
    let (side, inset) = MARK;
    if w <= side && h <= side {
        if x + HALF <= inset {
            return Stands::Mark(-1);
        }
        if HALF - (x + w) <= inset {
            return Stands::Mark(1);
        }
    }
    Stands::Fitted
}

/// `img` across `w` pixels in place of its own width.
fn stretched(img: &Image, w: u32) -> Image {
    let mut rgba = Vec::with_capacity((w * img.height * 4) as usize);
    let step = img.width as f32 / w.max(1) as f32;
    let last = img.width.saturating_sub(1);
    for y in 0..img.height {
        for x in 0..w {
            let at = ((x as f32 + 0.5) * step - 0.5).clamp(0.0, last as f32);
            let (a, t) = (at as u32, at.fract());
            let b = (a + 1).min(last);
            for c in 0..4 {
                let px = |x: u32| f32::from(img.rgba[((y * img.width + x) * 4 + c) as usize]);
                rgba.push((px(a) * (1.0 - t) + px(b) * t).round() as u8);
            }
        }
    }
    Image { width: w, height: img.height, rgba }
}

/// Column `at` of `img`, `w` pixels wide.
fn strip(img: &Image, at: u32, w: u32) -> Image {
    let rgba = (0..img.height)
        .flat_map(|y| {
            let i = ((y * img.width + at) * 4) as usize;
            img.rgba[i..i + 4].repeat(w as usize)
        })
        .collect();
    Image { width: w, height: img.height, rgba }
}

/// `img` with its top left at UI point (`x`, `y`) of `c`, as a window as
/// wide as `c` shows it. On the game's own canvas it is drawn as it is.
pub(super) fn image(c: &mut Canvas, img: &Image, x: i32, y: i32) {
    let half = c.width as i32 / 2;
    if half <= HALF || img.width == 0 {
        c.image(img, x, y, 255);
        return;
    }
    let w = img.width as i32;
    match stands(x, w, img.height as i32) {
        Stands::Fitted => c.image(img, x, y, 255),
        Stands::Mark(side) => c.image(img, x + side * (half - HALF), y, 255),
        Stands::Whole => {
            let to = |v: i32| (v * half) / HALF;
            c.image(&stretched(img, (to(x + w) - to(x)) as u32), to(x), y, 255);
        }
        Stands::Strips(left, right) => {
            c.image(img, x, y, 255);
            if left && x > -half {
                c.image(&strip(img, 0, (x + half) as u32), -half, y, 255);
            }
            if right && x + w < half {
                c.image(&strip(img, img.width - 1, (half - x - w) as u32), x + w, y, 255);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_piece_stands_as_the_renderer_s_rules_say() {
        assert_eq!(stands(-320, 640, 480), Stands::Whole, "edge to edge");
        assert_eq!(stands(-270, 1024, 512), Stands::Whole, "a long bitmap past one side");
        assert_eq!(stands(-300, 512, 40), Stands::Strips(true, true), "a bar");
        assert_eq!(stands(-320, 128, 256), Stands::Strips(true, false), "a panel on the left");
        assert_eq!(stands(-310, 32, 32), Stands::Mark(-1), "a corner mark");
        assert_eq!(stands(39, 220, 207), Stands::Fitted, "a level's picture");
    }

    fn flat(width: u32, height: u32) -> Image {
        Image { width, height, rgba: [200, 10, 10, 255].repeat((width * height) as usize) }
    }

    /// Edge art fills a wide canvas to its sides and a picture keeps its
    /// shape; the game's own canvas is untouched by any of it.
    #[test]
    fn edge_art_reaches_the_sides_and_a_picture_keeps_its_shape() {
        let lit = |c: &Canvas, x: u32| c.rgba[((240 * c.width + x) * 4) as usize] > 100;
        for (width, x) in [(854, 0), (640, 0)] {
            let mut c = Canvas::new(width, 480, [0, 0, 0, 255]);
            image(&mut c, &flat(640, 480), -320, 240);
            assert!(lit(&c, x) && lit(&c, width - 1), "{width}");
        }
        let mut c = Canvas::new(854, 480, [0, 0, 0, 255]);
        image(&mut c, &flat(100, 60), 0, 20);
        assert!(!lit(&c, 426) && lit(&c, 427) && lit(&c, 526) && !lit(&c, 527));
    }
}
