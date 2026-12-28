//! The software canvas of the UI preview: fills, alpha blending, bitmap
//! images, text runs and PNG output (docs/extensions/game/ui-screens.md),
//! and [`backdrop`], the blur under a dialog. What to draw is the game's
//! `ui_kit::preview`; this crate only puts pixels down.

pub mod backdrop;

use std::fs::File;
use std::path::Path;

pub use tags::ui::Rect;

/// A decoded bitmap image.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What a text draw needs of the fonts: the font for an engine font index
/// and the measures the game's layout gives it.
pub trait Typeface {
    /// The parsed font for engine font `index`.
    fn font(&self, index: i16) -> Option<font::Font<'_>>;
    /// `text`'s width in font `index`, widest line.
    fn width(&self, index: i16, text: &str) -> i32;
    /// `text` broken into lines `room` wide: each line's text and width.
    fn wrap(&self, index: i16, text: &str, room: i32) -> Vec<(String, i32)>;
    /// How many lines a rectangle `height` high draws in font `index`.
    fn lines_drawn(&self, index: i16, height: i32) -> usize;
}

/// An RGBA canvas in UI units: 640 by 480, origin at the centre, Y up.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, bg: [u8; 4]) -> Self {
        Canvas {
            width,
            height,
            rgba: bg.repeat((width * height) as usize),
        }
    }
    fn px(&self, x: i32, y: i32) -> (i32, i32) {
        (self.width as i32 / 2 + x, self.height as i32 / 2 - y)
    }
    fn blend(&mut self, x: i32, y: i32, c: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let i = ((y as u32 * self.width + x as u32) * 4) as usize;
        let a = u32::from(c[3]);
        let retained = u32::from(self.rgba[i + 3]) * (255 - a);
        let alpha = a * 255 + retained;
        if alpha == 0 {
            return;
        }
        for (d, s) in self.rgba[i..i + 3].iter_mut().zip(c) {
            *d = ((u32::from(s) * a * 255 + u32::from(*d) * retained) / alpha) as u8;
        }
        self.rgba[i + 3] = ((alpha + 127) / 255) as u8;
    }
    /// `img` with its top-left at UI point `(x, y)`, its alpha scaled by
    /// `alpha`.
    pub fn image(&mut self, img: &Image, x: i32, y: i32, alpha: u8) {
        let (x0, y0) = self.px(x, y);
        for row in 0..img.height {
            for col in 0..img.width {
                let i = ((row * img.width + col) * 4) as usize;
                let p = &img.rgba[i..i + 4];
                let a = (u32::from(p[3]) * u32::from(alpha) / 255) as u8;
                if a != 0 {
                    self.blend(x0 + col as i32, y0 + row as i32, [p[0], p[1], p[2], a]);
                }
            }
        }
    }
    pub fn fill(&mut self, r: Rect, c: [u8; 4]) {
        let (x0, y0) = self.px(i32::from(r.left), i32::from(r.top));
        let (x1, y1) = self.px(i32::from(r.right), i32::from(r.bottom));
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend(x, y, c);
            }
        }
    }
    pub fn outline(&mut self, r: Rect, c: [u8; 4]) {
        let (x0, y0) = self.px(i32::from(r.left), i32::from(r.top));
        let (x1, y1) = self.px(i32::from(r.right), i32::from(r.bottom));
        for x in x0..=x1 {
            self.blend(x, y0, c);
            self.blend(x, y1, c);
        }
        for y in y0..=y1 {
            self.blend(x0, y, c);
            self.blend(x1, y, c);
        }
    }
    /// One run of text at pixel `(x, y)` (its top-left).
    fn run(
        &mut self,
        font: &font::Font<'_>,
        units: &[u16],
        x: i32,
        y: i32,
        colour: [u8; 4],
        own: bool,
    ) {
        let Ok(b) = font::render(
            font,
            units,
            font::RenderOptions {
                color: colour,
                glyph_colors: own,
            },
        ) else {
            return;
        };
        for row in 0..b.height {
            for col in 0..b.width {
                let i = ((row * b.width + col) * 4) as usize;
                let p = [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2], b.rgba[i + 3]];
                if p[3] != 0 {
                    self.blend(x + col as i32, y + row as i32, p);
                }
            }
        }
    }
    /// `text` in font `index` in `r`, justified (0 left, 1 right, 2
    /// centre), with a drop shadow; button glyphs (U+E000 to U+E3FF) in
    /// their own colours. Not clipped: what runs out of the rectangle
    /// shows.
    pub fn text(
        &mut self,
        fonts: &dyn Typeface,
        index: i16,
        text: &str,
        r: Rect,
        just: u8,
        rgb: [u8; 3],
    ) {
        self.text_alpha(fonts, index, text, r, just, rgb, 255);
    }
    /// [`Canvas::text`] at `alpha`.
    pub fn text_alpha(
        &mut self,
        fonts: &dyn Typeface,
        index: i16,
        text: &str,
        r: Rect,
        just: u8,
        rgb: [u8; 3],
        alpha: u8,
    ) {
        let Some(font) = fonts.font(index) else {
            return;
        };
        let line_h = font.line_height();
        let (left, top) = self.px(i32::from(r.left), i32::from(r.top));
        for (n, line) in text.split('\n').enumerate() {
            let w = fonts.width(index, line);
            let x = match just {
                1 => left + r.width() - w,
                2 => left + (r.width() - w) / 2,
                _ => left,
            };
            self.line(fonts, &font, index, line, x, top + n as i32 * line_h, rgb, alpha);
        }
    }
    /// `text` as the game draws a text widget in `r` (docs/formats/tags/ui.md
    /// "Text layout"): broken into lines at the rectangle's width
    /// ([`Typeface::wrap`]), each justified in it, and only the lines whose
    /// baseline is above its bottom ([`Typeface::lines_drawn`]).
    #[allow(clippy::too_many_arguments)]
    pub fn text_boxed(
        &mut self,
        fonts: &dyn Typeface,
        index: i16,
        text: &str,
        r: Rect,
        just: u8,
        rgb: [u8; 3],
        alpha: u8,
    ) {
        let Some(font) = fonts.font(index) else {
            return;
        };
        let line_h = font.line_height();
        let (left, top) = self.px(i32::from(r.left), i32::from(r.top));
        let lines = fonts.wrap(index, text, r.width());
        let shown = fonts.lines_drawn(index, r.height());
        for (n, l) in lines.iter().take(shown).enumerate() {
            let x = match just {
                1 => left + r.width() - l.1,
                2 => left + (r.width() - l.1) / 2,
                _ => left,
            };
            self.line(fonts, &font, index, &l.0, x, top + n as i32 * line_h, rgb, alpha);
        }
    }
    /// Shadowless caption lines, already broken to fit at the shared
    /// scale. Sample the glyph coverage at pixel centres so small strokes
    /// retain fractional alpha. Scale the line advances before rounding.
    #[allow(clippy::too_many_arguments)]
    pub fn caption(
        &mut self,
        fonts: &dyn Typeface,
        index: i16,
        scale: f32,
        text: &str,
        r: Rect,
        just: u8,
        rgb: [u8; 3],
        alpha: u8,
    ) {
        let Some(font) = fonts.font(index) else { return };
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let (left, top) = self.px(i32::from(r.left), i32::from(r.top));
        for (row, line) in text.split('\n').enumerate().filter(|(_, l)| !l.is_empty()) {
            let units: Vec<_> = line.encode_utf16().collect();
            let opts = font::RenderOptions { color: [rgb[0], rgb[1], rgb[2], alpha], glyph_colors: false };
            let Ok(run) = font::render(&font, &units, opts) else { continue };
            let spare = r.width() as f32 - fonts.width(index, line) as f32 * scale;
            let x = left as f32 + match just {
                1 => spare,
                2 => spare * 0.5,
                _ => 0.0,
            };
            let y = top as f32 + row as f32 * font.line_height() as f32 * scale;
            let coverage = |u: i32, v: i32| {
                if u < 0 || v < 0 || u >= run.width as i32 || v >= run.height as i32 {
                    return 0.0;
                }
                f32::from(run.rgba[((v as u32 * run.width + u as u32) * 4 + 3) as usize])
            };
            let right = (x + run.width as f32 * scale).ceil().min(self.width as f32) as i32;
            let bottom = (y + run.height as f32 * scale).ceil().min(self.height as f32) as i32;
            for py in y.floor().max(0.0) as i32..bottom {
                let v = ((py as f32 + 0.5 - y) / scale - 0.5).clamp(-1.0, run.height as f32);
                let j = v.floor() as i32;
                let dy = v - j as f32;
                for px in x.floor().max(0.0) as i32..right {
                    let u = ((px as f32 + 0.5 - x) / scale - 0.5).clamp(-1.0, run.width as f32);
                    let i = u.floor() as i32;
                    let dx = u - i as f32;
                    let sample = |j| coverage(i, j) * (1.0 - dx) + coverage(i + 1, j) * dx;
                    let a = (sample(j) * (1.0 - dy) + sample(j + 1) * dy).round() as u8;
                    if a > 0 {
                        self.blend(px, py, [rgb[0], rgb[1], rgb[2], a]);
                    }
                }
            }
        }
    }
    /// One line of text with its top-left at pixel `(x, y)`: runs of
    /// plain text, shadowed, and of icons, each drawn on its own.
    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        fonts: &dyn Typeface,
        font: &font::Font<'_>,
        index: i16,
        line: &str,
        x: i32,
        y: i32,
        rgb: [u8; 3],
        alpha: u8,
    ) {
        let shadow = (160 * u32::from(alpha) / 255) as u8;
        let mut runs: Vec<(bool, String)> = Vec::new();
        for ch in line.chars() {
            let icon = ('\u{e000}'..='\u{e3ff}').contains(&ch);
            match runs.last_mut() {
                Some((i, s)) if *i == icon => s.push(ch),
                _ => runs.push((icon, ch.to_string())),
            }
        }
        let mut pen = x;
        for (icon, s) in runs {
            let units: Vec<u16> = s.encode_utf16().collect();
            if !icon {
                self.run(font, &units, pen + 1, y + 1, [0, 0, 0, shadow], false);
            }
            self.run(font, &units, pen, y, [rgb[0], rgb[1], rgb[2], alpha], icon);
            pen += fonts.width(index, &s);
        }
    }
    /// `other` copied in with its top-left at pixel `(x, y)`.
    pub fn blit(&mut self, other: &Canvas, x: u32, y: u32) {
        for row in 0..other.height.min(self.height.saturating_sub(y)) {
            let w = other.width.min(self.width.saturating_sub(x)) as usize * 4;
            let i = (row * other.width * 4) as usize;
            let o = (((y + row) * self.width + x) * 4) as usize;
            self.rgba[o..o + w].copy_from_slice(&other.rgba[i..i + w]);
        }
    }
    /// `text` in a 3 by 5 pixel font at twice its size, its top-left at
    /// pixel `(x, y)`: letters (either case), digits and `-./_`; anything
    /// else is a gap. For sheet labels, readable with no disc.
    pub fn label(&mut self, text: &str, x: u32, y: u32, rgb: [u8; 3]) {
        for (n, ch) in text.chars().enumerate() {
            let rows = tiny_glyph(ch.to_ascii_lowercase());
            for (r, bits) in rows.iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) != 0 {
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            self.blend(
                                (x + n as u32 * 8 + col * 2 + dx) as i32,
                                (y + r as u32 * 2 + dy) as i32,
                                [rgb[0], rgb[1], rgb[2], 255],
                            );
                        }
                    }
                }
            }
        }
    }
    /// Half size, each pixel the mean of four.
    pub fn half(&self) -> Canvas {
        let (w, h) = (self.width / 2, self.height / 2);
        let mut out = Canvas::new(w, h, [0, 0, 0, 255]);
        for y in 0..h {
            for x in 0..w {
                for ch in 0..4 {
                    let at = |dx: u32, dy: u32| {
                        u32::from(
                            self.rgba[(((2 * y + dy) * self.width + 2 * x + dx) * 4 + ch) as usize],
                        )
                    };
                    out.rgba[((y * w + x) * 4 + ch) as usize] =
                        ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8;
                }
            }
        }
        out
    }
    /// The canvas as an 8-bit RGBA PNG at `path`; an I/O error names the
    /// path.
    pub fn write_png(&self, path: &Path) -> Result<(), png::EncodingError> {
        let file = File::create(path).map_err(|e| {
            std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))
        })?;
        let f = std::io::BufWriter::new(file);
        let mut e = png::Encoder::new(f, self.width, self.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(&self.rgba)?;
        Ok(())
    }
}

