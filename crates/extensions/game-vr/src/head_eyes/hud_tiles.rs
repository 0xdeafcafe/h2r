//! The HUD layer's pixels in the eye stream (docs/extensions/game/vr-head-look.md,
//! "HUD in the headset"): the mono 1280 x 960 HUD target of a layered frame
//! as lossless dirty tiles in a second SEI NAL of the frame's access unit,
//! beside the render record's. The reader is
//! `quest/app/src/main/cpp/record.c` (`hud_apply`; the layout is in
//! `record.h`, "the HUD layer"), pinned by the same bytes
//! (`the_headsets_fixture_is_this_encoder`).
//!
//! The NAL is an SEI (H.264 type 6, HEVC prefix SEI 39), payload type 5, [`UUID`] then, little-endian:
//!
//! | offset | field |
//! |---|---|
//! | 0 | flags u8: bit 0 [`FULL`] (the canvas is cleared first) |
//! | 1 | reserved u8 (0) |
//! | 2 | tile count u16 |
//! | 4 | per tile: x u16, y u16 (pixel origin in the canvas), len u32, then a QOI file ([`super::qoi`]) of `len` bytes, RGBA, colour premultiplied by alpha, sRGB bytes, at most 64 x 64 |
//!
//! A unit carries the tiles that changed since the last unit sent; a key
//! unit, and the first unit after frames with no HUD layer, carries every
//! tile that is not empty with [`FULL`] set, so a client that joins or
//! skips to a key is whole. A frame with no HUD layer carries no HUD SEI
//! (its record's HUD flag is clear and the headset hides the layer).

use super::qoi;
use crate::render_record::{Codec, nals};

/// The HUD target's size: the 640 x 480 canvas at 2x (`native_render::hud_layer::SIZE`).
pub const WIDTH: usize = 1280;
pub const HEIGHT: usize = 960;
/// A tile's edge: the canvas is 20 x 15 of them.
pub const TILE: usize = 64;

/// The SEI payload's 16-byte UUID: "h2recomp-hud", three zero bytes and a
/// version byte.
pub const UUID: [u8; 16] = *b"h2recomp-hud\0\0\0\x01";

/// The payload flags' bit 0: a full HUD, the canvas cleared first.
pub const FULL: u8 = 1;

/// The tiles a stream has sent, to diff the next frame's HUD against.
pub struct Tiles {
    /// The last HUD sent, as drawn (premultiplied RGBA8, [`WIDTH`] x
    /// [`HEIGHT`]); `None` before the first and after a frame with no HUD.
    sent: Option<Vec<u8>>,
}

impl Default for Tiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Tiles {
    pub const fn new() -> Self {
        Self { sent: None }
    }

    /// The stream had a frame with no HUD layer: the next layered unit
    /// carries the whole HUD.
    pub fn forget(&mut self) {
        self.sent = None;
    }

    /// The payload of a unit whose frame drew `hud` (the target as read
    /// back: premultiplied RGBA8 rows, [`WIDTH`] x [`HEIGHT`]); `key` for a
    /// key unit. `None` when nothing changed since the last unit.
    pub fn payload(&mut self, hud: Vec<u8>, key: bool) -> Option<Vec<u8>> {
        if hud.len() != WIDTH * HEIGHT * 4 {
            return None;
        }
        let full = key || self.sent.is_none();
        let mut tiles = Vec::new();
        for ty in 0..HEIGHT / TILE {
            for tx in 0..WIDTH / TILE {
                let send = match (&self.sent, full) {
                    (_, true) => !tile_is_empty(&hud, tx, ty),
                    (Some(sent), false) => !tile_matches(&hud, sent, tx, ty),
                    (None, false) => unreachable!("no HUD sent is a full one"),
                };
                if send {
                    let tile = read_tile(&hud, tx, ty);
                    tiles.push(((tx * TILE) as u16, (ty * TILE) as u16, qoi::encode(TILE as u32, TILE as u32, &tile)));
                }
            }
        }
        if tiles.is_empty() && !full {
            return None;
        }
        self.sent = Some(hud);
        Some(build(full, &tiles))
    }
}

/// The tile at column `tx`, row `ty` of `rows`, 64 rows of 64 pixels.
fn read_tile(rows: &[u8], tx: usize, ty: usize) -> Vec<u8> {
    let mut tile = Vec::with_capacity(TILE * TILE * 4);
    for y in ty * TILE..(ty + 1) * TILE {
        let at = (y * WIDTH + tx * TILE) * 4;
        tile.extend_from_slice(&rows[at..at + TILE * 4]);
    }
    tile
}

