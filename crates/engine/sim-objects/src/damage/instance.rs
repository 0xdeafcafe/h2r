//! `d7b80`, one damage instance applied to an object and its parents, as a
//! typed kernel (docs/engine/sim-objects/object-update-entries.md, "Slice 8: damage"). Read at
//! its address with `h2 disasm`: six stack words (`ret 18h`), `ebp` the
//! damage record, `ebx` the object; nothing is left in `eax` for the callers
//! and `xmm0` at entry is not read.
//!
//! | Stack | Name | Use |
//! |---|---|---|
//! | 0 | record | its `+0` tag's definition `+10` is the damage definition |
//! | 1 | object | the victim; the chain starts here |
//! | 2 | `node` | word: the section's index in the information (`>= 0`), `frame+0x10` |
//! | 3 | `part` | word, sign-extended into `frame+0x0c` for the first object |
//! | 4 | `marker` | word: `ffff` for none, else an entry of the link definition's records (`+5c`, 20 bytes apiece) |
//! | 5 | `extra` | dword into `frame+0x14` for the first object |
//!
//! The retail frame is kept in guest memory, where the callees read and
//! write it ([`InstanceHost::frame`], `0x34` bytes):
//!
//! | `frame+` | Holds |
//! |---|---|
//! | `00` | the marker's record, or 0 |
//! | `04` | the victim's damage information |
//! | `08` | word: the section's value, `ffff` for none |
//! | `0c`, `10`, `14` | part, node, extra: for the first object, else `-1`, `-1`, 0 |
//! | `18` | the first scale (`d9b60`'s) |
//! | `1c` | this object's scale (the previous one's times `dc230`) |
//! | `20`, `24`, `28` | floats the apply steps leave |
//! | `2c`, `2e` | the words `dbc80` is told |
//! | `30` | flags: `0x200` first object, `0x20` `d9b60`'s, `0x10` team, `0x41` depleted, `4` delete |
//!
//! In order:
//!
//! 1. `d9b60` gives the scale and a byte. The chain is the object and its
//!    parents up to the root, or just the object when the record's flags
//!    (`+4`) have bit 0, bit 2 or bit 9. The damage information's flags
//!    (`d5b60`, bits 4 and 6) turn two of the later steps off.
//! 2. From the root down to the object, for each link: the frame is
//!    cleared and filled; a pending marker (`+7e`) is ended (`15cd90`); the
//!    section and marker are looked up in the information; the record's
//!    `+7c` and `+78` take the section's values; the victim's `+c2`, `+c4`
//!    and `+c8` take the record's; the team test (`1df560`, `cc010`) may
//!    set bit 2 and the record's `+84`; the chain weight (`dc230`) scales
//!    this link's amount; the shield step (`d6a70`, `d6800`), the shield
//!    damage (`d9110`), the notice (`db210`), the apply (`d82e0`) and the
//!    body damage (`d8cb0`) follow; a link whose apply left something may
//!    set the record's `+78` and `+7c` and tell its parent (`b7360`).
//! 3. Every link: `dbc80` for the frame's words, the report built by
//!    `d9490` is applied by `d9640` and, with frame flag 4, the object is
//!    deleted (`b8540`), unless the game mode is 4.
//!
//! The floats are single-precision SSE; every `comiss`/`jbe` is a strict
//! greater-than that is false on a NaN, as written here.

use std::future::Future;
use std::sync::Arc;

use guest_layout::Datum;
use sim_tags::generated::layout::{HlmtMaterials, HlmtNewDamageInfo as Information, Jpt};

use crate::bridge::{self, Capability, Route};
use crate::damage::owner_chain::Header;
use crate::damage::record::flags::{AREA_PASS, STAYS_ON_VICTIM};
use crate::damage_steps::{self, DamageSteps};
use crate::movement::{Kind, MovementModel};

/// The retail constants the pass reads from the image's data, in one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InstanceTuning {
    /// `[0x45dbd8]`: `0.0`.
    pub zero: f32,
    /// `[0x45dbdc]`: `1e-4`, the smallest result that counts.
    pub small: f32,
    /// `[0x45dbc0]`: `1.0`.
    pub one: f32,
}

