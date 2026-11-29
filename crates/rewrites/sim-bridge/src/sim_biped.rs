//! The biped update's typed systems as entries (docs/engine/
//! sim-world-design.md, slice K3): the live [`BipedCalls`] host over the
//! entry's `Cx` and one entry per replaced point. The kernels are in
//! `sim_objects::biped`; each reads and writes the guest's memory in place
//! and awaits the guest functions it still needs, which the tables below
//! state with the registers each reads (all others dead).
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `e6830` | stack: object, `ret 4` | `al` did something |
//! | `e68c0` | `ecx` action, stack: object, `ret 4` | |
//! | `e2d80` | stack: object, `ret 4` | `al` |
//! | `e45e0` | `esi` object | |
//! | `e4c50` | `edi` object | |
//! | `de190` | `eax` object | |
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | an action callback | `eax` callback, `ecx` object, stack: object, index | `al` |
//! | `e6900` | `eax` object, `edi` `&request` (eight words) | |
//! | `e5930` | `eax` object | |
//! | `10f430` | `eax` 2, stack: object, four names, 0, 0 | |
//! | `bfa40` | `eax` object, stack: 0 | |
//! | `1faf30` | `eax` block | |
//! | `ba1d0` | `eax` object, `ecx` `&frame`, stack: 0 | the frame |
//! | `e4d90` | `edx` 2, stack: object, kind, float | |
//! | `10f820` | `eax` object | `al` |
//! | the marker transforms | `eax` body, `ebx` `&buffer`, `cl` 0, `esi` matrices, stack: object, name, 1 | `ax`; the buffer |
//! | `cba50` | `eax` object, stack: `&aim`, 0 | the aim |
//! | `de080` | `esi` node, `edx` `&aim`, `ecx` `&A`, `edi` `&B` | the frames |
//! | `25aad0` | `eax` actor, `edx` actors' data, `ecx` `&rate`, stack: `&rate` | the rate |
//! | `e4770` | `edi` object, `esi` body, stack: object | `al` |
//! | `badc0` | `eax` contact, stack: -1 | `eax` |
//! | `1c9c00` | `eax` contact | |
//! | `1fb6f0` | stack: object | `al` |

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped::{self, BipedHost};

use crate::callouts::{Scratch, call};

/// The label of the entries.
pub const LABEL: &str = "biped: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 6] = [
    &points::UNIT_ACTIONS_UPDATE,
    &points::BIPED_ACTION,
    &points::BIPED_TIMER_UPDATE,
    &points::BIPED_FALL_UPDATE,
    &points::BIPED_ANIMATION_STATE_UPDATE,
    &points::BIPED_LOOK_UPDATE,
];

const REQUEST: u32 = 0x000e_6900;
const TIMER_BEGIN: u32 = 0x000e_5930;
const TIMER_NOTICE: u32 = 0x0010_f430;
const TIMER_UNWAKE: u32 = 0x000b_fa40;
const TIMER_STATE_TWO: u32 = 0x001f_af30;
const FALL_IMPACT: u32 = 0x000e_4d90;
const LOOK_BLOCKED: u32 = 0x0010_f820;
const LOOK_BASIS: u32 = 0x000d_e080;
const CROUCH_RATE: u32 = 0x0025_aad0;
const JUMP: u32 = 0x000e_4770;
const CONTACT_ACCEPTS: u32 = 0x000b_adc0;
const CONTACT_NOTICE: u32 = 0x001c_9c00;
const CONTACT_TARGET: u32 = 0x001f_b6f0;

/// The live host: the guest's memory and guest calls through the entry's
/// `Cx`.
pub struct BipedCalls {
    cx: Cx,
}

impl BipedCalls {
    pub fn new(cx: Cx) -> Self {
        Self { cx }
    }

    fn put(&mut self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("biped: write {addr:#x}: {e:?}"));
    }
}

