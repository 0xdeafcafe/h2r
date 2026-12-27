//! A stored picture recoloured where it is (docs/tools/workspace/level-colours.md):
//! block by block or pixel by pixel, in the format it has. How many sizes,
//! sides and slices it has, and how they are laid out, does not matter, and
//! no byte that is not a colour changes.
use bitmap_edit::{Known, Recolour};
use tags::PixelFormat;

/// Why a picture of `format` has no colours to change.
pub fn refusal(format: PixelFormat) -> Option<&'static str> {
    use PixelFormat as P;
    match format {
        P::Rgb565 | P::Argb1555 | P::Argb4444 | P::Xrgb8888 | P::Argb8888 | P::Dxt1 | P::Dxt3 | P::Dxt5 => None,
        P::A8 | P::Y8 | P::Ay8 | P::A8Y8 => Some("it is kept as greys alone"),
        P::P8Bump | P::P8 | P::V8U8 | P::G8B8 => Some("it holds directions, not colours"),
        P::ArgbF32 | P::RgbF32 | P::RgbF16 | P::Unknown(_) => Some("Studio does not write the way it is kept"),
    }
}

/// Recolours `stored`, bytes of a picture of `format` as the game keeps
/// them.
pub fn recolour(format: PixelFormat, stored: &mut [u8], how: &Recolour) -> Result<(), String> {
    use PixelFormat as P;
    if let Some(why) = refusal(format) {
        return Err(why.to_owned());
    }
    if how.is_nothing() {
        return Ok(());
    }
    let mut to = Known::new(how);
    match format {
        P::Dxt1 => stored.chunks_exact_mut(8).for_each(|b| block(&mut to, b, true)),
        P::Dxt3 | P::Dxt5 => stored.chunks_exact_mut(16).for_each(|b| block(&mut to, &mut b[8..], false)),
        P::Xrgb8888 | P::Argb8888 => {
            for px in stored.chunks_exact_mut(4) {
                let [r, g, b] = to.bytes([px[2], px[1], px[0]]);
                px[..3].copy_from_slice(&[b, g, r]);
            }
        }
        P::Argb1555 => words(stored, &mut to, [5, 5, 5]),
        P::Argb4444 => words(stored, &mut to, [4, 4, 4]),
        _ => words(stored, &mut to, [5, 6, 5]),
    }
    Ok(())
}

/// `v` of `bits` as a byte, as the console reads it.
fn wide(v: u16, bits: u16) -> u8 {
    let v = u32::from(v);
    let bits = u32::from(bits);
    ((v << (8 - bits)) | (v >> (2 * bits - 8))) as u8
}

fn narrow(v: u8, bits: u16) -> u16 {
    let most = (1u32 << bits) - 1;
    ((u32::from(v) * most + 127) / 255) as u16
}

fn unpack(w: u16, [r, g, b]: [u16; 3]) -> [u8; 3] {
    let part = |down: u16, bits: u16| wide((w >> down) & ((1 << bits) - 1), bits);
    [part(g + b, r), part(b, g), part(0, b)]
}

fn pack(c: [u8; 3], [r, g, b]: [u16; 3]) -> u16 {
    (narrow(c[0], r) << (g + b)) | (narrow(c[1], g) << b) | narrow(c[2], b)
}

/// Pixels of two bytes: red, green and blue of `bits` from the top down,
/// and above them what is not a colour.
fn words(stored: &mut [u8], to: &mut Known<'_>, bits: [u16; 3]) {
    let colours = u16::MAX >> (16 - (bits[0] + bits[1] + bits[2]));
    for px in stored.chunks_exact_mut(2) {
        let w = u16::from_le_bytes([px[0], px[1]]);
        let new = pack(to.bytes(unpack(w, bits)), bits);
        px.copy_from_slice(&((w & !colours) | new).to_le_bytes());
    }
}

const HIGH: [u16; 3] = [5, 6, 5];
/// The low bit of each pixel's number in a block.
const LOW: u32 = 0x5555_5555;