impl InstanceTuning {
    pub const RETAIL: InstanceTuning =
        InstanceTuning { zero: 0.0, small: f32::from_bits(0x38d1_b717), one: 1.0 };
}

/// The limits the kernel runs under; [`InstanceLimits::RETAIL`] holds
/// retail's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceLimits {
    /// How many objects the chain holds: the frame's `0x70..0x104` words.
    pub chain: usize,
}

impl InstanceLimits {
    pub const RETAIL: InstanceLimits = InstanceLimits { chain: 0x23 };
}

/// The game mode byte (`[[0x4e6948] + 0xc]`) in which the report's
/// bit 0 is cleared and nothing is deleted.
pub const MODE_SILENT: u8 = 4;
/// The section flags (`+4`) bit 8 the shield and body steps test.
const SECTION_FLAG_BIT: u32 = 0x100;
/// The frame's size.
pub const FRAME_BYTES: usize = 0x34;

/// The record's fields (the stack's first word), by offset
/// ([`DamageRecord`]).
pub mod rec {
    use crate::damage::record::DamageRecord;

    pub const FLAGS: u32 = DamageRecord::FLAGS.offset;
    pub const OWNER: u32 = DamageRecord::OWNER_PLAYER.offset;
    pub const WORD_0C: u32 = DamageRecord::OWNER_OBJECT.offset;
    pub const WORD_10: u32 = DamageRecord::OWNER_TEAM.offset;
    pub const F58: u32 = DamageRecord::WEIGHT.offset;
    pub const BYTE_68: u32 = DamageRecord::EMP.offset;
    pub const F78: u32 = DamageRecord::VITALITY.offset;
    pub const W7C: u32 = DamageRecord::MATERIAL.offset;
    pub const W7E: u32 = DamageRecord::MARKER.offset;
    pub const BYTE_84: u32 = DamageRecord::TEAM_BYTE.offset;
    pub const VECTOR: u32 = DamageRecord::TO_NEAR.offset;
}

/// The victim body's fields ([`ObjectCore`] and [`UnitPart`]).
pub mod body {
    use crate::fields::KIND_PART;
    use crate::object_core::ObjectCore;
    use crate::unit_part::UnitPart;

    pub const TAG: u32 = ObjectCore::DEFINITION.offset;
    pub const PARENT: u32 = ObjectCore::PARENT.offset;
    pub const KIND: u32 = ObjectCore::BODY_KIND.offset;
    pub const WORD_B4: u32 = ObjectCore::PHYSICS.offset;
    pub const W_C2: u32 = ObjectCore::DAMAGE_OWNER_TEAM.offset;
    pub const W_C4: u32 = ObjectCore::DAMAGE_OWNER_PLAYER.offset;
    pub const W_C8: u32 = ObjectCore::DAMAGE_OWNER_OBJECT.offset;
    /// The shield's maximum vitality; positive for a body with a shield.
    pub const SHIELD: u32 = ObjectCore::MAX_SHIELD.offset;
    /// The body's vitality.
    pub const F_EC: u32 = ObjectCore::HEALTH.offset;
    /// The shield's vitality.
    pub const F_F0: u32 = ObjectCore::SHIELD.offset;
    /// The shield's stun (`+104`) and the body's (`+106`) in ticks.
    pub const SHIELD_STUN: u32 = ObjectCore::SHIELD_STUN.offset;
    pub const BODY_STUN: u32 = ObjectCore::BODY_STUN.offset;
    pub const FLAGS: u32 = ObjectCore::DAMAGE_FLAGS.offset;
    /// The flag a body that cannot be killed carries (`+10a` bit 14).
    pub const CANNOT_DIE: u16 = 0x4000;
    /// A unit's team.
    pub const TEAM: u32 = KIND_PART + UnitPart::TEAM.offset;
    /// A unit's player.
    pub const MARKER_OWNER: u32 = KIND_PART + UnitPart::PLAYER.offset;
}

/// The definitions' and the information's fields.
pub mod def {
    use sim_tags::generated::layout::{Hlmt, HlmtMaterials, Obje};

    /// The object definition's model.
    pub const LINK: u32 = Obje::MODEL.offset;
    /// The model's materials, `RECORD_SIZE` apiece.
    pub const RECORDS: u32 = Hlmt::MATERIALS.offset;
    pub const RECORD_SIZE: u32 = HlmtMaterials::SIZE;
    /// The damage definition's block.
    pub const DAMAGE: u32 = crate::damage::record::BLOCK_OFFSET;
}

