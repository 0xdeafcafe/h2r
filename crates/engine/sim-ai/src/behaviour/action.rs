//! Action callbacks selected by the live behaviour descriptor.

use crate::entry::{Entry, Port};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

use crate::l2::{self, NONE, rd_vec, rd16, rd32, wr_vec, wr16, wr32, wrf};
use crate::records::Actor;
use crate::{AiCx, foreign, fp};
use sim_world::Handle;

#[derive(Clone, Copy)]
pub struct LookMode(u16);

impl LookMode {
    const NEUTRAL: Self = Self(0);
    pub const FOLLOW_TARGET: Self = Self(2);
    pub const DIRECTION: Self = Self(4);
    const OBJECT: Self = Self(6);
}

/// The actor's look priority and mode. The intervening word is independent.
#[derive(Clone, Copy)]
pub struct LookRequest {
    priority: u16,
    mode: LookMode,
}

impl LookRequest {
    pub const fn new(priority: u16, mode: LookMode) -> Self {
        Self { priority, mode }
    }

    /// The two actor fields, in write order.
    pub const fn actor_words(self) -> [(u32, u16); 2] {
        [(0x41c, self.priority), (0x420, self.mode.0)]
    }
}

fn look(a: &mut Actor, request: LookRequest) {
    for (offset, value) in request.actor_words() {
        wr16(&mut a.bytes, offset as usize, value);
    }
}

fn direction(a: &mut Actor, v: [f32; 3]) {
    look(a, LookRequest::new(4, LookMode::DIRECTION));
    wr_vec(&mut a.bytes, 0x424, v);
}

fn pose(a: &mut Actor, v: [f32; 3]) {
    a.bytes[0x456] = 1;
    wr_vec(&mut a.bytes, 0x458, v);
}

/// 1b7860 accepts the stored vector only when its dot product with the
/// actor's facing exceeds the double at 45de18. Retail adds z and y first.
fn faces(a: &Actor, v: [f32; 3]) -> bool {
    let x = fp::x87();
    let facing = rd_vec(&a.bytes, 0x290);
    let term = |i: usize| x.mul(fp::ld(&x, v[i]), fp::ld(&x, facing[i]));
    let dot = x.add(x.add(term(2), term(1)), term(0));
    fp::above(&x, dot, x.div(x.int(1), x.int(10)))
}

/// 1b21f0, 1bf360 and 1c22c0 share the direct target test. Action 5
/// also follows a tracked target when the observation permits it.
fn follow_target(cx: &mut AiCx, actor: Handle, function: u32) {
    let a = cx.actor(actor);
    let target = a.o338();
    let track_target = function == 0x1b21f0;
    if target != NONE && (!track_target || a.level2() > 1) {
        let reference = l2::prop_ref(cx.ai, target);
        if matches!(reference.o24(), 1 | 2) {
            let a = cx.actor_mut(actor);
            let priority = if function == 0x1c22c0 { 4 } else { 3 };
            look(a, LookRequest::new(priority, LookMode::FOLLOW_TARGET));
            a.bytes[0x488] = 1;
            return;
        }
        if track_target && reference.track() != NONE {
            let t = l2::track_block(l2::track(cx.ai, reference.track()));
            if rd16(t, 0) as i16 >= 5 || (t[0x69] != 0 && t[0x4c] != 0) {
                look(
                    cx.actor_mut(actor),
                    LookRequest::new(2, LookMode::FOLLOW_TARGET),
                );
            }
        }
    }
    if track_target {
        let a = cx.actor_mut(actor);
        a.bytes[0x484] = 1;
        a.bytes[0x4a1] = 1;
    }
}

fn object_target(cx: &mut AiCx, actor: Handle, layer: i16) {
    let a = cx.actor(actor);
    let object = a.o5ac();
    let active = a.layer(layer)[12] != 0;
    if active {
        cx.actor_mut(actor).bytes[0x480] = 1;
    }
    if object == NONE {
        return;
    }
    if active {
        let position = cx.obj(object).field(foreign::OBJECT_POSITION_30);
        let a = cx.actor_mut(actor);
        a.bytes[0x488] = 1;
        a.bytes[0x48c] = 1;
        a.bytes[0x4a0] = 1;
        wr_vec(&mut a.bytes, 0x490, position);
        wr16(&mut a.bytes, 0x49c, u16::MAX);
    }
    let a = cx.actor_mut(actor);
    look(
        a,
        LookRequest::new(if active { 4 } else { 2 }, LookMode::OBJECT),
    );
    wr32(&mut a.bytes, 0x424, object);
}

fn timed_target(cx: &mut AiCx, actor: Handle, layer: i16) {
    let a = cx.actor(actor);
    let r = a.layer(layer);
    if r[0x11] != 0 || (r[0x10] != 0 && l2::prop_ref(cx.ai, a.o338()).o28() < 1.25) {
        cx.actor_mut(actor).layer_mut(layer)[0x11] = 1;
    } else {
        let recent = l2::prop_ref(cx.ai, a.o338()).o28() < 2.5;
        let a = cx.actor_mut(actor);
        if recent {
            a.bytes[0x44a] = 1;
        }
        a.bytes[0x483] = 1;
    }
    let a = cx.actor_mut(actor);
    look(a, LookRequest::new(4, LookMode::FOLLOW_TARGET));
    a.bytes[0x449] = 1;
}