/// The colour half of a compressed block: two colours, and for each pixel
/// which of four between them it is. Those numbers stay, and the two
/// colours that come nearest to what the pixels should be are found.
///
/// `clears`: the order of the two says whether the fourth is clear.
fn block(to: &mut Known<'_>, b: &mut [u8], clears: bool) {
    let (c0, c1) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
    let mut which = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let four = !clears || c0 > c1;
    // How much of the first colour is in each, in sixths.
    let share: [u32; 4] = if four { [6, 0, 4, 2] } else { [6, 0, 3, 0] };
    let mut many = [0u32; 4];
    for px in 0..16 {
        many[(which >> (2 * px)) as usize & 3] += 1;
    }
    if !four {
        many[3] = 0;
    }
    let (p0, p1) = (unpack(c0, HIGH), unpack(c1, HIGH));
    let is = |k: usize| [0, 1, 2].map(|i| ((u32::from(p0[i]) * share[k] + u32::from(p1[i]) * (6 - share[k])) / 6) as u8);
    let used: Vec<(f32, f32, [f32; 3])> = (0..4)
        .filter(|k| many[*k] > 0)
        .map(|k| (share[k] as f32 / 6.0, many[k] as f32, to.bytes(is(k)).map(f32::from)))
        .collect();
    let Some(first) = used.first() else {
        return;
    };
    let (mut q0, mut q1) = if used.iter().all(|u| u.2 == first.2) {
        let q = pack(first.2.map(|v| v as u8), HIGH);
        (q, q)
    } else {
        nearest(&used, [p0, p1].map(|p| to.bytes(p)))
    };
    if clears && four {
        if q0 < q1 {
            std::mem::swap(&mut q0, &mut q1);
            which ^= LOW;
        } else if q0 == q1 {
            // Alike, the two mean the fourth is clear: none is that.
            which = 0;
        }
    } else if clears && q0 > q1 {
        std::mem::swap(&mut q0, &mut q1);
        // The third is halfway either way, and the fourth clear.
        which ^= !(which >> 1) & LOW;
    }
    b[..2].copy_from_slice(&q0.to_le_bytes());
    b[2..4].copy_from_slice(&q1.to_le_bytes());
    b[4..8].copy_from_slice(&which.to_le_bytes());
}

/// The two colours whose mixes come nearest to `used` (how much of the first,
/// for how many pixels, and the colour), or `ends` when those do better.
fn nearest(used: &[(f32, f32, [f32; 3])], ends: [[u8; 3]; 2]) -> (u16, u16) {
    let (mut aa, mut ab, mut bb) = (0.0f32, 0.0f32, 0.0f32);
    let (mut at, mut bt) = ([0.0f32; 3], [0.0f32; 3]);
    for (a, n, c) in used {
        let b = 1.0 - a;
        aa += n * a * a;
        ab += n * a * b;
        bb += n * b * b;
        for i in 0..3 {
            at[i] += n * a * c[i];
            bt[i] += n * b * c[i];
        }
    }
    let off = |q: [u16; 2]| {
        let [p0, p1] = q.map(|q| unpack(q, HIGH).map(f32::from));
        let each = used.iter().map(|(a, n, c)| {
            let far = |i: usize| (p0[i] * a + p1[i] * (1.0 - a) - c[i]).powi(2);
            n * (far(0) + far(1) + far(2))
        });
        each.sum::<f32>()
    };
    let plain = ends.map(|c| pack(c, HIGH));
    let det = aa * bb - ab * ab;
    if det <= 1e-4 {
        return (plain[0], plain[1]);
    }
    let end = |x: f32, y: f32, xt: [f32; 3], yt: [f32; 3]| [0, 1, 2].map(|i| ((x * xt[i] - y * yt[i]) / det).clamp(0.0, 255.0).round() as u8);
    let fitted = [end(bb, ab, at, bt), end(aa, ab, bt, at)].map(|c| pack(c, HIGH));
    let best = if off(fitted) <= off(plain) { fitted } else { plain };
    (best[0], best[1])
}

#[cfg(test)]
mod tests {
    use bitmap_edit::Tint;
    use gfx::dxt::{BcKind, decode_block};

    use super::*;

    fn night() -> Recolour {
        Recolour {
            hue: 25.0,
            light: -0.4,
            tint: Some(Tint { colour: [0.2, 0.6, 0.7], how_far: 0.5, keep_brightness: true }),
            ..Recolour::default()
        }
    }

    fn noise(len: usize) -> Vec<u8> {
        (0..len as u32).map(|i| (i.wrapping_mul(0x9e37_79b1) >> 13) as u8).collect()
    }

