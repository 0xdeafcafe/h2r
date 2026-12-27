//! The system's own picture of a device, by the code its maker has for the
//! model: `AppleTV14,1`. It is the system's to show and not ours to keep:
//! nothing that asks for one writes it to a file.

/// A picture: RGBA, tight, its colours not multiplied by its alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
}

/// The picture of the model `code`, `side` pixels square with nothing round
/// the device. `None` where the system has none, and for a model it does not
/// know. It is drawn when it is asked for: keep it for as long as the app
/// runs.
pub fn device_picture(code: &str, side: u32) -> Option<Rgba> {
    let known = !code.is_empty() && code.len() < 64 && code.bytes().all(|b| b.is_ascii_graphic());
    if !known || !(1..=1024).contains(&side) {
        return None;
    }
    crate::sys::device_picture(code, side)
}

/// Colours that were multiplied by their alpha, as they were before.
#[allow(dead_code)] // One platform has pictures to give.
pub(crate) fn straight(pixels: &mut [u8]) {
    for p in pixels.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = (u32::from(*c) * 255 / a).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_come_back_from_under_their_alpha() {
        let mut pixels = [64, 0, 128, 128, 9, 9, 9, 255, 0, 0, 0, 0];
        straight(&mut pixels);
        assert_eq!(pixels, [127, 0, 255, 128, 9, 9, 9, 255, 0, 0, 0, 0]);
    }

    /// A stand-in picture would be a lie: what is not known has none.
    #[test]
    fn a_model_nobody_makes_has_no_picture() {
        assert_eq!(device_picture("", 64), None);
        assert_eq!(device_picture("NoSuchDevice99,9", 64), None);
        assert_eq!(device_picture("AppleTV14,1", 0), None);
    }
}
