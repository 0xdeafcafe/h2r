//! The hand-ported builtins that branch, store or answer from the leaf
//! (`natives::hand_calls`): each test names the call the disassembly makes
//! and the branches that skip it.
use super::*;
use crate::natives::sound::{Place, SoundCall, SoundThen};

/// The calls the body recorded.
fn calls(m: &Mock) -> &[SoundCall] {
    &m.sound_calls
}

/// The one call the body at `evaluate` asks for over `args`.
fn one(evaluate: u32, args: &[u32]) -> SoundCall {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, evaluate, args), 0, "the value comes from the driver");
    assert_eq!(m.sound_calls.len(), 1, "{evaluate:#x} makes one call");
    m.sound_calls.remove(0)
}

fn none_made(evaluate: u32, args: &[u32]) {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, evaluate, args), 0);
    assert!(m.sound_calls.is_empty(), "{evaluate:#x} makes no call");
}

#[test]
fn effect_new_takes_the_short_in_ax_and_the_long_in_edx() {
    let c = one(0x002a_1120, &[0x1234_5678, 0xffff_8002]);
    assert_eq!((c.entry, c.eax, c.edx, c.stack.len()), (0x2a05f0, 0x8002, 0x1234_5678, 0));
}

#[test]
fn objects_detach_needs_both_and_the_childs_parent() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_1cc0, &[NONE, 5]);
    call(&mut m, 0x002a_1cc0, &[6, NONE]);
    // The mock's parent of an object is the object plus one.
    call(&mut m, 0x002a_1cc0, &[9, 5]);
    assert!(calls(&m).is_empty(), "a none handle or another parent skips");
    call(&mut m, 0x002a_1cc0, &[6, 5]);
    assert_eq!((calls(&m)[0].entry, calls(&m)[0].ebx), (0xb9a90, 5));
}

#[test]
fn damage_section_and_the_register_calls() {
    let c = one(0x002a_1f40, &[1, 2, 3]);
    assert_eq!((c.entry, c.eax, c.ebx, c.stack), (0xd8a40, 2, 1, vec![3]));
    let c = one(0x002a_5080, &[7, 8]);
    assert_eq!((c.entry, c.eax, c.ebx), (0x2735c0, 8, 7));
}

#[test]
fn the_distance_to_a_flag_answers_the_leafs_real() {
    let c = one(0x002a_2870, &[11, 0xabcd_0003]);
    assert_eq!((c.entry, c.eax, c.ecx, c.then), (0x29fc00, 3, Some(11), SoundThen::Xmm0));
}

#[test]
fn the_kills_set_their_bit_before_the_wake() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_3320, &[NONE]);
    call(&mut m, 0x002a_3390, &[NONE]);
    assert!(calls(&m).is_empty() && m.body.is_empty(), "a none unit is skipped");
    // The flag byte `+0x10a` is bits 16..24 of the word at `+0x108`.
    m.body.insert((5, 0x108), 0x0001_0000);
    call(&mut m, 0x002a_3320, &[5]);
    assert_eq!(m.body[&(5, 0x108)], 0x0021_0000);
    call(&mut m, 0x002a_3390, &[5]);
    assert_eq!(m.body[&(5, 0x108)], 0x0061_0000);
    assert!(calls(&m).iter().all(|c| (c.entry, c.eax, c.then) == (0xb7360, 5, SoundThen::Void)));
    assert_eq!(calls(&m).len(), 2);
}

#[test]
fn the_custom_animation_time_answers_frames_from_the_leafs_seconds() {
    let c = one(0x002a_3450, &[6]);
    assert_eq!((c.entry, c.eax, c.then), (0x11b6b0, 6, SoundThen::AnimationFrames));
}

#[test]
fn the_animation_at_a_frame_puts_the_boolean_over_the_graphs_low_byte() {
    // (unit, graph, name, boolean, frame)
    let c = one(0x002a_3740, &[0xe000_0001, 0x1234_5678, 0x0400_0010, 0x0101, 0x7_0020]);
    assert_eq!((c.entry, c.edx, c.ecx), (0x11b4a0, 0xe000_0001, Some(0x0400_0010)));
    assert_eq!(c.eax, 0x1234_5601, "mov al over the graph in eax");
    assert_eq!(c.stack, [0x1234_5678, 0x20], "the graph, then the frame word");
    assert_eq!(c.then, SoundThen::EaxMask { mask: 0xff });
}

