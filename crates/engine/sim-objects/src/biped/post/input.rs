//! The biped's physics input `dd0d0` (docs/engine/sim-world/sim-world-design.md, slice
//! K3): the record the physics step `1e68a0` takes, and the state's share of
//! its answer.
//!
//! `ba160` fills the object's world matrix. The input direction is its
//! forward axis when definition `+bc` bit 11 is set, else the unit's aim
//! (body `+168`). `1e68a0` takes it with the unit's throttle (`+1b0`), the
//! matrix translation, the flag, whether the counter `jump_ticks` is below
//! `[45dd74]` seconds, whether the word at body `+ (i16) [+33e]` (the unit
//! part's `channels_offset`) has bits 2 and 4, the landing test `e4050`, the
//! early mover (the core's `woken_by` when `physics_flags` bit 1 or 2 is
//! set, else none), the core's `physics` and definition `+264`, with `eax`
//! the record, `ecx` the address of body `+3dc` and `bl` body `+c1` bit 0.
//! Then, by the state (the image's jump table, by the state less 1): 1
//! stores body `+408` at record `+44`; 3 the bit `+34b != 0` at `+48`; 4 and
//! 5 the component's rigid-body index (or none) through `1d0870` (which
//! takes the component's record in `ecx`, as `dd28e` leaves it) into `+4c`;
//! every state sets record `+14` to 1.

use super::{BipedHost, K_45DD74, NONE, f, landing_test, tick_seconds};
use crate::biped::state1::UnitRow;
use crate::biped::{core, object_definition, part, unit};
use crate::kind_part::in_body;
use crate::kinds::biped::{LATCH, tail};
use crate::post_pose::node_tree::NodeMatrix;
use crate::{BipedPart, ObjectCore, UnitPart};
use guest_layout::datum::layout::DATA;
use guest_layout::points;
use sim_tags::generated::layout::Bipd;

/// The jump table `jmp [ecx*4 + dd2e4]` reads, by the state less 1.
pub const STATE_TABLE: u32 = 0x000d_d2e4;
/// Its targets: state 1, state 3, the states that only set the flag, and
/// states 4 and 5.
const STATE_ONE: u32 = 0x000d_d246;
const STATE_THREE: u32 = 0x000d_d25d;
const STATE_FLAG: u32 = 0x000d_d26b;
const STATE_BODY: u32 = 0x000d_d279;

guest_layout::layout! {
    /// State-specific fields of the input prepared by `1e68a0` for `1e5a60`.
    pub(super) struct PhysicsInput: 0x60 {
        PREPARED prepared @ 0x14: u8,
        STATE1_WORD state1_word @ 0x44: u32,
        STATE3_FLAG state3_flag @ 0x48: u8,
        BODY_VELOCITY body_velocity @ 0x4c: [u32; 3],
    }
}

/// The same physics component table that `e1a80` reads in state 3.
pub(super) fn component_row(host: &impl BipedHost, handle: u32) -> UnitRow {
    let data = host.read32(host.read32(points::PHYSICS_COMPONENTS.base).wrapping_add(DATA));
    UnitRow::at(data.wrapping_add((handle & 0xffff).wrapping_mul(UnitRow::SIZE)))
}

