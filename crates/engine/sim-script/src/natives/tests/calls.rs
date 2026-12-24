//! The one-call builtins (`natives::calls`): each names the guest call its
//! evaluator makes, with the registers and stack words the disassembly pushes.
use super::*;

/// The calls the bodies recorded, as (entry, eax, ecx, edi, stack).
fn calls(m: &Mock) -> Vec<(u32, u32, Option<u32>, u32, Vec<u32>)> {
    m.sound_calls.iter().map(|c| (c.entry, c.eax, c.ecx, c.edi, c.stack.clone())).collect()
}

#[test]
fn object_create_creates_by_name_and_skips_none() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_12f0, &[0xffff]);
    assert!(m.sound_calls.is_empty(), "a none name creates nothing");
    call(&mut m, 0x002a_12f0, &[7]);
    call(&mut m, 0x002a_12f0, &[0xfffe]);
    assert_eq!(calls(&m), [(0xbb670, 0, None, 0, vec![7, 0]), (0xbb670, 0, None, 0, vec![u32::MAX - 1, 0])]);
    assert_eq!(m.sound_calls[0].then, sound::SoundThen::Void);
}

#[test]
fn object_set_permutation_passes_the_three_words() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_26c0, &[NONE, 4, 5]);
    assert!(m.sound_calls.is_empty());
    call(&mut m, 0x002a_26c0, &[9, 4, 5]);
    assert_eq!(calls(&m), [(0xba410, 0, None, 0, vec![9, 4, 5])]);
}

#[test]
fn object_type_predict_hands_over_the_tag_data_block() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_2400, &[NONE]);
    assert!(m.sound_calls.is_empty());
    call(&mut m, 0x002a_2400, &[0xabcd_0005]);
    assert_eq!(calls(&m), [(0x16e5e0, 0, None, 2, vec![0x7000 + 0xb4])]);
}

#[test]
fn the_section_predictions_take_their_registers() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_c4b0, &[0x11, 3]);
    call(&mut m, 0x002a_c500, &[0x5_0002, 8, 0x0101]);
    assert_eq!(
        calls(&m),
        [(0x16e330, 3, None, 0, vec![0x11]), (0x16e510, 8, Some(2), 0, vec![1])],
        "the structure BSP is a short in cx and the boolean a byte"
    );
}

#[test]
fn camera_set_field_of_view_zero_extends_the_short() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_8c20, &[70.0f32.to_bits(), 0xffff_fff0]);
    assert_eq!(calls(&m), [(0x16c740, 0, None, 0, vec![70.0f32.to_bits(), 0xfff0])]);
}

#[test]
fn unit_set_emotional_state_scales_the_ticks_to_seconds() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_3c30, &[NONE, 1, 2, 3]);
    assert!(m.sound_calls.is_empty());
    // The mock's seconds constant is 0.5; the short -4 gives -2.0.
    call(&mut m, 0x002a_3c30, &[6, 12, 1.0f32.to_bits(), 0xffff_fffc]);
    assert_eq!(calls(&m), [(0x10e9a0, 6, Some(12), 0, vec![1.0f32.to_bits(), (-2.0f32).to_bits()])]);
}

#[test]
fn scenery_animation_start_relative_pushes_the_six_words() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_3070, &[10, 20, 30, 40]);
    assert_eq!(calls(&m), [(0x10a660, 20, None, 0, vec![10, 30, 0, 40, 1, 0])]);
}

#[test]
fn scenery_animation_start_at_frame_zero_extends_the_frame_without_a_relative_object() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_3110, &[10, 20, 30, 0xabcd_8003]), 0);
    assert_eq!(calls(&m), [(0x10a660, 20, None, 0, vec![10, 30, 0x8003, NONE, 1, 0])]);
    assert_eq!(m.sound_calls[0].then, sound::SoundThen::Void);
}

#[test]
fn effect_new_on_object_marker_takes_its_registers() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_1170, &[1, 2, 3]);
    assert_eq!(calls(&m), [(0x2a0650, 3, None, 2, vec![1])]);
}

#[test]
fn object_create_clone_passes_one() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_1340, &[0xffff]);
    assert!(m.sound_calls.is_empty());
    call(&mut m, 0x002a_1340, &[7]);
    assert_eq!(calls(&m), [(0xbb670, 0, None, 0, vec![7, 1])]);
}

#[test]
fn object_create_anew_zero_extends_the_name() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_1390, &[0xffff_fffe]);
    assert_eq!(calls(&m), [(0x29fd80, 0, None, 0, vec![0xfffe])]);
}

#[test]
fn the_containing_builtins_run_the_name_loop_with_their_callback() {
    for (evaluate, callback) in
        [(0x002a_13e0, 0x29fd40), (0x002a_1430, 0x29fd60), (0x002a_1480, 0x29fd80), (0x002a_1520, 0x29fdd0)]
    {
        let mut m = Mock::default();
        call(&mut m, evaluate, &[0x5000]);
        assert_eq!(calls(&m), [(0x29ff60, 0, None, 0, vec![callback])], "{evaluate:#x}");
        assert_eq!(m.sound_calls[0].ebx, 0x5000, "{evaluate:#x}: ebx is the name");
    }
}

#[test]
fn object_destroy_tests_then_destroys_and_skips_none() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_14d0, &[NONE]);
    assert!(m.sound_calls.is_empty());
    call(&mut m, 0x002a_14d0, &[0x1234]);
    assert_eq!(calls(&m), [(0xbeb30, 0, None, 0, vec![0x1234])]);
    assert_eq!(m.sound_calls[0].then, sound::SoundThen::ThenIfZero { entry: 0xb8540, arg: 0x1234 });
}

#[test]
fn the_type_destroys_call_the_core() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_1570, &[]);
    call(&mut m, 0x002a_1590, &[2]);
    assert_eq!(calls(&m), [(0x29fe10, 0, None, 0, vec![u32::MAX]), (0x29fe10, 0, None, 0, vec![2])]);
}

#[test]
fn ai_allegiance_passes_both_teams_as_low_words() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_54f0, &[1, 0xffff_0002]);
    assert_eq!(calls(&m), [(0x2742f0, 2, Some(1), 0, vec![])]);
    assert_eq!(m.sound_calls[0].then, sound::SoundThen::Void);
}

#[test]
fn the_low_and_shader_predictions_pick_their_block_and_priority() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_2470, &[NONE]);
    call(&mut m, 0x002a_2910, &[NONE]);
    assert!(m.sound_calls.is_empty());
    call(&mut m, 0x002a_2470, &[5]);
    call(&mut m, 0x002a_2910, &[5]);
    assert_eq!(calls(&m), [(0x16e5e0, 0, None, 1, vec![0x7000 + 0xb4]), (0x16e5e0, 0, None, 0, vec![0x7000 + 0x2c])]);
}

#[test]
fn the_other_predictions_take_their_registers() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_23c0, &[9]);
    call(&mut m, 0x002a_28c0, &[1, 2, 3]);
    call(&mut m, 0x002a_2970, &[NONE]);
    call(&mut m, 0x002a_c550, &[0x5_0002, 8]);
    assert_eq!(
        calls(&m),
        [
            (0x2a03d0, 0, Some(9), 0, vec![1]),
            (0x2a0470, 0, None, 0, vec![2, 3]),
            (0x2a04f0, NONE, None, 0, vec![]),
            (0x16e5a0, 8, Some(2), 0, vec![]),
        ]
    );
    assert_eq!(m.sound_calls[1].xmm, [(0, 1)]);
}
