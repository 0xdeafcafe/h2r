//! The creature update and post-physics update as typed entries (docs/
//! engine/sim-world-design.md, slice K3): the live [`CreatureCalls`] host
//! over the entry's `Cx` and one entry per replaced point. The kernels are
//! in `sim_objects::creature`; each reads and writes the guest's memory in
//! place and awaits the guest functions it still needs, which the tables
//! below state with the registers each reads (all others dead). The frame
//! the AI callees fill through pointers is the retail function's own, at the
//! same place under the entry's `esp` (`Scratch`, rounded up and aligned to
//! the entry's `esp`). `118b10` and its callee `211680` (with `290190`'s
//! body), `119c10`, the world position `b9dd0`, the root velocity `ba1d0`
//! and the velocity setter `b7740` are Rust:
//! `sim_objects::creature::{state_flag, take_pending, parent::parent_check}`,
//! `sim_objects::world_position`, and `sim_objects::transforms` through
//! `crate::sim_transforms` (their callouts below the frame). So are the
//! leaves `119380`, `1197b0`, `119bc0`, `119500`, `1195c0` (with `119650`)
//! and `11a140` (`sim_objects::creature::{leaves, unparented}`): the update
//! calls them directly, and each is a typed entry of its own. A host built
//! with [`Leaves::Guest`] makes them guest calls instead, for the
//! differential against the lifted update, which stubs them on both sides.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `118700` | stack: object, `ret 4` | `al` |
//! | `118b80` | stack: object, `ret 4` | |
//! | `119380` | stack: object, `&block`, `ret 8` | `al`; the block |
//! | `1197b0` | stack: object, `ret 4` | `eax` |
//! | `119500` | `eax` object, `edx` `&block`, stack: word, `ret 4` | `edx` kept |
//! | `119bc0` | `eax` object | `al` |
//! | `1195c0` | `edx` object, `ebx` `&block` | `eax` |
//! | `11a140` | `ebx` object | |
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | `118f90` | `edx` block | the block |
//! | `1d09d0` (`ba1d0`'s) | `eax` index, `edx` component record, `ecx` `&frame` | the frame |
//! | `1e5bb0` | `eax` block, `ecx` state, `edx` component, `edi` `&out`, `xmm0`, stack: 21 words | the out block |
//! | `1e6360` | `eax` physics flags >> 4, `edi` `&out`, `xmm0`, stack: object, 0 | the out block |
//! | `1e5af0` | `eax` `&out`, `ecx` up, `edx` state, stack: forward | |
//! | `1e6120` | typed ground initializer from the state and crouch flag | the out block |
//! | `1e55d0` | `eax` `&block`, stack: state, `&out` | the block |
//! | `1c4b00` | `eax` object, `ebx` `&velocity`, stack: 0, word | |
//! | `bb050` | stack: 1, 3, body `+28`, `+30`, radius, `&hits`, 16 | `ax` the count |
//! | `1df560` | `cx`, `si` words | `al` |
//! | `1696d0` | `eax` `0x1800038`, `ebx` hit index, `esi` as at `1df560`, `edi` `&out`, stack: object, start, direction, -1, -1 | `al`, the out block |
//! | `d66d0` | stack: object, `&record + 8` | |
//! | `d7b80` | `eax`, `ecx`, `esi` as the caller leaves them, stack: `&record`, child, three words, a pointer | |
//! | `11d180` | `eax`, `esi` `&vector`, `ebx` body `+7c`, `edi` `&out`, stack: direction | |
//! | `b75a0` | `eax` position, `ecx` forward, `edx` up, stack: object, pointer, 0 | |
//! | `b93b0` | stack: best, object, word | |
//! | `b58c0` (`b7740`'s) | stack: entity, `10` | |
//! | `b9b90` | `dl` 0, stack: object | |
//! | `b7360` | `eax` object | |
//! | `bba20` | `eax` object | |
//! | `d6bc0` | stack: object | |
//! | `baf80` | `ecx` object | `eax` the root |
//! | `1ec500` | `edi` object | `al` |
//! | `b77d0` | `esi` object, `eax` 0, stack: `&vector` (`spare`, `S - 16`) | |
//! | `1d1c10` | `esi` component | `al` |
//! | `1e68a0` | typed initializer from the state and move input | the block |
//! | `1e5a60` | `eax` `&block`, `ecx` `&out`, `ebx` state | the out block |
//! | `1cb710` | `esi` the animation block, stack: `0xbf600`, object, three words | |
//! | `2116c0` | `ecx` object, stack: two states | |
//! | `1cd070` | `eax` state, `ecx` the animation block, stack: five words | `al` |
//! | `ba350` | `esi` object, stack: rate | |
//! | `1ccba0` | `eax` the animation block | `eax` |
//! | `1faf80` | `eax` object, `ebx` body `+154`, stack: four words | `eax` |
//! | `118e80` | `eax` object, `esi` `&out` | the out vector |
//! | `11f0d0` | `edi` from, `esi` target, `ebx` `&out`, stack: `dt`, two rates | the out vector |
//! | `11ce20` | `eax` as `11d180` left it, `ecx`, `edx` two vectors | `xmm0` |
//! | `109290` | `edi` object, `ebx` `&facing`, stack: two pointers | |

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_effects::damage;
use sim_objects::creature::parent::{QUERY_CAPACITY, QUERY_LISTS, QUERY_TYPES, RAY_FLAGS};
use sim_objects::biped::movement_block::{self, GroundInput, MoveInput};
use sim_objects::world_position;
use sim_objects::creature::{self, CreatureHost, NONE, POST_FRAME, UPDATE_FRAME, leaves, unparented};

