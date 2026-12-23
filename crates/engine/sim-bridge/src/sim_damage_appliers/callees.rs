//! `d9b60`, `dc230`, `d9490`, `d82e0` and `db210`, the damage instance's
//! callees, as typed entries over `sim_objects::damage::{scale, weight,
//! report_build, apply, notice}` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage
//! instance callees"). One live host, [`Rt`], serves the five kernels and is
//! what `d7b80` runs them on directly.
//!
//! The retail frames are kept in guest memory below the entry's `ESP`, where
//! the callees read and write what they are handed: `d82e0` at `ESP - 0x15c`
//! and `db210` at `ESP - 0xbc` (their pieces are the kernels' `local`
//! tables); a callee's frame lies below the lowest frame the kernels have
//! entered ([`GuestMem::enter`]).
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `badc0` lookup | `eax` handle; stack: mask | `eax` |
//! | `1c8440` AI modifier | `ecx` actor, `edx` the amount's address; stack: record | none |
//! | `d7ae0` owner chain | the Rust kernel `owner_chain::owner_chain`, entered below the lowest frame | `eax` |
//! | `15dec0` relation | `eax` the chain, `ecx` the record's `+8` | `xmm0` |
//! | `1e9700` difficulty | stack: 0 | `xmm0` |
//! | `b8d30` marker | `ecx` victim with `cl` cleared, `ebx` buffer; stack: victim, marker, 1 | `ax` |
//! | `30bf0` normalise | `eax` vector | `xmm0` the length |
//! | `322bd8` arc cosine | `st0` | `st0` |
//! | `d5bc0` effect scale | `ecx`, `edx`; stack: two words | `xmm0` |
//! | `d5d20` norm | `eax` victim; stack: a word | `xmm0` |
//! | `c9e70` unit report | ebx: report, stack: victim, frame flags, record, report | none |
//! | `119280` special report | `eax` victim; stack: frame flags | none |
//! | `d05c0` child step | `esi` iterator | `eax` |
//! | `1df560` team test | `ecx`, `esi` (high halves as retail left them) | `al` |
//! | `d7b80` instance | `eax` section key or definition, `ecx` copy, `esi` row count, stack: record, victim, -1, -1, -1, 0 | none |
//! | `d9640` apply report | `edi` report; stack: victim | none |
//! | `b8540` delete | stack: victim | none |
//!
//! `d9b60` and `dc230` answer in `xmm0` ([`Ret::with_xmm0`]); `eax` is
//! whatever the last callee left in retail, which no caller reads.

use guest_layout::entry::Regs;
use sim_objects::damage::apply::{self, ApplyHost, FRAME_BYTES as APPLY_FRAME};
use sim_objects::damage::guest::GuestMem;
use sim_objects::damage::notice::{self, FRAME_BYTES as NOTICE_FRAME, NoticeHost};
use sim_objects::damage::report_build::{self, ReportHost};
use sim_objects::damage::scale::{self, ScaleHost};
use sim_objects::damage::weight;
use sim_objects::x80::f80_from_f64;

use super::*;
use crate::sim_projectile::step::f80_to_f64;

pub(super) const LOOKUP: u32 = 0x000b_adc0;
pub(super) const AI_MODIFIER: u32 = 0x001c_8440;
pub(super) const RELATION: u32 = 0x0015_dec0;
pub(super) const DIFFICULTY: u32 = 0x001e_9700;
pub(super) const MARKER: u32 = 0x000b_8d30;
pub(super) const NORMALIZE: u32 = 0x0003_0bf0;
pub(super) const ARC_COSINE: u32 = 0x0032_2bd8;
pub(super) const EFFECT_SCALE: u32 = 0x000d_5bc0;
pub(super) const NORM: u32 = 0x000d_5d20;
pub(super) const UNIT_REPORT: u32 = 0x000c_9e70;
pub(super) const SPECIAL_REPORT: u32 = 0x0011_9280;
pub(super) const CHILD_STEP: u32 = 0x000d_05c0;
pub(super) const INSTANCE: u32 = 0x000d_7b80;
const TEAM: u32 = 0x001d_f560;
const APPLY_REPORT_AT: u32 = 0x000d_9640;
const DELETE_AT: u32 = 0x000b_8540;

