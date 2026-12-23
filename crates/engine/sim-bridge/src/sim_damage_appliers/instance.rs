//! `d7b80`, one damage instance applied to an object and its parents, as a
//! typed entry over `sim_objects::damage::instance`
//! (docs/engine/sim-objects/object-update.md). The frame is retail's: `sub esp, f4` and
//! four pushes, so `ESP - 0x104` is where its locals lay: the byte `d9b60`
//! sets at `+14`, the `0x34`-byte frame at `+34` and the report `d9490`
//! builds at `+b0`. Each callout sets the registers its callee reads, with
//! the high halves retail left in them where the callee reads a word.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `d9b60` scale | `eax` record, `ecx` damage definition, `ebx` object; stack: `&byte` | `xmm0`, the byte |
//! | `15cd90` end marker | `eax` owner word; stack: record's owner, pending word | none |
//! | `1df560` team test | `cx`, `si` (`ecx`'s high half the body's address, `esi`'s the tag table's or the header's) | `al` |
//! | `cc010` contact | stack: object, the record's vector | `al` |
//! | `dc230` weight | `eax` object, `ecx` next, `edx` record | `xmm0` |
//! | `d6a70` shield step | `edi` object | none |
//! | `d6800` depletion | stack: object, `&record+8`, notify, 0 | none |
//! | `d9110` shield damage | stack: object, damage definition, record, frame | none |
//! | `db210` notice | stack: record, object | none |
//! | `d82e0` apply | stack: record, the scale's bits, object, frame | none |
//! | `d8cb0` body damage | `edi` frame; stack: object, damage definition, record | none |
//! | `b7360` parent notice | `eax` object | none |
//! | `dbc80` record effect | `ebx` damage flags or body, `esi` link info, `edi` link index; stack: object, two dwords | none |
//! | `d9490` report | `eax` report, `edi` frame, `esi` record; stack: object | none |
//! | `d9640` apply report | `edi` report; stack: object | none |
//! | `b8540` delete | stack: object | none |
//!
//! `d5b60`, the damage information, is the Rust leaf
//! ([`crate::sim_damage_leaves::info_of`]).

use guest_layout::entry::Regs;
use sim_objects::damage::{apply, notice, report_build, scale, weight};
use sim_objects::damage::instance::{self, FRAME_BYTES, InstanceArgs, InstanceHost, InstanceLimits, InstanceTuning};

use super::*;
use super::callees::Rt;

const SCALE: u32 = 0x000d_9b60;
const END_MARKER: u32 = 0x0015_cd90;
const TEAM_TEST: u32 = 0x001d_f560;
const CONTACT_TEST: u32 = 0x000c_c010;
const CHAIN_WEIGHT: u32 = 0x000d_c230;
const SHIELD_DEPLETED: u32 = 0x000d_6a70;
const SHIELD_DAMAGE: u32 = 0x000d_9110;
const NOTICE: u32 = 0x000d_b210;
const APPLY: u32 = 0x000d_82e0;
const BODY_DAMAGE: u32 = 0x000d_8cb0;
const BUILD_REPORT: u32 = 0x000d_9490;
const APPLY_REPORT: u32 = 0x000d_9640;

/// The callees that stay guest code, for the lift's keep list. `d9b60`,
/// `dc230`, `db210`, `d82e0` and `d9490` run as Rust ([`super::callees`]);
/// their guest calls are made only by [`entry_guest`], the differential's.
pub(super) const CALLS: &[u32] = &[END_MARKER, TEAM_TEST, CONTACT_TEST, SHIELD_DAMAGE, BODY_DAMAGE];

/// Retail's frame below the entry's `ESP` (`sub esp, f4` and four pushes)
/// and where its pieces lie in it.
const INSTANCE_FRAME: u32 = 0x104;
const BYTE: u32 = 0x14;
const FRAME: u32 = 0x34;
const REPORT: u32 = 0xb0;

