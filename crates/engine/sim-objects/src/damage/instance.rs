//! `d7b80`, one damage instance applied to an object and its parents, as a
//! typed kernel (docs/engine/sim-objects/object-update.md, "Slice 8: damage"). Read at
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
use sim_tags::formats::TagFormat;
use sim_tags::{Decode, TagBytes};

use crate::damage_steps::{self, Branch, DamageSteps, Section, Strike, Vitals};
use crate::damage_update::flags as body_flag;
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
/// The shield stun that never counts down (`0x7fff`): what a permanent
/// depletion leaves in the shield's stun timer.
pub const SHIELD_LOCK: u16 = 0x7fff;
/// The frame's size.
pub const FRAME_BYTES: usize = 0x34;

/// The record's fields (the stack's first word), by offset.
pub mod rec {
    pub const FLAGS: u32 = 0x04;
    pub const OWNER: u32 = 0x08;
    pub const WORD_0C: u32 = 0x0c;
    pub const WORD_10: u32 = 0x10;
    pub const F58: u32 = 0x58;
    pub const BYTE_68: u32 = 0x68;
    pub const F78: u32 = 0x78;
    pub const W7C: u32 = 0x7c;
    pub const W7E: u32 = 0x7e;
    pub const BYTE_84: u32 = 0x84;
    pub const VECTOR: u32 = 0x3c;
}

/// The victim body's fields.
pub mod body {
    pub const TAG: u32 = 0x00;
    pub const PARENT: u32 = 0x14;
    pub const KIND: u32 = 0xaa;
    pub const WORD_B4: u32 = 0xb4;
    pub const W_C2: u32 = 0xc2;
    pub const W_C4: u32 = 0xc4;
    pub const W_C8: u32 = 0xc8;
    pub const SHIELD: u32 = 0xe8;
    pub const F_EC: u32 = 0xec;
    pub const F_F0: u32 = 0xf0;
    /// The shield's stun (`+104`) and the body's (`+106`) in ticks.
    pub const SHIELD_STUN: u32 = 0x104;
    pub const BODY_STUN: u32 = 0x106;
    pub const FLAGS: u32 = 0x10a;
    /// The flag a body that cannot be killed carries (`+10a` bit 14).
    pub const CANNOT_DIE: u16 = 0x4000;
    pub const TEAM: u32 = 0x138;
    pub const MARKER_OWNER: u32 = 0x13c;
}

/// The definitions' and the information's fields.
pub mod def {
    pub const LINK: u32 = 0x38;
    pub const RECORDS: u32 = 0x5c;
    pub const RECORD_SIZE: u32 = 20;
    pub const DAMAGE: u32 = 0x10;
}

pub mod info {
    pub const SECTIONS: u32 = 0xbc;
    pub const SECTION_TABLE: u32 = 0xc0;
    pub const SECTION_SIZE: u32 = 0x38;
    pub const PART_COUNT: u32 = 0xc4;
    pub const PART_TABLE: u32 = 0xc8;
    pub const WORD_CC: u32 = 0xcc;
    pub const WORD_CE: u32 = 0xce;
}

/// The frame's fields, by offset.
pub mod frame {
    pub const MARKER: u32 = 0x00;
    pub const INFO: u32 = 0x04;
    pub const SECTION: u32 = 0x08;
    pub const PART: u32 = 0x0c;
    pub const NODE: u32 = 0x10;
    pub const EXTRA: u32 = 0x14;
    pub const FIRST: u32 = 0x18;
    pub const SCALE: u32 = 0x1c;
    pub const OUT_A: u32 = 0x20;
    pub const OUT_B: u32 = 0x24;
    pub const OUT_C: u32 = 0x28;
    pub const WORDS: u32 = 0x2c;
    pub const FLAGS: u32 = 0x30;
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
    /// The match's movement model, which picks a game's shield and body
    /// maths as it picks its movement ([`crate::movement`]).
    fn strike_model(&mut self) -> MovementModel {
        crate::movement::resolve()
    }
    /// The format of the definition `datum` (the loaded map's format table).
    fn strike_format(&self, datum: u32) -> TagFormat {
        sim_tags::formats::of(datum)
    }
    /// The tag bytes a registered step reads its numbers from; none when
    /// the host has no source, and Halo 2's maths runs after a named gap.
    fn strike_tags(&self) -> Option<&dyn TagBytes> {
        None
    }
    /// The `h3_damage_flags` of the model of the victim whose definition is
    /// `tag` (the `hlmt` extension, [`Strike::h3_flags`]); 0 for none.
    fn strike_h3_flags(&self, tag: u32) -> u32 {
        let _ = tag;
        0
    }
    /// The traits and difficulty scales of the victim whose body is at
    /// `body_at` ([`Strike::scales`]): its player's traits, the match's
    /// difficulty. Neutral unless the host sets them.
    fn strike_scales(&mut self, body_at: u32) -> damage_steps::Scales {
        let _ = body_at;
        damage_steps::Scales::default()
    }
    /// What the hit leaves behind once the registered step has taken it: the
    /// host builds the [`damage_steps::Aftermath`] from the object, the
    /// record and the game's options and calls the step's `aftermath` with
    /// its tag bytes and a host of its own. The default does nothing: a
    /// host without it leaves the step's aftermath unrun, which
    /// docs/games/h3/bipeds.md ("The engine host") names.
    fn strike_aftermath(&mut self, victim: Datum, record: u32, damage: u32, step: &dyn damage_steps::DamageStep) {
        let _ = (victim, record, damage, step);
    }
}

