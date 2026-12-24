//! Descriptor callbacks whose complete effect is local to the actor or request.
//! A slot names its actual callback even when more than one descriptor shares it.

use crate::l2::{self, NONE, rd16, rd32, wr16, wr32};
use crate::{AiCx, fp};
use sim_world::Handle;

/// Enter callbacks run before the current stack is retired. A recognised callback
/// can reject a request. Only an unported descriptor requires a guest call.
pub(super) fn initialise(
    function: u32,
    cx: &mut AiCx,
    actor: Handle,
    request: Option<&mut [u32; 16]>,
) -> Option<bool> {
    match function {
        0x1a8380 => cx.actor_mut(actor).set_update_level(4),
        0x1b2310 => cx.actor_mut(actor).set_update_level(3),
        0x1c2120 => request.expect("action 129")[3] = 0,
        0x1ad590 => request.expect("action 84")[3] &= 0xff00,
        0x1b2de0 => request.expect("selector 4")[4] &= 0xff0000ff,
        0x1b09b0 => cx.actor_mut(actor).clear_behaviour_target(),
        0x1b3ee0 | 0x1c10f0 => {
            let r = request.expect("action target");
            r[3] &= !0xff;
            r[4] = NONE;
            let a = cx.actor_mut(actor);
            a.clear_behaviour_target();
            if function == 0x1b3ee0 {
                a.bytes[0x314] |= 1;
            } else {
                r[14] &= !0xffff;
                r[8] &= !0xff;
            }
        }
        0x1b1eb0 => {
            let r = request.expect("action 5");
            if r[3] & 0xff00 == 0 {
                r[4] = r[4] & !0xffff | 3;
            }
            let a = cx.actor_mut(actor);
            r[5] = rd32(&a.bytes, 0x418);
            a.set_o3f2(0);
            a.clear_behaviour_target();
        }
        0x1c0430 => {
            let r = request.expect("action 124");
            r[3] &= !0xff;
            r[4] = cx.tick.tick;
            r[5] = cx.tick.tick;
            r[6] &= !0xff;
            let a = cx.actor_mut(actor);
            r[7] = a.o338();
            a.clear_behaviour_target();
        }
        0x1b4490 => {
            let r = request.expect("selector 99");
            r[3] = cx.actor(actor).o338();
            r[4] &= !0xffff;
            r[5] &= !0xff0000;
            r[6] &= !0xff00;
        }
        0x256150 => {
            let Some(longest) = clump_timer(cx, actor) else {
                return Some(false);
            };
            let r = request.expect("action 112");
            r[3] = r[3] & !0xffff | u32::from(longest);
        }
        0x2571e0 => {
            let character = cx.actor(actor).character();
            if let Some(block) = cx.tags.l2.chain_block(character, 0xc4, function) {
                let seconds = l2::rdf(&block.data, 8);
                let ticks = l2::ticks(cx, if seconds > 0.0 { seconds } else { 5.0 });
                cx.actor_mut(actor).set_o318(0.0);
                let r = request.expect("action 121");
                r[3] = r[3] & !0xffff | u32::from(ticks as u16);
            }
        }
        0x1b7770 => {
            let a = cx.actor(actor);
            if a.o3b8() == 0 {
                return Some(false);
            }
            // 1e28b0 sets o3b8 only after it has found this block.
            let block = cx
                .tags
                .l2
                .chain_block(a.character(), 0x3c, function)
                .expect("1b7770: actor marked by 1e28b0 has a response block");
            let (lo, hi) = (l2::rdf(&block.data, 0x54), l2::rdf(&block.data, 0x58));
            if hi.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                return Some(false);
            }
            let scale = a.o3bc();
            let v = a.o3c0();
            let x = fp::x87();
            let span = x.sub(fp::ld(&x, hi), fp::ld(&x, lo));
            let random = x.mul(fp::rand_real(&x, cx.rng), span);
            let seconds = x.add(x.mul(random, fp::ld(&x, scale)), fp::ld(&x, lo));
            let ticks = duration_ticks(&x, cx, seconds);
            let r = request.expect("action 128");
            r[3] = r[3] & !0xffff | u32::from(ticks);
            r[4..7].copy_from_slice(&v.map(f32::to_bits));
        }
        0x1aebd0 | 0x1b7650 => {
            let a = cx.actor_mut(actor);
            let guarded = function == 0x1b7650;
            if guarded {
                if a.o225() != 0 {
                    return Some(false);
                }
                a.set_o220(0);
            }
            a.set_update_level(4);
            a.set_o3fe(3);
            a.reset_behaviour_entries(false);
            let r = request.expect("selector state");
            r[3] = r[3] & !0xff | u32::from(guarded);
        }
        0x256b60 | 0x1ac090 => {
            let x = fp::x87();
            let duration = fp::rand_range(&x, cx.rng, 2.0, 4.0);
            let ticks = duration_ticks(&x, cx, duration);
            let r = request.expect("timed action");
            if function == 0x256b60 {
                r[3] = r[3] & !0xffff | u32::from(ticks);
            } else {
                r[3] = r[3] & 0xffff | u32::from(ticks) << 16;
                r[14] &= !0xff00;
            }
        }
        0x1aefc0 => {
            let x = fp::x87();
            let duration = fp::rand_range(&x, cx.rng, 3.0, 10.0);
            // 1af036 spills seconds to a float before scaling by the tick rate.
            let ticks = l2::ticks(cx, f32::from_bits(x.store32(duration))) as u16;
            let r = request.expect("action 15");
            r[3] = r[3] & 0xffff | u32::from(ticks) << 16;
            r[4] = u32::from(l2::ticks(cx, 0.2) as u16);
            r[5] = u32::from(cx.actor(actor).bytes[0x5d4] == 0) << 8;
            r[13] &= !0xff;
        }
        0x1befd0 => {
            let x = fp::x87();
            let duration = fp::rand_range(&x, cx.rng, 3.0, 5.0);
            let delay = fp::rand_range(&x, cx.rng, 0.0, 0.5);
            let ticks = duration_ticks(&x, cx, duration);
            let delay = l2::ticks(cx, f32::from_bits(x.store32(delay))) as u16;
            let r = request.expect("action 10");
            r[3] = crate::actors::WORD_470FA0;
            r[4] = u32::from(ticks) | u32::from(delay) << 16;
            cx.actor_mut(actor).clear_behaviour_target();
        }
        _ => return None,
    }
    Some(true)
}