    #[test]
    fn a_recipe_of_nothing_changes_no_byte_of_any_format() {
        use PixelFormat as P;
        for format in [P::Rgb565, P::Argb1555, P::Argb4444, P::Xrgb8888, P::Argb8888, P::Dxt1, P::Dxt3, P::Dxt5] {
            let mut b = noise(4096);
            recolour(format, &mut b, &Recolour::default()).unwrap();
            assert_eq!(b, noise(4096));
        }
        for format in [P::Y8, P::A8, P::P8Bump, P::V8U8, P::RgbF16, P::Unknown(40)] {
            assert!(recolour(format, &mut [0; 16], &night()).is_err());
        }
    }

    #[test]
    fn a_plain_pixel_keeps_what_is_not_its_colour() {
        use PixelFormat as P;
        let how = night();
        let mut b = noise(4096);
        recolour(P::Argb8888, &mut b, &how).unwrap();
        for (was, is) in noise(4096).chunks_exact(4).zip(b.chunks_exact(4)) {
            assert_eq!(is[3], was[3]);
            let [r, g, bl] = how.bytes([was[2], was[1], was[0]]);
            assert_eq!(is[..3], [bl, g, r]);
        }
        for (format, top) in [(P::Argb1555, 0x8000u16), (P::Argb4444, 0xf000)] {
            let mut b = noise(4096);
            recolour(format, &mut b, &how).unwrap();
            for (was, is) in noise(4096).chunks_exact(2).zip(b.chunks_exact(2)) {
                assert_eq!(was[1] & (top >> 8) as u8, is[1] & (top >> 8) as u8);
            }
        }
    }

    #[test]
    fn two_bytes_go_out_and_back() {
        for bits in [[5, 6, 5], [5, 5, 5], [4, 4, 4]] {
            let all = 1u32 << (bits[0] + bits[1] + bits[2]);
            assert!((0..all).all(|w| pack(unpack(w as u16, bits), bits) == w as u16));
        }
    }

    /// Every block is as clear as it was, pixel for pixel, and near the
    /// colours the recipe gives the pixels it had.
    #[test]
    fn a_block_keeps_what_is_clear_and_comes_near_its_colours() {
        let how = night();
        for (format, kind, len) in [
            (PixelFormat::Dxt1, BcKind::Bc1, 8),
            (PixelFormat::Dxt3, BcKind::Bc2, 16),
            (PixelFormat::Dxt5, BcKind::Bc3, 16),
        ] {
            let was = noise(len * 400);
            let mut is = was.clone();
            recolour(format, &mut is, &how).unwrap();
            let (mut far, mut seen) = (0.0f64, 0.0f64);
            for (a, b) in was.chunks_exact(len).zip(is.chunks_exact(len)) {
                if len == 16 {
                    assert_eq!(a[..8], b[..8], "how clear it is stays to the byte");
                }
                for (p, q) in decode_block(kind, a).into_iter().zip(decode_block(kind, b)) {
                    assert_eq!(p[3], q[3], "{format:?}");
                    if p[3] > 0 {
                        let want = how.bytes([p[0], p[1], p[2]]);
                        far += (0..3).map(|i| f64::from(want[i].abs_diff(q[i]))).sum::<f64>() / 3.0;
                        seen += 1.0;
                    }
                }
            }
            assert!(far / seen < 12.0, "{format:?} is off by {}", far / seen);
        }
    }

    /// A gradient that turns light to dark turns a block's two colours
    /// round, and what was clear is still.
    #[test]
    fn a_block_whose_colours_change_places_reads_the_same() {
        let turned = Recolour {
            gradient: Some(bitmap_edit::Ramp { stops: vec![(0.0, [1.0; 3]), (1.0, [0.0; 3])], how_far: 1.0 }),
            ..Recolour::default()
        };
        // Light first: four colours. Dark first: three and a clear one.
        for ends in [[0xffff_u16, 0x0000], [0x0000, 0xffff]] {
            let mut b = [ends[0].to_le_bytes(), ends[1].to_le_bytes()].concat();
            b.extend([0b1110_0100; 4]);
            let was = decode_block(BcKind::Bc1, &b);
            recolour(PixelFormat::Dxt1, &mut b, &turned).unwrap();
            for (p, q) in was.into_iter().zip(decode_block(BcKind::Bc1, &b)) {
                assert_eq!(p[3], q[3]);
                if p[3] > 0 {
                    assert!((255 - p[0]).abs_diff(q[0]) < 90, "{p:?} {q:?}");
                }
            }
            let of = |px: [u8; 4]| px[0];
            let now = decode_block(BcKind::Bc1, &b);
            let first = usize::from(ends[0] == 0);
            assert!(of(now[first]) < 60 && of(now[1 - first]) > 195, "{now:?}");
        }
    }
}