use crate::callouts::{Scratch, call};
pub use crate::sim_device_use::Leaves;

/// The label of the entries.
pub const LABEL: &str = "creature: typed";

/// The points these replace.
pub const REPLACED: [&points::Point; 8] = [
    &points::CREATURE_UPDATE,
    &points::CREATURE_POST_UPDATE,
    &points::CREATURE_ATTACHMENTS,
    &points::CREATURE_UNPARENTED,
    &points::CREATURE_SETTLE,
    &points::CREATURE_QUERY,
    &points::CREATURE_QUERY_AFTER,
    &points::CREATURE_COUNTDOWN_END,
];

const FRAME_INIT: u32 = 0x0011_8f90;
const ATTACHMENTS: u32 = 0x0011_9380;
const UNPARENTED: u32 = 0x0011_97b0;
const AI_UPDATE: u32 = 0x001e_5bb0;
const AI_CONVERT: u32 = 0x001e_6360;
const AI_VECTORS: u32 = 0x001e_5af0;
const AI_PHYSICS: u32 = 0x001e_55d0;
const SETTLE: u32 = 0x0011_9bc0;
const CONTACT: u32 = 0x001c_4b00;
const QUERY: u32 = 0x0011_9500;
const QUERY_AFTER: u32 = 0x0011_95c0;
const PAIR_TEST: u32 = 0x001d_f560;
const RAY: u32 = 0x0016_96d0;
const DAMAGE_FILL: u32 = 0x000d_66d0;
const CHILD_APPLY: u32 = 0x000d_7b80;
const ORIENT: u32 = 0x0011_d180;
const B93B0: u32 = 0x000b_93b0;
const REPLICA_PHYSICS: u32 = 0x000b_9b90;
const COUNTDOWN_END: u32 = 0x0011_a140;
const TIMER_END: u32 = 0x000d_6bc0;
const AI_HOOK: u32 = 0x001e_c500;
const PULL: u32 = 0x000b_77d0;
const COMPONENT_CHECK: u32 = 0x001d_1c10;
const AI_POST_OUT: u32 = 0x001e_5a60;
const ADVANCE: u32 = 0x001c_b710;
const PENDING: u32 = 0x0021_16c0;
const INSTALL: u32 = 0x001c_d070;
const RATE: u32 = 0x000b_a350;
const TRANSITION_END: u32 = 0x001c_cba0;
const AI_FRAME: u32 = 0x001f_af80;
const NODE_POSITION: u32 = 0x0011_8e80;
const TURN: u32 = 0x0011_f0d0;
const ANGLE: u32 = 0x0011_ce20;
const TYPE_VECTORS: u32 = 0x0010_9290;

/// The live host: the guest's memory and guest calls through the entry's
/// `Cx`, with the retail frame as scratch.
pub struct CreatureCalls {
    cx: Cx,
    scratch: Scratch,
    frame: u32,
    /// Stack reserved under the frame beyond it (`reserve`).
    extra: u32,
    leaves: Leaves,
}

impl CreatureCalls {
    /// A host whose frame is `bytes` under the entry's `esp`.
    pub fn new(cx: Cx, bytes: u32) -> Self {
        let scratch = Scratch::new(&cx, bytes);
        let frame = cx.entry().esp.wrapping_sub(bytes);
        Self { cx, scratch, frame, extra: 0, leaves: Leaves::Rust }
    }