/// The information's fields ([`HlmtNewDamageInfo`]).
pub mod info {
    use sim_tags::generated::layout::{HlmtNewDamageInfo as Information, HlmtNewDamageInfoDamageSections};

    pub const SECTIONS: u32 = Information::DAMAGE_SECTIONS_COUNT.offset;
    pub const SECTION_TABLE: u32 = Information::DAMAGE_SECTIONS.offset;
    pub const SECTION_SIZE: u32 = HlmtNewDamageInfoDamageSections::SIZE;
    pub const PART_COUNT: u32 = Information::NODES_COUNT.offset;
    pub const PART_TABLE: u32 = Information::NODES.offset;
    /// The shield's global material.
    pub const WORD_CC: u32 = Information::SHIELD_GLOBAL_MATERIAL_INDEX.offset;
    pub const WORD_CE: u32 = Information::INDIRECT_GLOBAL_MATERIAL_INDEX.offset;
}

/// The frame's fields, by offset ([`InstanceFrame`]).
pub mod frame {
    use crate::damage::record::InstanceFrame;

    pub const MARKER: u32 = InstanceFrame::MATERIAL.offset;
    pub const INFO: u32 = InstanceFrame::INFO.offset;
    pub const SECTION: u32 = InstanceFrame::SECTION.offset;
    pub const PART: u32 = InstanceFrame::PART.offset;
    pub const NODE: u32 = InstanceFrame::NODE.offset;
    pub const EXTRA: u32 = InstanceFrame::EXTRA.offset;
    pub const FIRST: u32 = InstanceFrame::FIRST_SCALE.offset;
    pub const SCALE: u32 = InstanceFrame::SCALE.offset;
    pub const OUT_A: u32 = InstanceFrame::SHIELD_TAKEN.offset;
    pub const OUT_B: u32 = InstanceFrame::LEFT_OVER.offset;
    pub const OUT_C: u32 = InstanceFrame::BODY_TAKEN.offset;
    pub const WORDS: u32 = InstanceFrame::WORDS.offset;
    pub const FLAGS: u32 = InstanceFrame::FLAGS.offset;
}

/// The frame flags.
pub mod flag {
    pub const DELETE: u32 = 0x04;
    pub const TEAM: u32 = 0x10;
    pub const D9B60: u32 = 0x20;
    pub const DEPLETED: u32 = 0x41;
    pub const FIRST: u32 = 0x200;
}

/// The stack words the entry takes after the record and the object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstanceArgs {
    pub node: u32,
    pub part: u32,
    pub marker: u32,
    pub extra: u32,
}

/// The reads, writes and calls the pass makes. Addresses are guest
/// addresses; every read and write is of live guest memory.
pub trait InstanceHost {
    fn read_u8(&self, at: u32) -> u8;
    fn read_u16(&self, at: u32) -> u16;
    fn read_u32(&self, at: u32) -> u32;
    fn write_u8(&mut self, at: u32, v: u8);
    fn write_u16(&mut self, at: u32, v: u16);
    fn write_u32(&mut self, at: u32, v: u32);

    /// The object table's header of a handle: `[[0x4e0300] + 0x44] +
    /// slot * 12`; its `+3` is the object's type, its `+8` the body.
    fn header(&self, h: Datum) -> u32;
    /// A tag's definition: `[[0x4e3b44] + (tag & ffff) * 16 + 8]`.
    fn definition(&self, tag: u32) -> u32;
    /// The tag table's pointer, `[0x4e3b44]`: its high half is what `esi`
    /// holds beside a word, in the team test.
    fn tag_table(&self) -> u32;
    /// The game mode byte, `[[0x4e6948] + 0xc]`.
    fn mode(&self) -> u8;
    /// `d5b60`: the object's damage information, 0 for none.
    fn info(&mut self, h: Datum) -> u32;
    /// The frame: `0x34` bytes of the retail stack at `frame+0`.
    fn frame(&self) -> u32;
    /// The report `d9490` builds: `0x54` bytes of the retail stack.
    fn report(&self) -> u32;