/// 256150 inherits the longest positive timer among the clump's other
/// active instances of action 112. A clump with no such peers starts at zero.
fn clump_timer(cx: &AiCx, actor: Handle) -> Option<u16> {
    let clump = cx.actor(actor).clump();
    if clump == NONE {
        return None;
    }
    let mut longest = 0i16;
    let mut next = l2::clump(cx.ai, clump).first_actor();
    while next != NONE {
        let peer = Handle::from_raw(next);
        let a = cx.actor(peer);
        next = a.next_in_clump();
        if peer.index() == actor.index() {
            continue;
        }
        let index = super::table::actor_executing_layer(cx, peer, 112) as i16;
        if index >= 0 {
            longest = longest.max(rd16(a.layer(index), 0xc) as i16);
        }
    }
    Some(longest as u16)
}

/// The duration stays on the x87 until the product is stored and reloaded
/// as single precision, then rounded to the nearest whole tick.
fn duration_ticks(x: &fp::X87, cx: &AiCx, duration: fp::St) -> u16 {
    let ticks = x.mul(duration, x.int(i64::from(cx.tick.rate_hz as i16)));
    x.fist32(x.load32(x.store32(ticks))) as u16
}

/// Exit, notification and action callbacks. Return whether the function ran.
pub(crate) fn event(
    function: u32,
    cx: &mut AiCx,
    actor: Handle,
    layer: i16,
    argument: u32,
    tick: u32,
) -> bool {
    match function {
        0x24dc50 | 0x2dae30 => {} // ret 8, ret 12
        0x1b4f10 | 0x1b68b0 | 0x1b68f0 | 0x1b8460 | 0x1bb530 | 0x1bdfd0 | 0x257cb0 => {
            super::joint::notify(cx, actor, layer, function, argument)
        }
        0x255520 => {
            let unit = cx.actor(actor).unit();
            let body = cx.obj_mut(unit);
            let flags = body.unit_field(sim_objects::UnitPart::FLAGS);
            body.set_unit_field(sim_objects::UnitPart::FLAGS, flags & !(1 << 21));
        }
        0x2562c0 => {
            let other = cx.actor(actor).other();
            if other != NONE {
                crate::swarms::swarm_mut(cx, other).set_o1c(0);
            }
        }
        0x1c04c0 => wr32(&mut cx.actor_mut(actor).bytes, 0x1f4, tick),
        0x1ab3a0 => wr32(&mut cx.actor_mut(actor).bytes, 0x1f8, tick),
        0x1abd70 => wr32(&mut cx.actor_mut(actor).bytes, 0x3e8, tick),
        0x1c1640 => cx.actor_mut(actor).set_o354(0),
        0x1be6b0 => cx.actor_mut(actor).set_o228(0),
        0x1b5dd0 => wr16(&mut cx.actor_mut(actor).bytes, 0x220, 0),
        0x1b5790 => cx.actor_mut(actor).set_o344(NONE),
        0x1b5fe0 => cx.actor_mut(actor).bytes[0x484] = 1,
        0x1b7850 => {
            let r = cx.actor_mut(actor).layer_mut(layer);
            let next = rd16(r, 0xc).wrapping_sub(1);
            wr16(r, 0xc, next);
        }
        0x1ac360 => {
            let r = cx.actor_mut(actor).layer_mut(layer);
            let left = rd16(r, 0xe);
            if left as i16 > 0 {
                wr16(r, 0xe, left - 1);
            }
        }
        0x1c1520 | 0x1c1990 | 0x1c0b60 => {
            let at = match function {
                0x1c1520 => 0x10,
                0x1c1990 => 0xc,
                _ => 0x1c,
            };
            let r = cx.actor_mut(actor).layer_mut(layer);
            if rd32(r, at) == argument {
                wr32(r, at, NONE);
            }
        }
        0x1b22e0 | 0x1bf3d0 | 0x1b06f0 => {
            let at = match function {
                0x1b22e0 => 0x14,
                0x1bf3d0 => 0xc,
                _ => 0x10,
            };
            let r = cx.actor_mut(actor).layer_mut(layer);
            if argument as u8 == 0 || r[at + 3] & 0x80 != 0 {
                wr32(r, at, crate::actors::WORD_470FA0);
            }
        }
        0x1be9d0 => wr32(cx.actor_mut(actor).layer_mut(layer), 0x10, NONE),
        0x1b4480 => wr32(cx.actor_mut(actor).layer_mut(layer), 0x2c, NONE),
        0x1ad4a0 => cx.actor_mut(actor).layer_mut(layer)[0x25] = 0,
        0x1ae350 => cx.actor_mut(actor).layer_mut(layer)[0x12] = 0,
        0x1be020 => {
            let r = cx.actor_mut(actor).layer_mut(layer);
            r[0x1c] &= !0x10;
            wr32(r, 0x38, 0);
        }
        _ => return super::action::control(cx, actor, layer, function),
    }
    true
}