#[test]
fn maximum_vitality_hands_the_leaf_two_locals_unless_the_unit_is_flagged() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_3f60, &[NONE, 1, 2]);
    assert!(calls(&m).is_empty());
    m.body.insert((5, 0x108), 0x0004_0000);
    call(&mut m, 0x002a_3f60, &[5, 1, 2]);
    assert!(calls(&m).is_empty(), "bit 2 of the flag byte skips");
    m.body.insert((5, 0x108), 0x0003_0000);
    call(&mut m, 0x002a_3f60, &[5, 10, 20]);
    let c = &calls(&m)[0];
    assert_eq!((c.entry, c.ecx), (0xd5c90, Some(5)));
    assert_eq!(c.locals, [20, 10], "the third cell first, as the evaluator spills them");
    assert_eq!(c.refs, [(Place::Ebx, 0), (Place::Edi, 1)]);
}

#[test]
fn migrate_skips_a_second_cell_with_a_top_bit() {
    none_made(0x002a_54a0, &[3, 0x4000_0001]);
    none_made(0x002a_54a0, &[3, 0x8000_0001]);
    let c = one(0x002a_54a0, &[3, 0x0007_0002]);
    assert_eq!((c.entry, c.eax, c.ecx, c.stack), (0x274140, 3, Some(2), vec![2]));
}

#[test]
fn the_ai_calls_load_their_registers() {
    let c = one(0x002a_5cf0, &[1, 2]);
    assert_eq!((c.entry, c.eax, c.ecx, c.then), (0x275d10, 2, Some(1), SoundThen::EaxMask { mask: 0xff }));
    let c = one(0x002a_5f10, &[1, 2, 3]);
    assert_eq!((c.entry, c.eax, c.ecx, c.stack), (0x274a50, 2, Some(1), vec![u32::MAX, 0]));
    let c = one(0x002a_5f60, &[1, 2, 3]);
    assert_eq!((c.entry, c.eax, c.ecx, c.stack), (0x274a50, 2, Some(1), vec![3, 1]));
}

#[test]
fn the_play_lines_answer_a_short_as_a_real() {
    let c = one(0x002a_63e0, &[1, 2]);
    assert_eq!((c.entry, c.ecx, c.edi, c.then), (0x276160, Some(1), 2, SoundThen::ShortReal));
    let c = one(0x002a_6440, &[1, 2]);
    assert_eq!((c.entry, c.eax, c.ecx, c.then), (0x2761d0, 2, Some(1), SoundThen::ShortReal));
}

#[test]
fn the_line_on_an_object_reads_the_seconds_the_leaf_writes() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_64a0, &[1, NONE]), 0, "no object answers 0.0");
    assert!(calls(&m).is_empty());
    let c = one(0x002a_64a0, &[1, 9]);
    assert_eq!((c.entry, c.ebx, c.stack.clone()), (0x292080, 9, vec![1, 0]));
    assert_eq!((c.locals, c.refs, c.then), (vec![0], vec![(Place::Stack(1), 0)], SoundThen::LineTime { local: 0 }));
}

#[test]
fn the_scenes_skip_a_none_first_cell_and_sign_extend_the_short() {
    none_made(0x002a_6530, &[NONE, 1, 2]);
    none_made(0x002a_65a0, &[NONE, 1, 2, 3]);
    let c = one(0x002a_6530, &[4, 0x0001_fffe, 6]);
    assert_eq!((c.entry, c.eax, c.stack), (0x291b40, 4, vec![u32::MAX - 1, 6, u32::MAX, u32::MAX]));
    assert_eq!(c.then, SoundThen::EaxMask { mask: 0xff });
    let c = one(0x002a_65a0, &[4, 0x7fff, 6, 7]);
    assert_eq!(c.stack, [0x7fff, 6, 7, u32::MAX]);
}

