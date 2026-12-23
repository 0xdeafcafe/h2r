//! The creature update `118700` and post-physics update `118b80`
//! (docs/engine/sim-world/sim-world-design.md, slice K3): the `crea` descriptor's
//! slots `+40` and `+44`, each `async` over [`CreatureHost`]. The host
//! reads and writes the guest's memory (a creature's body is read in place,
//! byte for byte as retail does) and answers the guest functions a system
//! still needs; the live host is `sim_bridge::sim_creature`. The leaves
//! `118700` calls for its animation and timer steps (`119380`, `1197b0`,
//! `119bc0`, `119500`, `1195c0`, `11a140`) are [`leaves`] and
//! [`unparented`], over the same host.
//!
//! Both read and write a frame of the retail function's own: the blocks the
//! AI callees fill through pointers (`S` below), which the host gives as
//! [`CreatureHost::frame`] with the retail layout, so the callees see the
//! pointers they always did. Offsets in this page are from `S`.
//!
//! **`118700 (object: stack 0) -> al`; `ret 4`.** `S` is `esp` after
//! `sub esp, 1f0` and four pushes (0x200 below the entry's `esp`).
//! `+1c` the attachment block `119380` fills, `+28` the world position,
//! `+34` the root velocity, `+40` the AI physics block (`+4c..+58` its
//! velocity, `+58..+70` the new forward and up), `+b0` the AI update's out
//! block (`+100`, `+102` two words set to none; `+1e8..+1f4` the frame
//! vector it leaves).
//!
//! In order: the world position; unless body `+12c` bit 0, `118f90` and the
//! copy of the forward and up vectors (`+70`, `+7c`) to `+154`, `+160`
//! (else the result is 1); `119380`, OR into the result; `1197b0` when
//! unparented; the root velocity; the AI update (21 arguments); `1e6360`
//! and `1e5af0`, or `1e6120`, by definition `+d4` bit 4; `1e55d0`; with
//! that bit, the vectors copied back to `+70`, `+7c` and `1e5af0` again;
//! body `+12c` bit 4 from the squared length of the frame vector against a
//! constant; `119bc0`, and the physics velocity into body `+88`; `1c4b00`,
//! `119500`, `1195c0`; the timer at `+204` (counted down, refilled from the
//! tick rate, or none); the wake unless body `+10a` bit 2 and `+c1` bit 0
//! (storing the tick at `+bc` first); the word timer at `+206`; body `+12c`
//! bit 6 cleared. Without a physics component (body `+b4` none) it answers
//! 0 at once.
//!
//! **`118b80 (object: stack 0)`; `ret 4`.** `S` is `esp` after `sub esp,
//! 6c` and four pushes (0x7c below the entry's `esp`): `+14` the world
//! position, `+24` the AI post update's block (`+38` a byte set to 1,
//! `+68` a word of body `+1a8`; `1e5a60` leaves its flags byte at
//! `+18`, in the block it is given at `+14`).
//!
//! In order: the root ancestor and, unless its body `+c1` bit 0, `1ec500`
//! (body `+10a |= 20` when it answers); the world position; `118b10`;
//! `1d1c10`; unless either answered nonzero or body `+c0` bit 6 is clear,
//! return; the AI post update `1e68a0` (10 arguments) and `1e5a60`; the two
//! byte counters at `+130`, `+131` (one counts up to `fe`, the other is
//! cleared) and bit 0 of `+12d` and bit 7 of `+12c` from `1e5a60`'s flags
//! byte; then bit 5 of `+12c` from the counters against a time threshold.
//! Without a physics component it returns at once.

use guest_layout::datum::layout::DATA;
use guest_layout::tags::entry_layout;
use guest_layout::{Object, points};
use sim_tags::generated::layout::Crea;

pub mod leaves;
pub mod parent;
pub mod unparented;

/// The "none" handle and index.
pub const NONE: u32 = u32::MAX;

/// The bytes of `118700`'s frame under the entry's `esp` (`S` to the
/// return address).
pub const UPDATE_FRAME: u32 = 0x200;
/// The bytes of `118b80`'s frame under the entry's `esp`.
pub const POST_FRAME: u32 = 0x7c;

