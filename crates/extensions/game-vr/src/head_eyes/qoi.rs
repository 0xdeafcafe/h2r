//! A QOI encoder (the "Quite OK Image" format, https://qoiformat.org/qoi-specification.pdf):
//! lossless RGBA, which the HUD layer's tiles go out in
//! ([`super::hud_tiles`]). The headset's decoder is
//! `quest/app/src/main/cpp/record.c` (`qoi_decode`).

const OP_INDEX: u8 = 0x00;
const OP_DIFF: u8 = 0x40;
const OP_LUMA: u8 = 0x80;
const OP_RUN: u8 = 0xc0;
const OP_RGB: u8 = 0xfe;
const OP_RGBA: u8 = 0xff;
const END: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];

fn hash([r, g, b, a]: [u8; 4]) -> usize {
    (usize::from(r) * 3 + usize::from(g) * 5 + usize::from(b) * 7 + usize::from(a) * 11) % 64
}

/// `rgba` (`width * height` pixels, four bytes each, rows from the top) as
/// a complete QOI file: 14-byte header (4 channels, colour space 0), the
/// chunks, the end marker.
pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), width as usize * height as usize * 4, "qoi: rows do not match the size");
    let mut out = Vec::with_capacity(14 + rgba.len() / 2 + END.len());
    out.extend_from_slice(b"qoif");
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&[4, 0]);
    let mut seen = [[0u8; 4]; 64];
    let mut prev = [0, 0, 0, 255];
    let mut run = 0u8;
    let pixels = rgba.len() / 4;
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        let px = [px[0], px[1], px[2], px[3]];
        if px == prev {
            run += 1;
            if run == 62 || i + 1 == pixels {
                out.push(OP_RUN | (run - 1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            out.push(OP_RUN | (run - 1));
            run = 0;
        }
        let at = hash(px);
        if seen[at] == px {
            out.push(OP_INDEX | at as u8);
        } else {
            seen[at] = px;
            if px[3] != prev[3] {
                out.push(OP_RGBA);
                out.extend_from_slice(&px);
            } else {
                let dr = px[0].wrapping_sub(prev[0]) as i8;
                let dg = px[1].wrapping_sub(prev[1]) as i8;
                let db = px[2].wrapping_sub(prev[2]) as i8;
                let (dr_dg, db_dg) = (dr.wrapping_sub(dg), db.wrapping_sub(dg));
                if (-2..2).contains(&dr) && (-2..2).contains(&dg) && (-2..2).contains(&db) {
                    out.push(OP_DIFF | ((dr + 2) as u8) << 4 | ((dg + 2) as u8) << 2 | (db + 2) as u8);
                } else if (-32..32).contains(&dg) && (-8..8).contains(&dr_dg) && (-8..8).contains(&db_dg) {
                    out.push(OP_LUMA | (dg + 32) as u8);
                    out.push(((dr_dg + 8) as u8) << 4 | (db_dg + 8) as u8);
                } else {
                    out.push(OP_RGB);
                    out.extend_from_slice(&px[..3]);
                }
            }
        }
        prev = px;
    }
    out.extend_from_slice(&END);
    out
}

/// A QOI file's RGBA rows and size; `None` for anything this module's
/// encoder would not have written. Used by the tests as the headset's
/// decoder.
#[cfg(test)]
pub fn decode(file: &[u8]) -> Option<((u32, u32), Vec<u8>)> {
    if file.get(..4)? != b"qoif" || file.get(12..14)? != [4, 0] {
        return None;
    }
    let width = u32::from_be_bytes(file[4..8].try_into().ok()?);
    let height = u32::from_be_bytes(file[8..12].try_into().ok()?);
    let total = width as usize * height as usize;
    let body = file.get(14..file.len().checked_sub(END.len())?)?;
    if file[file.len() - END.len()..] != END {
        return None;
    }
    let mut out = Vec::with_capacity(total * 4);
    let mut seen = [[0u8; 4]; 64];
    let mut px = [0, 0, 0, 255];
    let mut at = 0;
    while out.len() < total * 4 {
        let op = *body.get(at)?;
        at += 1;
        let mut run = 0;
        match op {
            OP_RGB => {
                px[..3].copy_from_slice(body.get(at..at + 3)?);
                at += 3;
            }
            OP_RGBA => {
                px.copy_from_slice(body.get(at..at + 4)?);
                at += 4;
            }
            _ => match op & 0xc0 {
                OP_INDEX => px = seen[usize::from(op)],
                OP_DIFF => {
                    px[0] = px[0].wrapping_add((op >> 4 & 3).wrapping_sub(2));
                    px[1] = px[1].wrapping_add((op >> 2 & 3).wrapping_sub(2));
                    px[2] = px[2].wrapping_add((op & 3).wrapping_sub(2));
                }
                OP_LUMA => {
                    let next = *body.get(at)?;
                    at += 1;
                    let dg = (op & 0x3f).wrapping_sub(32);
                    px[0] = px[0].wrapping_add(dg).wrapping_add((next >> 4).wrapping_sub(8));
                    px[1] = px[1].wrapping_add(dg);
                    px[2] = px[2].wrapping_add(dg).wrapping_add((next & 15).wrapping_sub(8));
                }
                _ => run = op & 0x3f,
            },
        }
        seen[hash(px)] = px;
        for _ in 0..=run {
            out.extend_from_slice(&px);
        }
    }
    (out.len() == total * 4 && at == body.len()).then_some(((width, height), out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let file = encode(width, height, rgba);
        let ((w, h), back) = decode(&file).expect("decodes");
        assert_eq!((w, h), (width, height));
        assert_eq!(back, rgba);
        file
    }

    /// Every chunk kind, in an order that exercises each: a run, an
    /// index hit, small and luma differences, alpha changes, plain RGB.
    #[test]
    fn a_tile_with_every_kind_of_chunk_round_trips() {
        let mut px: Vec<[u8; 4]> = vec![[0, 0, 0, 255]; 70]; // runs of 62 and 8
        px.extend([[10, 20, 30, 255], [11, 21, 29, 255], [40, 50, 60, 255], [10, 20, 30, 255]]);
        px.extend([[200, 10, 90, 255], [200, 10, 90, 128], [0, 0, 0, 0], [0, 0, 0, 0]]);
        let rgba: Vec<u8> = px.iter().flatten().copied().collect();
        round_trip(px.len() as u32, 1, &rgba);
    }

    #[test]
    fn a_blank_tile_is_a_few_runs_and_a_noisy_one_still_round_trips() {
        let blank = vec![0u8; 64 * 64 * 4];
        let file = round_trip(64, 64, &blank);
        assert!(file.len() < 14 + 70 + 8, "{} bytes", file.len());
        let mut x = 0x1234_5678u32;
        let noisy: Vec<u8> = (0..64 * 64 * 4)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 24) as u8
            })
            .collect();
        round_trip(64, 64, &noisy);
    }

    #[test]
    fn the_header_is_the_specs() {
        let file = encode(2, 1, &[1, 2, 3, 255, 1, 2, 3, 255]);
        assert_eq!(&file[..14], b"qoif\0\0\0\x02\0\0\0\x01\x04\0");
        assert_eq!(file[file.len() - 8..], END);
    }
}
