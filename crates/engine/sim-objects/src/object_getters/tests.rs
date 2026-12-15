use super::*;
use guest_layout::FlatRam;

const BASE: u32 = 0x004e_0000;
const STACK: u32 = 0x0057_0800;
const MASK: u32 = 0x0057_0100;
const HEADER: u32 = 0x0057_0200;
const BODY: u32 = 0x0057_0400;

fn ram() -> FlatRam {
    FlatRam::new(BASE, 0x10_0000)
}

fn put(m: &mut FlatRam, at: u32, v: u32) {
    w32(m, at, v).unwrap();
}

fn words(m: &FlatRam) -> Vec<u32> {
    (0..8).map(|i| r32(m, MASK + 4 * i).unwrap()).collect()
}

/// The objects array at `HEADER`: element size 12, high-water 2, slot 1
/// with salt `0x8201`, type 3 and its body at `BODY`.
fn pool(m: &mut FlatRam) {
    put(m, guest_layout::global::OBJECTS.base, HEADER);
    put(m, HEADER + DatumArray::ELEMENT_SIZE.offset, 12);
    put(m, HEADER + DatumArray::HIGH_WATER.offset, 2);
    put(m, HEADER + DatumArray::DATA.offset, HEADER + 0x100);
    let slot1 = HEADER + 0x100 + 12;
    put(m, slot1, 0x0300_8201);
    put(m, slot1 + 8, BODY);
}

#[test]
fn a_trim_clears_the_words_past_the_count_and_masks_the_partial_word() {
    let mut m = ram();
    for i in 0..8 {
        put(&mut m, MASK + 4 * i, u32::MAX);
    }
    let s = TrimStack { esp: STACK, ebx: 0xb0b0, edi: 0xd1d1 };
    assert_eq!(mask_trim(&mut m, 36, MASK, s).unwrap(), 0xf);
    assert_eq!(words(&m), [u32::MAX, 0xf, 0, 0, 0, 0, 0, 0]);
    assert_eq!((r32(&m, STACK - 4).unwrap(), r32(&m, STACK - 8).unwrap()), (0xb0b0, 0xd1d1));
}

#[test]
fn a_full_trim_pushes_no_edi_and_ands_the_last_word_with_all_ones() {
    let mut m = ram();
    for i in 0..8 {
        put(&mut m, MASK + 4 * i, 0x1234_5678);
    }
    let s = TrimStack { esp: STACK, ebx: 0xb0b0, edi: 0xd1d1 };
    assert_eq!(mask_trim(&mut m, 256, MASK, s).unwrap(), u32::MAX);
    assert_eq!(words(&m), [0x1234_5678; 8]);
    assert_eq!(r32(&m, STACK - 8).unwrap(), 0, "edi is pushed only around the clear");
}

#[test]
fn a_set_sets_or_clears_one_bit_and_an_empty_test_reads_the_words() {
    let mut m = ram();
    put(&mut m, MASK + 0x1c, 0x0012_3400);
    mask_set(&mut m, MASK, 0x23, true).unwrap();
    assert_eq!(r32(&m, MASK).unwrap(), 8);
    assert_eq!(mask_empty(&m, MASK).unwrap(), 0x0012_3400);
    mask_set(&mut m, MASK, 3, false).unwrap();
    put(&mut m, MASK + 0x1c, 0);
    assert_eq!(mask_empty(&m, MASK).unwrap(), 1);
}

#[test]
fn an_invert_flips_the_words_and_keeps_the_last_word_a_byte() {
    let mut m = ram();
    mask_invert(&mut m, MASK).unwrap();
    assert_eq!(words(&m), [u32::MAX, u32::MAX, u32::MAX, u32::MAX, u32::MAX, u32::MAX, u32::MAX, 0xff]);
}

#[test]
fn an_animation_is_valid_when_none_of_its_three_fields_is_none() {
    let mut m = ram();
    put(&mut m, MASK + 0x68, 7);
    put(&mut m, MASK, 9);
    put(&mut m, MASK + 4, 0x0004_0000);
    assert!(animation_valid(&m, MASK).unwrap());
    put(&mut m, MASK + 4, 0xffff_0000);
    assert!(!animation_valid(&m, MASK).unwrap());
}

#[test]
fn the_body_getters_read_through_the_header_and_keep_the_upper_bytes() {
    let mut m = ram();
    pool(&mut m);
    let h = 0x8201_0001;
    put(&mut m, BODY + 0x114, 0x0040_0000);
    put(&mut m, STACK + 4, 3);
    assert_eq!(node_matrix(&m, h, STACK).unwrap(), BODY + 0x40 + 3 * 0x34);
    put(&mut m, BODY + 0x128, 0xffff_0000);
    assert_eq!(has_animation(&m, h).unwrap(), BODY & !0xff);
    put(&mut m, BODY + 0x128, 0x0001_0000);
    assert_eq!(has_animation(&m, h).unwrap(), (BODY & !0xff) | 1);
    assert_eq!(attached(&m, NONE, 0x1234_5678).unwrap(), 0x1234_5600);
    put(&mut m, BODY + 0xb0, 0x0100_0000);
    assert_eq!(attached(&m, h, 0x1234_5678).unwrap(), 0x1234_5601);
}

#[test]
fn a_typed_get_answers_the_body_of_a_live_handle_whose_type_bit_is_set() {
    let mut m = ram();
    pool(&mut m);
    let s = TypedStack { esp: STACK, esi: 0x3333, edi: 0x4444 };
    let get = |m: &mut FlatRam, h: u32, types: u32| {
        put(m, STACK + 4, types);
        get_typed(m, h, s).unwrap()
    };
    assert_eq!(get(&mut m, 0x8201_0001, 1 << 3), BODY);
    assert_eq!(get(&mut m, 0x8201_0001, !(1 << 3)), 0, "another type");
    assert_eq!(get(&mut m, NONE, u32::MAX), 0);
    assert_eq!(get(&mut m, 0x8201_0002, u32::MAX), 0, "past the high-water mark");
    assert_eq!(get(&mut m, 0x8200_0000, u32::MAX), 0, "a free slot");
    assert_eq!(get(&mut m, 0x8202_0001, u32::MAX), 0, "a stale salt");
    assert_eq!((r32(&m, STACK - 4).unwrap(), r32(&m, STACK - 8).unwrap()), (0x3333, 0x4444));
}
