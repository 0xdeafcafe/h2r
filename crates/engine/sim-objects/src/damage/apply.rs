//! `d82e0`, a damage record's section pass over one object and then its
//! children, as a typed kernel (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage
//! instance callees"). Read at its address with `h2 disasm`: four stack
//! words (`ret 10h`): the record, a scale word that is only handed on, the
//! object and the instance's frame; `eax` is whatever the last callee left.
//!
//! The retail frame (`sub esp, 14c` and four pushes) is kept in guest
//! memory, where the callees read and write what they are handed:
//!
//! | `f+` | Holds |
//! |---|---|
//! | `00` | the local `d9b60` and `1c8440` read and write: the amount |
//! | `28` | the vector from the marker to the record's point, which `30bf0` normalises |
//! | `38` | the zeroed `0x34`-byte frame a child is applied with |
//! | `6c` | the report a child gets (`0x54` bytes) |
//! | `ec` | the marker `b8d30` fills (`+3c` its direction, `+60` its position) |
//!
//! In order, when the object has a damage information and its definition
//! links (`+38`) a definition with section links (`+68` count, `+6c` list
//! of `0x1c`-byte entries):
//!
//! 1. Each entry whose section (`+c`, a signed word into the information's
//!    sections, `0x38` bytes apiece) is missing, or has a size (`+8`) over
//!    0, asks `b8d30` for its marker (`+0`) on the object. A marker found:
//!    the vector from it to the record's point (`+30`) is normalised
//!    (`30bf0`, the length), its distance past the entry's radius (`+4`,
//!    floored at 0) must be within the damage definition's range (`+4`),
//!    and the angle (`322bd8`, the arc cosine on the x87 at 53 bits, of the
//!    marker's direction dotted with the vector) must be under the entry's
//!    cone (`+8`): the entry keeps a weight, 1 minus the distance's share
//!    of the range from `+0` to `+4`, clamped to `0..1`, or 1 when that
//!    range is not over 0. The kept entries are the *links*.
//! 2. The scale `d9b60` gives, times `d5bc0` of the record's `+7c` effect
//!    entry (`[0x4e034c]`: `+150` count, `+154` rows of `0xb4`), must be
//!    over 0. The links' weights are summed; a link's amount is its weight
//!    over the sum (when over `[0x45dbdc]`) times the scale over `d5d20`;
//!    divided by its section's size, it is applied through `daaa0`.
//! 3. Each child of the object (`+10` first, `+0c` next) whose flags
//!    (`+4`) bit 26 is set and whose `+10a` bit 7 is clear gets the same
//!    pass in a fresh frame, then a report built by `d9490` and applied by
//!    `d9640`, and with its frame's flag 4 (and the game mode not 4) is
//!    deleted (`b8540`).
//!
//! The links live in Rust vectors, not the retail frame's two arrays (32
//! entries before they overran), so a definition with more links than that
//! is not an overrun.

use std::future::Future;
use std::pin::Pin;

use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{
    Hlmt, HlmtNewDamageInfoDamageSections as Section, HlmtNewDamageInfo as Information, HlmtTargets, Jpt, Obje,
};

use super::guest::{MODE_SILENT, IMAGE_ONE, IMAGE_EPSILON, IMAGE_ZERO};
#[cfg(test)]
use super::guest::GuestMem;
use super::instance::{flag, frame as instance_frame};
use super::record::{BLOCK_OFFSET, DamageRecord, MATERIALS, MaterialRow, MaterialTable};
use super::report_build::{self, REPORT_BYTES, ReportHost};
use super::scale::{self, ScaleHost};
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The retail frame, from `f` to the return address.
pub const FRAME_BYTES: u32 = 0x15c;
/// Where the call's own frame lies below `f` for a child (four argument
/// words and the return address, then the callee's frame).
pub const CHILD_FRAME_DELTA: u32 = 0x170;
/// How far below `f` the frame's callees enter: the four argument words,
/// the return address and the callee's saved registers.
const CALL_DEPTH: u32 = 0x20;
/// Where `daaa0` enters below `f`: its six argument words and the return
/// address.
const SECTION_EFFECT_DEPTH: u32 = 0x1c;
/// The frame's pieces, from `f`.
pub mod local {
    pub const AMOUNT: u32 = 0x00;
    pub const VECTOR: u32 = 0x28;
    pub const CHILD_FRAME: u32 = 0x38;
    pub const REPORT: u32 = 0x6c;
    pub const MARKER: u32 = 0xec;
}
/// The marker's direction and position, from its buffer.
const MARKER_DIRECTION: u32 = 0x3c;
const MARKER_POSITION: u32 = 0x60;
/// The size of a child's frame.
const CHILD_FRAME_BYTES: u32 = 0x34;
/// The body flags bit 26 a child needs for the damage to pass to it.
const TAKES_PARENT_DAMAGE: u32 = 1 << 26;
/// The damage flags bit 7 a child must not have.
const DAMAGE_PASSES_BLOCKED: u16 = 1 << 7;