struct InstanceCalls {
    cx: Cx,
    scratch: Scratch,
    record: u32,
    chain_len: std::cell::Cell<u32>,
    link: Option<u32>,
    effect_ebx: u32,
    /// Whether the five callees that have Rust kernels run as them; the
    /// differential's entry calls the guest bodies instead, so the kernel is
    /// compared against the lifted original with its callees stubbed.
    direct: bool,
    /// The tag bytes a registered damage step's aftermath reads.
    tags: crate::tag_store::CxTags,
}

/// The stores and the random word an aftermath step reaches: the stores of
/// the process taken for the length of the call, and the shared stream's word
/// read before it and written back after.
struct AftermathHold {
    stores: sim_objects::steps::HeldStores,
    seed: u32,
}

impl sim_objects::damage_steps::AftermathHost for AftermathHold {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.stores.get(kind)
    }

    fn seed(&mut self) -> u32 {
        self.seed
    }

    fn set_seed(&mut self, seed: u32) {
        self.seed = seed;
    }
}

/// The top of a nested kernel's frame below the instance's: the argument
/// words and the return address.
const NESTED_TOP: u32 = 0x20;
/// The small kernels' frame below that.
const NESTED_SMALL: u32 = 0x40;

impl InstanceCalls {
    /// The host the nested kernels run on, below this frame.
    fn rt(&self) -> Rt {
        Rt::new(&self.cx, self.scratch.base.wrapping_sub(NESTED_TOP + NESTED_SMALL))
    }

    /// The top of a nested kernel's frame, `ESP` as its entry would see it.
    fn nested_top(&self) -> u32 {
        self.scratch.base.wrapping_sub(NESTED_TOP)
    }

    async fn go(&mut self, what: &str, c: GuestCall) -> Regs {
        call(&self.cx, what, self.scratch.below(c)).await
    }
}

fn low_f32(r: &Regs) -> f32 {
    f32::from_bits(r.xmm0 as u32)
}