    /// A host for a kernel run as Rust inside another entry (the type
    /// post update `108cd0` runs `118b80` so, `sim_object_update`): its
    /// frame `bytes` under `entry`, the `esp` retail's call gives it, which
    /// lies below the outer entry's.
    pub fn nested(cx: Cx, entry: u32, bytes: u32) -> Self {
        let base = entry.wrapping_sub(bytes.next_multiple_of(16));
        let scratch = Scratch { base, bytes: cx.entry().esp.wrapping_sub(base) };
        Self { cx, scratch, frame: entry.wrapping_sub(bytes), extra: 0, leaves: Leaves::Rust }
    }

    /// [`CreatureCalls::new`] with the leaves as `leaves` says.
    pub fn with_leaves(cx: Cx, bytes: u32, leaves: Leaves) -> Self {
        Self { leaves, ..Self::new(cx, bytes) }
    }

    /// The entry `esp` a leaf called from the frame with `args` stack
    /// words has: under its arguments and return address.
    fn leaf_entry(&self, args: u32) -> u32 {
        self.frame.wrapping_sub(4 * (args + 1))
    }

    fn put(&mut self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("creature: write {addr:#x}: {e:?}"));
    }

    /// `g` made below the frame.
    async fn go(&self, what: &str, g: GuestCall) -> guest_layout::entry::Regs {
        let under = Scratch { base: self.scratch.base, bytes: self.scratch.bytes + self.extra };
        call(&self.cx, what, under.below(g)).await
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
        // `b9dd0`, typed.
        let words = world_position::world_position(
            &|a, n| match n {
                1 => u32::from(self.read8(a)),
                2 => u32::from(self.read16(a)),
                _ => self.read32(a),
            },
            object,
        );
        for (i, w) in words.iter().enumerate() {
            self.put(out + 4 * i as u32, &w.to_le_bytes());
        }
    }
    async fn frame_init(&mut self, block: u32) {
        self.go("creature frame init 118f90", GuestCall::new(FRAME_INIT).edx(block)).await;
    }
    async fn attachments(&mut self, object: u32, out: u32) -> u8 {
        match self.leaves {
            Leaves::Rust => leaves::attachments(self, object, out).await,
            Leaves::Guest => self.go("creature attachments 119380", GuestCall::new(ATTACHMENTS).args([object, out])).await.eax as u8,
        }
    }
    async fn unparented(&mut self, object: u32) {
        match self.leaves {
            Leaves::Rust => {
                let entry = self.leaf_entry(1);
                unparented::unparented(self, entry, object).await;
            }
            Leaves::Guest => {
                self.go("creature unparented 1197b0", GuestCall::new(UNPARENTED).args([object])).await;
            }
        }
    }
    async fn root_velocity(&mut self, object: u32, out: u32) {
        // `ba1d0`, typed: its rigid body callouts go below the frame.
        crate::sim_transforms::root_velocity_at(&self.cx, self.scratch.bytes + self.extra, object, out, 0).await;
    }
    async fn ai_update(&mut self, block: u32, state: u32, component: u32, out: u32, threshold: u32, args: [u32; 21]) {
        let g = GuestCall::new(AI_UPDATE).eax(block).ecx(state).edx(component).edi(out).xmm0(u128::from(threshold)).args(args);
        self.go("creature ai update 1e5bb0", g).await;
    }
    async fn ai_convert(&mut self, object: u32, out: u32, scale: u32, shifted_flags: u32) {
        let g = GuestCall::new(AI_CONVERT).eax(shifted_flags).edi(out).xmm0(u128::from(scale)).args([object, 0]);
        self.go("creature ai convert 1e6360", g).await;
    }
    async fn ai_vectors(&mut self, out: u32, up: u32, state: u32, forward: u32) {
        let g = GuestCall::new(AI_VECTORS).eax(out).ecx(up).edx(state).args([forward]);
        self.go("creature ai vectors 1e5af0", g).await;
    }
    async fn ai_idle(&mut self, out: u32, state: u32, flag: u32) {
        let mut mem = crate::sim_damage_appliers::callees::Rt::new(&self.cx, self.frame);
        let input = GroundInput {
            special: false,
            seated: false,
            crouch: flag as u8,
            scale: 0.0,
            forward_speed: 0.0,
        };
        movement_block::state1(&mut mem, out, state, input);
    }
    async fn ai_physics(&mut self, block: u32, state: u32, out: u32) {
        let g = GuestCall::new(AI_PHYSICS).eax(block).args([state, out]);
        self.go("creature ai physics 1e55d0", g).await;
    }
    async fn settle(&mut self, object: u32) -> u8 {
        match self.leaves {
            Leaves::Rust => leaves::settle(self, object) as u8,
            Leaves::Guest => self.go("creature settle 119bc0", GuestCall::new(SETTLE).eax(object)).await.eax as u8,
        }
    }
    async fn contact(&mut self, object: u32, velocity: u32, word: u32) {
        let g = GuestCall::new(CONTACT).eax(object).ebx(velocity).args([0, word]);
        self.go("creature contact 1c4b00", g).await;
    }
    async fn query(&mut self, object: u32, block: u32, word: u32) -> u32 {
        match self.leaves {
            Leaves::Rust => {
                leaves::query(self, object, block, word);
                block
            }
            Leaves::Guest => {
                let g = GuestCall::new(QUERY).eax(object).edx(block).args([word]);
                self.go("creature query 119500", g).await.edx
            }
        }
    }
    async fn query_after(&mut self, object: u32, block: u32) {
        match self.leaves {
            Leaves::Rust => {
                leaves::query_after(self, object, block).await;
            }
            Leaves::Guest => {
                self.go("creature query 1195c0", GuestCall::new(QUERY_AFTER).edx(object).ebx(block)).await;
            }
        }
    }
    fn reserve(&mut self, bytes: u32) {
        self.extra = bytes;
    }
    async fn spatial_visit(&mut self, location: u32, center: u32, radius: u32, out: u32) -> u16 {
        let g = GuestCall::new(points::OBJECT_SPATIAL_VISIT.base)
            .args([QUERY_LISTS, QUERY_TYPES, location, center, radius, out, QUERY_CAPACITY]);
        self.go("creature spatial visit bb050", g).await.eax as u16
    }
    async fn pair_test(&mut self, ecx: u32, esi: u32) -> u8 {
        self.go("creature pair test 1df560", GuestCall::new(PAIR_TEST).ecx(ecx).esi(esi)).await.eax as u8
    }
    async fn ray(&mut self, object: u32, from: u32, direction: u32, out: u32, index: u32, esi: u32) -> u8 {
        let g = GuestCall::new(RAY).eax(RAY_FLAGS).ebx(index).esi(esi).edi(out).args([object, from, direction, NONE, NONE]);
        self.go("creature ray 1696d0", g).await.eax as u8
    }
    async fn damage_record(&mut self, at: u32, link: u32) {
        // `d6660`: the damage record's initial bytes in the frame's slot.
        let record = damage::initial_record(
            link,
            self.read16(damage::INIT_WORD_7C),
            self.read16(damage::INIT_WORD_22),
            self.read32(damage::INIT_ONE),
        );
        self.put(at, &record);
    }
    async fn damage_fill(&mut self, object: u32, vector: u32) {
        self.go("creature damage fill d66d0", GuestCall::new(DAMAGE_FILL).args([object, vector])).await;
    }
    async fn child_apply(&mut self, eax: u32, ecx: u32, esi: u32, args: [u32; 6]) {
        let g = GuestCall::new(CHILD_APPLY).eax(eax).ecx(ecx).esi(esi).args(args);
        self.go("creature child apply d7b80", g).await;
    }
    async fn orient(&mut self, vector: u32, body_7c: u32, out: u32, direction: u32) {
        let g = GuestCall::new(ORIENT).eax(vector).esi(vector).ebx(body_7c).edi(out).args([direction]);
        self.go("creature orient 11d180", g).await;
    }
    async fn place(&mut self, position: u32, forward: u32, up: u32, object: u32, pointer: u32) {
        let g = GuestCall::new(points::CREATURE_PROBE_OBJECT_POSITION.base)
            .eax(position)
            .ecx(forward)
            .edx(up)
            .args([object, pointer, 0]);
        self.go("creature place b75a0", g).await;
    }
    async fn b93b0(&mut self, best: u32, object: u32, word: u32) {
        self.go("creature b93b0", GuestCall::new(B93B0).args([best, object, word])).await;
    }
    async fn set_velocity(&mut self, object: u32, vector: u32) {
        // `b7740`, typed: its replication callout goes below the frame.
        crate::sim_transforms::set_velocity_at(&self.cx, self.scratch.bytes + self.extra, object, vector, 0, false).await;
    }
    async fn replica_physics(&mut self, object: u32) {
        self.go("creature replica physics b9b90", GuestCall::new(REPLICA_PHYSICS).edx(0).args([object])).await;
    }
    async fn wake_now(&mut self, object: u32) {
        self.go("creature wake b7360", GuestCall::new(points::OBJECT_WAKE.base).eax(object)).await;
    }
    async fn countdown_end(&mut self, object: u32) {
        match self.leaves {
            Leaves::Rust => {
                let entry = self.leaf_entry(0);
                leaves::countdown_end(self, entry, object).await;
            }
            Leaves::Guest => {
                self.go("creature countdown end 11a140", GuestCall::new(COUNTDOWN_END).ebx(object)).await;
            }
        }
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
        let [profile, component, early_mover, landing, both, short, pending, position, direction, throttle] = args;
        let input = MoveInput {
            profile,
            component,
            early_mover,
            flags: [flag as u8 != 0, landing as u8 != 0, both as u8 != 0, short as u8 != 0, pending as u8 != 0],
            position,
            direction,
            throttle,
        };
        self.cx.write(|mem| movement_block::initialize_move(mem, block, state, input))
            .expect("creature move input addresses are mapped");
    }
    async fn ai_post_out(&mut self, block: u32, out: u32, state: u32) {
        let g = GuestCall::new(AI_POST_OUT).eax(block).ecx(out).ebx(state);
        self.go("creature ai post out 1e5a60", g).await;
    }

    async fn advance(&mut self, anim: u32, args: [u32; 5]) {
        self.go("creature animation advance 1cb710", GuestCall::new(ADVANCE).esi(anim).args(args)).await;
    }
    async fn pending(&mut self, object: u32, first: u32, second: u32) {
        self.go("creature pending states 2116c0", GuestCall::new(PENDING).ecx(object).args([first, second])).await;
    }
    async fn install(&mut self, state: u32, anim: u32, args: [u32; 5]) -> u32 {
        self.go("creature animation install 1cd070", GuestCall::new(INSTALL).eax(state).ecx(anim).args(args)).await.eax
    }
    async fn rate(&mut self, object: u32, rate: u32) -> u32 {
        self.go("creature animation rate ba350", GuestCall::new(RATE).esi(object).args([rate])).await.eax
    }
    async fn transition_end(&mut self, anim: u32) -> u32 {
        self.go("creature transition end 1ccba0", GuestCall::new(TRANSITION_END).eax(anim)).await.eax
    }
    async fn ai_frame(&mut self, object: u32, out: u32, args: [u32; 4]) -> u32 {
        self.go("creature ai frame 1faf80", GuestCall::new(AI_FRAME).eax(object).ebx(out).args(args)).await.eax
    }
    async fn node_position(&mut self, object: u32, out: u32) {
        self.go("creature node position 118e80", GuestCall::new(NODE_POSITION).eax(object).esi(out)).await;
    }
    async fn turn(&mut self, from: u32, target: u32, out: u32, args: [u32; 3]) {
        let g = GuestCall::new(TURN).edi(from).esi(target).ebx(out).args(args);
        self.go("creature turn 11f0d0", g).await;
    }
    async fn orient_from(&mut self, eax: u32, esi: u32, ebx: u32, edi: u32, direction: u32) -> u32 {
        let g = GuestCall::new(ORIENT).eax(eax).esi(esi).ebx(ebx).edi(edi).args([direction]);
        self.go("creature orient 11d180", g).await.eax
    }
    async fn angle(&mut self, eax: u32, first: u32, second: u32) -> f32 {
        let g = GuestCall::new(ANGLE).eax(eax).ecx(first).edx(second);
        f32::from_bits(self.go("creature angle 11ce20", g).await.xmm0 as u32)
    }
    async fn type_vectors(&mut self, object: u32, facing: u32, args: [u32; 2]) {
        self.go("creature type vectors 109290", GuestCall::new(TYPE_VECTORS).edi(object).ebx(facing).args(args)).await;
    }
}

