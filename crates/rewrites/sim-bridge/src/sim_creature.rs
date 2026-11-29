//! The creature update and post-physics update as typed entries (docs/
//! engine/sim-world-design.md, slice K3): the live [`CreatureCalls`] host
//! over the entry's `Cx` and one entry per replaced point. The kernels are
//! in `sim_objects::creature`; each reads and writes the guest's memory in
//! place and awaits the guest functions it still needs, which the tables
//! below state with the registers each reads (all others dead). The frame
//! the AI callees fill through pointers is the retail function's own, at the
//! same place under the entry's `esp` (`Scratch`, rounded up and aligned to
//! the entry's `esp`). `118b10` and its callee `211680` (with `290190`'s
//! body) are Rust: `sim_objects::creature::{state_flag, take_pending}`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `118700` | stack: object, `ret 4` | `al` |
//! | `118b80` | stack: object, `ret 4` | |
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | `b9dd0` | `eax` object, `esi` `&position` | the position |
//! | `118f90` | `edx` block | the block |
//! | `119380` | stack: object, `&block` | `al`; the block |
//! | `1197b0` | stack: object | |
//! | `ba1d0` | `eax` object, `ecx` `&frame`, stack: 0 | the frame |
//! | `1e5bb0` | `eax` block, `ecx` state, `edx` component, `edi` `&out`, `xmm0`, stack: 21 words | the out block |
//! | `1e6360` | `edi` `&out`, `xmm0`, stack: object, 0 | the out block |
//! | `1e5af0` | `eax` `&out`, `ecx` up, `edx` state, stack: forward | |
//! | `1e6120` | `eax` `&out`, `edx` state, `xmm0` 0, stack: 0, 0, flag, 0 | |
//! | `1e55d0` | `eax` `&block`, stack: state, `&out` | the block |
//! | `119bc0` | `eax` object | `al` |
//! | `1c4b00` | `eax` object, `ebx` `&velocity`, stack: 0, word | |
//! | `119500` | `eax` object, `edx` `&block`, stack: word | `edx` |
//! | `1195c0` | `edx` object, `ebx` the `edx` above | |
//! | `119c10` | stack: object | |
//! | `11a140` | `ebx` object | |
//! | `bba20` | `eax` object | |
//! | `d6bc0` | stack: object | |
//! | `baf80` | `ecx` object | `eax` the root |
//! | `1ec500` | `edi` object | `al` |
//! | `b77d0` | `esi` object, `eax` 0, stack: `&vector` (`spare`, `S - 16`) | |
//! | `1d1c10` | `esi` component | `al` |
//! | `1e68a0` | `eax` `&block`, `ecx` state, `bl` flag, stack: 10 words | the block |
//! | `1e5a60` | `eax` `&block`, `ecx` `&out`, `ebx` state | the out block |

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::creature::{self, CreatureHost, POST_FRAME, UPDATE_FRAME};

use crate::callouts::{Scratch, call};

/// The label of the entries.
pub const LABEL: &str = "creature: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 2] = [&points::CREATURE_UPDATE, &points::CREATURE_POST_UPDATE];

const FRAME_INIT: u32 = 0x0011_8f90;
const ATTACHMENTS: u32 = 0x0011_9380;
const UNPARENTED: u32 = 0x0011_97b0;
const AI_UPDATE: u32 = 0x001e_5bb0;
const AI_CONVERT: u32 = 0x001e_6360;
const AI_VECTORS: u32 = 0x001e_5af0;
const AI_IDLE: u32 = 0x001e_6120;
const AI_PHYSICS: u32 = 0x001e_55d0;
const SETTLE: u32 = 0x0011_9bc0;
const CONTACT: u32 = 0x001c_4b00;
const QUERY: u32 = 0x0011_9500;
const QUERY_AFTER: u32 = 0x0011_95c0;
const PARENT_CHECK: u32 = 0x0011_9c10;
const COUNTDOWN_END: u32 = 0x0011_a140;
const TIMER_END: u32 = 0x000d_6bc0;
const AI_HOOK: u32 = 0x001e_c500;
const PULL: u32 = 0x000b_77d0;
const COMPONENT_CHECK: u32 = 0x001d_1c10;
const AI_POST: u32 = 0x001e_68a0;
const AI_POST_OUT: u32 = 0x001e_5a60;

