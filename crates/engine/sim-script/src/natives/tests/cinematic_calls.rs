//! The camera, cinematic and fade call bodies (`natives::cinematic_calls`):
//! each names the guest call its evaluator makes, with the registers, XMM
//! singles and stack words the disassembly sets.
use super::*;

/// (entry, eax, ebx, edx, esi, edi, xmm, stack) of a call recorded.
type Seen = (u32, u32, u32, u32, u32, u32, Vec<(usize, u32)>, Vec<u32>);

fn one(evaluate: u32, args: &[u32]) -> Seen {
    let mut m = Mock::default();
    call(&mut m, evaluate, args);
    assert_eq!(m.sound_calls.len(), 1);
    let c = &m.sound_calls[0];
    assert_eq!(c.then, sound::SoundThen::Void);
    assert_eq!(c.ecx, None);
    (c.entry, c.eax, c.ebx, c.edx, c.esi, c.edi, c.xmm.clone(), c.stack.clone())
}

/// A short argument with junk in the high half.
const J: u32 = 0xabcd_0007;

#[test]
fn camera_set_relative_zero_extends_both_shorts() {
    assert_eq!(one(0x002a_8a00, &[J, J, 9]), (0x16c2f0, 0, 0, 7, 0, 0, vec![], vec![7, 9]));
}

#[test]
fn camera_set_animation_passes_minus_one_twice() {
    let m = u32::MAX;
    assert_eq!(one(0x002a_8a50, &[5, 6]), (0x16bf70, 5, 6, 0, 0, 0, vec![], vec![m, m]));
}

#[test]
fn camera_set_animation_relative_pushes_the_unit_and_the_flag_short() {
    assert_eq!(one(0x002a_8aa0, &[5, 6, 8, J]), (0x16bf70, 5, 6, 0, 0, 0, vec![], vec![8, 7]));
}

#[test]
fn predicting_resources_at_a_frame_pushes_four_words() {
    assert_eq!(one(0x002a_8af0, &[5, 6, 8, J, 9]), (0x16c110, 5, 0, 0, 0, 0, vec![], vec![6, 8, 7, 9]));
}

#[test]
fn the_point_and_angle_calls_take_their_registers() {
    assert_eq!(super::super::lookup(0x002a_8b40).unwrap().name, "camera_predict_resources_at_point");
    assert_eq!(super::super::lookup(0x002a_8b80).unwrap().name, "camera_set_first_person");
    assert_eq!(one(0x002a_8b40, &[J]), (0x16c0b0, 7, 0, 0, 0, 0, vec![], vec![]));
    assert_eq!(one(0x002a_8c70, &[J, 0x1_0003]), (0x16c4f0, 0, 0, 7, 0, 3, vec![], vec![]));
}

#[test]
fn the_seven_argument_camera_call_orders_registers_and_stack() {
    let a = [0x1_0001, 0x1_0002, 0x1_0003, 0x1_0004, 5, 0x1_0006, 7];
    assert_eq!(one(0x002a_8cc0, &a), (0x16c5f0, 3, 0, 1, 0, 0, vec![], vec![2, 4, 5, 6, 7]));
}

#[test]
fn fade_in_takes_the_real_in_xmm0_and_the_short_in_ax() {
    let r = 0.5f32.to_bits();
    assert_eq!(
        one(0x002a_9640, &[r, 0x1234_5678, 9, 0x1_0030]),
        (0x154220, 0x1234_0030, 0, 0, 0, 0, vec![(0, r)], vec![0x1234_5678, 9])
    );
}

#[test]
fn the_titles_and_the_subtitle() {
    assert_eq!(one(0x002a_9870, &[J]), (0x13c1e0, 0, 0, 0, 0, 0, vec![], vec![7, 0]));
    assert_eq!(one(0x002a_98c0, &[J, 4]), (0x13c1e0, 0, 0, 0, 0, 0, vec![], vec![7, 4]));
    assert_eq!(one(0x002a_9960, &[8, 9]), (0x13cb50, 8, 0, 0, 0, 0, vec![], vec![9]));
}

#[test]
fn game_won_takes_no_arguments_and_game_lost_takes_a_byte() {
    assert_eq!(one(0x002a_99b0, &[]), (0x1388e0, 0, 0, 0, 0, 0, vec![], vec![]));
    assert_eq!(one(0x002a_99d0, &[0x1ff]), (0x138960, 0xff, 0, 0, 0, 0, vec![], vec![]));
}

#[test]
fn depth_of_field_takes_one_real_in_xmm0_and_six_on_the_stack() {
    let a: Vec<u32> = (1..=7).map(|i| (i as f32).to_bits()).collect();
    let rest = a[1..].to_vec();
    assert_eq!(one(0x002a_b210, &a), (0x1fc30, 0, 0, 0, 0, 0, vec![(0, a[0])], rest));
}

#[test]
fn the_bitmap_and_long_real_calls() {
    assert_eq!(one(0x002a_b4e0, &[3]), (0x204b0, 0, 0, 3, 0, 0, vec![], vec![]));
    assert_eq!(one(0x002a_b620, &[3, 4, 5]), (0x204f0, 0, 0, 0, 3, 0, vec![(5, 4)], vec![5]));
}

