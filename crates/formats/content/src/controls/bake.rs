//! Fit authored pointers to the desktop quad and the Quest's centred motif.
//! Studio and the game use the same test for ink outside the fixed quad.

use super::CursorSet;

const SIDE: u32 = 128;
// Source positions in 1/32 of an output pixel make every menu size exact.
const UNIT: u32 = 32;
const DESKTOP: u32 = 8;
const CENTRE: u32 = SIDE / 2;

struct Source {
    pixels: Vec<u8>,
    hot: [u32; 2],
}

impl Source {
    fn read(set: &CursorSet, pressed: bool) -> Result<Self, String> {
        let state = if pressed { "Pressed" } else { "Rest" };
        let hot = set.hot[usize::from(pressed && !set.same)];
        if hot.iter().any(|&v| v >= SIDE) {
            return Err(format!("Move the {state} hot spot inside the picture."));
        }
        let bytes = if pressed { &set.pressed } else { &set.rest };
        let unreadable = || format!("Choose a readable PNG for {state}.");
        // Check before allocating the expanded pixels of a package image.
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let info = decoder.read_header_info().map_err(|_| unreadable())?;
        if (info.width, info.height) != (SIDE, SIDE) {
            return Err(format!("Choose a 128 × 128 px PNG for {state}."));
        }
        let (_, _, pixels) = crate::map_list::decode_image(bytes).map_err(|_| unreadable())?;
        let mut low = [SIDE; 2];
        let mut high = [0; 2];
        for (i, p) in pixels.chunks_exact(4).enumerate() {
            if p[3] != 0 {
                let x = i as u32 % SIDE;
                let y = i as u32 / SIDE;
                low = [low[0].min(x), low[1].min(y)];
                high = [high[0].max(x + 1), high[1].max(y + 1)];
            }
        }
        if high[0] == 0 {
            return Err(format!("{state} is transparent. Choose a picture with visible pixels."));
        }
        if !(1..=UNIT).contains(&set.size) {
            return Err("Set Size between 1 and 32 px.".into());
        }
        // Outer edges, not pixel centres: partially clipped pixels matter too.
        for (axis, field, before, after) in [(0, "Across", "left", "right"), (1, "Down", "top", "bottom")] {
            let least = high[axis].saturating_sub((SIDE - DESKTOP) * UNIT / set.size);
            let most = low[axis] + DESKTOP * UNIT / set.size;
            let (edge, limit, value) = if hot[axis] < least {
                (after, "at least", least)
            } else if hot[axis] > most {
                (before, "at most", most)
            } else {
                continue;
            };
            return Err(format!(
                "{state} would clip on the {edge}. Set {field} to {limit} {value} px or reduce Size."
            ));
        }
        Ok(Self { pixels, hot })
    }

    /// Scatter the exact area of each source pixel into up to four neighbours.
    /// Accumulate premultiplied colours so transparent padding cannot tint an edge.
    fn render(&self, pin: u32, scale: u32) -> Vec<u8> {
        let mut sums = vec![[0u32; 4]; (SIDE * SIDE) as usize];
        for (n, p) in self.pixels.chunks_exact(4).enumerate() {
            if p[3] == 0 {
                continue;
            }
            // Source::read proved the desktop bounds. Half scale fits the
            // headset from any hot spot, including either edge.
            let x = pin * UNIT + n as u32 % SIDE * scale - self.hot[0] * scale;
            let y = pin * UNIT + n as u32 / SIDE * scale - self.hot[1] * scale;
            let dx = x / UNIT;
            let dy = y / UNIT;
            let w = scale.min(UNIT - x % UNIT);
            let h = scale.min(UNIT - y % UNIT);
            for (row, height) in [(dy, h), (dy + 1, scale - h)] {
                for (col, width) in [(dx, w), (dx + 1, scale - w)] {
                    let alpha = width * height * u32::from(p[3]);
                    if alpha == 0 {
                        continue;
                    }
                    let sum = &mut sums[(row * SIDE + col) as usize];
                    for c in 0..3 {
                        sum[c] += alpha * u32::from(p[c]);
                    }
                    sum[3] += alpha;
                }
            }
        }
        let mut out = vec![0; sums.len() * 4];
        for (dest, sum) in out.chunks_exact_mut(4).zip(sums) {
            let a = sum[3];
            if a != 0 {
                for c in 0..3 {
                    dest[c] = ((sum[c] + a / 2) / a) as u8;
                }
                dest[3] = ((a + UNIT * UNIT / 2) / (UNIT * UNIT)).max(1) as u8;
            }
        }
        out
    }
}