/// The section a hit landed in: the victim's damage information's section
/// `index` (the frame's section word, `0xffff` for none).
fn strike_section(tags: &dyn TagBytes, info: u32, index: u16) -> Option<Section> {
    if index == 0xffff || info == 0 {
        return None;
    }
    let info = sim_tags::generated::HlmtNewDamageInfo::decode(tags, info).ok()?;
    let section = info.damage_sections.get(usize::from(index))?;
    Some(Section { vitality: section.vitality_percentage, absorbs_body_damage: section.flags & 1 != 0 })
}

/// Whether the object type `kind` is one of the two the type mask `3`
/// holds (`shl` takes the count mod 32).
fn unit_kind(kind: u8) -> bool {
    (1u32 << (kind & 31)) & 3 != 0
}

/// The registered step that takes this victim's hits, when the match's
/// model has one for a biped whose definition carries its data; a biped that
/// lacks the data is a named gap, and Halo 2's maths runs.
fn strike_route<H: InstanceHost>(host: &mut H, body_at: u32) -> Option<(Arc<DamageSteps>, MovementModel, u32)> {
    if host.read_u8(body_at.wrapping_add(body::KIND)) != 0 {
        return None;
    }
    let model = host.strike_model();
    if matches!(model, MovementModel::Halo1 | MovementModel::Halo2) {
        return None;
    }
    let steps = host.strike_steps();
    let tag = host.read_u32(body_at.wrapping_add(body::TAG));
    match damage_steps::branch(model, steps.claim(model, Kind::Biped, host.strike_format(tag))) {
        Branch::Step(model) => Some((steps, model, tag)),
        Branch::Gap(model) => {
            crate::movement::note_gap(model, Kind::Biped, tag);
            None
        }
        Branch::Halo2 => None,
    }
}