/// The callees the kernels run, for the lift's keep list.
pub(super) const CALLS: &[u32] = &[
    LOOKUP,
    AI_MODIFIER,
    RELATION,
    DIFFICULTY,
    MARKER,
    NORMALIZE,
    ARC_COSINE,
    EFFECT_SCALE,
    NORM,
    UNIT_REPORT,
    SPECIAL_REPORT,
    CHILD_STEP,
    INSTANCE,
    TEAM,
    APPLY_REPORT_AT,
    DELETE_AT,
];

/// How far below the entry's `ESP` the small kernels keep their frame, and
/// where `d9b60`'s amount lies: the slot below the return address.
pub(super) const SMALL_FRAME: u32 = 0x40;
pub(super) const AMOUNT: u32 = 4;

/// The live host: guest memory, the tables and the guest callees, with the
/// guest calls made below the lowest frame entered.
pub(crate) struct Rt {
    cx: Cx,
    low: u32,
    pub(crate) noise_regs: Option<(u32, u32)>,
}

fn low_f32(r: &Regs) -> f32 {
    f32::from_bits(r.xmm0 as u32)
}

impl Rt {
    /// A host whose guest calls go below `low`.
    pub(crate) fn new(cx: &Cx, low: u32) -> Self {
        Rt { cx: cx.clone(), low, noise_regs: None }
    }

    /// The entry's context, for the typed leaves run as functions.
    pub(crate) fn cx(&self) -> &Cx {
        &self.cx
    }

    pub(crate) async fn go(&mut self, what: &str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
}

/// The classic cheats the running tick has on, for the damage kernels that carry a branch for them.
pub(crate) fn live_damage_cheats() -> sim_objects::callout::DamageCheats {
    let on = sim_game::cheats::active();
    sim_objects::callout::DamageCheats { chevy: on.chevy, valhalla: on.valhalla, reflexive: on.reflexive_damage_effects }
}

impl GuestMem for Rt {
    fn read_u8(&self, at: u32) -> u8 {
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }

    fn read_u16(&self, at: u32) -> u16 {
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }

    fn read_u32(&self, at: u32) -> u32 {
        word_of(&self.cx, at)
    }

    fn write_u8(&mut self, at: u32, v: u8) {
        fault("write", at, self.cx.write(|m| m.write(at, &[v])));
    }