impl BipedHost for BipedCalls {
    fn read8(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn read16(&self, addr: u32) -> u16 {
        self.cx.read(|m| m.u16(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn read32(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn write8(&mut self, addr: u32, v: u8) {
        self.put(addr, &[v]);
    }
    fn write16(&mut self, addr: u32, v: u16) {
        self.put(addr, &v.to_le_bytes());
    }
    fn write32(&mut self, addr: u32, v: u32) {
        self.put(addr, &v.to_le_bytes());
    }

    async fn action_callback(&mut self, callback: u32, object: u32, index: u32) -> bool {
        let g = GuestCall::new(callback).eax(callback).ecx(object).args([object, index]);
        call(&self.cx, "biped action callback", g).await.eax as u8 != 0
    }
    async fn request_action(&mut self, object: u32, request: [u32; 8]) {
        let s = Scratch::new(&self.cx, 32);
        let bytes: Vec<u8> = request.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.put(s.at(0), &bytes);
        let g = s.below(GuestCall::new(REQUEST).eax(object).edi(s.at(0)));
        call(&self.cx, "biped action request e6900", g).await;
    }
    async fn timer_begin(&mut self, object: u32) {
        call(&self.cx, "biped timer e5930", GuestCall::new(TIMER_BEGIN).eax(object)).await;
    }
    async fn timer_notice(&mut self, object: u32, names: [u32; 4]) {
        let args = [object, names[3], names[2], names[1], names[0], 0, 0];
        call(&self.cx, "biped timer notice 10f430", GuestCall::new(TIMER_NOTICE).eax(2).args(args)).await;
    }
    async fn timer_unwake(&mut self, object: u32) {
        call(&self.cx, "biped timer bfa40", GuestCall::new(TIMER_UNWAKE).eax(object).args([0])).await;
    }
    async fn timer_state_two(&mut self, block: u32) {
        call(&self.cx, "biped timer 1faf30", GuestCall::new(TIMER_STATE_TWO).eax(block)).await;
    }
    async fn root_velocity(&mut self, object: u32) -> [u32; 3] {
        let s = Scratch::new(&self.cx, 12);
        self.put(s.at(0), &[0; 12]);
        let g = s.below(GuestCall::new(points::OBJECT_ROOT_VELOCITY.base).eax(object).ecx(s.at(0)).args([0]));
        call(&self.cx, "biped root velocity ba1d0", g).await;
        [self.read32(s.at(0)), self.read32(s.at(4)), self.read32(s.at(8))]
    }
    async fn fall_impact(&mut self, object: u32, kind: u32, weight: u32) {
        let g = GuestCall::new(FALL_IMPACT).edx(2).args([object, kind, weight]);
        call(&self.cx, "biped fall impact e4d90", g).await;
    }
    async fn look_blocked(&mut self, object: u32) -> bool {
        call(&self.cx, "biped look gate 10f820", GuestCall::new(LOOK_BLOCKED).eax(object)).await.eax as u8 != 0
    }
    async fn look_marker(&mut self, object: u32, body: u32, matrices: u32, name: u32, position: [u32; 3]) -> (bool, [u32; 3]) {
        let s = Scratch::new(&self.cx, 0x70);
        let mut buffer = [0u8; 0x70];
        for (i, w) in position.iter().enumerate() {
            buffer[0x60 + 4 * i..0x64 + 4 * i].copy_from_slice(&w.to_le_bytes());
        }
        self.put(s.at(0), &buffer);
        let g = s.below(
            GuestCall::new(points::SIM_MARKER_TRANSFORMS.base).eax(body).ebx(s.at(0)).ecx(0).esi(matrices).args([object, name, 1]),
        );
        let regs = call(&self.cx, "biped look marker", g).await;
        let found = regs.eax & 0xffff != 0;
        (found, [self.read32(s.at(0x60)), self.read32(s.at(0x64)), self.read32(s.at(0x68))])
    }
    async fn look_clamp(&mut self, object: u32, aim: [u32; 3]) -> [u32; 3] {
        let s = Scratch::new(&self.cx, 12);
        let bytes: Vec<u8> = aim.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.put(s.at(0), &bytes);
        let g = s.below(GuestCall::new(points::UNIT_CLAMP_DIRECTION.base).eax(object).args([s.at(0), 0]));
        call(&self.cx, "biped look clamp cba50", g).await;
        [self.read32(s.at(0)), self.read32(s.at(4)), self.read32(s.at(8))]
    }
    async fn look_basis(&mut self, node: u32, aim: [u32; 3]) -> ([u32; 2], [u32; 2]) {
        let s = Scratch::new(&self.cx, 0x30);
        let mut bytes = [0u8; 0x30];
        for (i, w) in aim.iter().enumerate() {
            bytes[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        self.put(s.at(0), &bytes);
        let g = s.below(GuestCall::new(LOOK_BASIS).esi(node).edx(s.at(0)).ecx(s.at(0x10)).edi(s.at(0x20)));
        call(&self.cx, "biped look basis de080", g).await;
        ([self.read32(s.at(0x10)), self.read32(s.at(0x14))], [self.read32(s.at(0x20)), self.read32(s.at(0x24))])
    }
    async fn crouch_rate(&mut self, actor: u32, actors: u32, rate: u32) -> u32 {
        let s = Scratch::new(&self.cx, 4);
        self.put(s.at(0), &rate.to_le_bytes());
        let g = s.below(GuestCall::new(CROUCH_RATE).eax(actor).edx(actors).ecx(s.at(0)).args([s.at(0)]));
        call(&self.cx, "biped crouch rate 25aad0", g).await;
        self.read32(s.at(0))
    }
    async fn jump(&mut self, object: u32, body: u32) -> bool {
        let g = GuestCall::new(JUMP).edi(object).esi(body).args([object]);
        call(&self.cx, "biped jump e4770", g).await.eax as u8 != 0
    }
    async fn contact_accepts(&mut self, contact: u32) -> u32 {
        call(&self.cx, "biped contact test badc0", GuestCall::new(CONTACT_ACCEPTS).eax(contact).args([u32::MAX])).await.eax
    }
    async fn contact_notice(&mut self, contact: u32) {
        call(&self.cx, "biped contact notice 1c9c00", GuestCall::new(CONTACT_NOTICE).eax(contact)).await;
    }
    async fn contact_target(&mut self, object: u32) -> bool {
        call(&self.cx, "biped contact target 1fb6f0", GuestCall::new(CONTACT_TARGET).args([object])).await.eax as u8 != 0
    }
}

/// `e6830 (object: stack 0) -> al`; `ret 4`.
pub async fn actions_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx);
    let did = biped::actions::actions_update(&mut host, object).await;
    Ok(Ret::new(u32::from(did), 4))
}

/// `e68c0 (action: ecx, object: stack 0)`; `ret 4`.
pub async fn action(cx: Cx) -> EntryResult {
    let (action, object) = (cx.entry().ecx, cx.arg(0)?);
    let mut host = BipedCalls::new(cx);
    biped::state::action(&mut host, object, action).await;
    Ok(Ret::new(0, 4))
}

/// `e2d80 (object: stack 0) -> al`; `ret 4`.
pub async fn timer_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx);
    let did = biped::state::timer_update(&mut host, object).await;
    Ok(Ret::new(u32::from(did), 4))
}

/// `e45e0 (object: esi)`.
pub async fn fall_update(cx: Cx) -> EntryResult {
    let object = cx.entry().esi;
    let mut host = BipedCalls::new(cx);
    biped::state::fall_update(&mut host, object).await;
    Ok(Ret::new(0, 0))
}

/// `e4c50 (object: edi)`.
pub async fn animation_state(cx: Cx) -> EntryResult {
    let object = cx.entry().edi;
    let mut host = BipedCalls::new(cx);
    biped::state::animation_state(&mut host, object).await;
    Ok(Ret::new(0, 0))
}

/// The guest functions the kernels call, declared so the lift keeps them.
const CALLS: [u32; 11] = [
    REQUEST,
    TIMER_BEGIN,
    TIMER_NOTICE,
    TIMER_UNWAKE,
    TIMER_STATE_TWO,
    FALL_IMPACT,
    points::OBJECT_ROOT_VELOCITY.base,
    LOOK_BLOCKED,
    LOOK_BASIS,
    points::SIM_MARKER_TRANSFORMS.base,
    points::UNIT_CLAMP_DIRECTION.base,
];

/// `de190 (object: eax)`.
pub async fn look_update(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let mut host = BipedCalls::new(cx);
    biped::look::look_update(&mut host, object).await;
    Ok(Ret::new(0, 0))
}

pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(&CALLS);
    b.raw()
        .implement_async(&points::UNIT_ACTIONS_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(actions_update(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::BIPED_ACTION, LABEL, |cx| -> EntryFuture { Box::pin(action(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_TIMER_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(timer_update(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_FALL_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(fall_update(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::BIPED_ANIMATION_STATE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(animation_state(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::BIPED_LOOK_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(look_update(cx)) }).replaces_guest();
}
