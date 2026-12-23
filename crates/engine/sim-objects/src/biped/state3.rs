//! The state 3 move `e3c90` (docs/engine/sim-world/sim-world-design.md, slice K3):
//! what the biped does with its animation while in movement state 3, over
//! the biped's record, the update's three-word request record and its
//! movement output block.

use super::notice::{self, PROBE};
use super::state::animation_block;
use super::{BipedHost, NONE, core, object_definition, part, post, set_core};
use crate::anim_channels::block;
use crate::kinds::biped::{LATCH, tail};
use crate::{BipedPart, ObjectCore};
use guest_layout::Off;
use sim_tags::generated::layout::Bipd;

/// The animation the state 3 plays (`d000042`).
pub const NAME_PLAY: u32 = 0x0d00_0042;
/// The names the request record is set to.
pub const NAME_MOVE: u32 = 0x0c00_0043;
/// The request record's two words when the timer notice is pending.
pub const NOTICE_NAME: u32 = 0x0600_0087;
pub const NOTICE_KIND: u32 = 0x0400_000c;
/// The object's rate `ba350` is given when the biped leaves the wake.
pub const IDLE_RATE: u32 = 0x3e88_b439;
/// The notice's `eax`: its flags.
pub const NOTICE_FLAGS: u32 = 0x210;
/// Body `+3a0`: the float the state 3 move zeroes.
const STATE3_TIMER: Off<u32> = Off::new(0x3a0);