/// The live host: the guest's memory and guest calls through the entry's
/// `Cx`, with the retail frame as scratch.
pub struct CreatureCalls {
    cx: Cx,
    scratch: Scratch,
    frame: u32,
}

impl CreatureCalls {
    /// A host whose frame is `bytes` under the entry's `esp`.
    pub fn new(cx: Cx, bytes: u32) -> Self {
        let scratch = Scratch::new(&cx, bytes);
        let frame = cx.entry().esp.wrapping_sub(bytes);
        Self { cx, scratch, frame }
    }

    fn put(&mut self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("creature: write {addr:#x}: {e:?}"));
    }

    /// `g` made below the frame.
    async fn go(&self, what: &str, g: GuestCall) -> guest_layout::entry::Regs {
        call(&self.cx, what, self.scratch.below(g)).await
    }
}

impl CreatureHost for CreatureCalls {
    fn read8(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("creature: read {addr:#x}: {e:?}"))
    }
    fn read16(&self, addr: u32) -> u16 {
        self.cx.read(|m| m.u16(addr)).unwrap_or_else(|e| panic!("creature: read {addr:#x}: {e:?}"))
    }
    fn read32(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("creature: read {addr:#x}: {e:?}"))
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
    fn frame(&self) -> u32 {
        self.frame
    }

    async fn world_position(&mut self, object: u32, out: u32) {
        self.go("creature world position", GuestCall::new(points::OBJECT_WORLD_POSITION.base).eax(object).esi(out)).await;
    }
    async fn frame_init(&mut self, block: u32) {
        self.go("creature frame init 118f90", GuestCall::new(FRAME_INIT).edx(block)).await;
    }
    async fn attachments(&mut self, object: u32, out: u32) -> u8 {
        self.go("creature attachments 119380", GuestCall::new(ATTACHMENTS).args([object, out])).await.eax as u8
    }
    async fn unparented(&mut self, object: u32) {
        self.go("creature unparented 1197b0", GuestCall::new(UNPARENTED).args([object])).await;
    }
    async fn root_velocity(&mut self, object: u32, out: u32) {
        self.go("creature root velocity ba1d0", GuestCall::new(points::OBJECT_ROOT_VELOCITY.base).eax(object).ecx(out).args([0])).await;
    }
    async fn ai_update(&mut self, block: u32, state: u32, component: u32, out: u32, threshold: u32, args: [u32; 21]) {
        let g = GuestCall::new(AI_UPDATE).eax(block).ecx(state).edx(component).edi(out).xmm0(u128::from(threshold)).args(args);
        self.go("creature ai update 1e5bb0", g).await;
    }
    async fn ai_convert(&mut self, object: u32, out: u32, scale: u32) {
        let g = GuestCall::new(AI_CONVERT).edi(out).xmm0(u128::from(scale)).args([object, 0]);
        self.go("creature ai convert 1e6360", g).await;
    }
    async fn ai_vectors(&mut self, out: u32, up: u32, state: u32, forward: u32) {
        let g = GuestCall::new(AI_VECTORS).eax(out).ecx(up).edx(state).args([forward]);
        self.go("creature ai vectors 1e5af0", g).await;
    }
    async fn ai_idle(&mut self, out: u32, state: u32, flag: u32) {
        let g = GuestCall::new(AI_IDLE).eax(out).edx(state).xmm0(0).args([0, 0, flag, 0]);
        self.go("creature ai idle 1e6120", g).await;
    }
    async fn ai_physics(&mut self, block: u32, state: u32, out: u32) {
        let g = GuestCall::new(AI_PHYSICS).eax(block).args([state, out]);
        self.go("creature ai physics 1e55d0", g).await;
    }
    async fn settle(&mut self, object: u32) -> u8 {
        self.go("creature settle 119bc0", GuestCall::new(SETTLE).eax(object)).await.eax as u8
    }
    async fn contact(&mut self, object: u32, velocity: u32, word: u32) {
        let g = GuestCall::new(CONTACT).eax(object).ebx(velocity).args([0, word]);
        self.go("creature contact 1c4b00", g).await;
    }
    async fn query(&mut self, object: u32, block: u32, word: u32) -> u32 {
        let g = GuestCall::new(QUERY).eax(object).edx(block).args([word]);
        self.go("creature query 119500", g).await.edx
    }
    async fn query_after(&mut self, object: u32, block: u32) {
        self.go("creature query 1195c0", GuestCall::new(QUERY_AFTER).edx(object).ebx(block)).await;
    }
    async fn parent_check(&mut self, object: u32) {
        self.go("creature parent check 119c10", GuestCall::new(PARENT_CHECK).args([object])).await;
    }
    async fn countdown_end(&mut self, object: u32) {
        self.go("creature countdown end 11a140", GuestCall::new(COUNTDOWN_END).ebx(object)).await;
    }
    async fn wake(&mut self, object: u32) {
        self.go("creature wake bba20", GuestCall::new(points::OBJECT_WAKE_FOR_POST.base).eax(object)).await;
    }
    async fn timer_end(&mut self, object: u32) {
        self.go("creature timer end d6bc0", GuestCall::new(TIMER_END).args([object])).await;
    }

    async fn root(&mut self, object: u32) -> u32 {
        self.go("creature root baf80", GuestCall::new(points::OBJECT_ROOT.base).ecx(object)).await.eax
    }
    async fn ai_hook(&mut self, object: u32) -> u8 {
        self.go("creature ai hook 1ec500", GuestCall::new(AI_HOOK).edi(object)).await.eax as u8
    }
    async fn pull(&mut self, object: u32, vector: u32) {
        // The spare block lies under the frame: the callee's frame lies
        // under it.
        let under = Scratch { base: self.scratch.base, bytes: self.scratch.bytes + 16 };
        call(&self.cx, "creature pull b77d0", under.below(GuestCall::new(PULL).esi(object).eax(0).args([vector]))).await;
    }
    fn spare(&self) -> u32 {
        self.frame.wrapping_sub(16)
    }
    async fn component_check(&mut self, component: u32) -> u8 {
        self.go("creature component check 1d1c10", GuestCall::new(COMPONENT_CHECK).esi(component)).await.eax as u8
    }
    async fn ai_post(&mut self, block: u32, state: u32, flag: u32, args: [u32; 10]) {
        let g = GuestCall::new(AI_POST).eax(block).ecx(state).ebx(flag).args(args);
        self.go("creature ai post 1e68a0", g).await;
    }
    async fn ai_post_out(&mut self, block: u32, out: u32, state: u32) {
        let g = GuestCall::new(AI_POST_OUT).eax(block).ecx(out).ebx(state);
        self.go("creature ai post out 1e5a60", g).await;
    }
}