/// `.rdata`: the address of a pointer to the `f32` the AI update takes.
pub const STEP: u32 = 0x0051_e9c4;
/// `.rdata`: the float the AI update gets in `xmm0`, and `118b80`'s
/// threshold when definition `+d4` bit 3 is clear.
pub const THRESHOLD_CLEAR: u32 = 0x0045_dbc0;
/// `.rdata`: `118b80`'s threshold when definition `+d4` bit 3 is set.
pub const THRESHOLD_SET: u32 = 0x0045_dbd4;
/// `.rdata`: what both thresholds are multiplied by.
pub const THRESHOLD_SCALE: u32 = 0x0044_07b8;
/// `.rdata`: the squared speed above which body `+12c` bit 4 is set.
pub const MOVING: u32 = 0x0045_dbd8;
/// `.rdata`: what the tick rate (game time `+2`) is multiplied by to refill
/// the timer at body `+204`.
pub const TIMER_SCALE: u32 = 0x0045_dc5c;
/// `1.0f`, pushed as an argument.
const ONE: u32 = 0x3f80_0000;

/// What the creature systems need of the guest: its memory and the guest
/// functions they call. Every pointer argument is a guest address; the
/// registers each callee reads are stated, all others dead.
#[allow(async_fn_in_trait)]
pub trait CreatureHost {
    fn read8(&self, addr: u32) -> u8;
    fn read16(&self, addr: u32) -> u16;
    fn read32(&self, addr: u32) -> u32;
    fn write8(&mut self, addr: u32, v: u8);
    fn write16(&mut self, addr: u32, v: u16);
    fn write32(&mut self, addr: u32, v: u32);