/// One hit through the registered step: the victim's fractions and stuns
/// in, the new ones written back, and the frame's three floats left as the
/// shield's and the body's shares (docs/games/h3/bipeds.md, "Shields and
/// damage"). `None` when the step did not run.
#[allow(clippy::too_many_arguments)]
async fn strike<H: InstanceHost>(
    host: &mut H,
    route: &(Arc<DamageSteps>, MovementModel, u32),
    record: u32,
    fr: u32,
    body_at: u32,
    link_info: u32,
    damage: u32,
    current: Datum,
    hits: (bool, bool),
) -> Option<()> {
    let (steps, model, tag) = route;
    let bflags = host.read_u16(body_at.wrapping_add(body::FLAGS));
    let vitals = Vitals {
        body: f32_at(host, body_at.wrapping_add(body::F_EC)),
        shield: f32_at(host, body_at.wrapping_add(body::F_F0)),
        body_stun: host.read_u16(body_at.wrapping_add(body::BODY_STUN)),
        shield_stun: host.read_u16(body_at.wrapping_add(body::SHIELD_STUN)),
    };
    let section = host
        .strike_tags()
        .and_then(|tags| strike_section(tags, link_info, host.read_u16(fr.wrapping_add(frame::SECTION))));
    let hit = Strike {
        // The damage block starts 0x10 into the definition (the `jpt!`).
        damage: damage.wrapping_sub(def::DAMAGE),
        info: link_info,
        h3_flags: host.strike_h3_flags(*tag),
        amount: f32_at(host, fr + frame::SCALE),
        hits_shield: hits.0,
        hits_body: hits.1,
        cannot_die: bflags & body::CANNOT_DIE != 0,
        // A Halo 2 body has none of Halo 3's object flags or section data.
        pass_through: false,
        shield_locked: false,
        invulnerable: false,
        // Halo 2's depletion marks the body with the shield-effect flag
        // until the recharge clears it: the same "already handled" state as
        // Halo 3's object flag bit 3.
        shield_down: bflags & body_flag::SHIELD_EFFECT != 0,
        no_kill: false,
        // The record's word `+7c`, which the chain loop set from the
        // marker's or the section's material word: -1 (`0xffff`) for none.
        material: host.read_u16(record + rec::W7C) as i16,
        no_table: false,
        alt_table: false,
        section,
        ticks: 30.0,
        scales: host.strike_scales(body_at),
    };
    let step = steps.for_model(*model)?;
    let answer = match host.strike_tags() {
        Some(tags) => step.apply(tags, &hit, vitals),
        None => Err("the host has no tag source for the step"),
    };
    let applied = damage_steps::ran(answer, *model, *tag)?;
    host.write_u32(body_at.wrapping_add(body::F_EC), applied.vitals.body.to_bits());
    host.write_u32(body_at.wrapping_add(body::F_F0), applied.vitals.shield.to_bits());
    host.write_u16(body_at.wrapping_add(body::BODY_STUN), applied.vitals.body_stun);
    host.write_u16(body_at.wrapping_add(body::SHIELD_STUN), applied.vitals.shield_stun);
    host.write_u32(fr + frame::OUT_A, applied.shield_removed.to_bits());
    host.write_u32(fr + frame::OUT_B, applied.body_hit.to_bits());
    host.write_u32(fr + frame::OUT_C, applied.body_removed.to_bits());
    host.write_u32(fr + frame::SCALE, applied.remaining.to_bits());
    if applied.killed {
        host.write_u16(body_at.wrapping_add(body::FLAGS), bflags | body_flag::PENDING_KILL);
    }
    if applied.shield_depleted {
        host.shield_depleted(current).await;
    }
    if applied.shield_lock {
        // Halo 3's permanent depletion: the shield's stun timer held at its
        // cap, which neither the countdown nor a new stun touches.
        host.write_u16(body_at.wrapping_add(body::SHIELD_STUN), SHIELD_LOCK);
    }
    Some(())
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
    let (first_scale, d9b60_byte) = host.scale(record, damage, object).await;
    let flags = host.read_u32(record + rec::FLAGS);
    let mut scale = first_scale;
    let mut done = false;

    // The chain: the object and its parents, root last.
    let mut chain = [Datum::NONE; InstanceLimits::RETAIL.chain];
    let mut n = 0usize;
    if flags & 5 != 0 || flags & 0x200 != 0 {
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
        let slot_offset = (current.raw() & 0xffff).wrapping_mul(12);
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
                    let w = host.read_u16(r.wrapping_add(0x10));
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
                host.read_u16(marker_record.wrapping_add(6))
            } else {
                host.read_u16(link_info.wrapping_add(8))
            }) as i16 as i32;
            if section >= 0 && section < host.read_u32(link_info.wrapping_add(info::SECTIONS)) as i32 {
                let table = host.read_u32(link_info.wrapping_add(info::SECTION_TABLE));
                let at = table.wrapping_add((section as u32).wrapping_mul(info::SECTION_SIZE)).wrapping_add(4);
                if host.read_u32(at) & 0x100 != 0 {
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

            // The first object of an unparented, non-contact record.
            if i == 0
                && host.read_u32(body_at.wrapping_add(body::PARENT)) == u32::MAX
                && (host.read_u32(record + rec::FLAGS) >> 8) & 2 == 0
                && host.read_u16(damage) == 2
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

            // The shield's own damage. A victim a registered step takes
            // hits for has the shield and the body split in one call below.
            let route = strike_route(host, body_at);
            let mut hits = (false, false);
            if host.read_u8(record + rec::FLAGS) & 0x20 == 0 && (host.read_u32(damage + 4) >> 8) & 2 == 0 {
                let go = !section_flag || host.read_u8(record + rec::BYTE_68) != 0;
                if go && f32_at(host, body_at.wrapping_add(body::SHIELD)) > tuning.zero {
                    let shield = if i == 0 { true } else { step_c && host.read_u8(link_info) & 1 != 0 };
                    if shield {
                        hits.0 = true;
                        if route.is_none() {
                            host.shield_damage(current, damage, record).await;
                        }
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
            if host.read_u8(damage + 4) & 0x40 == 0 {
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
                    if route.is_none() {
                        host.body_damage(current, damage, record).await;
                    }
                }
            }
            if let Some(route) = &route {
                if hits.0 || hits.1 {
                    if strike(host, route, record, fr, body_at, link_info, damage, current, hits).await.is_some() {
                        if let Some(step) = route.0.for_model(route.1) {
                            host.strike_aftermath(current, record, damage.wrapping_sub(def::DAMAGE), step);
                        }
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