/// The calls the pass makes beside `d9b60` and `d9490`.
pub trait ApplyHost: ScaleHost + ReportHost {
    /// `b8d30(ebx: buffer, ecx: object with `cl` cleared; stack: object,
    /// marker, 1)`: whether `ax` is 1.
    fn marker(&mut self, object: Datum, marker: u32, buffer: u32) -> impl Future<Output = bool> + Send;
    /// `30bf0(eax: vector)`: normalises it in place and answers the length
    /// (`xmm0`).
    fn normalize(&mut self, vector: u32) -> impl Future<Output = f32> + Send;
    /// `322bd8(st0)`: the arc cosine, `st0`.
    fn arc_cosine(&mut self, x: f64) -> impl Future<Output = f64> + Send;
    /// `d5bc0(ecx, edx; stack: a, b)`: `xmm0`.
    fn effect_scale(&mut self, ecx: u32, edx: u32, a: u32, b: u32) -> impl Future<Output = f32> + Send;
    /// `d5d20(eax: object; stack: word)`: `xmm0`.
    fn norm(&mut self, object: Datum, word: u32) -> impl Future<Output = f32> + Send;
    /// `daaa0(stack: information, object, owner, index, amount, frame)`,
    /// entered at `e`: retail's entry `ESP` for the call, `0x1c` under the
    /// frame.
    fn section_effect(
        &mut self,
        e: u32,
        info: u32,
        object: Datum,
        owner: u32,
        index: u32,
        amount: f32,
        frame: u32,
    ) -> impl Future<Output = ()> + Send;
    /// `d9640(edi: report; stack: victim)`.
    fn apply_report(&mut self, report: u32, victim: Datum) -> impl Future<Output = ()> + Send;
    /// `b8540(stack: object)`.
    fn delete(&mut self, object: Datum) -> impl Future<Output = ()> + Send;
    /// Whether `object` is a rider whose seat blocks headshots
    /// ([`crate::seat_ext::blocks_headshots`]): a hit on a headshotable
    /// section of it lands on a body section instead. Halo 2's seats block
    /// none, so the default is no.
    fn blocks_headshots(&self, object: Datum) -> bool {
        let _ = object;
        false
    }
}

/// The section flag a head carries: `headshotable` (bit 7 of the section's
/// flags byte at `+4`, `tag-defs-data/defs/hlmt.txt`).
const SECTION_HEADSHOTABLE: u8 = 0x80;
/// The section's flags as the byte its headshotable bit is in.
const SECTION_FLAG_BYTE: Off<u8> = Off::new(4);

/// Whether the information's section `word` is a head.
fn headshotable<H: ApplyHost + ?Sized>(h: &H, info: u32, word: u32) -> bool {
    let at = h.field(info, Information::DAMAGE_SECTIONS).wrapping_add(word.wrapping_mul(Section::SIZE));
    h.field(at, SECTION_FLAG_BYTE) & SECTION_HEADSHOTABLE != 0
}

/// The section a blocked headshot lands on: the first section a link names
/// that is not a head, else the first section of the information with a
/// size that is not a head. `None` when every section is a head.
fn body_section<H: ApplyHost + ?Sized>(h: &H, info: u32, def2: u32, links: &[Link]) -> Option<u32> {
    let count = h.field(info, Information::DAMAGE_SECTIONS_COUNT);
    for l in links {
        let entry = h.field(def2, Hlmt::TARGETS).wrapping_add(u32::from(l.entry).wrapping_mul(HlmtTargets::SIZE));
        let word = i32::from(h.field(entry, HlmtTargets::DAMAGE_SECTION_INDEX));
        if word >= 0 && word < count && !headshotable(h, info, word as u32) {
            return Some(word as u32);
        }
    }
    let base = h.field(info, Information::DAMAGE_SECTIONS);
    (0..count.max(0) as u32).find(|&w| {
        !headshotable(h, info, w)
            && h.field(base.wrapping_add(w.wrapping_mul(Section::SIZE)), Section::VITALITY_PERCENTAGE) > 0.0
    })
}

/// One kept link: the entry's index and its weight.
struct Link {
    entry: u8,
    weight: f32,
}