    /// The body of `object` in guest memory
    /// (`[[objects] + 0x44] + (object & ffff) * 12 + 8`).
    fn body(&self, object: u32) -> u32 {
        let array = self.read32(points::OBJECTS.base);
        let data = self.read32(array.wrapping_add(DATA));
        self.read32(data.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8))
    }

    /// Resolve the body’s `crea` pointer without copying the definition.
    /// Retail reads the datum, the tag table, then the slot’s pointer,
    /// even for a stale salt or a null table. Fields stay live across calls.
    fn definition(&self, body: u32) -> Crea {
        let datum = self.read32(Object::DEFINITION.at(body));
        let tags = self.read32(points::TAG_ENTRIES.base);
        Crea::at(self.read32(entry_layout::data_field(tags, datum)))
    }

    /// `S`: the base of the entry's frame, [`UPDATE_FRAME`] or
    /// [`POST_FRAME`] bytes below the entry's `esp`, in guest memory the
    /// callees may read and write and that stays put across the calls.
    fn frame(&self) -> u32;

    /// `b9dd0` (`OBJECT_WORLD_POSITION`): `eax` the object, `esi` a
    /// three-word out block.
    async fn world_position(&mut self, object: u32, out: u32);
    /// `118f90`: `edx` the block at body `+13c` (0x30 bytes it fills).
    async fn frame_init(&mut self, block: u32);
    /// `119380`: stack: the object, a three-word out block (`S+1c`); `al`.
    /// The live host runs [`leaves::attachments`] (here and for the other
    /// leaves, the guest call only under a differential that stubs it).
    async fn attachments(&mut self, object: u32, out: u32) -> u8;
    /// `1197b0`: stack: the object ([`unparented::unparented`]).
    async fn unparented(&mut self, object: u32);
    /// `ba1d0` (`OBJECT_ROOT_VELOCITY`): `eax` the object, `ecx` a
    /// three-word out frame, stack: 0.
    async fn root_velocity(&mut self, object: u32, out: u32);
    /// `1e5bb0`, the AI update: `eax` the animation block, `ecx` body
    /// `+17c`, `edx` body `+b4`, `edi` the out block (`S+b0`), `xmm0`
    /// `threshold`, stack: the 21 words of `args`, first argument first.
    async fn ai_update(&mut self, block: u32, state: u32, component: u32, out: u32, threshold: u32, args: [u32; 21]);
    /// `1e6360`: `eax` the physics flags shifted right four bits, `edi` the
    /// out block, `xmm0` the float of body `+178`, stack: the object, 0.
    async fn ai_convert(&mut self, object: u32, out: u32, scale: u32, shifted_flags: u32);
    /// `1e5af0`: `eax` the out block, `ecx` body `+7c`, `edx` body
    /// `+17c`, stack: body `+70`.
    async fn ai_vectors(&mut self, out: u32, up: u32, state: u32, forward: u32);
    /// `1e6120`: `eax` the out block, `edx` body `+17c`, `xmm0` 0, stack:
    /// 0, 0, `flag` (body `+12c` bit 6), 0.
    async fn ai_idle(&mut self, out: u32, state: u32, flag: u32);
    /// `1e55d0`, the AI physics: `eax` a block (`S+40`) it fills, stack:
    /// body `+17c`, the out block.
    async fn ai_physics(&mut self, block: u32, state: u32, out: u32);
    /// `119bc0`: `eax` the object; `al` ([`leaves::settle`]).
    async fn settle(&mut self, object: u32) -> u8;
    /// `1c4b00`: `eax` the object, `ebx` the velocity block (`S+4c`),
    /// stack: 0, `word` (definition `+d4` with its low byte replaced by
    /// `119bc0`'s `al`).
    async fn contact(&mut self, object: u32, velocity: u32, word: u32);
    /// `119500`: `eax` the object, `edx` the attachment block (`S+1c`),
    /// stack: the word at `S+44`; the `edx` it leaves ([`leaves::query`]).
    async fn query(&mut self, object: u32, block: u32, word: u32) -> u32;
    /// `1195c0`: `edx` the object, `ebx` the `edx` `119500` left
    /// ([`leaves::query_after`]).
    async fn query_after(&mut self, object: u32, block: u32);
    /// Reserves `bytes` more of the stack under the frame for the calls
    /// that follow, until reserved again (0 ends it): `119c10`'s own frame.
    fn reserve(&mut self, bytes: u32);
    /// The object's type (the header's `+3`).
    fn kind(&self, object: u32) -> u8 {
        let array = self.read32(points::OBJECTS.base);
        let data = self.read32(array.wrapping_add(DATA));
        self.read8(data.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(3))
    }
    /// `bb050` (`OBJECT_SPATIAL_VISIT`), with the lists, types and capacity
    /// `119c10` passes: the number of handles it wrote at `out`.
    async fn spatial_visit(&mut self, location: u32, center: u32, radius: u32, out: u32) -> u16;
    /// `1df560`: `ecx` and `esi` whose low halves are the two words; `al`.
    async fn pair_test(&mut self, ecx: u32, esi: u32) -> u8;
    /// `1696d0`: `eax` the flags, `edi` the out block, `ebx` the hit index,
    /// `esi` as at `1df560`, stack: the object, the start, the direction, -1, -1; `al`.
    async fn ray(&mut self, object: u32, from: u32, direction: u32, out: u32, index: u32, esi: u32) -> u8;
    /// `d6660`: the damage record for tag `link`, written at `at`.
    async fn damage_record(&mut self, at: u32, link: u32);
    /// `d66d0`: stack: the object, the record's `+8`.
    async fn damage_fill(&mut self, object: u32, vector: u32);
    /// `d7b80` receives the registers left by the contact or countdown
    /// caller and six stack words (record, child, three words, pointer).
    async fn child_apply(&mut self, eax: u32, ecx: u32, esi: u32, args: [u32; 6]);
    /// `11d180`: `eax` and `esi` the vector, `ebx` body `+7c`, `edi` the
    /// out block, stack: the direction.
    async fn orient(&mut self, vector: u32, body_7c: u32, out: u32, direction: u32);
    /// `b75a0` (`CREATURE_PROBE_OBJECT_POSITION`): `eax` the position,
    /// `ecx` the forward, `edx` the up, stack: the object, a pointer, 0.
    async fn place(&mut self, position: u32, forward: u32, up: u32, object: u32, pointer: u32);
    /// `b93b0`: stack: the best contact, the object, a word.
    async fn b93b0(&mut self, best: u32, object: u32, word: u32);
    /// `b7740` (`OBJECT_SET_VELOCITY`): `eax` the object, `ecx` the
    /// vector, `edi` 0, stack: 0.
    async fn set_velocity(&mut self, object: u32, vector: u32);
    /// `b9b90`: `dl` 0, stack: the object.
    async fn replica_physics(&mut self, object: u32);
    /// `b7360` (`OBJECT_WAKE`): `eax` the object.
    async fn wake_now(&mut self, object: u32);
    /// `11a140`: `ebx` the object ([`leaves::countdown_end`]).
    async fn countdown_end(&mut self, object: u32);
    /// `bba20` (`OBJECT_WAKE_FOR_POST`): `eax` the object.
    async fn wake(&mut self, object: u32);
    /// `d6bc0`: stack: the object.
    async fn timer_end(&mut self, object: u32);

    /// `baf80` (`OBJECT_ROOT`): `ecx` the object; the root's handle.
    async fn root(&mut self, object: u32) -> u32;
    /// `1ec500`: `edi` the object; `al`.
    async fn ai_hook(&mut self, object: u32) -> u8;
    /// `b77d0`: `esi` the object, `eax` 0, stack: a three-word vector.
    async fn pull(&mut self, object: u32, vector: u32);
    /// A three-word block below the entry's frame that stays put across
    /// the calls: `118b10`'s own local in retail.
    fn spare(&self) -> u32;
    /// `1d1c10`: `esi` the physics component record; `al`.
    async fn component_check(&mut self, component: u32) -> u8;
    /// `1e68a0`, the AI post update: `eax` a block (`S+24`), `ecx` body
    /// `+17c`, `bl` `flag` (body `+c1` bit 0), stack: the ten words of
    /// `args`, first argument first.
    async fn ai_post(&mut self, block: u32, state: u32, flag: u32, args: [u32; 10]);
    /// `1e5a60`: `eax` the block `1e68a0` filled (`S+24`), `ecx` a block
    /// (`S+14`) whose flags byte (`+4`) it sets, `ebx` body `+17c`.
    async fn ai_post_out(&mut self, block: u32, out: u32, state: u32);

    // The callees of the leaves (`leaves`, `unparented`).
    /// `1cb710`: `esi` the animation block, stack: the five words of
    /// `args`; `ret 14`. The animation advances.
    async fn advance(&mut self, anim: u32, args: [u32; 5]);
    /// `2116c0`: `ecx` the object, stack: the block's two states; `ret 8`.
    async fn pending(&mut self, object: u32, first: u32, second: u32);
    /// `1cd070`: `eax` the state, `ecx` the animation block, stack: the
    /// five words of `args`; `ret 14`. Its `eax` (`al` 1 when installed).
    async fn install(&mut self, state: u32, anim: u32, args: [u32; 5]) -> u32;
    /// `ba350`: `esi` the object, stack: the rate's bits; `ret 4`. Its `eax`.
    async fn rate(&mut self, object: u32, rate: u32) -> u32;
    /// `1ccba0`: `eax` the animation block. Its `eax`.
    async fn transition_end(&mut self, anim: u32) -> u32;
    /// `1faf80`, the AI frame: `eax` the object, `ebx` the out vector,
    /// stack: the four words of `args`; `ret 10`. Its `eax`.
    async fn ai_frame(&mut self, object: u32, out: u32, args: [u32; 4]) -> u32;
    /// `118e80`: `eax` the object, `esi` the three-word out vector.
    async fn node_position(&mut self, object: u32, out: u32);
    /// `11f0d0`, the turn toward a target: `edi` the vector it starts
    /// from, `esi` the target, `ebx` the out vector, stack: `dt` and the
    /// two rates' bits; `ret c`.
    async fn turn(&mut self, from: u32, target: u32, out: u32, args: [u32; 3]);
    /// `11d180` with every register its own: `eax`, `esi`, `ebx`, `edi`,
    /// stack: the direction; `ret 4`. Its `eax`.
    async fn orient_from(&mut self, eax: u32, esi: u32, ebx: u32, edi: u32, direction: u32) -> u32;
    /// `11ce20`, the angle between two vectors: `ecx` and `edx` the
    /// vectors, `eax` as the caller leaves it; the angle in `xmm0`.
    async fn angle(&mut self, eax: u32, first: u32, second: u32) -> f32;
    /// `109290`: `edi` the object, `ebx` the facing vector, stack: the
    /// two words of `args`; `ret 8`.
    async fn type_vectors(&mut self, object: u32, facing: u32, args: [u32; 2]);

}