    fn write_u16(&mut self, at: u32, v: u16) {
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    fn write_u32(&mut self, at: u32, v: u32) {
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    fn header(&self, h: Datum) -> u32 {
        let array = word_of(&self.cx, points::OBJECTS.base);
        let data = word_of(&self.cx, array.wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }

    fn definition(&self, tag: u32) -> u32 {
        let entries = word_of(&self.cx, points::TAG_ENTRIES.base);
        word_of(&self.cx, entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }

    fn info(&mut self, h: Datum) -> u32 {
        crate::sim_damage_leaves::info_of(&self.cx, h.raw())
    }

    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
}

impl ScaleHost for Rt {
    fn chevy(&self) -> bool {
        sim_game::cheats::active().chevy
    }

    async fn lookup(&mut self, handle: u32, mask: u32) -> u32 {
        self.go("damage scale lookup badc0", GuestCall::new(LOOKUP).eax(handle).args([mask])).await.eax
    }

    async fn ai_modifier(&mut self, actor: u32, amount: u32, record: u32) {
        self.go("damage scale ai modifier 1c8440", GuestCall::new(AI_MODIFIER).ecx(actor).edx(amount).args([record])).await;
    }

    async fn owner_chain(&mut self, object: Datum) -> u32 {
        // `d7ae0` runs as Rust. It writes nothing on its stack, so where it
        // enters only places its one callee: below the lowest frame entered.
        let e = self.low.wrapping_sub(4);
        sim_objects::damage::owner_chain::owner_chain(self, e, object.raw()).await
    }

    async fn relation(&mut self, chain: u32, owner: u32) -> f32 {
        low_f32(&self.go("damage scale relation 15dec0", GuestCall::new(RELATION).eax(chain).ecx(owner)).await)
    }

    async fn difficulty(&mut self) -> f32 {
        low_f32(&self.go("damage scale difficulty 1e9700", GuestCall::new(DIFFICULTY).args([0])).await)
    }
}

impl ReportHost for Rt {
    async fn unit_report(&mut self, victim: Datum, flags: u32, record: u32, report: u32) {
        let c = GuestCall::new(UNIT_REPORT).ebx(report).args([victim.raw(), flags, record, report]);
        self.go("damage report unit c9e70", c).await;
    }

    async fn special_report(&mut self, victim: Datum, flags: u32, report: u32) {
        let c = GuestCall::new(SPECIAL_REPORT).eax(victim.raw()).ebx(report).args([flags]);
        self.go("damage report special 119280", c).await;
    }
}

impl ApplyHost for Rt {
    async fn marker(&mut self, object: Datum, marker: u32, buffer: u32) -> bool {
        let c = GuestCall::new(MARKER).ecx(object.raw() & !0xff).ebx(buffer).args([object.raw(), marker, 1]);
        self.go("damage apply marker b8d30", c).await.eax & 0xffff == 1
    }

    async fn normalize(&mut self, vector: u32) -> f32 {
        low_f32(&self.go("damage apply normalise 30bf0", GuestCall::new(NORMALIZE).eax(vector)).await)
    }

    async fn arc_cosine(&mut self, x: f64) -> f64 {
        let r = self.go("damage apply arc cosine 322bd8", GuestCall::new(ARC_COSINE).st(f80_from_f64(x))).await;
        f80_to_f64(r.st0.unwrap_or_else(|| panic!("damage appliers: arc cosine 322bd8 left nothing in st(0)")))
    }

    async fn effect_scale(&mut self, ecx: u32, edx: u32, a: u32, b: u32) -> f32 {
        low_f32(&self.go("damage apply effect scale d5bc0", GuestCall::new(EFFECT_SCALE).ecx(ecx).edx(edx).args([a, b])).await)
    }

    async fn norm(&mut self, object: Datum, word: u32) -> f32 {
        low_f32(&self.go("damage apply norm d5d20", GuestCall::new(NORM).eax(object.raw()).args([word])).await)
    }

    async fn section_effect(&mut self, e: u32, info: u32, object: Datum, owner: u32, index: u32, amount: f32, frame: u32) {
        // `daaa0` runs in Rust, entered where `d82e0`'s call enters it.
        sim_objects::damage::section::amount(self, e, info, object.raw(), owner, index, amount, frame).await;
    }

    fn blocks_headshots(&self, object: Datum) -> bool {
        self.cx.read(|m| crate::sim_seat::blocks_headshots(m, object.raw(), &crate::sim_seat::tag_seat_flags(m)))
    }

    async fn apply_report(&mut self, report: u32, victim: Datum) {
        self.go("damage apply report d9640", GuestCall::new(APPLY_REPORT_AT).edi(report).args([victim.raw()])).await;
    }

    async fn delete(&mut self, object: Datum) {
        self.go("damage apply delete b8540", GuestCall::new(DELETE_AT).args([object.raw()])).await;
    }
}

impl NoticeHost for Rt {
    async fn next_child(&mut self, iterator: u32) -> bool {
        self.go("damage notice child step d05c0", GuestCall::new(CHILD_STEP).esi(iterator)).await.eax != 0
    }

    async fn team_test(&mut self, ecx: u32, esi: u32) -> bool {
        self.go("damage notice team test 1df560", GuestCall::new(TEAM).ecx(ecx).esi(esi)).await.eax & 0xff != 0
    }

    async fn apply(&mut self, record: u32, object: Datum) {
        // db392..db40d: the iterator owns the parent. ESI retains its
        // row count, ECX addresses the scaled copy. The outside branch
        // replaces the matched section key in EAX with the damage definition.
        let parent = Datum(self.read_u32(record.wrapping_sub(notice::local::COPY - notice::local::ITERATOR)));
        let info = self.info(parent);
        let count = self.read_u32(info.wrapping_add(0xd8));
        let child = self.body(object);
        let section = self.read_u16(child.wrapping_add(0x1fc)) as i16 as u32;
        let def = self.definition(self.read_u32(self.body(parent)));
        let table = self.read_u32(def.wrapping_add(0x1cc));
        let key = self.read_u32(table.wrapping_add(section.wrapping_mul(0xb0)).wrapping_add(4));
        let rows = self.read_u32(info.wrapping_add(0xdc));
        let row = (0..count)
            .map(|i| rows.wrapping_add(i.wrapping_mul(0x14)))
            .find(|&r| self.read_u32(r) == key)
            .expect("notice just matched this section");
        let reach = self.f32_at(row.wrapping_add(8));
        let delta = |i| self.f32_at(child.wrapping_add(i)) - self.f32_at(record.wrapping_add(i));
        let (x, y, z) = (delta(0x30), delta(0x34), delta(0x38));
        let eax = if reach * reach > z * z + y * y + x * x {
            key
        } else {
            self.definition(self.read_u32(record))
        };
        let c = GuestCall::new(INSTANCE).eax(eax).ecx(record).esi(count)
            .args([record, object.raw(), u32::MAX, u32::MAX, u32::MAX, 0]);
        self.go("damage notice instance d7b80", c).await;
    }
}

/// `d9b60 (eax: record, ecx: block, ebx: victim; stack: byte) -> xmm0`
/// (`ret 4`).
pub(super) async fn scale_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let byte = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let s = scale::scale(&mut rt, e.esp.wrapping_sub(AMOUNT), e.eax, e.ecx, Datum(e.ebx)).await;
    if s.flag {
        rt.write_u8(byte, 1);
    }
    Ok(Ret::new(0, 4).with_xmm0(s.value))
}

/// `dc230 (eax: object, ecx: next, edx: record) -> xmm0`.
pub(super) async fn weight_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let w = weight::chain_weight(&mut rt, Datum(e.eax), Datum(e.ecx), e.edx);
    Ok(Ret::new(0, 0).with_xmm0(w))
}

/// `d9490 (eax: report, edi: frame, esi: record; stack: victim)`.
pub(super) async fn build_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let victim = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    report_build::build_report(&mut rt, e.eax, e.edi, e.esi, Datum(victim)).await;
    Ok(Ret::new(0, 4))
}

/// `d82e0 (record, scale word, victim, frame: stack 0 to 3)`.
pub(super) async fn apply_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (record, scale_word, victim, frame) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let f = e.esp.wrapping_sub(APPLY_FRAME);
    let mut rt = Rt::new(&cx, f);
    apply::apply(&mut rt, f, record, scale_word, Datum(victim), frame).await;
    Ok(Ret::new(0, 16))
}

/// `db210 (record, victim: stack 0, 1)`.
pub(super) async fn notice_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (record, victim) = (cx.arg(0)?, cx.arg(1)?);
    let f = e.esp.wrapping_sub(NOTICE_FRAME);
    let mut rt = Rt::new(&cx, f);
    notice::notice(&mut rt, f, record, Datum(victim)).await;
    Ok(Ret::new(0, 8))
}

#[cfg(test)]
mod tests;