    /// `d9b60(eax: record, ecx: damage definition, ebx: object; stack: a
    /// byte the callee may set, cleared first)`: the scale (`xmm0`) and the
    /// byte.
    fn scale(&mut self, record: u32, damage: u32, object: Datum) -> impl Future<Output = (f32, bool)> + Send;
    /// `15cd90(eax: owner word; stack: the record's owner, the pending word)`.
    fn end_marker(&mut self, owner: u32, record_owner: u32, word: u32) -> impl Future<Output = ()> + Send;
    /// `1df560(ecx, esi)`: the team test, `al`.
    fn team_test(&mut self, ecx: u32, esi: u32) -> impl Future<Output = bool> + Send;
    /// `cc010(stack: object, the record's vector)`: `al`.
    fn contact_test(&mut self, object: Datum, vector: u32) -> impl Future<Output = bool> + Send;
    /// `dc230(eax: object, ecx: next, edx: record)`: the weight (`xmm0`).
    fn chain_weight(&mut self, object: Datum, next: Datum, record: u32) -> impl Future<Output = f32> + Send;
    /// `d6a70(edi: object)`.
    fn shield_depleted(&mut self, object: Datum) -> impl Future<Output = ()> + Send;
    /// `d6800(stack: object, the record's owner address, notify, 0)`.
    fn deplete(&mut self, object: Datum, owner: u32, notify: u32) -> impl Future<Output = ()> + Send;
    /// `d9110(stack: object, damage definition, record, frame)`.
    fn shield_damage(&mut self, object: Datum, damage: u32, record: u32) -> impl Future<Output = ()> + Send;
    /// `db210(stack: record, object)`.
    fn notice(&mut self, record: u32, object: Datum) -> impl Future<Output = ()> + Send;
    /// `d82e0(stack: record, the scale's bits, object, frame)`.
    fn apply(&mut self, record: u32, scale: f32, object: Datum) -> impl Future<Output = ()> + Send;
    /// `d8cb0(edi: frame; stack: object, damage definition, record)`.
    fn body_damage(&mut self, object: Datum, damage: u32, record: u32) -> impl Future<Output = ()> + Send;
    /// `b7360(eax: object)`.
    fn parent_notice(&mut self, object: Datum) -> impl Future<Output = ()> + Send;
    /// `dbc80(stack: object, the words)`.
    fn record_effect(&mut self, object: Datum, a: u32, b: u32) -> impl Future<Output = ()> + Send;
    /// `d9490(eax: report, edi: frame, esi: record; stack: object)`.
    fn build_report(&mut self, record: u32, object: Datum) -> impl Future<Output = ()> + Send;
    /// `d9640(edi: report; stack: object)`.
    fn apply_report(&mut self, object: Datum) -> impl Future<Output = ()> + Send;
    /// `b8540(stack: object)`.
    fn delete(&mut self, object: Datum) -> impl Future<Output = ()> + Send;

    /// The damage steps games registered ([`crate::damage_steps`]); the
    /// process's registry unless a host holds its own.
    fn strike_steps(&self) -> Arc<DamageSteps> {
        damage_steps::registered()
    }
    /// The omnipotent cheat is on for the tick this runs in. The default is off: retail.
    fn omnipotent(&self) -> bool {
        false
    }
    /// The match's movement model, which picks a game's shield and body
    /// maths as it picks its movement ([`crate::movement`]).
    fn strike_model(&mut self) -> MovementModel {
        crate::movement::resolve()
    }
    /// The model word the definition `datum`'s data is in for its hit
    /// aftermath ([`crate::bridge::model_of`]).
    fn strike_data(&self, datum: u32) -> MovementModel {
        bridge::model_of(Capability::UnitHitAftermath, datum)
    }
    /// What the hit leaves behind once Halo 2's shield and body damage have
    /// taken it: the host builds the [`damage_steps::Aftermath`] from the
    /// object, the record and the game's options and calls the step's
    /// `aftermath` with its tag bytes and a host of its own. The default
    /// does nothing: a host without it leaves the step's aftermath unrun,
    /// which docs/games/h3/bipeds.md ("The engine host") names.
    fn strike_aftermath(&mut self, victim: Datum, record: u32, damage: u32, step: &dyn damage_steps::DamageStep) {
        let _ = (victim, record, damage, step);
    }
}

