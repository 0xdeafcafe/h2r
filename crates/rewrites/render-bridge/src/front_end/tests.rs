use super::*;
use guest_layout::memory::FlatMemory;

fn mem() -> FlatMemory {
    FlatMemory::new(0, 0x0060_0000)
}

#[test]
fn colour_unpack_writes_alpha_first() {
    let mut m = mem();
    m.set_f32(0x0045_dbb4, 0.5).unwrap();
    colour_unpack(&mut m, 0x1000, 0x0408_1020).unwrap();
    assert_eq!(m.f32(0x1000).unwrap(), 2.0);
    assert_eq!(m.f32(0x1004).unwrap(), 4.0);
    assert_eq!(m.f32(0x1008).unwrap(), 8.0);
    assert_eq!(m.f32(0x100c).unwrap(), 16.0);
}

#[test]
fn the_none_format_has_no_bits() {
    assert_eq!(format_bits(&mem(), 0xffff).unwrap(), 0);
}

#[test]
fn sphere_contains_is_inclusive() {
    let mut m = mem();
    m.set_f32(0x10c, 3.0).unwrap();
    m.set_f32(0x114, 4.0).unwrap();
    assert!(sphere_contains(&m, 0x100, 0x10c, 5.0).unwrap());
    assert!(!sphere_contains(&m, 0x100, 0x10c, 4.9).unwrap());
}

#[test]
fn freeing_a_flare_clears_its_bit_and_words() {
    let mut m = mem();
    m.set_u32(FLARE_BITMAPS, 0xffff_ffff).unwrap();
    m.set_u32(FLARE_ENTRIES, 0x10).unwrap();
    flare_free(&mut m, 0).unwrap();
    assert_eq!(m.u32(FLARE_BITMAPS).unwrap(), 0xffff_fffe);
    assert_eq!(m.u32(FLARE_ENTRIES).unwrap(), 0);
    assert_eq!(m.u32(FLARE_ENTRIES + 4).unwrap(), 0xff80);
}
