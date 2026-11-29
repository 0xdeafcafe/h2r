//! The biped's physics input `dd0d0` (docs/engine/sim-world-design.md, slice
//! K3): the record the physics step `1e68a0` takes, and the state's share of
//! its answer.
//!
//! `ba160` fills the object's world matrix. The input direction is its
//! forward axis when definition `+bc` bit 11 is set, else body `+168`.
//! `1e68a0` takes it with the body's `+1b0`, the matrix translation, the
//! flag, whether the counter `+39c` is below `[45dd74]` seconds, whether the
//! word at body `+ (i16) [+33e]` has bits 2 and 4, the landing test `e4050`,
//! the early mover (body `+b8` when `+c0` bit 1 or 2 is set, else none),
//! body `+b4` and definition `+264`, with `eax` the record, `ecx` the
//! address of body `+3dc` and `bl` body `+c1` bit 0. Then, by the state
//! (the image's jump table, by the state less 1): 1 stores body `+408` at
//! record `+44`; 3 the bit `+34b != 0` at `+48`; 4 and 5 the component's
//! rigid-body index (or none) through `1d0870` (which takes the component's
//! record in `ecx`, as `dd28e` leaves it) into `+4c`; every state sets
//! record `+14` to 1.

use super::{BipedHost, K_45DD74, NONE, f, landing_test, tick_seconds};
use guest_layout::datum::layout::DATA;
use guest_layout::points;

/// The jump table `jmp [ecx*4 + dd2e4]` reads, by the state less 1.
pub const STATE_TABLE: u32 = 0x000d_d2e4;
/// Its targets: state 1, state 3, the states that only set the flag, and
/// states 4 and 5.
const STATE_ONE: u32 = 0x000d_d246;
const STATE_THREE: u32 = 0x000d_d25d;
const STATE_FLAG: u32 = 0x000d_d26b;
const STATE_BODY: u32 = 0x000d_d279;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `dd0d0 (object: stack 0, record: stack 1, flag: stack 2)`.
pub async fn physics_input<H: BipedHost>(host: &mut H, object: u32, record: u32, flag: u32) {
    let b = host.body(object);
    let d = host.tag_data(host.read32(b));
    let word = at(b, host.read16(at(b, 0x33e)) as i16 as i32 as u32);

    let matrix = host.frame(guest_layout::object::NODE_MATRIX_SIZE);
    let vector = host.frame(16);
    host.world_matrix(object, matrix).await;
    let source = if (host.read32(at(d, 0xbc)) >> 11) & 1 != 0 { at(matrix, 4) } else { at(b, 0x168) };
    for i in 0..3 {
        let v = host.read32(at(source, 4 * i));
        host.write32(at(vector, 4 * i), v);
    }

    let held = f32::from(host.read8(at(b, 0x39c)) as i8) * tick_seconds(host);
    let short = f(host, K_45DD74) > held;
    let bits = host.read16(word);
    let both = (bits >> 2) & 1 != 0 && (bits >> 4) & 1 != 0;
    let flags = host.read16(at(b, 0xc0));
    let early = if (flags >> 2) & 1 != 0 || (flags >> 1) & 1 != 0 { host.read32(at(b, 0xb8)) } else { NONE };
    let supported = (flags >> 8) & 1 != 0;
    let landing = u32::from(landing_test(host, object));
    let component = host.read32(at(b, 0xb4));
    let args = [
        at(d, 0x264),
        component,
        early,
        landing,
        u32::from(both),
        u32::from(short),
        flag,
        at(matrix, 0x28),
        vector,
        at(b, 0x1b0),
    ];
    host.physics_prepare(record, at(b, 0x3dc), supported, args).await;

    let state = host.read8(at(b, 0x3dc));
    let target = host.read32(STATE_TABLE.wrapping_add(u32::from(state).wrapping_sub(1).wrapping_mul(4)));
    match target {
        STATE_ONE => {
            host.write8(at(record, 0x14), 1);
            let v = host.read32(at(b, 0x408));
            host.write32(at(record, 0x44), v);
        }
        STATE_THREE => {
            let set = host.read8(at(b, 0x34b)) != 0;
            host.write8(at(record, 0x48), u8::from(set));
            host.write8(at(record, 0x14), 1);
        }
        STATE_FLAG => host.write8(at(record, 0x14), 1),
        STATE_BODY => {
            let data = host.read32(host.read32(points::PHYSICS_COMPONENTS.base).wrapping_add(DATA));
            let slot = at(data, (component & 0xffff).wrapping_mul(0xa0));
            let index = host.read8(at(slot, 0x18));
            let count = host.read32(at(slot, 0x74)) as i32;
            let index = if (index as i8) >= 0 && i32::from(index as i8) < count { u32::from(index) } else { NONE };
            host.body_velocity(index, slot, vector).await;
            for i in 0..3 {
                let v = host.read32(at(vector, 4 * i));
                host.write32(at(record, 0x4c + 4 * i), v);
            }
            host.write8(at(record, 0x14), 1);
        }
        other => panic!("biped physics input: state {state} jumps to {other:#x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::fake::{Fake, block_on};
    use super::*;

    /// A biped at `1000` in `state` whose component is slot 5 of a
    /// components array at `2000`.
    fn biped(state: u8, target: u32) -> Fake {
        let mut f = Fake { body: 0x1000, ..Default::default() };
        f.write8(0x1000 + 0x3dc, state);
        f.put(STATE_TABLE + 4 * (u32::from(state) - 1), target);
        f.put(0x1000 + 0xb4, 0xe300_0005);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        f
    }

    #[test]
    fn states_4_and_5_hand_1d0870_the_component_record_with_the_rigid_body_index() {
        // `dd28e`: `add ecx, esi` leaves the record in `ecx`, which
        // `1d0870` reads at its first instruction (`mov edx, [ecx+4]`).
        let slot = 0x2000 + 5 * 0xa0;
        let mut f = biped(4, STATE_BODY);
        f.write8(slot + 0x18, 2);
        f.put(slot + 0x74, 3);
        block_on(physics_input(&mut f, 1, 0x4000, 0));
        assert_eq!(f.log, [format!("body_velocity(0x2, {slot:#x})")]);
        assert_eq!(f.read8(0x4000 + 0x14), 1);

        // An index outside the component's bodies is none.
        let mut f = biped(5, STATE_BODY);
        f.write8(slot + 0x18, 3);
        f.put(slot + 0x74, 3);
        block_on(physics_input(&mut f, 1, 0x4000, 0));
        assert_eq!(f.log, [format!("body_velocity(0xffffffff, {slot:#x})")]);
    }

    #[test]
    fn state_1_stores_the_body_word_and_calls_nothing_more() {
        let mut f = biped(1, STATE_ONE);
        f.put(0x1000 + 0x408, 0x1234);
        block_on(physics_input(&mut f, 1, 0x4000, 0));
        assert!(f.log.is_empty());
        assert_eq!(f.read32(0x4000 + 0x44), 0x1234);
        assert_eq!(f.read8(0x4000 + 0x14), 1);
    }
}