fn at(base: u32, off: u32) -> u32 {
    base.wrapping_add(off)
}

fn float(host: &impl CreatureHost, addr: u32) -> f32 {
    f32::from_bits(host.read32(addr))
}

/// `fld` the f32 and `fistp m32` under round to nearest; out of range or
/// NaN the x87 stores its integer indefinite.
fn fistp(v: f32) -> i32 {
    let r = v.round_ties_even();
    if (-2147483648.0..2147483648.0).contains(&r) { r as i32 } else { i32::MIN }
}

/// A read-modify-write of the byte at `addr`.
fn update_byte(host: &mut impl CreatureHost, addr: u32, f: impl FnOnce(u8) -> u8) {
    let v = f(host.read8(addr));
    host.write8(addr, v);
}

/// `118700 (object: stack 0) -> al`.
pub async fn update<H: CreatureHost>(host: &mut H, object: u32) -> u8 {
    let body = host.body(object);
    let definition = host.definition(body);
    let block = at(body, host.read16(at(body, 0x12a)) as i16 as i32 as u32);
    if host.read32(at(body, 0xb4)) == NONE {
        return 0;
    }
    let s = host.frame();
    host.write16(at(s, 0x100), 0xffff);
    host.write16(at(s, 0x102), 0xffff);
    let mut result = 0u8;
    host.world_position(object, at(s, 0x28)).await;
    if host.read8(at(body, 0x12c)) & 1 != 0 {
        result = 1;
    } else {
        host.frame_init(at(body, 0x13c)).await;
        for (from, to) in [(0x70, 0x154), (0x7c, 0x160)] {
            for i in [0, 4, 8] {
                let v = host.read32(at(body, from + i));
                host.write32(at(body, to + i), v);
            }
        }
    }
    result |= host.attachments(object, at(s, 0x1c)).await;
    if host.read32(at(body, 0x14)) == NONE {
        host.unparented(object).await;
    }
    host.root_velocity(object, at(s, 0x34)).await;

    // The AI update.
    let flags = definition.addr_of(Crea::PHYSICS_FLAGS);
    let w = host.read16(at(body, 0x12c));
    let c0 = host.read16(at(body, 0xc0));
    let step = host.read32(host.read32(STEP));
    let threshold = host.read32(THRESHOLD_CLEAR);
    let component = host.read32(at(body, 0xb4));
    let forward = at(body, 0x70);
    let args = [
        object,
        flags,
        0x0f,
        u32::from((c0 as u8 >> 6) & 1),
        0,
        1,
        0,
        u32::from((c0 >> 8) as u8 & 1),
        u32::from((w as u8 >> 5) & 1),
        u32::from((w >> 8) as u8 & 1),
        0,
        step,
        ONE,
        at(body, 0x148),
        at(s, 0x28),
        forward,
        at(body, 0x7c),
        forward,
        forward,
        at(s, 0x34),
        0,
    ];
    host.ai_update(block, at(body, 0x17c), component, at(s, 0xb0), threshold, args).await;
    // `1188a5` shifts eax, then tests al without masking the upper bits.
    let shifted_flags = host.read32(flags) >> 4;
    if shifted_flags & 1 != 0 {
        let scale = host.read32(at(body, 0x178));
        host.ai_convert(object, at(s, 0xb0), scale, shifted_flags).await;
        host.ai_vectors(at(s, 0xb0), at(body, 0x7c), at(body, 0x17c), forward).await;
    } else {
        let flag = u32::from((host.read8(at(body, 0x12c)) >> 6) & 1);
        host.ai_idle(at(s, 0xb0), at(body, 0x17c), flag).await;
    }
    host.ai_physics(at(s, 0x40), at(body, 0x17c), at(s, 0xb0)).await;
    if (host.read32(flags) >> 4) & 1 != 0 {
        for (to, from) in [(forward, 0x58), (at(body, 0x7c), 0x64)] {
            for i in [0, 4, 8] {
                let v = host.read32(at(s, from + i));
                host.write32(at(to, i), v);
            }
        }
        host.ai_vectors(at(s, 0xb0), at(body, 0x7c), at(body, 0x17c), forward).await;
    }

    // Moving: the squared length of the frame vector, in retail's order.
    let (a, b, c) = (float(host, at(s, 0x1e8)), float(host, at(s, 0x1ec)), float(host, at(s, 0x1f0)));
    let speed = (c * c + b * b) + a * a;
    let moving = speed > float(host, MOVING);
    update_byte(host, at(body, 0x12c), |f| if moving { f | 0x10 } else { f & 0xef });

    let settled = host.settle(object).await;
    let moved = host.body(object);
    for i in [0, 4, 8] {
        let v = host.read32(at(s, 0x4c + i));
        host.write32(at(moved, 0x88 + i), v);
    }
    host.contact(object, at(s, 0x4c), (flags & 0xffff_ff00) | u32::from(settled)).await;
    let word = host.read32(at(s, 0x44));
    let left = host.query(object, at(s, 0x1c), word).await;
    host.query_after(object, left).await;

    // The timer at `+204`.
    let skip = (host.read8(at(body, 0x10a)) >> 2) & 1 != 0 || host.read8(at(body, 0x144)) & 8 == 0;
    let parented = if !skip && host.read32(at(body, 0x14)) != NONE {
        true
    } else {
        if !skip {
            parent::parent_check(host, object).await;
        }
        host.read32(at(body, 0x14)) != NONE
    };
    if parented {
        let t = host.read8(at(body, 0x204)).wrapping_sub(1);
        host.write8(at(body, 0x204), t);
        if t == 0 {
            host.countdown_end(object).await;
            let time = host.read32(points::GAME_TIME.base);
            let rate = host.read16(at(time, 2)) as i16;
            let refill = f32::from(rate) * float(host, TIMER_SCALE);
            host.write8(at(body, 0x204), fistp(refill) as u8);
        }
        result = 1;
    } else {
        host.write8(at(body, 0x204), 0xff);
    }

    // The wake, unless the body sleeps by choice.
    if !((host.read8(at(body, 0x10a)) >> 2) & 1 != 0 && host.read8(at(body, 0xc1)) & 1 != 0) {
        let time = host.read32(points::GAME_TIME.base);
        let tick = host.read32(at(time, 8));
        host.write32(at(body, 0xbc), tick);
        host.wake(object).await;
        result = 1;
    }

    // The word timer at `+206`.
    let t = host.read16(at(body, 0x206));
    if t != 0 {
        let t = t.wrapping_sub(1);
        host.write16(at(body, 0x206), t);
        if (t as i16) <= 0 {
            host.timer_end(object).await;
        }
        result = 1;
    }
    update_byte(host, at(body, 0x12c), |f| f & 0xbf);
    result
}

