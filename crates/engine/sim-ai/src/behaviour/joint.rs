//! Joint behaviours (lane 6): `26e3d0` to `26f150`.

use crate::entry::{Entry, Port};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

use crate::AiCx;
use crate::l2::{self, NONE, rd16, rd32, wr16, wr32};
use sim_world::Handle;

/// Release references shared by the layer and its joint record. The layer may
/// retain an independent reference after the actor's own slots are cleared.
pub(super) fn notify(cx: &mut AiCx, actor: Handle, layer: i16, function: u32, removed: u32) {
    let raw = rd32(cx.actor(actor).layer(layer), 0x10);
    if function == 0x1b4f10 {
        let r = cx.actor_mut(actor).layer_mut(layer);
        if rd32(r, 0x24) == removed {
            wr32(r, 0x24, NONE);
        }
        if raw != NONE {
            let j = l2::joint_mut(cx.ai, raw);
            if j.o88() == removed {
                j.set_o88(NONE);
            }
        }
        return;
    }

    let joint = l2::joint_mut(cx.ai, raw);
    match function {
        0x1b68f0 => {
            if joint.o94() == 1 {
                joint.set_o84(NONE);
            }
        }
        0x1b68b0 => {
            if joint.o84() == removed {
                joint.set_o84(NONE);
            }
        }
        0x1b8460 => {
            if joint.o80() == removed {
                joint.set_o80(NONE);
            }
        }
        0x257cb0 => {
            if joint.o80() == removed || joint.o84() == removed {
                joint.set_o80(NONE);
                joint.set_o84(NONE);
            }
        }
        0x1bb530 | 0x1bdfd0 => {
            let shared = joint.o80() == removed;
            let r = cx.actor(actor).layer(layer);
            let flags = rd16(r, 0x1c);
            let local = if function == 0x1bb530 {
                rd32(r, 0x1c) == removed
            } else {
                flags & 1 != 0 && rd32(r, 0x20) == removed
            };
            if shared || local {
                l2::joint_mut(cx.ai, raw).set_o80(NONE);
                let r = cx.actor_mut(actor).layer_mut(layer);
                if function == 0x1bb530 {
                    wr32(r, 0x1c, NONE);
                } else {
                    wr16(r, 0x1c, flags & !0x11);
                    wr32(r, 0x20, NONE);
                }
            }
        }
        _ => unreachable!("joint notification {function:#x}"),
    }
}
