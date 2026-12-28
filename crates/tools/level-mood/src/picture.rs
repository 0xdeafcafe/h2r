//! A mood as a small picture, for its card: a valley under it, lit by its own
//! sun and sky. No level is in it.

use sky_edit::{Result, Sky, Wash, looks};

use crate::kinds::mix;
use crate::{Ask, Level, Picture, Which, change};

/// `mood` at its full strength over a small valley, four bytes a pixel from
/// the top left.
pub fn card(mood: impl Into<Which>, width: usize, height: usize) -> Result<Vec<u8>> {
    let day = Level { sky: Sky::default(), wash: Wash::default(), water: None, lamps: Vec::new(), picture: Picture::default() };
    let ask = Ask { strong: 1.0, ..Ask::of(mood) };
    shown(&change(&day, &day, &day, &ask, &[]).level, width, height)
}

/// The valley under the sky of `level`, as its picture is drawn.
fn shown(level: &Level, width: usize, height: usize) -> Result<Vec<u8>> {
    let hour = level.sky.day.hour(0.0);
    let mut out = looks::over_a_valley(&level.sky, hour, width, height)?;
    falling(&level.sky, hour, &mut out, width, height);
    for pixel in out.chunks_exact_mut(4) {
        let colour = graded(&level.picture, std::array::from_fn(|c| f32::from(pixel[c]) / 255.0));
        for (to, is) in pixel.iter_mut().zip(colour) {
            *to = (is * 255.0).round() as u8;
        }
    }
    Ok(out)
}

/// A colour of the screen, 0 to 1, as `picture` has it: what the renderer does
/// with one (`native_render::glamour::grade`), without its highlight shoulder.
pub fn graded(picture: &Picture, colour: [f32; 3]) -> [f32; 3] {
    let brighter = picture.stops.exp2().powf(1.0 / 2.2);
    let curved = colour.map(|v| {
        let v = (v * brighter).clamp(0.0, 1.0);
        mix(v, v * v * (3.0 - 2.0 * v), picture.contrast)
    });
    let grey = 0.2126 * curved[0] + 0.7152 * curved[1] + 0.0722 * curved[2];
    curved.map(|v| mix(grey, v, picture.colour).clamp(0.0, 1.0))
}

/// Rain as thin streaks, snow and ash as flecks, so much of them as falls.
fn falling(sky: &Sky, hour: f32, out: &mut [u8], width: usize, height: usize) {
    let falls = sky.falls(hour, 0.0);
    // The colour, how much of it shows, how long a streak is and how many
    // there are at most.
    let kinds = [
        (falls.rain, [168, 178, 190], 0.3, height / 9, 260),
        (falls.snow, [236, 240, 246], 0.8, 1, 420),
        (falls.ash, [70, 62, 56], 0.7, 1, 320),
    ];
    let mut seed = 0x2545_f491u32;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below.max(1)
    };
    for (much, colour, shows, long, most) in kinds {
        for _ in 0..(much * most as f32) as usize {
            let (x, y) = (next(width), next(height));
            for k in 0..long.max(1) {
                let (x, y) = (x + k / 4, y + k);
                if x >= width || y >= height {
                    break;
                }
                let at = 4 * (y * width + x);
                for c in 0..3 {
                    out[at + c] = mix(f32::from(out[at + c]), colour[c] as f32, shows) as u8;
                }
            }
        }
    }
}