/// Compare corresponding tile rows without copying either tile.
fn tile_matches(a: &[u8], b: &[u8], tx: usize, ty: usize) -> bool {
    (ty * TILE..(ty + 1) * TILE).all(|y| {
        let at = (y * WIDTH + tx * TILE) * 4;
        a[at..at + TILE * 4] == b[at..at + TILE * 4]
    })
}

/// Whether every byte in a tile is transparent black, without collecting it.
fn tile_is_empty(rows: &[u8], tx: usize, ty: usize) -> bool {
    (ty * TILE..(ty + 1) * TILE).all(|y| {
        let at = (y * WIDTH + tx * TILE) * 4;
        rows[at..at + TILE * 4].iter().all(|&b| b == 0)
    })
}

/// The SEI payload after the UUID for `tiles` (origin x, origin y, QOI file).
pub fn build(full: bool, tiles: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![if full { FULL } else { 0 }, 0];
    out.extend_from_slice(&(tiles.len() as u16).to_le_bytes());
    for (x, y, file) in tiles {
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
        out.extend_from_slice(&(file.len() as u32).to_le_bytes());
        out.extend_from_slice(file);
    }
    out
}

/// The tiles in a payload: the full flag and each tile's origin and QOI file.
pub fn parse(payload: &[u8]) -> Option<(bool, Vec<(u16, u16, &[u8])>)> {
    let (&flags, rest) = payload.split_first()?;
    let count = usize::from(u16::from_le_bytes(rest.get(1..3)?.try_into().ok()?));
    let mut at = 3;
    let mut tiles = Vec::with_capacity(count);
    for _ in 0..count {
        let head = rest.get(at..at + 8)?;
        let x = u16::from_le_bytes([head[0], head[1]]);
        let y = u16::from_le_bytes([head[2], head[3]]);
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        tiles.push((x, y, rest.get(at + 8..at + 8 + len)?));
        at += 8 + len;
    }
    (at == rest.len()).then_some((flags & FULL != 0, tiles))
}

/// `payload` as one SEI NAL behind a long start code: the codec's SEI header, payload
/// type 5, payload size, [`UUID`], the payload, the RBSP stop bit, with
/// emulation prevention applied after the header.
pub fn encode_sei(payload: &[u8], codec: Codec) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(payload.len() + 32);
    rbsp.push(5);
    let mut left = UUID.len() + payload.len();
    while left >= 255 {
        rbsp.push(255);
        left -= 255;
    }
    rbsp.push(left as u8);
    rbsp.extend_from_slice(&UUID);
    rbsp.extend_from_slice(payload);
    rbsp.push(0x80);
    let mut out = vec![0, 0, 0, 1];
    out.extend_from_slice(codec.sei_header());
    let mut zeros = 0;
    for b in rbsp {
        if zeros >= 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        out.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    out
}

/// The access unit with the HUD SEI inserted ahead of its first slice (a
/// slice NAL), as the render record's is.
pub fn insert_sei(au: &[u8], payload: &[u8], codec: Codec) -> Vec<u8> {
    let at = nals(au)
        .into_iter()
        .find(|&(_, header, end)| header < end && codec.is_slice(codec.nal_type(au[header])))
        .map_or(au.len(), |(begin, _, _)| begin);
    let sei = encode_sei(payload, codec);
    let mut out = Vec::with_capacity(au.len() + sei.len());
    out.extend_from_slice(&au[..at]);
    out.extend_from_slice(&sei);
    out.extend_from_slice(&au[at..]);
    out
}

/// The HUD payload in an access unit's SEI NAL, un-emulated; `None` when
/// the unit has none.
pub fn parse_sei(au: &[u8], codec: Codec) -> Option<Vec<u8>> {
    for (_, header, end) in nals(au) {
        if header + codec.header_len() > end || !codec.is_sei(codec.nal_type(au[header])) {
            continue;
        }
        let mut rbsp = Vec::with_capacity(end - header);
        let mut zeros = 0;
        for &b in &au[header + codec.header_len()..end] {
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            rbsp.push(b);
        }
        let mut at = 0;
        while at + 2 <= rbsp.len() {
            let kind = rbsp[at];
            at += 1;
            let mut size = 0usize;
            while *rbsp.get(at)? == 255 {
                size += 255;
                at += 1;
            }
            size += *rbsp.get(at)? as usize;
            at += 1;
            let body = rbsp.get(at..at + size)?;
            if kind == 5 && body.len() >= UUID.len() && body[..16] == UUID {
                return Some(body[16..].to_vec());
            }
            at += size;
        }
    }
    None
}

