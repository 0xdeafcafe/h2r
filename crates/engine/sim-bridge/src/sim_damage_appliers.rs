//! The damage group's appliers as typed entries (docs/engine/
//! lifted-to-rust-map.md, slice K): `d6a70`, the shield-depleted step the
//! depletion `d6800` ends with, over `sim_objects::damage::shield`, and
//! `d7b80`, the damage instance, over `sim_objects::damage::instance`
//! (`instance`), and `d6bc0`, the object's destruction, over `sim_objects::damage::destroyed`,
//! and its two cleanups `d6b60` and `e6460` over `sim_objects::damage::cleanup`. The
//! entry reads the body's damage fields through the object table's header
//! (`[[0x4e0300] + 0x44] + slot * 12 + 8`) and writes the two words the
//! kernel changes through the typed `DamageBody`'s offsets.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `176780` recharge effect | `edx` object, `ebx` `[0x467420]`, `xmm0` 0; stack: effect, 0, 0, 0 | none |
//! | `ba7f0` shield effect | stack: object, all ones, 2, all ones | `eax` |
//! | `d6800` depletion | stack: object, `[0x467420]`, 1, 0 | none (`eax` unused) |
//! | `dae60` section effect | the Rust kernel `section::effect`, entered below the block: information, object, `[0x467420]`, index, record | none |
//! | `108fd0` child test | stack: child | `al` |
//! | `b9dd0` place | `eax` object, `esi` the `0xc`-byte record at `ESP - 0xc` of `e6460`'s entry | none |
//! | `1e0fe0` spawn | `eax` the record, `ebx` leaves; stack: object, definition `+30c`, definition word `+310` | `eax` |
//! | `b8540` finish | stack: object | `eax` |
//!
//! The `0x34`-byte record `dae60` fills is retail's: at `ESP - 0x34` of the
//! entry, zeroed once, so the callee's address is the one retail passed.
//!
//! `d5b60`, the damage information, is the Rust leaf
//! ([`crate::sim_damage_leaves::info_of`]).

use guest_layout::datum::layout::DATA;
use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use guest_layout::RecordImage;
use hooks::Builder;
use sim_objects::damage::cleanup::{self, ChildrenHost, UnitDestroyedHost};
use sim_objects::damage::deplete::{self, DepleteHost};
use sim_objects::damage::destroyed::{self, DestroyedHost};
use sim_objects::damage::section;
use sim_objects::damage::shield::{self, ShieldHost};
use sim_objects::damage_update::{DamageBody, at};

use crate::callouts::{Scratch, call};

/// The label of the entries.
pub const LABEL: &str = "damage appliers: typed";

const RECHARGE_EFFECT: u32 = 0x0017_6780;
const SHIELD_EFFECT: u32 = 0x000b_a7f0;
const DEPLETE: u32 = 0x000d_6800;
const CHILD_TEST: u32 = 0x0010_8fd0;
const PLACE: u32 = 0x000b_9dd0;
const SPAWN: u32 = 0x001e_0fe0;
const FINISH: u32 = 0x000b_8540;
/// The owner word `d6a70` passes `176780` in `ebx`.
const OWNER: u32 = 0x0046_7420;
/// The scratch block the callees' frames lie below.
const FRAME: u32 = 0x40;
/// The frame the destruction keeps below its `ESP` (`sub esp, 34` and
/// three pushes), and where its `0x34`-byte record lies in it.
const DESTROYED_FRAME: u32 = 0x40;
const RECORD: u32 = 0x0c;
const RECORD_SIZE: usize = 0x34;
/// The body's type byte, the information's sections and their size.
const KIND: u32 = 0xaa;
const SECTION_COUNT: u32 = 0xbc;
const SECTIONS: u32 = 0xc0;
const SECTION_SIZE: u32 = 0x38;
/// `e6460`'s frame below its `ESP` (`sub esp, 0c` and four pushes) and
/// where its `0xc`-byte record lies in it: `esi` at `ESP - 0xc`.
const UNIT_FRAME: u32 = 0x20;
const UNIT_RECORD: u32 = 0x14;
/// The body's flag word and the shield's running sum.
const FLAGS: u32 = 0x10a;
const SHIELD_SUM: u32 = 0xf4;
/// The damage information's recharge effect.
const INFO_EFFECT: u32 = 0xb0;