/// `118700 (object: stack 0) -> al`; `ret 4`.
pub async fn creature_update(cx: Cx) -> EntryResult {
    creature_update_with(cx, Leaves::Rust).await
}

/// [`creature_update`] with the leaves as `leaves` says.
pub async fn creature_update_with(cx: Cx, leaves: Leaves) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = CreatureCalls::with_leaves(cx, UPDATE_FRAME, leaves);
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

/// `119380 (object, out: stack) -> al`; `ret 8`. Retail stores a 0 byte
/// over its `out` argument; so does this.
async fn attachments_entry(cx: Cx) -> EntryResult {
    let (object, out) = (cx.arg(0)?, cx.arg(1)?);
    let slot = cx.entry().esp.wrapping_add(8);
    let mut host = CreatureCalls::new(cx, 0);
    host.write8(slot, 0);
    let al = leaves::attachments(&mut host, object, out).await;
    Ok(Ret::new(u32::from(al), 8))
}

/// `1197b0 (object: stack 0) -> eax`; `ret 4`.
async fn unparented_entry(cx: Cx) -> EntryResult {
    let (object, entry) = (cx.arg(0)?, cx.entry().esp);
    let eax = unparented::unparented(&mut CreatureCalls::new(cx, 0), entry, object).await;
    Ok(Ret::new(eax, 4))
}