/// `290190 (ecx: object, esi: out) -> al`: with no creature state word
/// (body `+134` zero) and a pending record (the byte at `+57` of the block
/// at the offset in body `+13a`), its three words (`+58`) go to `out`, the
/// pending byte clears and it answers 1. `211680` is this with the state
/// word tested first, which `state_flag` does the same.
pub fn take_pending(host: &mut impl CreatureHost, object: u32, out: u32) -> bool {
    let body = host.body(object);
    if host.read32(at(body, 0x134)) != 0 {
        return false;
    }
    let record = at(body, host.read16(at(body, 0x13a)) as i16 as i32 as u32);
    if record == 0 || host.read8(at(record, 0x57)) == 0 {
        return false;
    }
    for i in [0, 4, 8] {
        let v = host.read32(at(record, 0x58 + i));
        host.write32(at(out, i), v);
    }
    host.write8(at(record, 0x57), 0);
    true
}

/// `118b10 (object: eax) -> al`: 1 when the creature has the flag (body
/// `+144` bit 4), is not held (`+12c` bit 5 clear), has a state word
/// other than none (`+134`) and a pending record (`211680`, here
/// [`take_pending`] into the spare block), whose vector `b77d0` then
/// takes.
pub async fn state_flag<H: CreatureHost>(host: &mut H, object: u32) -> u8 {
    let body = host.body(object);
    if host.read8(at(body, 0x144)) & 0x10 == 0 {
        return 0;
    }
    if (host.read8(at(body, 0x12c)) >> 5) & 1 != 0 {
        return 0;
    }
    if host.read32(at(body, 0x134)) == NONE {
        return 0;
    }
    let block = host.spare();
    if !take_pending(host, object, block) {
        return 0;
    }
    host.pull(object, block).await;
    1
}

