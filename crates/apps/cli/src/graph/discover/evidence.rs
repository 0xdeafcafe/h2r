//! Instruction patterns for repeated short bodies.
use iced_x86::{Decoder, DecoderOptions, FlowControl, OpKind};

// Complete straight-line bodies only. Keep the registers, addressing
// modes and return pop. Constants and branch destinations may vary.
pub(super) fn shape(code: &[u8]) -> Option<String> {
    let mut decoder = Decoder::new(32, code, DecoderOptions::NONE);
    let mut ops = Vec::new();
    while decoder.can_decode() {
        let i = decoder.decode();
        let mut op = format!("{:?}", i.code());
        for n in 0..i.op_count() {
            match i.op_kind(n) {
                OpKind::Register => op.push_str(&format!(":{:?}", i.op_register(n))),
                OpKind::Memory => op.push_str(&format!(
                    ":{:?}[{:?}+{:?}*{}]",
                    i.memory_segment(),
                    i.memory_base(),
                    i.memory_index(),
                    i.memory_index_scale()
                )),
                OpKind::Immediate16 if i.flow_control() == FlowControl::Return => {
                    op.push_str(&format!(":{}", i.immediate16()))
                }
                _ => {}
            }
        }
        ops.push(op);
        match i.flow_control() {
            FlowControl::Next | FlowControl::Call | FlowControl::IndirectCall => {}
            FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch
                if !decoder.can_decode() =>
            {
                return Some(ops.join(" "));
            }
            _ => return None,
        }
    }
    None
}

#[test]
fn shapes_require_a_complete_body_with_the_same_registers_and_stack_pop() {
    let leaf = |r, v, pop| shape(&[r, v, 0, 0, 0, 0xc2, pop, 0]);
    assert!(leaf(0xb8, 1, 4).is_some());
    assert_eq!(leaf(0xb8, 1, 4), leaf(0xb8, 2, 4));
    assert_ne!(leaf(0xb8, 1, 4), leaf(0xb9, 1, 4));
    assert_ne!(leaf(0xb8, 1, 4), leaf(0xb8, 1, 8));
    assert!(shape(&[0x74, 0, 0xc3]).is_none());
    assert!(shape(&[0xc3, 0x90]).is_none());
}
