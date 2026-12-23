use super::*;
use guest_layout::memory::FlatMemory;

const TABLE: u32 = 0x0050_0000;
const TAG: u32 = 0x0050_1000;
const PATCH: u32 = 0x0050_2000;
const SEED: u32 = 0x0050_3000;
const CAMERA: u32 = 0x0050_4000;
const FOG_DATUM: u32 = 0xe1a3_0012;
const IDENTITY: [f32; 13] = [1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

fn put_basis(m: &mut FlatMemory, at: u32, basis: [f32; 13]) {
    for (i, w) in basis.into_iter().enumerate() {
        m.set_f32(at + 4 * i as u32, w).unwrap();
    }
}

/// A view setup with the fog at the origin: identity cameras, near 0 and
/// far 16, a 640 by 480 window, the clock at 2, a patch of 8 images and a
/// tag whose layers scroll over a period of 4 with no wind, rotation or
/// scroll gain and a placement scale of 0.
fn world() -> FlatMemory {
    let mut m = FlatMemory::new(0x0040_0000, 0x0012_0000);
    m.set_u32(global::DATUM, FOG_DATUM).unwrap();
    m.set_u32(global::TAG_TABLE, TABLE).unwrap();
    m.set_u32(TABLE + (0x12 << 4) + 8, TAG).unwrap();
    m.set_u32(TABLE + (0x13 << 4) + 8, PATCH).unwrap();
    m.set_u32(PATCH + 0x44, 8).unwrap();
    m.set_u8(TAG, 1).unwrap();
    m.set_u32(TAG + 0x18, 0x13).unwrap();
    for (o, v) in [(0x10, 1.0), (0x1c, 1.0), (0x20, 3.0), (0x24, 0.5), (0x28, 4.0)] {
        m.set_f32(TAG + o, v).unwrap();
    }
    m.write(global::TIME, &2.0f64.to_le_bytes()).unwrap();
    m.set_u32(global::SEED_POINTER, SEED).unwrap();
    m.set_u32(global::CAMERA_POINTER, CAMERA).unwrap();
    put_basis(&mut m, CAMERA, IDENTITY);
    put_basis(&mut m, global::CONTEXT_CAMERA, IDENTITY);
    m.set_f32(global::CONTEXT_FOV, std::f32::consts::FRAC_PI_2).unwrap();
    for (i, v) in [0u16, 0, 480, 640].into_iter().enumerate() {
        m.set_u16(global::CONTEXT_WINDOW + 2 * i as u32, v).unwrap();
    }
    m.set_f32(global::NEAR, 0.0).unwrap();
    m.set_f32(global::FAR, 16.0).unwrap();
    m
}

fn bits(v: [f32; 8]) -> [u32; 8] {
    v.map(f32::to_bits)
}

#[test]
fn an_unset_tag_changes_nothing() {
    let mut m = world();
    for datum in [0, u32::MAX] {
        m.set_u32(global::DATUM, datum).unwrap();
        let mut fog = FogLayers::default();
        update(&mut m, &mut fog).unwrap();
        assert_eq!(fog, FogLayers::default());
        assert_eq!(m.u32(SEED + 4).unwrap(), 0);
    }
}

/// The first call on a fresh slot, worked by hand.
///
/// Mix: `c = (cos(0) + 1) / 2 = 1`, so the aspect is the tag's `+0x1c`
/// (1) and the third factor `0.5 * 0 + 1 = 1`. The cameras are the
/// identity, so the delta is too: no scroll (the phase stays 0, no draw),
/// no rotation (cos 1, sin 0), and `p = q = 0` leave each layer's offsets
/// where the slot's first draws put them.
///
/// Layer images (`0x00028140`): `x = 8 * gain[n] + 2 / 4` with the gains
/// 0, 0.7135, 0.3422, 0.5798 gives 0.5, 6.208, 3.2376 and 5.1384: images
/// 0, 6, 3 and 5 of 8, fractions 0.5, 0.208, 0.2376 and 0.1384.
///
/// Layer `i` sits at `z = 4 i` of the 0..16 span: `u = i / 4`, `a = |2u - 1|`
/// = 1, 0.5, 0, 0.5, weight `(1 - a^3)^2` = 0, 0.765625, 1, 0.765625. Its
/// colour is `w * ((1 - f)^2, 2 f (1 - f), f^2)` for its fraction `f`, its
/// amount `u`. The matrix is `h = z / 16` times `(cos / 2, sin * ratio / 2,
/// 0, a, -sin / 2, cos * ratio / 2, 0, b)` with the window's ratio 0.75.
#[test]
fn the_first_update_of_a_still_camera_lays_the_layers_out() {
    let mut m = world();
    let mut fog = FogLayers::default();
    update(&mut m, &mut fog).unwrap();
    assert_eq!((fog.aspect, fog.third, fog.target_scale, fog.branch), (1.0, 1.0, 0.5, true));
    assert_eq!(fog.layers.map(|l| l.image), [0, 6, 3, 5]);
    assert_eq!(
        fog.layers.map(|l| l.fraction),
        [0.5, 0.208_000_18, 0.237_600_09, 0.138_400_08]
    );
    assert_eq!(fog.layers[0].colour, [0.0; 3]);
    assert_eq!(fog.layers[1].colour, [0.480_248_78, 0.252_252_16, 0.033_124_06]);
    assert_eq!(fog.layers[2].colour, [0.581_253_65, 0.362_292_56, 0.056_453_8]);
    assert_eq!(fog.layers[3].colour, [0.568_365_16, 0.182_594_67, 0.014_665_227]);
    assert_eq!(fog.layers.map(|l| l.amount), [0.0, 0.25, 0.5, 0.75]);
    // The slot's first draws, two steps each from seed 0, are the offsets.
    let offsets = [0x3e8e_a08f, 0x3f2a_f9ab, 0x3f1f_2e9f, 0x3f23_d9a4].map(f32::from_bits);
    for (n, layer) in fog.layers.iter().enumerate() {
        let (h, o) = ([0.0, 0.25, 0.5, 0.75][n], offsets[n]);
        assert_eq!(bits(layer.matrix), bits([h * 0.5, 0.0, 0.0, o, -0.0, h * 0.375, 0.0, o]), "layer {n}");
    }
    // Eight steps of the stream: only the render's `+4` word moved.
    assert_eq!(m.u32(SEED).unwrap(), 0);
    let mut seed = 0u32;
    for _ in 0..8 {
        seed = seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    }
    assert_eq!(m.u32(SEED + 4).unwrap(), seed);
    assert_eq!(fog.index, 0);
    assert!(fog.slots[0].made);
}

#[test]
fn the_next_frame_follows_a_new_patch_bitmap_and_its_live_image_count() {
    let mut m = world();
    let mut fog = FogLayers::default();
    update(&mut m, &mut fog).unwrap();
    assert_eq!(fog.layers.each_ref().map(|l| l.image), [0, 6, 3, 5]);

    let bitmap = 0xafff_8001;
    let data = 0x0050_5000;
    m.set_u32(TAG + 0x18, bitmap).unwrap();
    // Relocate the table, with a bitmap slot whose sign bit is set.
    let entries = 0x0040_0000;
    m.set_u32(global::TAG_TABLE, entries).unwrap();
    m.set_u32(entries + 0x12 * 16 + 8, TAG).unwrap();
    m.set_u32(entries + 0x8001 * 16 + 8, data).unwrap();
    m.set_i32(data + 0x44, 2).unwrap();
    m.set_f32(TAG + 0x28, 0.0).unwrap();
    update(&mut m, &mut fog).unwrap();
    assert_eq!(crate::fog_fans::layers_bitmap(&m, &fog).unwrap(), (bitmap, [0, 1, 0, 1]));
    m.set_i32(data + 0x44, 3).unwrap();
    update(&mut m, &mut fog).unwrap();
    assert_eq!(fog.layers.each_ref().map(|l| l.image), [0, 1, 2, 0]);
}

#[test]
fn the_same_inputs_give_the_same_layers() {
    let (mut a, mut b) = (world(), world());
    let (mut fa, mut fb) = (FogLayers::default(), FogLayers::default());
    for _ in 0..3 {
        update(&mut a, &mut fa).unwrap();
        update(&mut b, &mut fb).unwrap();
    }
    assert_eq!(fa, fb);
    assert_eq!(a.u32(SEED + 4).unwrap(), b.u32(SEED + 4).unwrap());
}

/// A camera that moves 4 up with a scroll gain of 1 over a quarter of the
/// span 4: the phase `0 - (1 / 4) * 4 = -1` wraps to 0 with the floor -1,
/// the shift advances to 1 and one new offset pair is drawn, for layer
/// `(1 + 3) & 3 = 0`. The slot is not rebuilt, so the first call's eight
/// draws are the only others.
#[test]
fn a_camera_that_moves_a_cell_scrolls_the_shift_and_redraws_one_pair() {
    let mut m = world();
    m.set_f32(TAG + 0xc, 1.0).unwrap();
    let mut fog = FogLayers::default();
    update(&mut m, &mut fog).unwrap();
    let before = (m.u32(SEED + 4).unwrap(), fog.slots[0].offsets);
    let mut moved = IDENTITY;
    moved[12] = 4.0;
    put_basis(&mut m, global::CONTEXT_CAMERA, moved);
    update(&mut m, &mut fog).unwrap();
    let slot = &fog.slots[0];
    assert_eq!((slot.shift, slot.phase), (1, 0.0));
    let seed = before.0.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    assert_eq!(m.u32(SEED + 4).unwrap(), seed);
    let r = (seed >> 16) as f32 * INV_RANGE;
    assert_eq!(slot.offsets[0], [r, r]);
    assert_eq!(slot.offsets[1..], before.1[1..]);
    assert_eq!(slot.camera, words(&m, global::CONTEXT_CAMERA).unwrap());
}

#[test]
fn a_context_flag_chooses_slot_4_for_the_wind_and_the_next_call() {
    let mut m = world();
    m.set_u8(global::CONTEXT + 7, 1).unwrap();
    let mut fog = FogLayers::default();
    update(&mut m, &mut fog).unwrap();
    // The slot the call worked in was the previous call's, slot 0.
    assert_eq!(fog.index, 4);
    assert!(fog.slots[0].made && !fog.slots[4].made);
    update(&mut m, &mut fog).unwrap();
    assert!(fog.slots[4].made);
}

#[test]
fn compose_applies_the_child_after_the_parent() {
    let mut parent = IDENTITY;
    parent[0] = 2.0;
    parent[10..].copy_from_slice(&[1.0, 2.0, 3.0]);
    let mut child = IDENTITY;
    child[10] = 1.0;
    let w = |b: [f32; 13]| b.map(f32::to_bits);
    let out = compose(&w(parent), &w(child)).map(f32::from_bits);
    // Scale 2 times 1; the point (1, 0, 0) scaled by 2 and moved by (1, 2, 3).
    assert_eq!(out, [2.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 3.0, 2.0, 3.0]);
}

#[test]
fn normalise_divides_by_the_length_unless_it_is_tiny() {
    let mut v = [3.0, 4.0];
    assert_eq!(normalise(&mut v), 5.0);
    assert_eq!(v, [0.6, 0.8]);
    let mut tiny = [1.0e-5, 0.0];
    assert_eq!(normalise(&mut tiny), 0.0);
    assert_eq!(tiny, [1.0e-5, 0.0]);
}

/// Wind magnitude 1, easing 1: the heading takes the target (0, 1), the
/// strength its goal 1, and two seconds make a step of (0, 2, 0). The
/// hold has not run out, so nothing is drawn.
#[test]
fn the_wind_steps_along_its_heading_without_drawing() {
    let mut m = world();
    m.set_f32(TAG + 0x30, 1.0).unwrap();
    m.set_f32(TAG + 0x3c, 1.0).unwrap();
    let mut slot = Slot { target: [0.0, 1.0], strength: 1.0, goal: 1.0, hold: 10.0, ..Slot::default() };
    let step = wind(&mut m, &mut slot, Fpch::at(TAG), 2.0).unwrap();
    assert_eq!(step, [0.0, 2.0, 0.0]);
    assert_eq!((slot.heading, slot.time), ([0.0, 1.0], 2.0));
    assert_eq!(m.u32(SEED + 4).unwrap(), 0);
    // Wind off (magnitude 0): the heading and strength stay.
    m.set_f32(TAG + 0x30, 0.0).unwrap();
    assert_eq!(wind(&mut m, &mut slot, Fpch::at(TAG), 3.0).unwrap(), [0.0, 1.0, 0.0]);
}

/// A hold that has run out rolls a new heading and a new hold: four draws
/// (the turn's power, its sign, the goal, the hold).
#[test]
fn the_wind_rolls_a_new_heading_when_its_hold_runs_out() {
    let mut m = world();
    for (o, v) in [(0x2c, 1.0), (0x30, 3.0), (0x34, 5.0), (0x38, 9.0), (0x3c, 0.5), (0x40, 0.0)] {
        m.set_f32(TAG + o, v).unwrap();
    }
    let mut slot = Slot { heading: [1.0, 0.0], target: [1.0, 0.0], hold: 1.0, ..Slot::default() };
    wind(&mut m, &mut slot, Fpch::at(TAG), 2.0).unwrap();
    let mut seed = 0u32;
    let mut next = || {
        seed = seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
        seed
    };
    let power = (f64::from(next() >> 16) * f64::from(INV_RANGE)).powf(1.0) as f32;
    let sign = if next() & 0x8000_0000 != 0 { -1.0 } else { 1.0 };
    let goal = ((f64::from(next() >> 16) * f64::from(INV_RANGE)) * 2.0 + 1.0) as f32;
    let hold = ((f64::from(next() >> 16) * f64::from(INV_RANGE)) * 4.0 + 5.0) as f32;
    assert_eq!(m.u32(SEED + 4).unwrap(), seed);
    assert_eq!((slot.goal, slot.hold, slot.rolled), (goal, hold, 2.0));
    // The heading (1, 0) turned by `sign * power` and made unit length.
    let turn = sign * power;
    let mut target = [1.0 * (1.0 - power) + turn * (0.0 - 0.0), 0.0 * (1.0 - power) + 1.0 * turn];
    normalise(&mut target);
    assert_eq!(slot.target, target);
}

#[test]
fn render_state_is_shared_through_the_process_copy() {
    let mut m = world();
    update_frame(&mut m).unwrap();
    assert_eq!(current().layers.map(|l| l.image), [0, 6, 3, 5]);
}