/// `118700 (object: stack 0) -> al`; `ret 4`.
pub async fn creature_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = CreatureCalls::new(cx, UPDATE_FRAME);
    let did = creature::update(&mut host, object).await;
    Ok(Ret::new(u32::from(did), 4))
}

/// `118b80 (object: stack 0)`; `ret 4`.
pub async fn creature_post_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = CreatureCalls::new(cx, POST_FRAME);
    creature::post_update(&mut host, object).await;
    Ok(Ret::new(0, 4))
}

/// The guest functions the kernels call, declared so the lift keeps them.
const CALLS: [u32; 24] = [
    points::OBJECT_WORLD_POSITION.base,
    FRAME_INIT,
    ATTACHMENTS,
    UNPARENTED,
    points::OBJECT_ROOT_VELOCITY.base,
    AI_UPDATE,
    AI_CONVERT,
    AI_VECTORS,
    AI_IDLE,
    AI_PHYSICS,
    SETTLE,
    CONTACT,
    QUERY,
    QUERY_AFTER,
    PARENT_CHECK,
    COUNTDOWN_END,
    points::OBJECT_WAKE_FOR_POST.base,
    TIMER_END,
    points::OBJECT_ROOT.base,
    AI_HOOK,
    PULL,
    COMPONENT_CHECK,
    AI_POST,
    AI_POST_OUT,
];

pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(&CALLS);
    // The opt-in creature probe's `before` (`game::actor_net::creature`)
    // answers a replica and otherwise continues into these; it never
    // transfers to the guest body, so they replace it.
    b.raw().implement_async(&points::CREATURE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(creature_update(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::CREATURE_POST_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(creature_post_update(cx)) })
        .replaces_guest();
}
