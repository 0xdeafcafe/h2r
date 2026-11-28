use guest_layout::memory::FlatMemory;

use super::*;

const VIEW: u32 = 0x0057_0000;

fn set_f(m: &mut FlatMemory, at: u32, v: f32) {
    m.set_f32(at, v).unwrap();
}

/// A game view of kind 0 over 640 x 480, with the game's constants.
fn mem() -> FlatMemory {
    let mut m = FlatMemory::new(0x0001_0000, 0x0060_0000);
    for (at, v) in [(ONE, 1.0), (HALF, 0.5), (MINUS_HALF, -0.5), (SCALE, 1.0), (SCALE_MIN, 0.5), (Z_OFFSET, 0.25)] {
        set_f(&mut m, at, v);
    }
    for (at, v) in [(KIND2_EXTENT, 2.0), (ROW_SCALE, 1.0), (TRANSFORM_27, 3.0), (TRANSFORM_31, 4.0)] {
        set_f(&mut m, at, v);
    }
    set_f(&mut m, COLOUR_SCALE, 255.0);
    // The view: kind 0, a clear, the window, the matrices, the clear colour.
    m.set_u16(VIEW + 2, 0).unwrap();
    m.set_u16(VIEW + 8, 1).unwrap();
    for (off, v) in [(0x48, 0u16), (0x4a, 0), (0x4c, 480), (0x4e, 640)] {
        m.set_u16(VIEW + off, v).unwrap();
    }
    set_f(&mut m, VIEW + 0x5c, 2.0);
    for k in 1..=12 {
        set_f(&mut m, VIEW + 0x8c + 4 * k, k as f32);
    }
    for i in 0..16 {
        set_f(&mut m, VIEW + 0x8c + 0x78 + 4 * i, 0.5 * i as f32);
    }
    for (off, v) in [(0xc, 1.0), (0x10, 0.5), (0x14, 0.0)] {
        set_f(&mut m, VIEW + off, v);
    }
    m
}

/// The transform is `0x00012fa0`'s arithmetic: the rows, the view's
/// words, and the screen mapping of the window.
#[test]
fn the_transform_is_the_bodys_arithmetic() {
    let mut m = mem();
    set_f(&mut m, VIEW + 0x8c + 0x38, 11.0);
    let t = transform(&m, VIEW).unwrap();
    let f = |i: usize| f32::from_bits(t[i]);
    // Row 0: (a2 v3 + v1 a0 + a1 v2) s with a = 0, 0.5 * 4, 0.5 * 8, 0.5 * 12 and s = 1 / 2.
    assert_eq!(f(0), (4.0 * 3.0 + 1.0 * 0.0 + 2.0 * 2.0) * 0.5);
    assert_eq!(f(3), 6.0 * 0.5 + (4.0 * 12.0 + 11.0 * 2.0 + 0.0 * 10.0) * 0.5);
    assert_eq!((f(19), f(23), f(27), f(31)), (1.0, 0.5, 3.0, 4.0));
    assert_eq!(t[16], 11f32.to_bits(), "the matrix word at +0xc4");
    assert_eq!(f(32), 320.0, "width / 2");
    assert_eq!(f(35), 641.0 * 0.5 + 0.25);
    assert_eq!(f(37), -240.0, "height / -2");
    assert_eq!(f(39), 481.0 * 0.5 + 0.25);
    assert_eq!((f(40), f(41), f(42)), (320.0, -240.0, 1.0));
    assert_eq!((f(44), f(45)), (320.5, 240.5));
    assert_eq!((t[33], t[46], t[47]), (0, 0, 0));
}

/// View kind 2 maps a 2 x 2 square at the origin, with no scale or offset,
/// onto a 128 square viewport.
#[test]
fn view_kind_two_is_the_square() {
    let mut m = mem();
    m.set_u16(VIEW + 2, 2).unwrap();
    let t = transform(&m, VIEW).unwrap();
    assert_eq!(f32::from_bits(t[32]), 1.0);
    assert_eq!(f32::from_bits(t[35]), 1.5, "(2 + 1) / 2, no offset");
    assert_eq!(viewport(&m, VIEW, 0).unwrap(), [0, 0, 0x80, 0x80, 0, 1f32.to_bits()]);
}