/// Whether the object type `kind` is one of the two the type mask `3`
/// holds (`shl` takes the count mod 32).
fn unit_kind(kind: u8) -> bool {
    (1u32 << (kind & 31)) & 3 != 0
}

/// The registered step whose aftermath this victim takes, when the shared
/// router ([`crate::bridge`], `unit.hit_aftermath`) gives a biped the
/// match's step for its definition's data; a biped with no bridge is a
/// named gap, and a game that answers off adds nothing. Halo 2's shield
/// and body damage take the hit either way.
fn aftermath_route<H: InstanceHost>(host: &mut H, body_at: u32) -> Option<(Arc<DamageSteps>, MovementModel)> {
    if host.read_u8(body_at.wrapping_add(body::KIND)) != 0 {
        return None;
    }
    let model = host.strike_model();
    let steps = host.strike_steps();
    let tag = host.read_u32(body_at.wrapping_add(body::TAG));
    let data = host.strike_data(tag);
    let stepped = match bridge::route_data(&steps, Capability::UnitHitAftermath, model, data, tag) {
        Route::Step(model, step) if step.serves(Kind::Biped) => Some(model),
        Route::Step(..) | Route::Native(_) | Route::Off | Route::Gap(_) => None,
    };
    stepped.map(|model| (steps, model))
}

fn f32_at<H: InstanceHost>(h: &H, at: u32) -> f32 {
    f32::from_bits(h.read_u32(at))
}