/// `d82e0 (record, scale word, object, frame: stack 0 to 3)`, in the retail
/// frame whose lowest address is `f`.
pub fn apply<'a, H: ApplyHost + Send>(
    h: &'a mut H,
    f: u32,
    record: u32,
    scale_word: u32,
    object: Datum,
    frame: u32,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        h.enter(f.wrapping_sub(CALL_DEPTH));
        let body = h.body(object);
        let info = h.info(object);
        let damage_def = h.definition(h.field(record, DamageRecord::DEFINITION));
        let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
        if info != 0 {
            let link = h.field(def, Obje::MODEL);
            if link.0 != u32::MAX {
                let def2 = h.definition(link.0);
                if h.field(def2, Hlmt::TARGETS_COUNT) > 0 {
                    sections(h, f, record, object, info, damage_def, def2, frame).await;
                }
            }
        }
        children(h, f, record, scale_word, body).await;
    })
}

/// The links, their scale and their effects.
#[allow(clippy::too_many_arguments)]
async fn sections<H: ApplyHost + Send>(
    h: &mut H,
    f: u32,
    record: u32,
    object: Datum,
    info: u32,
    damage_def: u32,
    def2: u32,
    frame: u32,
) {
    let (zero, one) = (h.f32_at(IMAGE_ZERO), h.f32_at(IMAGE_ONE));
    let buffer = f.wrapping_add(local::MARKER);
    let vector = f.wrapping_add(local::VECTOR);
    let [range0, range4] = h.field(damage_def, Jpt::RADIUS);
    let point = DamageRecord::POINT.at(record);
    let mut links: Vec<Link> = Vec::new();
    let mut index = 0u32;
    let mut offset = 0u32;
    loop {
        let e = h.field(def2, Hlmt::TARGETS).wrapping_add(offset);
        let word = i32::from(h.field(e, HlmtTargets::DAMAGE_SECTION_INDEX));
        let mut section = None;
        if word >= 0 && word < h.field(info, Information::DAMAGE_SECTIONS_COUNT) {
            let s = (word as u32).wrapping_mul(Section::SIZE).wrapping_add(h.field(info, Information::DAMAGE_SECTIONS));
            if s != 0 {
                section = Some(s);
            }
        }
        let skipped = section.is_some_and(|s| !(h.field(s, Section::VITALITY_PERCENTAGE) > zero));
        if !skipped {
            let marker = h.field(e, HlmtTargets::MARKER);
            if h.marker(object, marker, buffer).await {
                let at = |o: u32| buffer.wrapping_add(o);
                for k in 0..3u32 {
                    let d = h.f32_at(point.wrapping_add(4 * k)) - h.f32_at(at(MARKER_POSITION + 4 * k));
                    h.put_f32(vector.wrapping_add(4 * k), d);
                }
                let length = h.normalize(vector).await;
                let past = length - h.field(e, HlmtTargets::RADIUS);
                let dist = if past > 0.0 { past } else { 0.0 };
                if range4 >= dist {
                    // The closures borrow the host, so they end before the await.
                    let dot = {
                        let v = |k: u32| f64::from(h.f32_at(vector.wrapping_add(4 * k)));
                        let d = |k: u32| f64::from(h.f32_at(at(MARKER_DIRECTION + 4 * k)));
                        d(2) * v(2) + d(1) * v(1) + d(0) * v(0)
                    };
                    let angle = h.arc_cosine(dot).await;
                    if f64::from(h.field(e, HlmtTargets::CONE_ANGLE)) > angle {
                        let range = range4 - range0;
                        let weight = if range > 0.0 {
                            let w = one - (dist - range0) / range;
                            if 0.0 > w {
                                0.0
                            } else if w > one {
                                one
                            } else {
                                w
                            }
                        } else {
                            one
                        };
                        links.push(Link { entry: index as u8, weight });
                    }
                }
            }
        }
        index += 1;
        offset = offset.wrapping_add(HlmtTargets::SIZE);
        if (index as i32) >= h.field(def2, Hlmt::TARGETS_COUNT) {
            break;
        }
    }
    if links.is_empty() {
        return;
    }

    let block = damage_def.wrapping_add(BLOCK_OFFSET);
    let result = scale::scale(h, f.wrapping_add(local::AMOUNT), record, block, object).await;
    let mut amount = result.value;
    // The word `d5d20` is handed is the frame's slot `+18`: `d9b60`'s byte
    // in its low byte, the end of the entry offsets above it.
    let flag_word = (offset & 0xffff_ff00) | u32::from(result.flag);

    let material = h.field(record, DamageRecord::MATERIAL);
    if material != 0xffff && (material as i16) >= 0 {
        let table = h.read_u32(MATERIALS);
        let count = h.field(table, MaterialTable::COUNT);
        if i32::from(material as i16) < count {
            let row = (i32::from(material as i16) as u32)
                .wrapping_mul(MaterialRow::SIZE)
                .wrapping_add(h.field(table, MaterialTable::ROWS));
            if row != 0 {
                let (a, b) = (h.field(row, MaterialRow::FIRST), h.field(row, MaterialRow::SECOND));
                let (c, d) = (h.field(damage_def, Jpt::GENERAL_DAMAGE), h.field(damage_def, Jpt::SPECIFIC_DAMAGE));
                let r = h.effect_scale(c, d, a, b).await;
                amount *= r;
            }
        }
    }
    if !(amount > 0.0) {
        return;
    }
    let norm = h.norm(object, flag_word).await;
    let inverse = if norm > 0.0 { one / norm } else { 0.0 };
    let factor = inverse * amount;
    let mut sum = 0.0f32;
    for l in &links {
        sum += l.weight;
    }
    let small = h.f32_at(IMAGE_EPSILON);
    let blocked = h.blocks_headshots(object);
    for l in &links {
        let entry = h.field(def2, Hlmt::TARGETS).wrapping_add(u32::from(l.entry).wrapping_mul(HlmtTargets::SIZE));
        let mut share = if sum > small { l.weight / sum * factor } else { 0.0 };
        let word = i32::from(h.field(entry, HlmtTargets::DAMAGE_SECTION_INDEX));
        if word < 0 || word >= h.field(info, Information::DAMAGE_SECTIONS_COUNT) {
            continue;
        }
        let mut word = word as u32;
        // A rider whose seat blocks headshots takes a hit on a head as body
        // damage (Halo 3's `blocks headshots`).
        if blocked && headshotable(h, info, word) {
            match body_section(h, info, def2, &links) {
                Some(body) => word = body,
                None => {
                    // Content, not a port gap: a model whose every section is a head.
                    logging::warn_once!(
                        target: "gap",
                        key: "blocks headshots: no body section",
                        "blocks headshots: object {:#010x} has no section that is not a head, so the hit lands on its head",
                        object.raw()
                    );
                }
            }
        }
        let size_at = h.field(info, Information::DAMAGE_SECTIONS).wrapping_add(word.wrapping_mul(Section::SIZE));
        share /= h.field(size_at, Section::VITALITY_PERCENTAGE);
        h.section_effect(
            f.wrapping_sub(SECTION_EFFECT_DEPTH),
            info,
            object,
            DamageRecord::OWNER_PLAYER.at(record),
            word,
            share,
            frame,
        )
        .await;
    }
}