/// `119bc0 (eax: object) -> al`; `ret 0`.
async fn settle_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let eax = leaves::settle(&CreatureCalls::new(cx, 0), object);
    Ok(Ret::new(eax, 0))
}

/// `119500 (eax: object, edx: block; action: stack 0)`; `ret 4`. `edx`
/// is the entry's.
async fn query_entry(cx: Cx) -> EntryResult {
    let (object, block, action) = (cx.entry().eax, cx.entry().edx, cx.arg(0)?);
    let eax = leaves::query(&mut CreatureCalls::new(cx, 0), object, block, action);
    Ok(Ret::new(eax, 4))
}

/// `1195c0 (edx: object, ebx: block) -> eax`; `ret 0`.
async fn query_after_entry(cx: Cx) -> EntryResult {
    let (object, block) = (cx.entry().edx, cx.entry().ebx);
    let eax = leaves::query_after(&mut CreatureCalls::new(cx, 0), object, block).await;
    Ok(Ret::new(eax, 0))
}

/// `11a140 (ebx: object)`; `ret 0`. No caller reads its `eax`; the
/// entry's is left.
async fn countdown_end_entry(cx: Cx) -> EntryResult {
    let (object, entry) = (cx.entry().ebx, cx.entry());
    leaves::countdown_end(&mut CreatureCalls::new(cx, 0), entry.esp, object).await;
    Ok(Ret::new(entry.eax, 0))
}

