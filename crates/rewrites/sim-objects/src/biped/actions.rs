//! The unit action callbacks `e6830` (docs/engine/sim-world-design.md,
//! slice K3): each active action of the unit's action record (a bitmap at
//! `+4`, found by the signed word at body `+0x346`) has a descriptor whose
//! `+4` is a callback. A callback that answers true is the one that did
//! something, and its action stays; any other clears its bit. The answer is
//! whether some callback did something. A callback can change the bitmap,
//! including other actions in its own word, so the bitmap is read again
//! after each.

use super::BipedHost;
use crate::walk::next_live;

/// The action descriptors (a table of pointers).
pub const DESCRIPTORS: u32 = 0x0046_77c8;
/// The signed `imm8` of the loop limit at `e68a8`.
pub const ACTION_LIMIT: u32 = 0x000e_68aa;

/// `e6830 (object: stack 0) -> al`.
pub async fn actions_update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let body = host.body(object);
    let record = body.wrapping_add(host.read16(body.wrapping_add(0x346)) as i16 as i32 as u32);
    let bitmap = record.wrapping_add(4);
    let limit = host.read8(ACTION_LIMIT) as i8 as i32;
    // The first action is visited before the loop tests the limit.
    let end = limit.max(1) as u32;
    let mut did = false;
    let mut index = 0;
    while index < end {
        let live = next_live::<std::convert::Infallible>(index..end, |at| Ok(host.read32(bitmap.wrapping_add((at >> 5) * 4))));
        let Ok(Some(active)) = live else { break };
        index = active;
        let descriptor = host.read32(DESCRIPTORS.wrapping_add(index.wrapping_mul(4)));
        let callback = host.read32(descriptor.wrapping_add(4));
        if callback != 0 {
            if host.action_callback(callback, object, index).await {
                did = true;
            } else {
                let word = bitmap.wrapping_add((index >> 5) * 4);
                let v = host.read32(word) & !(1 << (index & 31));
                host.write32(word, v);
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
    use crate::biped::BipedHost;

    fn world(limit: u8, bits: u32, answers: &[(u32, bool)]) -> Fake {
        let mut f = Fake { body: 0x1000, ..Default::default() };
        f.write8(ACTION_LIMIT, limit);
        f.write16(0x1000 + 0x346, 0x200);
        f.put(0x1200 + 4, bits);
        for i in 0..8 {
            f.put(DESCRIPTORS + 4 * i, 0x3000 + 8 * i);
            f.put(0x3000 + 8 * i + 4, 0x5000 + i);
        }
        f.answers = answers.iter().copied().collect();
        f
    }

    #[test]
    fn a_callback_that_answers_false_clears_its_action_and_one_that_answers_true_keeps_it() {
        let mut f = world(8, 0b1011, &[(0, false), (1, true), (3, false)]);
        assert!(block_on(actions_update(&mut f, 7)));
        assert_eq!(f.calls, [(0x5000, 7, 0), (0x5001, 7, 1), (0x5003, 7, 3)]);
        assert_eq!(f.read32(0x1204), 0b0010);
    }

    #[test]
    fn the_first_action_is_visited_when_the_limit_is_not_positive() {
        let mut f = world(0, 0b11, &[(0, false)]);
        assert!(!block_on(actions_update(&mut f, 1)));
        assert_eq!(f.calls, [(0x5000, 1, 0)]);
        assert_eq!(f.read32(0x1204), 0b10);
    }
}