/// A character of [`Canvas::label`]'s font: five rows of three bits, the
/// left pixel the high bit.
fn tiny_glyph(c: char) -> [u8; 5] {
    match c {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 1, 1],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        'a' => [2, 5, 7, 5, 5],
        'b' => [6, 5, 6, 5, 6],
        'c' => [3, 4, 4, 4, 3],
        'd' => [6, 5, 5, 5, 6],
        'e' => [7, 4, 6, 4, 7],
        'f' => [7, 4, 6, 4, 4],
        'g' => [3, 4, 5, 5, 3],
        'h' => [5, 5, 7, 5, 5],
        'i' => [7, 2, 2, 2, 7],
        'j' => [1, 1, 1, 5, 2],
        'k' => [5, 5, 6, 5, 5],
        'l' => [4, 4, 4, 4, 7],
        'm' => [5, 7, 7, 5, 5],
        'n' => [6, 5, 5, 5, 5],
        'o' => [2, 5, 5, 5, 2],
        'p' => [6, 5, 6, 4, 4],
        'q' => [2, 5, 5, 6, 3],
        'r' => [6, 5, 6, 5, 5],
        's' => [3, 4, 2, 1, 6],
        't' => [7, 2, 2, 2, 2],
        'u' => [5, 5, 5, 5, 7],
        'v' => [5, 5, 5, 5, 2],
        'w' => [5, 5, 7, 7, 5],
        'x' => [5, 5, 2, 5, 5],
        'y' => [5, 5, 2, 2, 2],
        'z' => [7, 1, 2, 4, 7],
        '-' => [0, 0, 7, 0, 0],
        '.' => [0, 0, 0, 0, 2],
        '/' => [1, 1, 2, 4, 4],
        '_' => [0, 0, 0, 0, 7],
        _ => [0; 5],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(c: &Canvas, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * c.width + x) * 4) as usize;
        [c.rgba[i], c.rgba[i + 1], c.rgba[i + 2], c.rgba[i + 3]]
    }

    #[test]
    fn an_opaque_fill_replaces_and_a_clear_one_leaves() {
        let mut c = Canvas::new(8, 8, [10, 20, 30, 255]);
        let r = Rect { top: 1, left: -1, bottom: -1, right: 1 };
        c.fill(r, [200, 100, 50, 255]);
        assert_eq!(px(&c, 4, 4), [200, 100, 50, 255]);
        assert_eq!(px(&c, 0, 0), [10, 20, 30, 255]);
        c.fill(r, [0, 0, 0, 0]);
        assert_eq!(px(&c, 4, 4), [200, 100, 50, 255]);
    }

    #[test]
    fn a_half_clear_fill_over_opaque_is_a_mean() {
        let mut c = Canvas::new(4, 4, [0, 0, 0, 255]);
        c.fill(Rect { top: 2, left: -2, bottom: -2, right: 2 }, [255, 255, 255, 128]);
        let p = px(&c, 1, 1);
        assert!((127..=129).contains(&p[0]), "{p:?}");
        assert_eq!(p[3], 255);
    }

    #[test]
    fn drawing_past_the_edge_is_clipped() {
        let mut c = Canvas::new(4, 4, [0, 0, 0, 255]);
        c.fill(Rect { top: 100, left: -100, bottom: -100, right: 100 }, [1, 2, 3, 255]);
        assert!(c.rgba.chunks(4).all(|p| p == [1, 2, 3, 255]));
    }

    #[test]
    fn an_image_lands_at_its_top_left_with_its_alpha_scaled() {
        let img = Image { width: 1, height: 1, rgba: vec![255, 0, 0, 255] };
        let mut c = Canvas::new(4, 4, [0, 0, 0, 255]);
        c.image(&img, -2, 2, 255);
        assert_eq!(px(&c, 0, 0), [255, 0, 0, 255]);
        let mut d = Canvas::new(4, 4, [0, 0, 0, 255]);
        d.image(&img, -2, 2, 0);
        assert_eq!(px(&d, 0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn half_is_the_mean_of_four() {
        let mut c = Canvas::new(2, 2, [0, 0, 0, 255]);
        c.rgba[0] = 200;
        assert_eq!(c.half().rgba[0], 50);
    }
}
