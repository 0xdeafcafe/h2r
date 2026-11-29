//! The biped's physics input `dd0d0` (docs/engine/sim-world-design.md, slice
//! K3): the record the physics step `1e68a0` takes, and the state's share of
//! its answer.
//!
//! The input velocity is `ba160`'s when definition `+bc` bit 11 is set, else
//! body `+168`. `1e68a0` takes it with the body's `+1b0`, a buffer, the
//! flag, whether the counter `+39c` is below `[45dd74]` seconds, whether the
//! word at body `+ (i16) [+33e]` has bits 2 and 4, the landing test `e4050`,
//! the early mover (body `+b8` when `+c0` bit 1 or 2 is set, else none),
//! body `+b4` and definition `+264`, with `eax` the record, `ecx` the
//! address of body `+3dc` and `bl` body `+c1` bit 0. Then, by the state
//! (the image's jump table, by the state less 1): 1 stores body `+408` at
//! record `+44`; 3 the bit `+34b != 0` at `+48`; 4 and 5 the component's
//! rigid-body index (or none) through `1d0870` into `+4c`; every state sets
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

    let velocity = host.frame(16);
    let vector = host.frame(16);
    let buffer = host.frame(16);
    host.input_velocity(object, velocity).await;
    let source = if (host.read32(at(d, 0xbc)) >> 11) & 1 != 0 { at(velocity, 4) } else { at(b, 0x168) };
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
        buffer,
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
            host.body_velocity(index, vector).await;
            for i in 0..3 {
                let v = host.read32(at(vector, 4 * i));
                host.write32(at(record, 0x4c + 4 * i), v);
            }
            host.write8(at(record, 0x14), 1);
        }
        other => panic!("biped physics input: state {state} jumps to {other:#x}"),
    }
}