/// `e3c90 (object: eax; stack: record, out) -> al`; `ret 8`.
///
/// With the landing test (`e4050`) true, the body `+c1` bit 0 clear and the
/// body flags (`+4`) bit 29 set, the biped has just woken: with a node word
/// at `+112` the wake is undone (`bfa40`, then the bit cleared), the object's
/// rate is set (`ba350`), the notice (`10f430`) asks for [`NAME_PLAY`] and
/// the answer is true. Otherwise the animation block's first word (a name)
/// or `+6` (a word) set, or its channel flags `+11` bits 1 or 3 set, gives
/// the biped a turn to wake: unless the flags' bit 29 is set or the block's
/// name `+7c` is [`NAME_PLAY`] the bit is set (with the node word) and the
/// answer is false. A non-zero `+34b` writes the record (`7000101`,
/// [`NAME_MOVE`], two zero bytes) and answers true when it is exactly 1.
/// Otherwise when the landing test holds and `10f340` allows [`NAME_PLAY`]
/// the block name [`NAME_PLAY`] turns (`e3910`), the block's flag bit 0 is
/// cleared, the record's second word is [`NAME_PLAY`] and the answer is
/// true; else with that name the timer `+3a0` and the output's `+28` are
/// zeroed and the movement vectors are rebuilt (`1e5af0`), and the record's
/// second word is [`NAME_MOVE`] with the answer false. Last, unless the
/// damage flags' bit 2 is set, with the definition's `+1f0` bit 10 and a
/// non-zero `timer_counter` the record is [`NOTICE_NAME`] and [`NOTICE_KIND`] (two
/// bytes of 1) and the answer true; any other end clears the record's
/// byte `+9`.
pub async fn state3_move<H: BipedHost>(host: &mut H, object: u32, record: u32, out: u32) -> bool {
    let at = animation_block(host, object);
    let definition = object_definition::<Bipd>(host, object);
    let wake_bit = 1u32 << 29;
    let flags = |host: &H| core(host, object, ObjectCore::BODY_FLAGS);

    let airborne = post::landing_test(host, object);
    if airborne && core(host, object, LATCH) & 1 == 0 && flags(host) & wake_bit != 0 {
        if object != NONE && core(host, object, tail::NODE_WORD) != 0xffff {
            if flags(host) & wake_bit != 0 {
                host.timer_unwake(object).await;
            }
            let v = flags(host) & !wake_bit;
            set_core(host, object, ObjectCore::BODY_FLAGS, v);
        }
        host.object_rate(object, IDLE_RATE).await;
        notice::notice(host, NOTICE_FLAGS, object, [PROBE, PROBE, PROBE, NAME_PLAY, 0, 0]).await;
        return true;
    }

    let first = host.rec(object).body_u32(at);
    let word = host.rec(object).body_u16(at + 6);
    let channel = host.rec(object).body_u8(at + 0x11);
    if first == NONE || word == 0xffff || channel & 0x0a != 0 {
        if flags(host) & wake_bit == 0 && host.rec(object).body_u32(at + block::NAME_B) != NAME_PLAY {
            if object != NONE && core(host, object, tail::NODE_WORD) != 0xffff {
                let v = flags(host) | wake_bit;
                set_core(host, object, ObjectCore::BODY_FLAGS, v);
            }
            return false;
        }
    }

    let state3 = part(host, object, BipedPart::STATE3_FLAG);
    if state3 != 0 {
        host.write32(record, PROBE);
        host.write32(record.wrapping_add(4), NAME_MOVE);
        host.write8(record.wrapping_add(8), 0);
        host.write8(record.wrapping_add(9), 0);
        return state3 == 1;
    }

    let mut answer = false;
    if airborne && host.animation_ready(object, PROBE, NAME_PLAY).await {
        if host.rec(object).body_u32(at + block::NAME_B) == NAME_PLAY {
            host.state3_turn(object).await;
        }
        let byte = host.rec(object).body_u8(at + block::FLAGS);
        if byte & 1 != 0 {
            host.rec_mut(object).set_body_u8(at + block::FLAGS, byte & 0xfe);
        }
        host.write32(record.wrapping_add(4), NAME_PLAY);
        answer = true;
    } else {
        if host.rec(object).body_u32(at + block::NAME_B) == NAME_PLAY {
            set_core(host, object, STATE3_TIMER, 0);
            host.write32(out.wrapping_add(0x28), 0);
            let body = host.body_addr(object);
            host.move_vectors(
                out,
                body.wrapping_add(ObjectCore::UP.offset),
                body.wrapping_add(ObjectCore::SIZE as u32 + BipedPart::STATE.offset),
                body.wrapping_add(ObjectCore::FORWARD.offset),
            )
            .await;
        }
        host.write32(record.wrapping_add(4), NAME_MOVE);
    }

    if (core(host, object, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 == 0
        && (host.read32(definition.addr_of(Bipd::BIPD_FLAGS)) >> 10) & 1 != 0
        && part(host, object, BipedPart::TIMER_COUNTER) != 0
    {
        host.write32(record, NOTICE_NAME);
        host.write32(record.wrapping_add(4), NOTICE_KIND);
        host.write8(record.wrapping_add(8), 1);
        host.write8(record.wrapping_add(9), 1);
        return true;
    }
    host.write8(record.wrapping_add(9), 0);
    answer
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;
    use super::super::set_part;

    /// A biped in state 3 with its block at `0x200`, the record at `0x8000`.
    fn world() -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::ANIMATION_MANAGER, 0x200);
        set_core(&mut f, o, tail::NODE_WORD, 5);
        f.rec_mut(o).set_body_u32(0x200, NONE);
        (f, o)
    }

    #[test]
    fn a_state_3_biped_with_a_flag_gives_the_flag_record() {
        let (mut f, o) = world();
        set_part(&mut f, o, BipedPart::STATE3_FLAG, 1);
        set_core(&mut f, o, ObjectCore::BODY_FLAGS, 1 << 29);
        assert!(block_on(state3_move(&mut f, o, 0x8000, 0x8100)));
        assert_eq!(f.read32(0x8000), PROBE);
        assert_eq!(f.read32(0x8004), NAME_MOVE);
        set_part(&mut f, o, BipedPart::STATE3_FLAG, 2);
        assert!(!block_on(state3_move(&mut f, o, 0x8000, 0x8100)));
    }

    #[test]
    fn a_block_with_no_name_and_no_wake_sets_the_wake_bit() {
        let (mut f, o) = world();
        assert!(!block_on(state3_move(&mut f, o, 0x8000, 0x8100)));
        assert_eq!(core(&f, o, ObjectCore::BODY_FLAGS) & (1 << 29), 1 << 29);
    }
}