/// 1aa6e0 is also the first half of 1ab300. The latter consumes a
/// pending layer request and copies the four words to the actor.
fn aim(a: &mut Actor, layer: i16, pending: bool) {
    look(a, LookRequest::new(4, LookMode::FOLLOW_TARGET));
    a.set_o3e0(0);
    if a.o50c() != 0 && a.o504() == 1 {
        a.bytes[0x44d] = 1;
    }
    if pending && a.layer(layer)[0x18] != 0 {
        let data: [u8; 16] = a.layer(layer)[0x1c..0x2c].try_into().unwrap();
        a.bytes[0x464..0x467].fill(1);
        a.bytes[0x468..0x478].copy_from_slice(&data);
        let r = a.layer_mut(layer);
        r[0x17] = 1;
        r[0x18] = 0;
        wr16(r, 0x1a, 0);
    }
}

/// The action's descriptor slots at +0x44 (before 1e3860) and +0x48 (after).
pub(super) fn control(cx: &mut AiCx, actor: Handle, layer: i16, function: u32) -> bool {
    match function {
        0x1a94b0 => {
            let target = cx.actor(actor).o338();
            let tracked = target != NONE
                && crate::perception::prop_view_get(cx, target)
                    .is_some_and(|t| rd16(l2::track_block(l2::track(cx.ai, t)), 0) as i16 >= 6);
            let a = cx.actor_mut(actor);
            if tracked {
                a.bytes[0x488] = 1;
                look(a, LookRequest::new(4, LookMode::FOLLOW_TARGET));
            } else {
                let mode = if a.o358() as i16 > 0 {
                    LookMode(5)
                } else {
                    LookMode::FOLLOW_TARGET
                };
                look(a, LookRequest::new(2, mode));
            }
        }
        0x1aa6e0 | 0x1ab300 => aim(cx.actor_mut(actor), layer, function == 0x1ab300),
        0x1ab2c0 => {
            let a = cx.actor(actor);
            let r = a.layer(layer);
            if r[0x17] != 0 && r[0x12] == 0 && a.o264() == 0 {
                let value = rd16(r, 0x1a).wrapping_add(1);
                wr16(cx.actor_mut(actor).layer_mut(layer), 0x1a, value);
            }
        }
        0x1ac380 => {
            let unit = cx.actor(actor).unit();
            let offset = i32::from(cx.obj(unit).field(foreign::UNIT_346)) + 0x36;
            let state = l2::body_u16(cx, unit, offset as u32);
            let a = cx.actor_mut(actor);
            look(a, LookRequest::new(4, LookMode::FOLLOW_TARGET));
            if state == 7 {
                a.bytes[0x488] = 1;
            }
        }
        0x1b0c70 => {
            let a = cx.actor_mut(actor);
            if a.o270() != 4 {
                if a.level2() >= 7 {
                    a.bytes[0x488] = 1;
                    look(a, LookRequest::new(3, LookMode::FOLLOW_TARGET));
                } else {
                    look(a, LookRequest::new(2, LookMode::FOLLOW_TARGET));
                }
            }
        }
        0x1b21f0 | 0x1bf360 | 0x1c22c0 => follow_target(cx, actor, function),
        0x1b3540 | 0x1bce80 => {
            let a = cx.actor_mut(actor);
            a.bytes[0x4ae] = 1;
            a.bytes[0x484] = 1;
            if function == 0x1bce80 {
                a.bytes[0x485] = 1;
            }
            if a.o26c() != NONE {
                wrf(&mut a.bytes, 0x4b4, 0.6);
            }
        }
        0x1b7860 => {
            let a = cx.actor_mut(actor);
            a.set_o450(0x070000c9);
            let v = rd_vec(a.layer(layer), 0x10);
            if faces(a, v) {
                pose(a, v);
            }
            a.bytes[0x488] = 0;
            look(a, LookRequest::new(2, LookMode::NEUTRAL));
        }
        0x1bca20 => {
            let a = cx.actor_mut(actor);
            if a.o50c() != 0 {
                look(a, LookRequest::new(2, LookMode::NEUTRAL));
            }
        }
        0x1bcc10 => {
            let a = cx.actor(actor);
            if a.o504() == 2 {
                let key = rd32(&a.bytes, 0x418);
                crate::props::third::actor_discard_firing_position(cx, actor, 0, key);
            }
        }
        0x1bcc50 => {
            let a = cx.actor_mut(actor);
            look(a, LookRequest::new(3, LookMode::FOLLOW_TARGET));
            a.bytes[0x4ae] = 1;
            a.bytes[0x488] = 1;
        }
        0x1bd1e0 => direction(cx.actor_mut(actor), fp::FORWARD),
        0x1be1e0 => object_target(cx, actor, layer),
        0x1c0230 | 0x1c14b0 => {
            let a = cx.actor_mut(actor);
            let r = a.layer(layer);
            if function == 0x1c0230 {
                if r[0x1b] != 0 {
                    let v = rd_vec(r, 0x1c);
                    direction(a, v);
                }
            } else if a.o504() == 2 && r[0x20] != 0 {
                let v = rd_vec(r, 0x14);
                direction(a, v);
                a.bytes[0x44d] = 1;
            }
        }
        0x1c18f0 => timed_target(cx, actor, layer),
        0x255660 | 0x257010 => {
            let a = cx.actor_mut(actor);
            if function == 0x255660 {
                let v = rd_vec(a.layer(layer), 0x10);
                a.set_o450(0x04000089);
                pose(a, v);
            } else {
                let v = rd_vec(&a.bytes, 0x290);
                a.set_o450(0x06000085);
                a.set_o454(0);
                pose(a, v);
            }
        }
        0x256460 | 0x2564e0 | 0x256680 => {
            let a = cx.actor_mut(actor);
            let target = a.o338();
            a.bytes[0x4a4] = match function {
                0x256460 => 6,
                0x2564e0 => 1,
                _ => 3,
            };
            a.bytes[0x4a5] = 2;
            wr32(&mut a.bytes, 0x4a8, target);
        }
        _ => return false,
    }
    true
}