/// `118b80 (object: stack 0)`.
pub async fn post_update<H: CreatureHost>(host: &mut H, object: u32) {
    let body = host.body(object);
    let index = host.read32(at(body, 0xb4));
    if index == NONE {
        return;
    }
    let s = host.frame();
    let components = host.read32(points::PHYSICS_COMPONENTS.base);
    let data = host.read32(at(components, DATA));
    let component = at(data, (index & 0xffff).wrapping_mul(0xa0));
    let definition = host.definition(body);

    let root = host.root(object).await;
    let root_body = host.body(root);
    if host.read8(at(root_body, 0xc1)) & 1 == 0 && host.ai_hook(object).await != 0 {
        update_byte(host, at(body, 0x10a), |f| f | 0x20);
    }
    host.world_position(object, at(s, 0x14)).await;
    let state = state_flag(host, object).await;
    let checked = host.component_check(component).await;
    if checked == 0 && state == 0 && (host.read8(at(body, 0xc0)) >> 6) & 1 != 0 {
        return;
    }

    // The AI post update.
    let c0 = host.read16(at(body, 0xc0));
    let carried = if (c0 as u8 >> 2) & 1 != 0 || (c0 as u8 >> 1) & 1 != 0 { host.read32(at(body, 0xb8)) } else { NONE };
    let flags = definition.addr_of(Crea::PHYSICS_FLAGS);
    let args = [
        flags,
        host.read32(at(body, 0xb4)),
        carried,
        u32::from((host.read8(at(body, 0x12c)) >> 5) & 1),
        0,
        0,
        (object & 0xffff_ff00) | u32::from(state),
        at(s, 0x14),
        at(body, 0x70),
        at(body, 0x148),
    ];
    host.ai_post(at(s, 0x24), at(body, 0x17c), u32::from((c0 >> 8) as u8 & 1), args).await;
    let word = host.read32(flags);
    host.write8(at(s, 0x38), 1);
    if (word >> 4) & 1 == 0 {
        let v = host.read32(at(body, 0x1a8));
        host.write32(at(s, 0x68), v);
    }
    host.ai_post_out(at(s, 0x24), at(s, 0x14), at(body, 0x17c)).await;

    // The counters: ticks in this state (to `fe`), and the other cleared.
    let flag = host.read8(at(s, 0x18)) & 1 != 0;
    let (up, clear) = if flag { (0x130, 0x131) } else { (0x131, 0x130) };
    let n = (u32::from(host.read8(at(body, up))) + 1).min(0xfe);
    host.write8(at(body, clear), 0);
    host.write8(at(body, up), n as u8);
    update_byte(host, at(body, 0x12d), |f| if flag { f | 1 } else { f & 0xfe });
    update_byte(host, at(body, 0x12c), |f| if flag { f | 0x80 } else { f & 0x7f });

    let held = (host.read8(at(body, 0x12c)) >> 5) & 1 != 0;
    let set = (host.read32(flags) >> 3) & 1 != 0;
    let threshold = float(host, if set { THRESHOLD_SET } else { THRESHOLD_CLEAR });
    // `counter * [time+4] > threshold * scale`.
    let past = |host: &H, counter: u32| {
        let ticks = host.read8(at(body, counter));
        let time = host.read32(points::GAME_TIME.base);
        let limit = threshold * float(host, THRESHOLD_SCALE);
        f32::from(ticks) * float(host, at(time, 4)) > limit
    };
    if held {
        if past(host, 0x131) {
            update_byte(host, at(body, 0x12c), |f| f & 0xdf);
        }
    } else if state != 0 || past(host, 0x130) {
        update_byte(host, at(body, 0x12c), |f| f | 0x20);
    }
}
