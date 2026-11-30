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