#[test]
fn the_ragdoll_needs_a_live_biped_and_sets_two_bits() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_a520, &[NONE]);
    call(&mut m, 0x002a_a520, &[5]);
    assert!(calls(&m).is_empty() && m.body.is_empty(), "none or not live does nothing");
    m.live.push(5);
    m.body.insert((5, 0x108), 0x0001_0000);
    m.body.insert((5, 0x134), 1);
    call(&mut m, 0x002a_a520, &[5]);
    assert_eq!((m.body[&(5, 0x108)], m.body[&(5, 0x134)]), (0x0041_0000, 0x0800_0001));
    assert_eq!((calls(&m)[0].entry, calls(&m)[0].eax), (0xb7360, 5));
}

#[test]
fn play_credits_chains_the_second_leaf_on_the_first_answer() {
    let c = one(0x002a_b8c0, &[]);
    assert_eq!((c.entry, c.stack.clone(), c.locals.len(), c.refs.clone()), (0x223aa8, vec![0x4575ec], 0x40, vec![(Place::Eax, 0)]));
    assert_eq!(c.then, SoundThen::ThenIfSet { entry: 0x156090, first: 0, second: 0x40c, first_local: true });
}

#[test]
fn the_sound_environment_is_stored_then_handed_over() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_c2f0, &[1, 2, 3, 4, 5, 6]);
    assert_eq!(m.log, ["environment [1, 2, 3, 4, 5, 6]"]);
    assert_eq!((calls(&m)[0].entry, calls(&m)[0].eax), (0x220fd0, 0x9000 + 0x228));
}

#[test]
fn the_crossfade_hands_the_real_to_the_screen_effect() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_b270, &[2.5f32.to_bits()]);
    assert_eq!(m.log, [format!("crossfade {:#x}", 2.5f32.to_bits())]);
    assert!(calls(&m).is_empty());
}

#[test]
fn set_facing_is_the_teleport_leaf_with_the_facing_words() {
    // `push 1; push 0; push cx; push edx; call 0x29ffb0`.
    let c = one(0x002a_2530, &[0x1234_5678, 0xffff_0003]);
    assert_eq!((c.entry, c.stack, c.then), (0x29ffb0, vec![0x1234_5678, 3, 0, 1], SoundThen::Void));
}

#[test]
fn unit_suspended_hands_the_unit_in_eax_and_the_byte_on_the_stack() {
    let c = one(0x002a_4570, &[0xe000_0007, 0x0101]);
    assert_eq!((c.entry, c.eax, c.stack, c.then), (0x11a770, 0xe000_0007, vec![1], SoundThen::Void));
    let c = one(0x002a_4570, &[0xe000_0007, 0x0100]);
    assert_eq!(c.stack, [0], "the byte, not the word");
}

#[test]
fn unit_set_emotion_skips_a_none_unit_and_pushes_one_point_oh() {
    none_made(0x002a_3b70, &[NONE, 2]);
    let c = one(0x002a_3b70, &[0xe000_0001, 0xabcd_0002]);
    assert_eq!(
        (c.entry, c.eax, c.esi, c.stack, c.xmm),
        (0x10e9f0, 0xe000_0001, 2, vec![0x3f80_0000], vec![(0, 0x3f80_0000)])
    );
}

#[test]
fn vehicle_riders_answers_the_typed_hosts_list() {
    let mut m = Mock { rider_list: Some(0x8000_0002), ..Mock::default() };
    assert_eq!(call(&mut m, 0x002a_4230, &[0xe000_0009]), 0x8000_0002);
    assert_eq!(m.log, ["unit riders 0xe0000009"]);
    assert!(calls(&m).is_empty());
}

#[test]
fn cinematic_shadow_reads_the_enable_byte_and_preserves_scale_bits() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_2f80, &[0x1ff, 2, 3, 0x8000_0000]), 0);
    assert_eq!(call(&mut m, 0x002a_2f80, &[0x100, 2, 3, 4]), 0);
    assert_eq!(m.log, ["cinematic shadow true 0x2 0x3 0x80000000", "cinematic shadow false 0x2 0x3 0x4"]);
    assert!(calls(&m).is_empty());
}

#[test]
fn the_pvs_camera_is_the_word_in_ax() {
    let c = one(0x002a_8e30, &[0xabcd_ffff]);
    assert_eq!((c.entry, c.eax), (0x138a40, 0xffff));
}

#[test]
fn hud_clear_uses_the_typed_host_operation() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_ae20, &[]), 0);
    assert_eq!(m.log, ["clear scripted HUD messages"]);
    assert!(calls(&m).is_empty());
}
