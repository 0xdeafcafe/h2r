//! The measured traits of a picture: what a brief says about an asset in
//! words and numbers, so no pixel of it goes to a generator
//! (docs/apps/studio/asset-makers.md, "Traits").

use serde_json::{Value, json};

/// A colour of the palette: the middle of a 16-level bucket and its share
/// of the picture's visible pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    pub hex: String,
    pub share: f32,
}

/// What was measured on an asset's picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Traits {
    pub width: u32,
    pub height: u32,
    /// The bitmap format the asset is stored in (`A8R8G8B8`, `DXT5`...).
    pub format: String,
    pub mips: u16,
    /// Share of pixels that are not opaque (0 for a picture with no alpha).
    pub transparent: f32,
    /// Up to five colours, most used first, of the pixels that show.
    pub palette: Vec<Swatch>,
    /// The median width in pixels of a stroke or shape of the foreground
    /// (runs of foreground pixels along rows and columns); 0 with none.
    pub line_weight: f32,
    /// Share of pixels that are foreground.
    pub coverage: f32,
}

const PALETTE: usize = 5;

/// Measures straight RGBA8 pixels.
pub fn measure(rgba: &[u8], width: u32, height: u32, format: &str, mips: u16) -> Traits {
    let (w, h) = (width as usize, height as usize);
    let n = w * h;
    assert!(rgba.len() >= n * 4, "{} bytes for {width}x{height}", rgba.len());
    let px = |i: usize| &rgba[i * 4..i * 4 + 4];
    let clear = (0..n).filter(|&i| px(i)[3] < 250).count();
    let has_alpha = clear > 0;

    // Palette: 16 levels a channel, pixels that show only.
    let mut buckets: std::collections::BTreeMap<[u8; 3], u32> = Default::default();
    let mut shown = 0u32;
    for i in 0..n {
        let p = px(i);
        if p[3] < 128 {
            continue;
        }
        shown += 1;
        *buckets.entry([p[0] >> 4, p[1] >> 4, p[2] >> 4]).or_default() += 1;
    }
    let mut ranked: Vec<_> = buckets.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let palette = ranked
        .into_iter()
        .take(PALETTE)
        .map(|(c, count)| Swatch {
            hex: format!("#{:02x}{:02x}{:02x}", c[0] * 16 + 8, c[1] * 16 + 8, c[2] * 16 + 8),
            share: count as f32 / shown.max(1) as f32,
        })
        .collect();

    // Foreground: what shows (with alpha), else what differs from the
    // background, the border's median colour.
    let foreground: Vec<bool> = if has_alpha {
        (0..n).map(|i| px(i)[3] >= 128).collect()
    } else {
        let bg = border_median(rgba, w, h);
        (0..n)
            .map(|i| {
                let p = px(i);
                (0..3).map(|c| (p[c] as i32 - bg[c] as i32).abs()).sum::<i32>() > 48
            })
            .collect()
    };
    let mut runs = Vec::new();
    let mut run = |len: &mut u32| {
        if *len > 0 {
            runs.push(*len);
            *len = 0;
        }
    };
    for y in 0..h {
        let mut len = 0;
        for x in 0..w {
            if foreground[y * w + x] { len += 1 } else { run(&mut len) }
        }
        run(&mut len);
    }
    for x in 0..w {
        let mut len = 0;
        for y in 0..h {
            if foreground[y * w + x] { len += 1 } else { run(&mut len) }
        }
        run(&mut len);
    }
    runs.sort_unstable();
    let line_weight = runs.get(runs.len() / 2).map_or(0.0, |&r| r as f32);
    Traits {
        width,
        height,
        format: format.to_owned(),
        mips,
        transparent: clear as f32 / n.max(1) as f32,
        palette,
        line_weight,
        coverage: foreground.iter().filter(|&&f| f).count() as f32 / n.max(1) as f32,
    }
}