const ANNOUNCE: u32 = 0x000b_8b70;
const ATTACH: u32 = 0x000b_58c0;
const CHILD_EFFECT: u32 = 0x000d_bfb0;
const ITER_BEGIN: u32 = 0x000d_0620;
const ITER_NEXT: u32 = 0x000d_0690;
const PARENT_NOTICE: u32 = 0x000b_7360;
const RECORD_EFFECT: u32 = 0x000d_bc80;
/// The game-mode record's pointer; its byte `+0xc` is the mode.
const MODE: u32 = 0x004e_6948;
/// `d6800`'s frame below the entry's `ESP` (`sub esp, 50` and three
/// pushes) and where its pieces lie in it: the child iterator and the
/// `0x34`-byte record (`ESP - 0x4c` and `ESP - 0x34` at entry).
const DEPLETE_FRAME: u32 = 0x5c;
const ITERATOR: u32 = 0x14;
const DEPLETE_RECORD: u32 = 0x2c;
/// The body fields the depletion reads.
const ATTACH_WORD: u32 = 0xd4;
const CHILD_WORD: u32 = 0x1fc;

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 29] = [
    &points::SHIELD_DAMAGE,
    &points::DAMAGE_PENDING,
    &points::DAMAGE_SECTION_EFFECTS,
    &points::BODY_DAMAGE,
    &points::DAMAGE_OWNER_CHAIN,
    &points::DAMAGE_AREA_TEST,
    &points::DAMAGE_AREA_MARK,
    &points::DAMAGE_AREA_BLOCKED,
    &points::DAMAGE_STATE_SPAWN,
    &points::DAMAGE_STATE_END,
    &points::DAMAGE_STATE_REGIONS,
    &points::DAMAGE_INSTANCE,
    &points::DAMAGE_AREA_OBJECT,
    &points::DAMAGE_STATE_CHECK,
    &points::DAMAGE_SECTION_STATE,
    &points::DAMAGE_SECTION_AMOUNT,
    &points::DAMAGE_SECTION_EFFECT,
    &points::DAMAGE_SCALE,
    &points::DAMAGE_CHAIN_WEIGHT,
    &points::DAMAGE_REPORT_BUILD,
    &points::DAMAGE_SECTION_PASS,
    &points::DAMAGE_NOTICE,
    &points::DAMAGE_REPORT,
    &points::DAMAGE_DEPLETE,
    &points::DAMAGE_AREA_APPLY,
    &points::DAMAGE_SHIELD_DEPLETED,
    &points::DAMAGE_DESTROYED,
    &points::DAMAGE_CHILDREN_DETACHED,
    &points::DAMAGE_UNIT_DESTROYED,
];

/// The guest functions the entries call out to, declared so the lift keeps
/// them (docs/recompiler/emit/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[
    RECHARGE_EFFECT,
    SHIELD_EFFECT,
    DEPLETE,
    FINISH,
    CHILD_TEST,
    PLACE,
    SPAWN,
    ANNOUNCE,
    ATTACH,
    CHILD_EFFECT,
    ITER_BEGIN,
    ITER_NEXT,
    PARENT_NOTICE,
    RECORD_EFFECT,
];