/// `0x00131ed0` packs red, green and blue as bytes, each rounded to
/// nearest even.
#[test]
fn the_clear_colour_packs_as_the_guest_rounds() {
    let mut m = mem();
    for (off, v) in [(0, 1.0), (4, 0.5), (8, 2.0 / 255.0)] {
        set_f(&mut m, 0x0050_0000 + off, v);
    }
    assert_eq!(pack(&m, 0x0050_0000).unwrap(), 0x00ff_8002, "127.5 rounds to 128");
    set_f(&mut m, 0x0050_0000, 1.0e30);
    assert_eq!(pack(&m, 0x0050_0000).unwrap() >> 16, 0, "out of range: the indefinite's low byte");
}

/// The cache's surface for a target: its record's `+0x18` when it has a
/// texture, is not off and has a size.
#[test]
fn the_cached_target_needs_a_live_record() {
    let mut m = mem();
    let record = TARGET_CACHE + CACHED_TARGET * TARGET_RECORD;
    assert_eq!(cached(&m, CACHED_TARGET).unwrap(), 0, "no texture: no surface");
    m.set_u32(record + 0x88, 1).unwrap();
    m.set_i32(record + 0x78, 64).unwrap();
    assert_eq!(cached(&m, CACHED_TARGET).unwrap(), record + 0x18);
    m.set_u8(record + 0x95, 1).unwrap();
    assert_eq!(cached(&m, CACHED_TARGET).unwrap(), 0, "an off record: no surface");
}


/// The viewport takes the clamped scale off the screen target, and is the
/// 640 x 480 screen on it with the view's `+7`.
#[test]
fn the_viewport_scales_the_window() {
    let mut m = mem();
    m.set_u8(VIEW + 7, 1).unwrap();
    set_f(&mut m, SCALE, 0.75);
    assert_eq!(viewport(&m, VIEW, 0).unwrap(), [0, 0, 480, 360, 0, 1f32.to_bits()]);
    set_f(&mut m, SCALE, 0.1);
    assert_eq!(viewport(&m, VIEW, 0).unwrap()[2..4], [320, 240], "clamped at the floor");
    m.set_u16(VIEW + 0x4a, 3).unwrap();
    set_f(&mut m, SCALE, 0.75);
    assert_eq!(viewport(&m, VIEW, 0).unwrap()[..3], [2, 0, 477], "truncated: 2.25, 637 * 0.75");
    m.set_u32(SCREEN_B.0, 1).unwrap();
    assert_eq!(screen_target(&m).unwrap(), 0x12);
    assert_eq!(viewport(&m, VIEW, CACHED_TARGET).unwrap(), [0, 0, 640, 480, 0, 1f32.to_bits()], "the screen target");
    m.set_u8(VIEW + 7, 0).unwrap();
    assert_eq!(viewport(&m, VIEW, CACHED_TARGET).unwrap()[..4], [3, 0, 637, 480], "scale 1 on the screen target");
    m.set_u32(SCREEN_A.0, 1).unwrap();
    assert_eq!(screen_target(&m).unwrap(), 0x14);
}

/// The game view clears to the context's colour `+0xc` when its word
/// `+8` is set (`0x0001333a`), black while `0x004670cd` holds the colour
/// off, and not at all with the word clear.
#[test]
fn the_game_view_clears_to_the_context_colour() {
    let mut m = mem();
    m.set_u16(CONTEXT + 8, 2).unwrap();
    for (off, v) in [(0xc, 0.2), (0x10, 0.4), (0x14, 0.6)] {
        set_f(&mut m, CONTEXT + off, v);
    }
    let rgba = game_clear(&m).unwrap().unwrap();
    assert_eq!(
        rgba.map(|c| (c * 255.0).round() as u8),
        [51, 102, 153, 0],
        "RGB from the context, the packed word's alpha byte 0"
    );
    m.set_u8(CLEAR_BLACK, 1).unwrap();
    assert_eq!(game_clear(&m).unwrap(), Some([0.0; 4]), "held off: black");
    m.set_u16(CONTEXT + 8, 0).unwrap();
    assert_eq!(game_clear(&m).unwrap(), None, "no clear");
}