impl InstanceHost for InstanceCalls {
    fn omnipotent(&self) -> bool {
        sim_game::cheats::active().omnipotent
    }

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
        if at == self.record.wrapping_add(instance::rec::BYTE_84) {
            self.effect_ebx = (self.effect_ebx & !0xff) | 1; // d7fe0
        }
        fault("write", at, self.cx.write(|m| m.write(at, &[v])));
    }

    fn write_u16(&mut self, at: u32, v: u16) {
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    fn write_u32(&mut self, at: u32, v: u32) {
        if at == self.frame().wrapping_add(instance::frame::INFO) && v != 0 {
            // d7ee3..d7f0f: shr ebx,2 then and bl,1 (upper bytes survive).
            let flags = self.read_u32(self.record.wrapping_add(instance::rec::FLAGS));
            self.effect_ebx = (flags >> 2) & 0xffff_ff01;
        }
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    fn header(&self, h: Datum) -> u32 {
        // The kernel visits each chain header once before its first info
        // lookup. A forced single-object chain skips that walk.
        if self.link.is_none() {
            self.chain_len.set(self.chain_len.get() + 1);
        }
        let array = word_of(&self.cx, points::OBJECTS.base);
        let data = word_of(&self.cx, array.wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }

    fn definition(&self, tag: u32) -> u32 {
        let entries = word_of(&self.cx, points::TAG_ENTRIES.base);
        word_of(&self.cx, entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }

    fn tag_table(&self) -> u32 {
        word_of(&self.cx, points::TAG_ENTRIES.base)
    }

    fn strike_aftermath(&mut self, victim: Datum, record: u32, damage: u32, step: &dyn sim_objects::damage_steps::DamageStep) {
        let header = self.header(victim);
        let body_at = self.read_u32(header.wrapping_add(8));
        let tag = self.read_u32(body_at);
        let definition = self.definition(tag);
        // The record's share (`+0x54`) times its multiplier (`+0x5c`): the
        // scale the amount is built from (`d9b60`, `0x82339c80`).
        let share = f32::from_bits(self.read_u32(record.wrapping_add(0x54)));
        let multiplier = f32::from_bits(self.read_u32(record.wrapping_add(0x5c)));
        // The unit part's player handle (body `+0x12c + 0x10`).
        let player = self.read_u32(body_at.wrapping_add(0x13c)) != u32::MAX;
        let seed_at = self.read_u32(scale::RANDOM);
        let seed = self.read_u32(seed_at);
        let hit = sim_objects::damage_steps::Aftermath {
            victim: victim.raw(),
            damage,
            definition,
            scale: share * multiplier,
            player,
            game_mode: self.mode(),
        };
        let mut hold = AftermathHold { stores: sim_objects::steps::take_stores(), seed };
        let answer = step.aftermath(&self.tags, &hit, &mut hold);
        let after = hold.seed;
        sim_objects::steps::put_stores(hold.stores);
        if after != seed {
            self.write_u32(seed_at, after);
        }
        if let Err(why) = answer {
            logging::gap!((), "a registered damage step's aftermath did not run (definition {definition:#010x}): {why}");
        }
    }

    fn mode(&self) -> u8 {
        let record = word_of(&self.cx, MODE).wrapping_add(0x0c);
        self.read_u8(record)
    }

    fn info(&mut self, h: Datum) -> u32 {
        // The victim lookup precedes the root-to-victim loop (d7c70).
        self.link = Some(self.link.map_or(self.chain_len.get(), |i| i.saturating_sub(1)));
        crate::sim_damage_leaves::info_of(&self.cx, h.raw())
    }

    fn frame(&self) -> u32 {
        self.scratch.at(FRAME)
    }

    fn report(&self) -> u32 {
        self.scratch.at(REPORT)
    }

    async fn scale(&mut self, record: u32, damage: u32, object: Datum) -> (f32, bool) {
        let byte = self.scratch.at(BYTE);
        self.write_u8(byte, 0);
        if self.direct {
            let mut rt = self.rt();
            let amount = self.nested_top().wrapping_sub(callees::AMOUNT);
            let s = scale::scale(&mut rt, amount, record, damage, object).await;
            if s.flag {
                self.write_u8(byte, 1);
            }
            return (s.value, s.flag);
        }
        let c = GuestCall::new(SCALE).eax(record).ecx(damage).ebx(object.raw()).args([byte]);
        let r = self.go("damage instance scale d9b60", c).await;
        (low_f32(&r), self.read_u8(byte) != 0)
    }

    async fn end_marker(&mut self, owner: u32, record_owner: u32, word: u32) {
        let c = GuestCall::new(END_MARKER).eax(owner).args([record_owner, word]);
        self.go("damage instance end marker 15cd90", c).await;
    }

    async fn team_test(&mut self, ecx: u32, esi: u32) -> bool {
        let c = GuestCall::new(TEAM_TEST).ecx(ecx).esi(esi);
        self.go("damage instance team test 1df560", c).await.eax & 0xff != 0
    }

    async fn contact_test(&mut self, object: Datum, vector: u32) -> bool {
        let c = GuestCall::new(CONTACT_TEST).args([object.raw(), vector]);
        self.go("damage instance contact cc010", c).await.eax & 0xff != 0
    }

    async fn chain_weight(&mut self, object: Datum, next: Datum, record: u32) -> f32 {
        if self.direct {
            return weight::chain_weight(&mut self.rt(), object, next, record);
        }
        let c = GuestCall::new(CHAIN_WEIGHT).eax(object.raw()).ecx(next.raw()).edx(record);
        low_f32(&self.go("damage instance weight dc230", c).await)
    }

    async fn shield_depleted(&mut self, object: Datum) {
        self.effect_ebx = body_of(&self.cx, object.raw()); // d803e
        self.go("damage instance shield step d6a70", GuestCall::new(SHIELD_DEPLETED).edi(object.raw())).await;
    }

    async fn deplete(&mut self, object: Datum, owner: u32, notify: u32) {
        let c = GuestCall::new(DEPLETE).args([object.raw(), owner, notify, 0]);
        self.go("damage instance deplete d6800", c).await;
    }

    async fn shield_damage(&mut self, object: Datum, damage: u32, record: u32) {
        let frame = self.frame();
        let c = GuestCall::new(SHIELD_DAMAGE).args([object.raw(), damage, record, frame]);
        self.go("damage instance shield damage d9110", c).await;
    }

    async fn notice(&mut self, record: u32, object: Datum) {
        if self.direct {
            let f = self.nested_top().wrapping_sub(notice::FRAME_BYTES);
            notice::notice(&mut self.rt(), f, record, object).await;
            return;
        }
        self.go("damage instance notice db210", GuestCall::new(NOTICE).args([record, object.raw()])).await;
    }

    async fn apply(&mut self, record: u32, scale: f32, object: Datum) {
        let frame = self.frame();
        if self.direct {
            let f = self.nested_top().wrapping_sub(apply::FRAME_BYTES);
            apply::apply(&mut self.rt(), f, record, scale.to_bits(), object, frame).await;
            return;
        }
        let c = GuestCall::new(APPLY).args([record, scale.to_bits(), object.raw(), frame]);
        self.go("damage instance apply d82e0", c).await;
    }

    async fn body_damage(&mut self, object: Datum, damage: u32, record: u32) {
        let frame = self.frame();
        let c = GuestCall::new(BODY_DAMAGE).edi(frame).args([object.raw(), damage, record]);
        self.go("damage instance body damage d8cb0", c).await;
    }

    async fn parent_notice(&mut self, object: Datum) {
        self.go("damage instance parent notice b7360", GuestCall::new(PARENT_NOTICE).eax(object.raw())).await;
    }

    async fn record_effect(&mut self, object: Datum, a: u32, b: u32) {
        let info = self.read_u32(self.frame().wrapping_add(instance::frame::INFO));
        let c = GuestCall::new(RECORD_EFFECT)
            .ebx(self.effect_ebx).esi(info).edi(self.link.unwrap_or(0))
            .args([object.raw(), a, b]);
        self.go("damage instance record effect dbc80", c).await;
    }

    async fn build_report(&mut self, record: u32, object: Datum) {
        let (report, frame) = (self.report(), self.frame());
        if self.direct {
            report_build::build_report(&mut self.rt(), report, frame, record, object).await;
            return;
        }
        let c = GuestCall::new(BUILD_REPORT).eax(report).edi(frame).esi(record).args([object.raw()]);
        self.go("damage instance report d9490", c).await;
    }

    async fn apply_report(&mut self, object: Datum) {
        let report = self.report();
        self.go("damage instance apply report d9640", GuestCall::new(APPLY_REPORT).edi(report).args([object.raw()])).await;
    }

    async fn delete(&mut self, object: Datum) {
        self.go("damage instance delete b8540", GuestCall::new(FINISH).args([object.raw()])).await;
    }
}

/// `d7b80 (record: stack 0, object: stack 1, node, part, marker, extra:
/// stack 2 to 5)`; `ret 18h`.
pub(super) async fn entry(cx: Cx) -> EntryResult {
    entry_with(cx, true).await
}

/// [`entry`] with the five Rust callees' guest bodies called, for the
/// differential.
#[cfg(test)]
pub(super) async fn entry_guest(cx: Cx) -> EntryResult {
    entry_with(cx, false).await
}

async fn entry_with(cx: Cx, direct: bool) -> EntryResult {
    let (record, object) = (cx.arg(0)?, cx.arg(1)?);
    let args = InstanceArgs { node: cx.arg(2)?, part: cx.arg(3)?, marker: cx.arg(4)?, extra: cx.arg(5)? };
    let esp = cx.entry().esp;
    let scratch = Scratch { base: esp.wrapping_sub(INSTANCE_FRAME), bytes: INSTANCE_FRAME };
    debug_assert!(FRAME + FRAME_BYTES as u32 <= REPORT);
    let mut host = InstanceCalls {
        cx: cx.clone(), scratch, direct, tags: crate::tag_store::CxTags(cx.clone()),
        record, chain_len: Default::default(), link: None, effect_ebx: 0,
    };
    instance::instance(&mut host, &InstanceTuning::RETAIL, &InstanceLimits::RETAIL, record, Datum(object), args).await;
    Ok(Ret::new(0, 24))
}

#[cfg(test)]
mod tests;
