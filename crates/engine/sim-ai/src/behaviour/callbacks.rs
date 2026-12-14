//! Descriptor callbacks whose complete effect is local to the actor or request.
//! A slot names its actual callback even when more than one descriptor shares it.

use crate::AiCx;
use crate::l2::{NONE, rd16, rd32, wr16, wr32};
use sim_world::Handle;

/// Initialisers that unconditionally accept. A request is present for the
/// non-root selectors and actions that initialise private layer data.
pub(super) fn initialise(
    function: u32,
    cx: &mut AiCx,
    actor: Handle,
    request: Option<&mut [u32; 16]>,
) -> bool {
    match function {
        0x1a8380 => cx.actor_mut(actor).set_update_level(4),
        0x1b2310 => cx.actor_mut(actor).set_update_level(3),
        0x1c2120 => request.expect("action 129")[3] = 0,
        0x1ad590 => request.expect("action 84")[3] &= 0xff00,
        0x1b2de0 => request.expect("selector 4")[4] &= 0xff0000ff,
        _ => return false,
    }
    true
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
        _ => return false,
    }
    true
}