/// `dd0d0 (object: stack 0, record: stack 1, flag: stack 2)`.
pub async fn physics_input<H: BipedHost>(host: &mut H, object: u32, record: u32, flag: u32) {
    let definition = object_definition::<Bipd>(host, object);
    // The word the channels offset names: bits 2 and 4 of it.
    let word = usize::try_from(unit(host, object, UnitPart::CHANNELS_OFFSET))
        .ok()
        .filter(|at| at + 2 <= host.rec(object).body.len())
        .unwrap_or_else(|| panic!("biped physics input: the channels word is outside the body"));
    let matrix = NodeMatrix::at(host.frame(NodeMatrix::SIZE));
    let vector = host.frame(16);
    host.world_matrix(object, matrix.addr).await;
    let direction: [u32; 3] = if (host.read32(definition.addr_of(Bipd::UNIT_FLAGS)) >> 11) & 1 != 0 {
        let forward = matrix.addr_of(NodeMatrix::ROTATION);
        std::array::from_fn(|i| host.read32(forward.wrapping_add(4 * i as u32)))
    } else {
        unit(host, object, UnitPart::AIM).map(f32::to_bits)
    };
    for (i, v) in direction.into_iter().enumerate() {
        host.write32(vector.wrapping_add(4 * i as u32), v);
    }
    let held = f32::from(part(host, object, BipedPart::JUMP_TICKS) as i8) * tick_seconds(host);
    let short = f(host, K_45DD74) > held;
    let bits = host.rec(object).body_u16(word);
    let both = (bits >> 2) & 1 != 0 && (bits >> 4) & 1 != 0;
    // `+c0` read as the word retail reads: the physics flags, then the
    // latch byte.
    let flags = u16::from(core(host, object, ObjectCore::PHYSICS_FLAGS)) | (u16::from(core(host, object, LATCH)) << 8);
    let early = if (flags >> 2) & 1 != 0 || (flags >> 1) & 1 != 0 { core(host, object, ObjectCore::WOKEN_BY).raw() } else { NONE };
    let supported = (flags >> 8) & 1 != 0;
    let landing = u32::from(landing_test(host, object));
    let component = core(host, object, ObjectCore::PHYSICS);
    let body = host.body_addr(object);
    let args = [
        definition.addr_of(Bipd::PHYSICS_FLAGS),
        component,
        early,
        landing,
        u32::from(both),
        u32::from(short),
        flag,
        matrix.addr_of(NodeMatrix::TRANSLATION),
        vector,
        in_body(UnitPart::THROTTLE).at(body),
    ];
    host.physics_prepare(record, in_body(BipedPart::STATE).at(body), supported, args).await;
    let input = PhysicsInput::at(record);
    let prepared = input.addr_of(PhysicsInput::PREPARED);
    let state = part(host, object, BipedPart::STATE);
    let target = host.read32(STATE_TABLE.wrapping_add(u32::from(state).wrapping_sub(1).wrapping_mul(4)));
    match target {
        STATE_ONE => {
            host.write8(prepared, 1);
            let v = core(host, object, tail::STATE1_WORD);
            host.write32(input.addr_of(PhysicsInput::STATE1_WORD), v);
        }
        STATE_THREE => {
            let set = part(host, object, BipedPart::STATE3_FLAG) != 0;
            host.write8(input.addr_of(PhysicsInput::STATE3_FLAG), u8::from(set));
            host.write8(prepared, 1);
        }
        STATE_FLAG => host.write8(prepared, 1),
        STATE_BODY => {
            let slot = component_row(host, component);
            let index = host.read8(slot.addr_of(UnitRow::RECORD_INDEX));
            let count = host.read32(slot.addr_of(UnitRow::RECORD_COUNT)) as i32;
            let index = if (index as i8) >= 0 && i32::from(index as i8) < count { u32::from(index) } else { NONE };
            host.body_velocity(index, slot.addr, vector).await;
            let velocity = input.addr_of(PhysicsInput::BODY_VELOCITY);
            for i in 0..3 {
                let v = host.read32(vector.wrapping_add(4 * i));
                host.write32(velocity.wrapping_add(4 * i), v);
            }
            host.write8(prepared, 1);
        }
        other => panic!("biped physics input: state {state} jumps to {other:#x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::fake::{Fake, block_on};
    use super::super::super::set_part;
    use super::*;

    /// A biped in `state` whose component is slot 5 of a components array
    /// at `2000`, its channels word at body `+300`.
    fn biped(state: u8, target: u32) -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        set_part(&mut f, o, BipedPart::STATE, state);
        f.put(STATE_TABLE + 4 * (u32::from(state) - 1), target);
        crate::biped::set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
        crate::biped::set_unit(&mut f, o, UnitPart::CHANNELS_OFFSET, 0x300);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        (f, o)
    }

    #[test]
    fn states_4_and_5_hand_1d0870_the_component_record_with_the_rigid_body_index() {
        // `dd28e`: `add ecx, esi` leaves the record in `ecx`, which
        // `1d0870` reads at its first instruction (`mov edx, [ecx+4]`).
        let slot = 0x2000 + 5 * 0xa0;
        let (mut f, o) = biped(4, STATE_BODY);
        f.write8(slot + 0x18, 2);
        f.put(slot + 0x74, 3);
        block_on(physics_input(&mut f, o, 0x4000, 0));
        assert_eq!(f.log, [format!("body_velocity(0x2, {slot:#x})")]);
        assert_eq!(f.read8(0x4000 + 0x14), 1);
        // An index outside the component's bodies is none.
        let (mut f, o) = biped(5, STATE_BODY);
        f.write8(slot + 0x18, 3);
        f.put(slot + 0x74, 3);
        block_on(physics_input(&mut f, o, 0x4000, 0));
        assert_eq!(f.log, [format!("body_velocity(0xffffffff, {slot:#x})")]);
    }

    #[test]
    fn state_1_stores_the_body_word_and_calls_nothing_more() {
        let (mut f, o) = biped(1, STATE_ONE);
        crate::biped::set_core(&mut f, o, tail::STATE1_WORD, 0x1234);
        block_on(physics_input(&mut f, o, 0x4000, 0));
        assert!(f.log.is_empty());
        assert_eq!(f.read32(0x4000 + 0x44), 0x1234);
        assert_eq!(f.read8(0x4000 + 0x14), 1);
    }

    #[test]
    fn state_3_stores_whether_the_state_3_flag_is_set() {
        let (mut f, o) = biped(3, STATE_THREE);
        set_part(&mut f, o, BipedPart::STATE3_FLAG, 2);
        block_on(physics_input(&mut f, o, 0x4000, 0));
        assert_eq!(f.read8(0x4000 + 0x48), 1);
        assert_eq!(f.read8(0x4000 + 0x14), 1);
    }
}