/// Whether an access unit is a key unit: it carries an IDR slice.
pub fn is_key(au: &[u8], codec: Codec) -> bool {
    nals(au).into_iter().any(|(_, header, end)| header < end && codec.is_idr(codec.nal_type(au[header])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A HUD of transparent black with the given `(x, y, premultiplied pixel)`.
    fn hud(pixels: &[(usize, usize, [u8; 4])]) -> Vec<u8> {
        let mut rows = vec![0u8; WIDTH * HEIGHT * 4];
        for &(x, y, px) in pixels {
            let at = (y * WIDTH + x) * 4;
            rows[at..at + 4].copy_from_slice(&px);
        }
        rows
    }

    fn origins(payload: &[u8]) -> Vec<(u16, u16)> {
        parse(payload).expect("parses").1.iter().map(|&(x, y, _)| (x, y)).collect()
    }

    #[test]
    fn a_delta_carries_only_the_tiles_that_changed() {
        let mut tiles = Tiles::default();
        let first = hud(&[(70, 130, [255, 0, 0, 255]), (1279, 959, [0, 128, 0, 255])]);
        let identical = first.clone();
        let first_pixels = first.as_ptr();
        let full = tiles.payload(first, false).expect("the first is whole");
        assert!(parse(&full).unwrap().0, "the first unit is a full one");
        assert_eq!(origins(&full), [(64, 128), (1216, 896)]);
        // Nothing changed: nothing to send.
        assert_eq!(tiles.payload(identical, false), None);
        assert_eq!(tiles.sent.as_ref().unwrap().as_ptr(), first_pixels);
        // One tile changed, one went empty.
        let second = hud(&[(70, 130, [255, 0, 0, 255]), (70, 131, [9, 9, 9, 9])]);
        let delta = tiles.payload(second, false).expect("a change");
        let (is_full, sent) = parse(&delta).unwrap();
        assert!(!is_full);
        assert_eq!(sent.iter().map(|&(x, y, _)| (x, y)).collect::<Vec<_>>(), [(64, 128), (1216, 896)]);
        // The emptied tile is sent as transparent so the headset clears it.
        let (_, rows) = qoi::decode(sent[1].2).unwrap();
        assert!(rows.iter().all(|&b| b == 0));
    }

    #[test]
    fn a_key_unit_carries_every_tile_that_is_not_empty() {
        let mut tiles = Tiles::default();
        let screen = hud(&[(0, 0, [1, 2, 3, 255]), (640, 480, [0, 0, 0, 40])]);
        tiles.payload(screen.clone(), false).unwrap();
        // Unchanged, but a key unit repeats the whole HUD.
        let key = tiles.payload(screen, true).expect("a key is whole");
        let (full, sent) = parse(&key).unwrap();
        assert!(full);
        assert_eq!(sent.iter().map(|&(x, y, _)| (x, y)).collect::<Vec<_>>(), [(0, 0), (640, 448)]);
        // A key over an empty HUD is a clear: full, no tiles.
        let blank = tiles.payload(hud(&[]), true).unwrap();
        assert_eq!(parse(&blank), Some((true, vec![])));
    }

    #[test]
    fn a_frame_with_no_layer_makes_the_next_unit_whole() {
        let mut tiles = Tiles::default();
        let screen = hud(&[(5, 5, [200, 200, 200, 255])]);
        tiles.payload(screen.clone(), false).unwrap();
        tiles.forget();
        let again = tiles.payload(screen, false).expect("whole again");
        assert!(parse(&again).unwrap().0);
    }

    #[test]
    fn a_tile_keeps_the_targets_premultiplied_pixels_in_a_qoi_file() {
        let mut tiles = Tiles::default();
        // Half-alpha white (premultiplied) and added light (colour, no alpha)
        // go through as drawn: the headset's compositor adds the second.
        let payload = tiles.payload(hud(&[(2, 3, [128, 128, 128, 128]), (4, 3, [0, 90, 200, 0])]), true).unwrap();
        let (_, sent) = parse(&payload).unwrap();
        let ((w, h), rows) = qoi::decode(sent[0].2).unwrap();
        assert_eq!((w, h), (64, 64));
        let at = (3 * 64 + 2) * 4;
        assert_eq!(rows[at..at + 4], [128, 128, 128, 128]);
        assert_eq!(rows[at + 8..at + 12], [0, 90, 200, 0]);
        assert_eq!(rows[..4], [0, 0, 0, 0]);
    }

    #[test]
    fn the_sei_round_trips_and_goes_ahead_of_the_slice() {
        let mut tiles = Tiles::default();
        let payload = tiles.payload(hud(&[(1, 1, [0, 0, 0, 7]), (900, 700, [1, 2, 3, 255])]), true).unwrap();
        // The NAL's own bytes never form a start code.
        for codec in [Codec::H264, Codec::Hevc] {
            let nal = encode_sei(&payload, codec);
            assert!(!nal[4 + codec.header_len()..].windows(3).any(|w| w == [0, 0, 0] || w == [0, 0, 1] || w == [0, 0, 2]));
            assert_eq!(parse_sei(&nal, codec), Some(payload.clone()));
            for key in [true, false] {
                let au = crate::render_record::tests::unit(codec, key);
                let out = insert_sei(&au, &payload, codec);
                assert_eq!(parse_sei(&out, codec), Some(payload.clone()));
                assert_eq!(is_key(&out, codec), key);
                let want: &[u8] = match (codec, key) {
                    (Codec::H264, true) => &[9, 7, 8, 6, 5],
                    (Codec::H264, false) => &[9, 6, 1],
                    (Codec::Hevc, true) => &[35, 32, 33, 34, 39, 19],
                    (Codec::Hevc, false) => &[35, 39, 1],
                };
                assert_eq!(crate::render_record::tests::kinds(&out, codec), want, "{codec:?}");
            }
            assert_eq!(parse_sei(&[0, 0, 0, 1, 9, 0xf0], codec), None);
        }
    }

    /// The bytes `record_test dump` prints (quest/test/record_test.c, built
    /// by `cc -I quest/app/src/main/cpp quest/app/src/main/cpp/record.c
    /// quest/test/record_test.c -lm`): the headset's own builder's key
    /// unit SEI, two 4x2 tiles whose QOI files are all RGBA chunks. This
    /// encoder's wire layout, framing and escaping make the same bytes.
    const HEADSET_KEY: &str = "000000014e0105a068327265636f6d702d687564000003000101000200400080003e00000300716f6966000003000400000300020400ffff0000ffff80808080ff0000030000ff005ac800ff00000300ffff00000300ffff00000300ffff00000300ff0000030000030000030001fc04be033e00000300716f6966000003000400000300020400ff00ff00ffff00ff00ffff00ff00ffff00ff00ffff00ff00ffff00ff00ffff00ff00ffff00ff00ff000003000003000003000180";

    /// quest/test/record_test.c's `qoi_file`: every pixel an RGBA chunk.
    fn all_rgba_chunks(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = b"qoif".to_vec();
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[4, 0]);
        for px in rgba.chunks_exact(4) {
            out.push(0xff);
            out.extend_from_slice(px);
        }
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        out
    }

    #[test]
    fn the_headsets_fixture_is_this_encoder() {
        // Tile 0: opaque red, half-alpha white (premultiplied), clear, added
        // light (colour, no alpha), then opaque black;
        // tile 1: opaque green.
        let mut t0 = [0u8; 32];
        for i in 0..8 {
            t0[4 * i + 3] = 255;
        }
        t0[..3].copy_from_slice(&[255, 0, 0]);
        t0[4..8].copy_from_slice(&[128, 128, 128, 128]);
        t0[8..12].copy_from_slice(&[0, 0, 0, 0]);
        t0[12..16].copy_from_slice(&[0, 90, 200, 0]);
        let t1: Vec<u8> = (0..8).flat_map(|_| [0, 255, 0, 255]).collect();
        let payload = build(
            true,
            &[(64, 128, all_rgba_chunks(4, 2, &t0)), (1276, 958, all_rgba_chunks(4, 2, &t1))],
        );
        let hex: String = encode_sei(&payload, Codec::Hevc).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, HEADSET_KEY);
    }
}
