//! The unit action callbacks `e6830` (docs/rewrites/sim-world/sim-world-design.md,
//! slice K3): each active action of the unit's action record (a bitmap at
//! `+4`, found by the unit part's signed `record_offset`, body `+0x346`) has
//! a descriptor whose `+4` is a callback. A callback that answers true is
//! the one that did something, and its action stays; any other clears its
//! bit. The answer is whether some callback did something. A callback can
//! change the bitmap, including other actions in its own word, so the
//! bitmap is read again after each.

use super::{BipedHost, unit};
use crate::UnitPart;
use crate::walk::next_live;

/// The action descriptors (a table of pointers).
pub const DESCRIPTORS: u32 = 0x0046_77c8;
/// The signed `imm8` of the loop limit at `e68a8`.
pub const ACTION_LIMIT: u32 = 0x000e_68aa;

/// The body offset of the bitmap's word holding action `index`: the unit's
/// action record `+4`, a word per 32 actions. A word outside the body is a
/// named stop.
fn word_at(host: &impl BipedHost, object: u32, index: u32) -> usize {
    let record = i64::from(unit(host, object, UnitPart::RECORD_OFFSET));
    let at = record + 4 + i64::from((index >> 5) * 4);
    usize::try_from(at)
        .ok()
        .filter(|at| at + 4 <= host.rec(object).body.len())
        .unwrap_or_else(|| panic!("biped actions: the action bitmap reads body{at:+#x}, outside the body"))
}

/// `e6830 (object: stack 0) -> al`.
pub async fn actions_update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let limit = host.read8(ACTION_LIMIT) as i8 as i32;
    // The first action is visited before the loop tests the limit.
    let end = limit.max(1) as u32;
    let mut did = false;
    let mut index = 0;
    while index < end {
        let live = next_live::<std::convert::Infallible>(index..end, |at| {
            Ok(host.rec(object).body_u32(word_at(host, object, at)))
        });
        let Ok(Some(active)) = live else { break };
        index = active;
        let descriptor = host.read32(DESCRIPTORS.wrapping_add(index.wrapping_mul(4)));
        let callback = host.read32(descriptor.wrapping_add(4));
        if callback != 0 {
            if host.action_callback(callback, object, index).await {
                did = true;
            } else {
                let word = word_at(host, object, index);
                let v = host.rec(object).body_u32(word) & !(1 << (index & 31));
                host.rec_mut(object).set_body_u32(word, v);
            }
        }
        index += 1;
    }
    did
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;
    use crate::biped::set_unit;

    /// A biped whose action record is at body `+200`, its bitmap `bits`.
    fn world(limit: u8, bits: u32, answers: &[(u32, bool)]) -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        f.write8(ACTION_LIMIT, limit);
        set_unit(&mut f, o, UnitPart::RECORD_OFFSET, 0x200);
        f.rec_mut(o).set_body_u32(0x204, bits);
        for i in 0..8 {
            f.put(DESCRIPTORS + 4 * i, 0x3000 + 8 * i);
            f.put(0x3000 + 8 * i + 4, 0x5000 + i);
        }
        f.answers = answers.iter().copied().collect();
        (f, o)
    }

    #[test]
    fn a_callback_that_answers_false_clears_its_action_and_one_that_answers_true_keeps_it() {
        let (mut f, o) = world(8, 0b1011, &[(0, false), (1, true), (3, false)]);
        assert!(block_on(actions_update(&mut f, o)));
        assert_eq!(f.calls, [(0x5000, o, 0), (0x5001, o, 1), (0x5003, o, 3)]);
        assert_eq!(f.rec(o).body_u32(0x204), 0b0010);
    }

    #[test]
    fn the_first_action_is_visited_when_the_limit_is_not_positive() {
        let (mut f, o) = world(0, 0b11, &[(0, false)]);
        assert!(!block_on(actions_update(&mut f, o)));
        assert_eq!(f.calls, [(0x5000, o, 0)]);
        assert_eq!(f.rec(o).body_u32(0x204), 0b10);
    }

    #[test]
    #[should_panic(expected = "outside the body")]
    fn a_record_outside_the_body_is_a_named_stop() {
        let (mut f, o) = world(8, 1, &[(0, true)]);
        set_unit(&mut f, o, UnitPart::RECORD_OFFSET, -0x400);
        block_on(actions_update(&mut f, o));
    }
}
