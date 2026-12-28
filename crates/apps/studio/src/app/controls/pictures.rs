use super::{App, CURSORS, CursorSet, Desk, View};
use image::{ImageEncoder, ImageFormat, ImageReader, RgbaImage, imageops};
use std::sync::LazyLock;

macro_rules! art {
    ($name:literal) => {
        include_bytes!(concat!("../../../../../../content/ui/art/cursor-", $name, ".png")).to_vec()
    };
}

pub(super) fn builtin(elite: bool, replaced: bool) -> &'static CursorSet {
    static DEFAULTS: LazyLock<[CursorSet; 4]> = LazyLock::new(|| {
        std::array::from_fn(|i| CursorSet {
            name: CURSORS[i % 2].into(),
            rest: if i % 2 == 0 { art!("human") } else { art!("covenant") },
            pressed: if i % 2 == 0 { art!("human-pressed") } else { art!("covenant-pressed") },
            size: 32,
            hot: [[8; 2]; 2],
            same: true,
            spartan: i == 0,
            elite: i == 1,
        })
    });
    &DEFAULTS[usize::from(elite) + 2 * usize::from(replaced)]
}

fn encode(pixels: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = vec![];
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(pixels.as_raw(), pixels.width(), pixels.height(), image::ExtendedColorType::Rgba8)
        .map_err(|_| "Could not save this picture as a PNG.")?;
    Ok(bytes)
}

impl Desk {
    pub fn headset_preview(&self) -> Result<Vec<u8>, String> {
        if !self.headset().picture {
            return encode(&RgbaImage::from_fn(128, 128, |x, y| {
                let r = (x as f32 - 63.5).hypot(y as f32 - 63.5);
                image::Rgba([255, 255, 255, ((64.0 - r).clamp(0.0, 1.0) * 255.0) as u8])
            }));
        }
        Ok(match (self.cursor, self.pressed) {
            (0, false) => art!("dot-human"),
            (0, true) => art!("dot-human-pressed"),
            (1, false) => art!("dot-covenant"),
            (1, true) => art!("dot-covenant-pressed"),
            _ => return content::controls::bake::headset_png(self.cursor_set(), self.pressed),
        })
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub fn controls_import(&mut self, png: &[u8]) -> Result<(), String> {
        if self.controls.stock() {
            return Err(super::COPY.into());
        }
        if png.len() > 16 * 1024 * 1024 {
            return Err("Choose a picture smaller than 16 MB.".into());
        }
        let reader = || ImageReader::with_format(std::io::Cursor::new(png), ImageFormat::Png);
        let bad = "Choose a readable PNG picture.";
        let (w, h) = reader().into_dimensions().map_err(|_| bad)?;
        if w.max(h) > 4096 {
            return Err("Choose a picture no larger than 4096 px on either side.".into());
        }
        let mut pixels = reader().decode().map_err(|_| bad)?.into_rgba8();
        if pixels.pixels().all(|p| p[3] == 0) {
            return Err("Choose a picture with visible pixels.".into());
        }
        let buttons = self.controls.view == View::Buttons;
        let side = if buttons { w.max(h).min(512) } else { 128 };
        if w.max(h) != side {
            let fit = |n: u32| ((n * side + w.max(h) / 2) / w.max(h)).max(1);
            pixels = imageops::resize(&pixels, fit(w), fit(h), imageops::FilterType::Lanczos3);
        }
        if buttons {
            let mut set = self.controls.button_set();
            set.pictures[self.controls.unit] = Some(encode(&pixels)?);
            set.copied[self.controls.unit] = None;
            self.controls_edit_button(set)
        } else {
            let mut square = RgbaImage::new(side, side);
            imageops::replace(&mut square, &pixels, i64::from((side - pixels.width()) / 2), i64::from((side - pixels.height()) / 2));
            let mut set = self.controls.cursor_set().clone();
            let picture = encode(&square)?;
            if self.controls.pressed {
                set.pressed = picture;
            } else {
                set.rest = picture;
            }
            self.controls_edit_cursor(set)
        }
    }
}
