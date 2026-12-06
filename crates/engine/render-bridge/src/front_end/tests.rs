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

/// The chain's entries are listed once, and none is a function Rust calls
/// into: a declared-replaced body that a Rust call reached would stop.
#[test]
fn the_scene_chain_is_declared_once_and_called_by_no_rust() {
    let mut seen = std::collections::BTreeSet::new();
    let calls: Vec<u32> = crate::GUEST_CALL_LISTS.iter().flat_map(|(_, list)| list.iter().copied()).collect();
    for &(addr, name) in SCENE_CHAIN {
        assert!(seen.insert(addr), "{name} is listed twice");
        assert!(!calls.contains(&addr), "{name} is a declared guest call");
    }
}

/// The residual D3D sites of a view all lie inside the declared chain's
/// functions: the five base target selections and the clear in
/// `render_scene_passes`, the alternate view's three sites in its body.
#[test]
fn every_residual_view_site_lies_in_a_declared_function() {
    let scene = 0x0002_bcd0..0x0002_c336;
    for site in [0x0002_bde2, 0x0002_be83, 0x0002_bf0e, 0x0002_bf7f, 0x0002_bfe3, 0x0002_be01] {
        assert!(scene.contains(&site), "{site:#x}");
    }
    let alternate = 0x0002_c790..0x0002_c8a0;
    for site in [0x0002_c863, 0x0002_c884, 0x0002_c889] {
        assert!(alternate.contains(&site), "{site:#x}");
    }
    for entry in [0x0002_bcd0, 0x0002_c790] {
        assert!(SCENE_CHAIN.iter().any(|&(addr, _)| addr == entry), "{entry:#x}");
    }
}
