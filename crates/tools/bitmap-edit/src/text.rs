//! Text on a layer, from glyphs its owner draws: the crate knows no font
//! format and reads no font file.

use serde::{Deserialize, Serialize};

use crate::canvas::Canvas;
use crate::error::Error;
use crate::mask::Mask;
use crate::select::place;

/// One drawn character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glyph {
    /// From the pen to the picture's first column, in pixels.
    pub left: i32,
    /// From the baseline to the picture's first row: under 0 for a row over
    /// the baseline.
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// `width * height` bytes, 255 where the character is.
    pub cover: Vec<u8>,
    /// How far the pen goes on.
    pub advance: f32,
}

/// Where glyphs come from.
pub trait GlyphSource {
    /// The character drawn `size` pixels high, or `None` when the font has
    /// no such character.
    fn glyph(&self, c: char, size: f32) -> Option<Glyph>;

    /// From one baseline to the next.
    fn line_height(&self, size: f32) -> f32;

    /// What to add to the pen between two characters.
    fn kern(&self, _before: char, _after: char, _size: f32) -> f32 {
        0.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Centre,
    Right,
}

/// What a text layer says and how: kept with the layer, so it can be set
/// again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    /// Lines end with `\n`.
    pub text: String,
    /// The first baseline: its left end, middle or right end by `align`.
    pub at: [f32; 2],
    pub size: f32,
    pub colour: [u8; 4],
    #[serde(default)]
    pub align: Align,
    /// Added after every character, in pixels.
    #[serde(default)]
    pub tracking: f32,
    /// From one baseline to the next; the font's own without it.
    #[serde(default)]
    pub leading: Option<f32>,
}

impl Text {
    fn validate(&self) -> Result<(), Error> {
        let numbers = [
            self.at[0],
            self.at[1],
            self.tracking,
            self.leading.unwrap_or(0.0),
        ];
        if !numbers.iter().all(|v| v.abs() <= 1e6) {
            return Err(Error::Params("the text's place is not in reach".to_owned()));
        }
        if !(self.size > 0.0 && self.size <= 4096.0) {
            return Err(Error::Params(format!(
                "a text size of {} is not in 0 to 4096",
                self.size
            )));
        }
        Ok(())
    }

    /// The text on a clear canvas of `width` by `height`. A character the
    /// font does not have is an error that names it.
    pub fn draw(&self, width: u32, height: u32, glyphs: &dyn GlyphSource) -> Result<Canvas, Error> {
        self.validate()?;
        let mut cover = Mask::new(width, height, 0)?;
        let leading = self
            .leading
            .unwrap_or_else(|| glyphs.line_height(self.size));
        for (row, line) in self.text.split('\n').enumerate() {
            // Each glyph and where its pen is from the start of the line.
            let mut pens: Vec<(f32, Glyph)> = Vec::new();
            let (mut pen, mut before) = (0.0f32, None);
            for c in line.chars().filter(|c| *c != '\r') {
                let g = glyphs
                    .glyph(c, self.size)
                    .ok_or_else(|| Error::Params(format!("the font has no {c:?}")))?;
                if g.cover.len() != g.width as usize * g.height as usize {
                    return Err(Error::Rect(format!("the glyph {c:?} is not its own size")));
                }
                if let Some(b) = before {
                    pen += glyphs.kern(b, c, self.size);
                }
                let at = pen;
                pen += g.advance + self.tracking;
                pens.push((at, g));
                before = Some(c);
            }
            let long = if pens.is_empty() {
                0.0
            } else {
                pen - self.tracking
            };
            let start = self.at[0]
                - match self.align {
                    Align::Left => 0.0,
                    Align::Centre => long * 0.5,
                    Align::Right => long,
                };
            let base = (self.at[1] + leading * row as f32).round() as i64;
            for (at, g) in pens {
                let x = (start + at).round() as i64 + i64::from(g.left);
                stamp(&mut cover, x, base + i64::from(g.top), &g)?;
            }
        }
        let mut out = Canvas::new(width, height, [0; 4])?;
        for part in cover.parts(cover.covered()) {
            let [r, g, b, a] = self.colour;
            let px: Vec<u8> = cover
                .read_rect(part)
                .1
                .into_iter()
                .flat_map(|v| match (u32::from(v) * u32::from(a) + 127) / 255 {
                    0 => [0; 4],
                    alpha => [r, g, b, alpha as u8],
                })
                .collect();
            out.write_changed(part, &px)?;
        }
        Ok(out)
    }
}

/// Puts a glyph on the mask with its first pixel at (`x`, `y`), over what
/// other glyphs left.
fn stamp(cover: &mut Mask, x: i64, y: i64, g: &Glyph) -> Result<(), Error> {
    let Some((to, from)) = place(cover.bounds(), x, y, g.width, g.height) else {
        return Ok(());
    };
    let (_, mut now) = cover.read_rect(to);
    for (row, line) in now.chunks_exact_mut(to.w as usize).enumerate() {
        let o = (from.y as usize + row) * g.width as usize + from.x as usize;
        for (v, new) in line.iter_mut().zip(&g.cover[o..o + to.w as usize]) {
            *v = (*v).max(*new);
        }
    }
    cover.write_changed(to, &now)?;
    Ok(())
}