fn encode(pixels: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let error = |_| "Could not save the cursor picture.".to_owned();
    let mut writer = encoder.write_header().map_err(error)?;
    writer.write_image_data(pixels).map_err(error)?;
    writer.finish().map_err(error)?;
    Ok(out)
}

/// A refusal next to the hot spot, without needing to encode a preview.
pub fn check(set: &CursorSet, pressed: bool) -> Result<(), String> {
    Source::read(set, pressed).map(|_| ())
}

/// The desktop renderer takes straight RGBA at a fixed 128 × 128.
pub fn desktop_rgba(set: &CursorSet, pressed: bool) -> Result<Vec<u8>, String> {
    Ok(Source::read(set, pressed)?.render(DESKTOP, set.size))
}

/// Desktop PNG with the hot spot at (8, 8) and the authored size baked in.
pub fn bake(set: &CursorSet, pressed: bool) -> Result<Vec<u8>, String> {
    encode(&desktop_rgba(set, pressed)?)
}

/// Quest doubles the canvas around the hit. Keep the two states at one
/// scale so a smaller pressed picture stays smaller when the trigger moves.
pub fn headset_png(set: &CursorSet, pressed: bool) -> Result<Vec<u8>, String> {
    encode(&Source::read(set, pressed)?.render(CENTRE, UNIT / 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: usize, y: usize, side: usize) -> Vec<u8> {
        let mut pixels = vec![0; 128 * 128 * 4];
        for row in y..y + side {
            for col in x..x + side {
                let i = (row * 128 + col) * 4;
                pixels[i..i + 4].copy_from_slice(&[80, 90, 100, 255]);
            }
        }
        encode(&pixels).unwrap()
    }

    fn set() -> CursorSet {
        CursorSet {
            name: "Test".into(),
            rest: square(12, 16, 4),
            pressed: square(20, 32, 2),
            size: 16,
            hot: [[12, 16], [20, 32]],
            same: false,
            spartan: true,
            elite: false,
        }
    }

    fn rgba(bytes: &[u8]) -> Vec<u8> {
        let (w, h, pixels) = crate::map_list::decode_image(bytes).unwrap();
        assert_eq!((w, h), (128, 128));
        pixels
    }

    #[test]
    fn both_hot_spots_land_on_the_desktop_pin() {
        let mut set = set();
        assert_eq!(rgba(&bake(&set, false).unwrap()), rgba(&square(8, 8, 2)));
        assert_eq!(desktop_rgba(&set, true).unwrap(), rgba(&square(8, 8, 1)));
        set.same = true;
        assert_eq!(desktop_rgba(&set, true).unwrap(), rgba(&square(12, 16, 1)));
    }

    #[test]
    fn quest_centres_the_hot_spot_and_keeps_the_pressed_scale() {
        let mut set = set();
        set.size = 27;
        assert_eq!(rgba(&headset_png(&set, false).unwrap()), rgba(&square(64, 64, 2)));
        assert_eq!(rgba(&headset_png(&set, true).unwrap()), rgba(&square(64, 64, 1)));
    }

    #[test]
    fn clip_warning_names_the_state_edge_and_safe_limit() {
        let mut set = set();
        set.size = 32;
        set.pressed = square(0, 0, 1);
        set.hot[1] = [9, 8];
        let message = bake(&set, true).unwrap_err();
        assert!(message.contains("Pressed would clip on the left"));
        assert!(message.contains("Across to at most 8 px"));
        set.size = 28;
        check(&set, true).unwrap();
        set.size = 32;
        set.pressed = square(127, 127, 1);
        set.hot[1] = [8, 7];
        let message = check(&set, true).unwrap_err();
        assert!(message.contains("bottom"));
        assert!(message.contains("Down to at least 8 px"));
        set.hot[1] = [8, 8];
        check(&set, true).unwrap();
    }

    #[test]
    fn downsampling_preserves_colour_at_a_transparent_edge() {
        let mut set = set();
        set.rest = square(12, 16, 1);
        let pixels = desktop_rgba(&set, false).unwrap();
        let start = (8 * 128 + 8) * 4;
        assert_eq!(&pixels[start..start + 4], &[80, 90, 100, 64]);
    }

    #[test]
    fn unusable_art_and_out_of_range_values_are_refused() {
        let mut set = set();
        set.size = 0;
        assert!(check(&set, false).unwrap_err().contains("Size"));
        set.size = 1;
        set.rest = square(0, 0, 0);
        assert!(check(&set, false).unwrap_err().contains("transparent"));
        set.pressed.clear();
        assert!(check(&set, true).unwrap_err().contains("PNG"));
        set.hot[0] = [128, 8];
        assert!(check(&set, false).unwrap_err().contains("hot spot"));
    }
}
