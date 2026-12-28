//! A picture as it is shown flat under what lies on it: solid, as what a
//! game's picture keeps in its alpha is how much it shines and not what is
//! cut out of it, and brighter where it is a dark one
//! (docs/apps/studio/design/model.md, "Wrap"). Nothing here is saved.

use crate::app::map_pack::Picture;

/// How much brighter a picture can be shown.
pub const MOST: f32 = 4.0;
/// Half way from black to white, as a picture has it.
const MIDDLE: f32 = 128.0;

/// How bright a pixel looks, 0 to 255.
fn looks(p: &[u8]) -> usize {
    (usize::from(p[0]) * 54 + usize::from(p[1]) * 183 + usize::from(p[2]) * 19) / 256
}

/// How much brighter `picture` starts, by tenths: half the way, as the eye has
/// it, to where the middle one of its pixels is mid grey. All the way turns
/// what is pale on a dark picture white. A bright one stays as it is.
pub fn usual(picture: &Picture) -> f32 {
    let mut counts = [0usize; 256];
    for p in picture.rgba.chunks_exact(4) {
        counts[looks(p).min(255)] += 1;
    }
    let half = picture.rgba.len() / 4 / 2;
    let mut sum = 0;
    let middle = counts.iter().position(|n| {
        sum += n;
        sum > half
    });
    let by = (MIDDLE / middle.unwrap_or(255).max(1) as f32).sqrt();
    ((by * 10.0).round() / 10.0).clamp(1.0, MOST)
}

/// `picture` solid, and `by` times as bright.
pub fn shown(picture: &Picture, by: f32) -> Picture {
    let by = if by.is_finite() { by.clamp(1.0, MOST) } else { 1.0 };
    let to: Vec<u8> = (0..256).map(|v| (v as f32 * by).round().min(255.0) as u8).collect();
    let rgba = picture.rgba.chunks_exact(4).flat_map(|p| [to[usize::from(p[0])], to[usize::from(p[1])], to[usize::from(p[2])], 255]).collect();
    Picture { width: picture.width, height: picture.height, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(of: &[u8]) -> Picture {
        Picture { width: of.len() as u32, height: 1, rgba: of.iter().flat_map(|v| [*v, *v, *v, 0]).collect() }
    }

    #[test]
    fn a_dark_picture_starts_half_way_to_mid_grey() {
        assert_eq!(usual(&grey(&[4, 32, 250])), 2.0);
        assert_eq!(usual(&grey(&[4, 88, 150])), 1.2);
        assert_eq!(usual(&grey(&[0, 2, 9])), MOST, "no more than that");
        assert_eq!(usual(&grey(&[200, 210, 220])), 1.0, "a bright one is not made darker");
        assert_eq!(usual(&grey(&[])), 1.0);
    }

    #[test]
    fn it_is_shown_solid() {
        let made = shown(&grey(&[10, 200]), 2.0);
        assert_eq!(made.rgba, [20, 20, 20, 255, 255, 255, 255, 255]);
        assert_eq!(shown(&grey(&[10]), f32::NAN).rgba, [10, 10, 10, 255]);
    }
}