/// The area pass's callees, kept with the others.
pub const AREA_CALLS: &[u32] = area::CALLS;
/// The report pass's callees.
pub const REPORT_CALLS: &[u32] = report::CALLS;
/// The damage instance's callees.
pub const INSTANCE_CALLS: &[u32] = instance::CALLS;
/// The instance's callees that run as Rust, and what they call.
pub const CALLEE_CALLS: &[u32] = callees::CALLS;
/// The section and area kernels' callees.
pub const SECTION_CALLS: &[u32] = sections::CALLS;
pub const AREA_OBJECT_CALLS: &[u32] = sections::AREA_CALLS;
/// The area tests' and the state change callees' kernels' callees.
pub const AREA_TEST_CALLS: &[u32] = section_callees::AREA_TEST_CALLS;
pub const STATE_TAIL_CALLS: &[u32] = section_callees::STATE_TAIL_CALLS;
pub const OWNER_CHAIN_CALLS: &[u32] = section_callees::OWNER_CHAIN_CALLS;
/// The pending damage's, the section effects', the body step's and the shield step's callees.
pub const EFFECTS_CALLS: &[u32] = effect_callouts::EFFECTS_CALLS;
pub const BODY_CALLS: &[u32] = effect_callouts::BODY_CALLS;
pub const SHIELD_CALLS: &[u32] = effect_callouts::SHIELD_CALLS;

fn fault<T>(what: &str, at: u32, r: Result<T, guest_layout::memory::MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("damage appliers: {what} {at:#x}: {e:?}"))
}

/// The live host for one object.
struct ShieldCalls {
    cx: Cx,
    object: u32,
    body: u32,
    scratch: Scratch,
}

impl ShieldCalls {
    fn open(cx: &Cx, object: u32) -> Self {
        let array = fault("read", points::OBJECTS.base, cx.read(|m| m.u32(points::OBJECTS.base)));
        let data = fault("read", array, cx.read(|m| m.u32(array.wrapping_add(DATA))));
        let header = data.wrapping_add((object & 0xffff) * 12);
        let body = fault("read", header, cx.read(|m| m.u32(header.wrapping_add(8))));
        ShieldCalls { cx: cx.clone(), object, body, scratch: Scratch::new(cx, FRAME) }
    }

    fn u32_at(&self, at: u32) -> u32 {
        fault("read", at, self.cx.read(|m| m.u32(at)))
    }
}

impl ShieldHost for ShieldCalls {
    fn body(&self) -> DamageBody {
        let at = self.body.wrapping_add(at::BODY);
        let bytes = fault("read", at, self.cx.read(|m| m.bytes(at, DamageBody::SIZE)));
        DamageBody::from_retail(&bytes)
    }

    fn set_shield_sum(&mut self, v: f32) {
        let at = self.body.wrapping_add(SHIELD_SUM);
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_bits().to_le_bytes())));
    }

    fn set_flags(&mut self, v: u16) {
        let at = self.body.wrapping_add(FLAGS);
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    fn info(&mut self) -> u32 {
        crate::sim_damage_leaves::info_of(&self.cx, self.object)
    }

    fn info_effect(&self, info: u32) -> u32 {
        self.u32_at(info.wrapping_add(INFO_EFFECT))
    }

    fn owner(&self) -> u32 {
        self.u32_at(OWNER)
    }

    async fn recharge_effect(&mut self, effect: u32, owner: u32) {
        let c = GuestCall::new(RECHARGE_EFFECT).edx(self.object).ebx(owner).xmm0(0).args([effect, 0, 0, 0]);
        call(&self.cx, "damage recharge effect 176780", self.scratch.below(c)).await;
    }

    async fn shield_effect(&mut self) -> u32 {
        let c = GuestCall::new(SHIELD_EFFECT).args([self.object, u32::MAX, 2, u32::MAX]);
        call(&self.cx, "damage shield effect ba7f0", self.scratch.below(c)).await.eax
    }
}

impl DestroyedHost for ShieldCalls {
    fn kind(&self) -> u8 {
        let at = self.body.wrapping_add(KIND);
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }

    fn info(&mut self) -> u32 {
        crate::sim_damage_leaves::info_of(&self.cx, self.object)
    }