/// `d7b80 (record: stack 0, object: stack 1, node, part, marker, extra:
/// stack 2 to 5)`; `ret 18h`. `eax` is not defined.
pub async fn instance<H: InstanceHost>(
    host: &mut H,
    tuning: &InstanceTuning,
    limits: &InstanceLimits,
    record: u32,
    object: Datum,
    args: InstanceArgs,
) {
    assert!(limits.chain <= InstanceLimits::RETAIL.chain, "damage instance: the frame holds {} links, not {}", InstanceLimits::RETAIL.chain, limits.chain);
    let fr = host.frame();
    let report = host.report();
    let node = args.node as u16;
    let part = args.part as u16;
    let marker_word = args.marker as u16;

    // Whether the information's flags leave the two later steps on.
    let mut step_a = true; // bit 4 clear: the part's apply
    let mut step_c = true; // bit 6 clear: the shield damage past the first
    let tag = host.read_u32(record);
    let damage = host.definition(tag).wrapping_add(def::DAMAGE);
    let jpt = damage.wrapping_sub(def::DAMAGE);
    let (first_scale, d9b60_byte) = host.scale(record, damage, object).await;
    let flags = host.read_u32(record + rec::FLAGS);
    let mut scale = first_scale;
    let mut done = false;

    // The chain: the object and its parents, root last.
    let mut chain = [Datum::NONE; InstanceLimits::RETAIL.chain];
    let mut n = 0usize;
    if flags & (STAYS_ON_VICTIM | AREA_PASS) != 0 {
        chain[0] = object;
        n = 1;
    } else if !object.is_none() {
        let mut at = object;
        loop {
            assert!(n < limits.chain, "damage instance: more than {} parents", limits.chain);
            chain[n] = at;
            n += 1;
            let body = host.read_u32(host.header(at).wrapping_add(8));
            at = Datum(host.read_u32(body.wrapping_add(body::PARENT)));
            if at.is_none() {
                break;
            }
        }
    }
    let object_info = if object.is_none() { 0 } else { host.info(object) };
    if object_info != 0 {
        let f = host.read_u32(object_info);
        step_a = (f >> 4) & 1 == 0;
        step_c = (f >> 6) & 1 == 0;
    }

    let mut i = n as i32 - 1;
    while i >= 0 {
        let at = i as usize;
        let current = chain[at];
        let header = host.header(current);
        let slot_offset = (current.raw() & 0xffff).wrapping_mul(Header::SIZE);
        let body_at = host.read_u32(header.wrapping_add(8));
        let link_info = if current.is_none() { 0 } else { host.info(current) };
        let bdef = host.definition(host.read_u32(body_at.wrapping_add(body::TAG)));

        // The frame, cleared and filled.
        for k in 0..(FRAME_BYTES as u32 / 4) {
            host.write_u32(fr + 4 * k, 0);
        }
        host.write_u32(fr + frame::FIRST, first_scale.to_bits());
        host.write_u32(fr + frame::SCALE, scale.to_bits());
        host.write_u16(fr + frame::SECTION, 0xffff);
        if i == 0 {
            host.write_u32(fr + frame::FLAGS, flag::FIRST);
        }

        // A pending marker of the record ends.
        let pending = host.read_u16(record + rec::W7E);
        if pending != 0xffff {
            let owner = host.read_u32(record + rec::OWNER);
            if owner != u32::MAX {
                let kind = host.read_u8(body_at.wrapping_add(body::KIND));
                if unit_kind(kind) {
                    let word = host.read_u32(body_at.wrapping_add(body::MARKER_OWNER));
                    if word != u32::MAX {
                        host.end_marker(word, owner, u32::from(pending)).await;
                        host.write_u16(record + rec::W7E, 0xffff);
                    }
                }
            }
        }

        'apply: {
            if link_info == 0 {
                break 'apply;
            }
            let link = host.read_u32(bdef.wrapping_add(def::LINK));
            if link == u32::MAX {
                break 'apply;
            }
            let ldef = host.definition(link);
            let mut section_flag = false;
            host.write_u32(fr + frame::INFO, link_info);
            if (node as i16) >= 0 {
                let count = host.read_u32(link_info.wrapping_add(info::PART_COUNT)) as i32;
                let index = i32::from(node as i16);
                if index < count {
                    let table = host.read_u32(link_info.wrapping_add(info::PART_TABLE));
                    let w = host.read_u16(table.wrapping_add((index as u32) << 4));
                    host.write_u16(fr + frame::SECTION, w);
                }
            }
            let from_info = |host: &mut H| {
                let w = host.read_u16(link_info.wrapping_add(info::WORD_CE));
                host.write_u16(record + rec::W7C, w);
            };
            if current == object {
                if marker_word == 0xffff {
                    from_info(host);
                } else {
                    let base = host.read_u32(ldef.wrapping_add(def::RECORDS));
                    let r = base.wrapping_add((i32::from(marker_word as i16) * def::RECORD_SIZE as i32) as u32);
                    let w = host.read_u16(HlmtMaterials::GLOBAL_MATERIAL_INDEX.at(r));
                    host.write_u16(record + rec::W7C, w);
                    host.write_u32(fr + frame::MARKER, r);
                }
            } else if host.read_u8(record + rec::FLAGS) & 1 != 0 {
                from_info(host);
            }
            if i == 0 {
                host.write_u32(fr + frame::PART, i32::from(part as i16) as u32);
                host.write_u32(fr + frame::EXTRA, args.extra);
                host.write_u32(fr + frame::NODE, i32::from(node as i16) as u32);
            } else {
                host.write_u32(fr + frame::PART, u32::MAX);
                host.write_u32(fr + frame::EXTRA, 0);
                host.write_u32(fr + frame::NODE, u32::MAX);
            }
            let marker_record = host.read_u32(fr + frame::MARKER);
            let section = (if marker_record != 0 {
                host.read_u16(HlmtMaterials::DAMAGE_SECTION.at(marker_record))
            } else {
                host.read_u16(Information::INDIRECT_DAMAGE_SECTION_INDEX.at(link_info))
            }) as i16 as i32;
            if section >= 0 && section < host.read_u32(link_info.wrapping_add(info::SECTIONS)) as i32 {
                let table = host.read_u32(link_info.wrapping_add(info::SECTION_TABLE));
                let at = table.wrapping_add((section as u32).wrapping_mul(info::SECTION_SIZE)).wrapping_add(4);
                if host.read_u32(at) & SECTION_FLAG_BIT != 0 {
                    section_flag = true;
                }
            }
            if scale == 0.0 && i == 0 {
                let f = f32_at(host, body_at.wrapping_add(body::F_F0));
                if f > tuning.zero && !section_flag {
                    let w = host.read_u16(link_info.wrapping_add(info::WORD_CC));
                    host.write_u16(record + rec::W7C, w);
                    let v = host.read_u32(body_at.wrapping_add(body::F_F0));
                    host.write_u32(record + rec::F78, v);
                }
            }
            if !(scale > tuning.zero || host.read_u8(record + rec::BYTE_68) != 0 || f32_at(host, record + rec::F58) > tuning.zero) {
                break 'apply;
            }

            // The record's source goes into the victim.
            let rflags = host.read_u32(record + rec::FLAGS);
            let v = host.read_u32(record + rec::WORD_0C);
            host.write_u32(body_at.wrapping_add(body::W_C8), v);
            let v = host.read_u32(record + rec::OWNER);
            host.write_u32(body_at.wrapping_add(body::W_C4), v);
            let v = host.read_u16(record + rec::WORD_10);
            host.write_u16(body_at.wrapping_add(body::W_C2), v);
            let mut bit2 = (rflags >> 2) & 1 != 0;
            if d9b60_byte {
                let f = host.read_u32(fr + frame::FLAGS);
                host.write_u32(fr + frame::FLAGS, f | flag::D9B60);
            }
            let w10 = host.read_u16(record + rec::WORD_10);
            if w10 != 0xffff {
                let kind = host.read_u8(body_at.wrapping_add(body::KIND));
                if unit_kind(kind) {
                    let team = host.read_u16(body_at.wrapping_add(body::TEAM));
                    let ecx = (body_at & 0xffff_0000) | u32::from(team);
                    let esi = (host.tag_table() & 0xffff_0000) | u32::from(w10);
                    if !host.team_test(ecx, esi).await {
                        let f = host.read_u32(fr + frame::FLAGS);
                        host.write_u32(fr + frame::FLAGS, f | flag::TEAM);
                    }
                }
            }

            // The omnipotent cheat (the original's, tested here before the contact step): damage a
            // player caused takes the shield and body down whatever its definition says.
            if host.omnipotent() && host.read_u32(record + rec::OWNER) != u32::MAX {
                bit2 = true;
            }

            // The first object of an unparented, non-contact record.
            if i == 0
                && host.read_u32(body_at.wrapping_add(body::PARENT)) == u32::MAX
                && (host.read_u32(record + rec::FLAGS) >> 8) & 2 == 0
                && host.read_u16(Jpt::SIDE_EFFECT.at(jpt)) == 2
                && host.contact_test(current, record + rec::VECTOR).await
                && (host.read_u8(body_at.wrapping_add(body::FLAGS)) >> 7) & 1 == 0
            {
                let kind = host.read_u8(header.wrapping_add(3));
                let blocked = if unit_kind(kind) {
                    let b = host.read_u32(header.wrapping_add(8));
                    let team = host.read_u16(b.wrapping_add(body::TEAM));
                    let ecx = (slot_offset & 0xffff_0000) | u32::from(host.read_u16(record + rec::WORD_10));
                    let esi = (header & 0xffff_0000) | u32::from(team);
                    !host.team_test(ecx, esi).await
                } else {
                    false
                };
                if !blocked {
                    let b = host.read_u8(record + rec::BYTE_84);
                    host.write_u8(record + rec::BYTE_84, (b & 0x3f) | 0x80);
                    bit2 = true;
                }
            }

            // The chain weight scales this link's amount.
            if at + 1 < n {
                let w = host.chain_weight(current, chain[at + 1], record).await;
                host.write_u32(fr + frame::SCALE, (w * scale).to_bits());
            }

            // The shield step and the depletion.
            if (host.read_u8(link_info) as i8) >= 0 {
                let bflags = host.read_u16(body_at.wrapping_add(body::FLAGS));
                if (bflags >> 14) & 1 == 0 && bit2 && (bflags >> 2) & 1 == 0 {
                    host.write_u32(body_at.wrapping_add(body::F_F0), 0);
                    host.shield_depleted(current).await;
                    host.write_u32(body_at.wrapping_add(body::F_EC), 0);
                    let v = host.read_u32(record + rec::FLAGS) >> 7;
                    let notify = (v & 0xffff_ff00) | (!v & 1);
                    host.deplete(current, record + rec::OWNER, notify).await;
                    let f = host.read_u32(fr + frame::FLAGS);
                    host.write_u32(fr + frame::FLAGS, f | flag::DEPLETED);
                }
            }

            // The shield's own damage. A victim a registered step claims
            // takes the step's aftermath once the shield and body are settled.
            let route = aftermath_route(host, body_at);
            let mut hits = (false, false);
            if host.read_u8(record + rec::FLAGS) & 0x20 == 0 && (host.read_u32(Jpt::DAMAGE_FLAGS.at(jpt)) >> 8) & 2 == 0 {
                let go = !section_flag || host.read_u8(record + rec::BYTE_68) != 0;
                if go && f32_at(host, body_at.wrapping_add(body::SHIELD)) > tuning.zero {
                    let shield = if i == 0 { true } else { step_c && host.read_u8(link_info) & 1 != 0 };
                    if shield {
                        hits.0 = true;
                        host.shield_damage(current, damage, record).await;
                    }
                }
            }

            // The notice, for the first object of a unit when the game is on.
            if host.mode() != MODE_SILENT {
                let kind = host.read_u8(header.wrapping_add(3));
                if (1u32 << (kind & 31)) & 2 != 0 && i == 0 && host.read_u32(fr + frame::INFO) != 0 {
                    let call = if (host.read_u32(record + rec::FLAGS) >> 8) & 0x10 != 0 {
                        (host.read_u32(link_info) >> 8) & 1 != 0
                    } else {
                        true
                    };
                    if call {
                        host.notice(record, current).await;
                    }
                }
            }

            // The apply and the body damage.
            if host.read_u8(Jpt::DAMAGE_FLAGS.at(jpt)) & 0x40 == 0 {
                let go = i == 0 || (step_a && {
                    let info_at = host.read_u32(fr + frame::INFO);
                    host.read_u8(info_at) & 2 != 0
                });
                if go {
                    let rflags = host.read_u32(record + rec::FLAGS);
                    if rflags & 1 != 0 || (rflags >> 8) & 1 != 0 {
                        let s = f32_at(host, fr + frame::SCALE);
                        host.apply(record, s, current).await;
                    }
                    hits.1 = true;
                    host.body_damage(current, damage, record).await;
                }
            }
            if let Some((steps, model)) = &route {
                if hits.0 || hits.1 {
                    if let Some(step) = steps.step(*model) {
                        // The damage block starts 0x10 into the definition (the `jpt!`).
                        host.strike_aftermath(current, record, damage.wrapping_sub(def::DAMAGE), step);
                    }
                }
            }

            // What the apply left decides the record's last values.
            if !done {
                let a = f32_at(host, fr + frame::OUT_A);
                let b = f32_at(host, fr + frame::OUT_B);
                let c = f32_at(host, fr + frame::OUT_C);
                if a > tuning.small || b > tuning.small || c > tuning.small {
                    let m = if c > b { c } else { b };
                    if a > m {
                        let info_at = host.read_u32(fr + frame::INFO);
                        let w = host.read_u16(info_at.wrapping_add(info::WORD_CC));
                        host.write_u16(record + rec::W7C, w);
                        let v = host.read_u32(body_at.wrapping_add(body::F_F0));
                        host.write_u32(record + rec::F78, v);
                    } else {
                        let v = f32_at(host, body_at.wrapping_add(body::F_EC));
                        let out = if tuning.zero > v {
                            tuning.zero
                        } else if v > tuning.one {
                            tuning.one
                        } else {
                            v
                        };
                        host.write_u32(record + rec::F78, out.to_bits());
                    }
                    host.parent_notice(current).await;
                    done = true;
                }
            }
        }

        if host.read_u32(body_at.wrapping_add(body::WORD_B4)) != u32::MAX {
            let (a, b) = (host.read_u16(fr + frame::WORDS), host.read_u16(fr + frame::WORDS + 2));
            if a != 0 || b != 0 {
                let a = host.read_u32(fr + frame::WORDS);
                let b = host.read_u32(fr + frame::WORDS + 2);
                host.record_effect(object, a, b).await;
            }
        }

        host.build_report(record, current).await;
        if host.mode() == MODE_SILENT {
            let f = host.read_u32(report + 4);
            host.write_u32(report + 4, f & !1);
        }
        host.apply_report(current).await;
        if host.read_u8(fr + frame::FLAGS) & flag::DELETE as u8 != 0 && host.mode() != MODE_SILENT {
            host.delete(current).await;
        }
        scale = f32_at(host, fr + frame::SCALE);
        i -= 1;
    }
}

#[cfg(test)]
mod tests;