/// The guest functions the kernels call, declared so the lift keeps them.
/// The leaves' own addresses are not among them: only a differential
/// host calls those.
pub(crate) const CALLS: &[u32] = &[
    FRAME_INIT,
    sim_objects::transforms::addr::RIGID_LINEAR,
    sim_objects::transforms::addr::RIGID_ANGULAR,
    AI_UPDATE,
    AI_CONVERT,
    AI_VECTORS,
    AI_PHYSICS,
    CONTACT,
    points::OBJECT_SPATIAL_VISIT.base,
    PAIR_TEST,
    RAY,
    DAMAGE_FILL,
    CHILD_APPLY,
    ORIENT,
    points::CREATURE_PROBE_OBJECT_POSITION.base,
    B93B0,
    sim_objects::transforms::addr::REPLICATION_DIRTY,
    REPLICA_PHYSICS,
    points::OBJECT_WAKE.base,
    points::OBJECT_WAKE_FOR_POST.base,
    TIMER_END,
    points::OBJECT_ROOT.base,
    AI_HOOK,
    PULL,
    COMPONENT_CHECK,
    AI_POST_OUT,
    ADVANCE,
    PENDING,
    INSTALL,
    RATE,
    TRANSITION_END,
    AI_FRAME,
    NODE_POSITION,
    TURN,
    ANGLE,
    TYPE_VECTORS,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    // The opt-in creature probe's `before` (`game::actor_net::creature`)
    // answers a replica and otherwise continues into these; it never
    // transfers to the guest body, so they replace it.
    b.raw().implement_async(&points::CREATURE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(creature_update(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::CREATURE_POST_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(creature_post_update(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::CREATURE_ATTACHMENTS, LABEL, |cx| -> EntryFuture { Box::pin(attachments_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::CREATURE_UNPARENTED, LABEL, |cx| -> EntryFuture { Box::pin(unparented_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::CREATURE_SETTLE, LABEL, |cx| -> EntryFuture { Box::pin(settle_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::CREATURE_QUERY, LABEL, |cx| -> EntryFuture { Box::pin(query_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::CREATURE_QUERY_AFTER, LABEL, |cx| -> EntryFuture { Box::pin(query_after_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::CREATURE_COUNTDOWN_END, LABEL, |cx| -> EntryFuture { Box::pin(countdown_end_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