    fn owner(&self) -> u32 {
        self.u32_at(OWNER)
    }

    fn count(&self, info: u32) -> i32 {
        self.u32_at(info.wrapping_add(SECTION_COUNT)) as i32
    }

    fn section_flags(&self, info: u32, index: u32) -> u8 {
        let sections = self.u32_at(info.wrapping_add(SECTIONS));
        let at = sections.wrapping_add(index.wrapping_mul(SECTION_SIZE)).wrapping_add(4);
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }

    fn clear_record(&mut self) {
        let at = self.scratch.at(RECORD);
        fault("write", at, self.cx.write(|m| m.write(at, &[0u8; RECORD_SIZE])));
    }

    async fn deplete(&mut self, owner: u32) {
        let c = GuestCall::new(DEPLETE).args([self.object, owner, 1, 0]);
        call(&self.cx, "damage deplete d6800", self.scratch.below(c)).await;
    }

    async fn section_effect(&mut self, info: u32, owner: u32, index: u32) {
        // `dae60` runs as Rust, entered where retail's call enters it: below
        // the block and the `push ebx` `d6bc0` makes after it.
        let record = self.scratch.at(RECORD);
        let low = self.scratch.base.wrapping_sub(4);
        let mut rt = callees::Rt::new(&self.cx, low);
        let e = sections::entered_below(low, 5);
        section::effect(&mut rt, e, info, self.object, owner, index, record).await;
    }

    async fn unit_destroyed(&mut self) {
        // `e6460` runs as Rust here, in a frame below this one's.
        let scratch = Scratch { base: self.scratch.base.wrapping_sub(UNIT_FRAME), bytes: self.scratch.bytes + UNIT_FRAME };
        let mut unit = UnitCalls { cx: self.cx.clone(), object: self.object, body: self.body, scratch };
        crate::sim_grenade::destroyed(&self.cx, self.object, self.scratch.bytes + UNIT_FRAME).await;
        cleanup::unit_destroyed(&mut unit).await;
    }

    async fn detach_children(&mut self) {
        let mut children = ChildCalls { cx: self.cx.clone(), scratch: Scratch::new(&self.cx, FRAME) };
        cleanup::detach_children(&mut children, self.object).await;
    }

    async fn finish(&mut self) -> u32 {
        let c = GuestCall::new(FINISH).args([self.object]);
        call(&self.cx, "damage finish b8540", self.scratch.below(c)).await.eax
    }
}

/// The body address of the object `handle` names.
fn body_of(cx: &Cx, handle: u32) -> u32 {
    let array = fault("read", points::OBJECTS.base, cx.read(|m| m.u32(points::OBJECTS.base)));
    let data = fault("read", array, cx.read(|m| m.u32(array.wrapping_add(DATA))));
    let header = data.wrapping_add((handle & 0xffff) * 12);
    fault("read", header, cx.read(|m| m.u32(header.wrapping_add(8))))
}

fn word_of(cx: &Cx, at: u32) -> u32 {
    fault("read", at, cx.read(|m| m.u32(at)))
}

/// The live host of `d6b60`.
struct ChildCalls {
    cx: Cx,
    scratch: Scratch,
}

impl ChildrenHost for ChildCalls {
    fn body_address(&self, handle: u32) -> u32 {
        body_of(&self.cx, handle)
    }

    fn first_child(&self, handle: u32) -> u32 {
        word_of(&self.cx, body_of(&self.cx, handle).wrapping_add(0x10))
    }

    fn next_sibling(&self, handle: u32) -> u32 {
        word_of(&self.cx, body_of(&self.cx, handle).wrapping_add(0x0c))
    }

    async fn child_test(&mut self, child: u32) -> u32 {
        let c = GuestCall::new(CHILD_TEST).args([child]);
        call(&self.cx, "damage child test 108fd0", self.scratch.below(c)).await.eax
    }
}