fn border_median(rgba: &[u8], w: usize, h: usize) -> [u8; 3] {
    let mut chans: [Vec<u8>; 3] = Default::default();
    let mut take = |x: usize, y: usize| {
        let p = &rgba[(y * w + x) * 4..];
        for c in 0..3 {
            chans[c].push(p[c]);
        }
    };
    for x in 0..w {
        take(x, 0);
        take(x, h - 1);
    }
    for y in 1..h.saturating_sub(1) {
        take(0, y);
        take(w - 1, y);
    }
    let mut out = [0u8; 3];
    for c in 0..3 {
        chans[c].sort_unstable();
        out[c] = chans[c].get(chans[c].len() / 2).copied().unwrap_or(0);
    }
    out
}

impl Traits {
    /// [`measure`] as a constructor.
    pub fn measure_of(rgba: &[u8], width: u32, height: u32, format: &str, mips: u16) -> Traits {
        measure(rgba, width, height, format, mips)
    }

    pub fn json(&self) -> Value {
        json!({
            "size": [self.width, self.height],
            "format": self.format,
            "mips": self.mips,
            "transparent": round2(self.transparent),
            "palette": self.palette.iter().map(|s| json!({"hex": s.hex, "share": round2(s.share)})).collect::<Vec<_>>(),
            "line_weight_px": round2(self.line_weight),
            "coverage": round2(self.coverage),
        })
    }

    /// The traits as the sentences a prompt carries.
    pub fn sentences(&self) -> String {
        let colours = self
            .palette
            .iter()
            .map(|s| format!("{} ({}%)", s.hex, (s.share * 100.0).round() as u32))
            .collect::<Vec<_>>()
            .join(", ");
        let mut out = format!("Measured on the original: {} by {} pixels", self.width, self.height);
        if self.transparent > 0.01 {
            out.push_str(&format!(", {}% of it transparent", (self.transparent * 100.0).round() as u32));
        } else {
            out.push_str(", fully opaque");
        }
        out.push_str(&format!(". Palette: {colours}."));
        if self.line_weight > 0.0 {
            out.push_str(&format!(
                " Strokes and shapes are about {} pixels thick; the picture fills {}% of the frame.",
                self.line_weight.round() as u32,
                (self.coverage * 100.0).round() as u32
            ));
        }
        out
    }
}

fn round2(v: f32) -> f64 {
    (v as f64 * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16 by 16 picture: a transparent ground with a 4 pixel wide red bar.
    fn bar() -> Vec<u8> {
        let mut px = vec![0u8; 16 * 16 * 4];
        for y in 0..16 {
            for x in 6..10 {
                px[(y * 16 + x) * 4..][..4].copy_from_slice(&[200, 30, 30, 255]);
            }
        }
        px
    }

    #[test]
    fn a_bar_measures_its_width_palette_and_cover() {
        let t = measure(&bar(), 16, 16, "A8R8G8B8", 1);
        assert_eq!((t.width, t.height, t.mips), (16, 16, 1));
        assert!((t.transparent - 0.75).abs() < 1e-6);
        assert!((t.coverage - 0.25).abs() < 1e-6);
        assert_eq!(t.palette.len(), 1);
        assert_eq!(t.palette[0].hex, "#c81818");
        assert_eq!(t.line_weight, 4.0);
        assert!(t.sentences().contains("about 4 pixels thick"));
    }

    #[test]
    fn an_opaque_picture_takes_its_foreground_from_the_border() {
        let mut px = vec![20u8; 8 * 8 * 4];
        for i in 0..64 {
            px[i * 4 + 3] = 255;
        }
        for y in 3..5 {
            for x in 2..6 {
                px[(y * 8 + x) * 4..][..3].copy_from_slice(&[240, 240, 240]);
            }
        }
        let t = measure(&px, 8, 8, "X8R8G8B8", 1);
        assert_eq!(t.transparent, 0.0);
        assert!((t.coverage - 8.0 / 64.0).abs() < 1e-6);
        assert!(t.sentences().contains("fully opaque"));
    }
}