/// The children: the pass in a fresh frame, the report, the deletion.
async fn children<H: ApplyHost + Send>(h: &mut H, f: u32, record: u32, scale_word: u32, body: u32) {
    let mut child = h.field(body, ObjectCore::FIRST_CHILD).0;
    let child_frame = f.wrapping_add(local::CHILD_FRAME);
    let report = f.wrapping_add(local::REPORT);
    debug_assert!(local::REPORT + REPORT_BYTES as u32 <= local::MARKER);
    while child != u32::MAX {
        let c = Datum(child);
        let cb = h.body(c);
        if h.field(cb, ObjectCore::BODY_FLAGS) & TAKES_PARENT_DAMAGE != 0
            && h.field(cb, ObjectCore::DAMAGE_FLAGS) & DAMAGE_PASSES_BLOCKED == 0
        {
            for k in 0..CHILD_FRAME_BYTES / 4 {
                h.write_u32(child_frame.wrapping_add(k * 4), 0);
            }
            apply(h, f.wrapping_sub(CHILD_FRAME_DELTA), record, scale_word, c, child_frame).await;
            h.enter(f.wrapping_sub(CALL_DEPTH));
            report_build::build_report(h, report, child_frame, record, c).await;
            if h.mode() == MODE_SILENT {
                let flags = h.read_u32(report.wrapping_add(4));
                h.write_u32(report.wrapping_add(4), flags & !1);
            }
            h.apply_report(report, c).await;
            if h.read_u8(child_frame.wrapping_add(instance_frame::FLAGS)) & flag::DELETE as u8 != 0
                && h.mode() != MODE_SILENT
            {
                h.delete(c).await;
            }
        }
        child = h.field(cb, ObjectCore::NEXT_SIBLING).0;
    }
}

#[cfg(test)]
mod tests;