/// `d6b60 (object: stack 0) -> eax`; `ret 4`.
async fn children_detached(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = ChildCalls { cx: cx.clone(), scratch: Scratch::new(&cx, FRAME) };
    let eax = cleanup::detach_children(&mut host, object).await;
    Ok(Ret::new(eax, 4))
}

/// The tag's definition of an object's body: `[[tags] + (tag & ffff) * 16 + 8]`.
fn definition_of(cx: &Cx, body: u32) -> u32 {
    let tag = word_of(cx, body);
    let entries = word_of(cx, points::TAG_ENTRIES.base);
    word_of(cx, entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// The live host of `e6460`: the `0xc`-byte record lies at the entry's
/// `ESP - 0xc`, where retail's `esi` pointed.
struct UnitCalls {
    cx: Cx,
    object: u32,
    body: u32,
    scratch: Scratch,
}

impl UnitCalls {
    fn open(cx: &Cx, object: u32) -> Self {
        UnitCalls { cx: cx.clone(), object, body: body_of(cx, object), scratch: Scratch::new(cx, UNIT_FRAME) }
    }
}

impl UnitDestroyedHost for UnitCalls {
    fn body_address(&self) -> u32 {
        self.body
    }

    fn leaves(&self) -> u32 {
        word_of(&self.cx, definition_of(&self.cx, self.body).wrapping_add(0x30c))
    }

    fn flags(&self) -> u32 {
        word_of(&self.cx, definition_of(&self.cx, self.body).wrapping_add(0x1f0))
    }

    fn leaves_word(&self) -> u16 {
        let at = definition_of(&self.cx, self.body).wrapping_add(0x310);
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }

    async fn place(&mut self) {
        let record = self.scratch.at(UNIT_RECORD);
        let c = GuestCall::new(PLACE).eax(self.object).esi(record);
        call(&self.cx, "damage place b9dd0", self.scratch.below(c)).await;
    }

    async fn spawn(&mut self, leaves: u32, word: u32) -> u32 {
        let record = self.scratch.at(UNIT_RECORD);
        let c = GuestCall::new(SPAWN).eax(record).ebx(leaves).args([self.object, leaves, word]);
        call(&self.cx, "damage spawn 1e0fe0", self.scratch.below(c)).await.eax
    }
}

/// `e6460 (object: stack 0) -> eax`; `ret 4`.
async fn unit_destroyed_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    crate::sim_grenade::destroyed(&cx, object, 0).await;
    let mut host = UnitCalls::open(&cx, object);
    let eax = cleanup::unit_destroyed(&mut host).await;
    Ok(Ret::new(eax, 4))
}

/// The live host of `d6800`.
struct DepleteCalls {
    cx: Cx,
    object: Datum,
    scratch: Scratch,
    // d6a38 preserves the last section, child or parent loop's registers.
    ebx: std::cell::Cell<u32>,
    esi: std::cell::Cell<u32>,
}

impl DepleteCalls {
    fn field(&self, handle: Datum, at: u32) -> u32 {
        body_of(&self.cx, handle.raw()).wrapping_add(at)
    }

    fn u8_of(&self, handle: Datum, at: u32) -> u8 {
        let a = self.field(handle, at);
        fault("read", a, self.cx.read(|m| m.u8(a)))
    }

    fn u16_of(&self, handle: Datum, at: u32) -> u16 {
        let a = self.field(handle, at);
        fault("read", a, self.cx.read(|m| m.u16(a)))
    }

    fn u32_of(&self, handle: Datum, at: u32) -> u32 {
        word_of(&self.cx, self.field(handle, at))
    }

    fn record_at(&self) -> u32 {
        self.scratch.at(DEPLETE_RECORD)
    }

    async fn go(&mut self, what: &str, c: GuestCall) -> u32 {
        call(&self.cx, what, self.scratch.below(c)).await.eax
    }
}

impl DepleteHost for DepleteCalls {
    fn body_address(&self, object: Datum) -> u32 {
        body_of(&self.cx, object.raw())
    }

    fn mode_is_silent(&self) -> bool {
        let record = word_of(&self.cx, MODE).wrapping_add(0x0c);
        fault("read", record, self.cx.read(|m| m.u8(record))) == deplete::MODE_SILENT
    }

    fn flag_byte(&self, object: Datum) -> u8 {
        self.u8_of(object, FLAGS)
    }

    fn flag_word(&self, object: Datum) -> u16 {
        self.esi.set(body_of(&self.cx, object.raw())); // d6999 parent body
        self.u16_of(object, FLAGS)
    }

    fn or_flag_byte(&mut self, object: Datum, bits: u8) {
        let at = self.field(object, FLAGS);
        let v = fault("read", at, self.cx.read(|m| m.u8(at))) | bits;
        fault("write", at, self.cx.write(|m| m.write(at, &[v])));
    }

    fn or_flag_high(&mut self, object: Datum, bits: u8) {
        let at = self.field(object, FLAGS + 1);
        let v = fault("read", at, self.cx.read(|m| m.u8(at))) | bits;
        fault("write", at, self.cx.write(|m| m.write(at, &[v])));
    }

    fn kind(&self, object: Datum) -> u8 {
        self.u8_of(object, KIND)
    }

    fn attach_word(&self, object: Datum) -> Datum {
        self.ebx.set(body_of(&self.cx, object.raw())); // d686f
        Datum(self.u32_of(object, ATTACH_WORD))
    }

    fn first_child(&self, object: Datum) -> Datum {
        Datum(self.u32_of(object, 0x10))
    }

    fn next_sibling(&self, object: Datum) -> Datum {
        self.ebx.set(body_of(&self.cx, object.raw())); // d6922 child body
        Datum(self.u32_of(object, 0x0c))
    }

    fn parent(&self, object: Datum) -> Datum {
        Datum(self.u32_of(object, 0x14))
    }

    fn word_1fc(&self, object: Datum) -> u16 {
        self.u16_of(object, CHILD_WORD)
    }

    fn info(&mut self) -> u32 {
        let info = crate::sim_damage_leaves::info_of(&self.cx, self.object.raw());
        if info != 0 {
            self.ebx.set(0); // d68ae, before the first section only
        }
        info
    }

    fn count(&self, info: u32) -> i32 {
        word_of(&self.cx, info.wrapping_add(SECTION_COUNT)) as i32
    }

    fn section_flags(&self, info: u32, index: u32) -> u8 {
        self.ebx.set(index + 1); // d68e5, d68e6
        self.esi.set((index + 1).wrapping_mul(SECTION_SIZE));
        let sections = word_of(&self.cx, info.wrapping_add(SECTIONS));
        let at = sections.wrapping_add(index.wrapping_mul(SECTION_SIZE)).wrapping_add(4);
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }

    fn clear_record(&mut self) {
        let at = self.record_at();
        fault("write", at, self.cx.write(|m| m.write(at, &[0u8; RECORD_SIZE])));
    }

    fn record(&self) -> [u8; RECORD_SIZE] {
        let at = self.record_at();
        let bytes = fault("read", at, self.cx.read(|m| m.bytes(at, RECORD_SIZE)));
        let mut out = [0u8; RECORD_SIZE];
        out.copy_from_slice(&bytes);
        out
    }

    fn set_record_flags(&mut self, v: u32) {
        let at = self.record_at().wrapping_add(0x30);
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    fn iter_owner(&self) -> Datum {
        Datum(word_of(&self.cx, self.scratch.at(ITERATOR + 0x10)))
    }

    fn iter_word(&self) -> u16 {
        let at = self.scratch.at(ITERATOR + 0x14);
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }

    async fn announce(&mut self) {
        let c = GuestCall::new(ANNOUNCE).esi(self.object.raw());
        self.go("damage announce b8b70", c).await;
    }

    async fn attach(&mut self, word: Datum) {
        self.go("damage attach b58c0", GuestCall::new(ATTACH).args([word.raw(), 1])).await;
    }

    async fn section_effect(&mut self, info: u32, owner: u32, index: u32) {
        // `dae60` runs as Rust, entered below the frame as its call would.
        let record = self.record_at();
        let mut rt = callees::Rt::new(&self.cx, self.scratch.base);
        let e = sections::entered_below(self.scratch.base, 5);
        section::effect(&mut rt, e, info, self.object.raw(), owner, index, record).await;
    }

    async fn child_effect(&mut self, child: Datum, owner: u32) {
        self.esi.set(owner);
        let c = GuestCall::new(CHILD_EFFECT).esi(owner).edi(child.raw()).args([0, 0, 0]);
        self.go("damage child effect dbfb0", c).await;
    }

    async fn shield_depleted(&mut self) {
        // `d6a70` runs as Rust, in a frame below this one's.
        let scratch = Scratch { base: self.scratch.base.wrapping_sub(0x10), bytes: self.scratch.bytes + 0x10 };
        let mut host = ShieldCalls::open(&self.cx, self.object.raw());
        host.scratch = scratch;
        shield::shield_depleted(&mut host, self.object.raw() & 0xffff).await;
    }

    async fn iter_begin(&mut self, parent: Datum) {
        self.ebx.set(self.scratch.at(ITERATOR));
        let c = GuestCall::new(ITER_BEGIN).eax(parent.raw()).ebx(self.scratch.at(ITERATOR));
        self.go("damage iterator d0620", c).await;
    }

    async fn iter_next(&mut self) -> bool {
        let c = GuestCall::new(ITER_NEXT).edx(self.scratch.at(ITERATOR));
        self.go("damage iterator d0690", c).await & 0xff != 0
    }

    async fn parent_notice(&mut self, parent: Datum) {
        self.go("damage parent notice b7360", GuestCall::new(PARENT_NOTICE).eax(parent.raw())).await;
    }

    async fn record_effect(&mut self, a: u32, b: u32) -> u32 {
        // d6962 restored the caller's edi before testing the parent.
        let c = GuestCall::new(RECORD_EFFECT)
            .ebx(self.ebx.get()).esi(self.esi.get()).edi(self.cx.entry().edi)
            .args([self.object.raw(), a, b]);
        self.go("damage record effect dbc80", c).await
    }

    async fn finish(&mut self) -> u32 {
        self.go("damage finish b8540", GuestCall::new(FINISH).args([self.object.raw()])).await
    }
}

/// `d6800 (object: stack 0, owner: stack 1, notify: stack 2, record: stack
/// 3)`; `ret 10h`.
async fn deplete_entry(cx: Cx) -> EntryResult {
    let (object, owner, notify, record) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let mut host = DepleteCalls {
        cx: cx.clone(), object: Datum(object), scratch: Scratch::new(&cx, DEPLETE_FRAME),
        ebx: Default::default(), esi: object.into(),
    };
    let eax = deplete::deplete(&mut host, Datum(object), owner, notify as u8, record as u8).await;
    Ok(Ret::new(eax, 16))
}

/// `d6bc0 (object: stack 0) -> eax`; `ret 4`.
async fn destroyed_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = ShieldCalls::open(&cx, object);
    host.scratch = Scratch::new(&cx, DESTROYED_FRAME);
    let eax = destroyed::destroyed(&mut host).await;
    Ok(Ret::new(eax, 4))
}

/// `d6a70 (object: edi) -> eax`.
async fn shield_depleted(cx: Cx) -> EntryResult {
    let object = cx.entry().edi;
    let mut host = ShieldCalls::open(&cx, object);
    let eax = shield::shield_depleted(&mut host, object & 0xffff).await;
    Ok(Ret::new(eax, 0))
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS, AREA_CALLS, REPORT_CALLS, INSTANCE_CALLS, CALLEE_CALLS, SECTION_CALLS, AREA_OBJECT_CALLS, AREA_TEST_CALLS, STATE_TAIL_CALLS, OWNER_CHAIN_CALLS, EFFECTS_CALLS, BODY_CALLS, SHIELD_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::DAMAGE_PENDING, LABEL, |cx| -> EntryFuture { Box::pin(effect_callouts::pending_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_EFFECTS, LABEL, |cx| -> EntryFuture { Box::pin(effect_callouts::section_effects_entry(cx)) }).replaces_guest();
    // `BODY_DAMAGE` and `SHIELD_DAMAGE` are also the game options' points: their hooks run around these entries.
    b.raw().implement_async(&points::BODY_DAMAGE, LABEL, |cx| -> EntryFuture { Box::pin(effect_callouts::body_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::SHIELD_DAMAGE, LABEL, |cx| -> EntryFuture { Box::pin(effect_callouts::shield_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_AREA_TEST, LABEL, |cx| -> EntryFuture { Box::pin(section_callees::test_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_AREA_MARK, LABEL, |cx| -> EntryFuture { Box::pin(section_callees::mark_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_AREA_BLOCKED, LABEL, |cx| -> EntryFuture { Box::pin(section_callees::blocked_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_STATE_SPAWN, LABEL, |cx| -> EntryFuture { Box::pin(section_callees::spawn_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_STATE_END, LABEL, |cx| -> EntryFuture { Box::pin(section_callees::end_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_STATE_REGIONS, LABEL, |cx| -> EntryFuture { Box::pin(section_callees::regions_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_OWNER_CHAIN, LABEL, |cx| -> EntryFuture { Box::pin(section_callees::owner_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_AREA_OBJECT, LABEL, |cx| -> EntryFuture { Box::pin(sections::area_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_STATE_CHECK, LABEL, |cx| -> EntryFuture { Box::pin(sections::check_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_STATE, LABEL, |cx| -> EntryFuture { Box::pin(sections::state_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_AMOUNT, LABEL, |cx| -> EntryFuture { Box::pin(sections::amount_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_EFFECT, LABEL, |cx| -> EntryFuture { Box::pin(sections::effect_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SCALE, LABEL, |cx| -> EntryFuture { Box::pin(callees::scale_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_CHAIN_WEIGHT, LABEL, |cx| -> EntryFuture { Box::pin(callees::weight_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_REPORT_BUILD, LABEL, |cx| -> EntryFuture { Box::pin(callees::build_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_PASS, LABEL, |cx| -> EntryFuture { Box::pin(callees::apply_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_NOTICE, LABEL, |cx| -> EntryFuture { Box::pin(callees::notice_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_INSTANCE, LABEL, |cx| -> EntryFuture { Box::pin(instance::entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_REPORT, LABEL, |cx| -> EntryFuture { Box::pin(report::entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_AREA_APPLY, LABEL, |cx| -> EntryFuture { Box::pin(area::entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::DAMAGE_DEPLETE, LABEL, |cx| -> EntryFuture { Box::pin(deplete_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::DAMAGE_SHIELD_DEPLETED, LABEL, |cx| -> EntryFuture { Box::pin(shield_depleted(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::DAMAGE_DESTROYED, LABEL, |cx| -> EntryFuture { Box::pin(destroyed_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::DAMAGE_CHILDREN_DETACHED, LABEL, |cx| -> EntryFuture { Box::pin(children_detached(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::DAMAGE_UNIT_DESTROYED, LABEL, |cx| -> EntryFuture { Box::pin(unit_destroyed_entry(cx)) })
        .replaces_guest();
}

mod area;
pub(crate) mod callees;
mod effect_callouts;
mod instance;
mod report;
mod section_callees;
pub(crate) mod sections;

#[cfg(test)]
mod tests;
