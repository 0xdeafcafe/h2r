//! `d6c80`, the area damage's victim pass, as a typed entry over
//! `sim_objects::damage::area` (docs/engine/sim-objects/object-update.md). The frame is
//! retail's: `push ebp`, `and esp, -8`, `sub esp, 1b4`, three pushes, so the
//! locals and the `0x40`-entry list lie at the addresses the callees saw.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `bb050` query | stack: 0, mode, point `+1c`, point `+24`, radius, list, limit | `ax` count |
//! | `badc0` lookup | `eax` handle; stack: kind mask | `eax` |
//! | `d74e0` apply | the Rust kernel `area_object::area_object`, entered below the frame: the record copy, handle, 0 | none |
//! | `184250` after | stack: record | none |

use sim_objects::damage::area::{self, AreaDef, AreaHost, AreaLimits, MODE_SILENT};

use super::*;

const QUERY: u32 = 0x000b_b050;
const LOOKUP: u32 = 0x000b_adc0;
const AFTER: u32 = 0x0018_4250;
/// The proximity table's pointer.
const PROXIMITY: u32 = 0x004e_8c24;
/// Retail's frame: below the aligned `ebp`, the locals and the list.
const LOCALS: u32 = 0x1b4 + 12;
/// The walk's cursor local.
const CURSOR: u32 = 0x34;
const COPY: u32 = 0x38;
const LIST: u32 = 0xc0;
const RECORD_BYTES: usize = 0x88;

/// The callees, for the lift's keep list.
pub(super) const CALLS: &[u32] = &[QUERY, LOOKUP, AFTER];

struct AreaCalls {
    cx: Cx,
    record: u32,
    scratch: Scratch,
}

impl AreaCalls {
    fn f32_at(&self, at: u32) -> f32 {
        f32::from_bits(word_of(&self.cx, at))
    }

    fn table(&self) -> u32 {
        word_of(&self.cx, PROXIMITY)
    }

    fn definition(&self) -> u32 {
        let tag = word_of(&self.cx, self.record);
        let entries = word_of(&self.cx, points::TAG_ENTRIES.base);
        word_of(&self.cx, entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }

    async fn go(&mut self, what: &str, c: GuestCall) -> u32 {
        call(&self.cx, what, self.scratch.below(c)).await.eax
    }
}

impl AreaHost for AreaCalls {
    fn def(&self) -> AreaDef {
        let d = self.definition();
        AreaDef {
            r04: self.f32_at(d.wrapping_add(0x04)),
            r58: self.f32_at(d.wrapping_add(0x58)),
            r68: self.f32_at(d.wrapping_add(0x68)),
            r64: self.f32_at(d.wrapping_add(0x64)),
            flags: word_of(&self.cx, d.wrapping_add(0x0c)),
        }
    }

    fn point(&self) -> [f32; 3] {
        let at = self.record.wrapping_add(0x24);
        [self.f32_at(at), self.f32_at(at.wrapping_add(4)), self.f32_at(at.wrapping_add(8))]
    }

    fn mark_used(&mut self) {
        let at = self.record.wrapping_add(4);
        let v = word_of(&self.cx, at) | 1;
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    async fn query(&mut self, mode: u32, radius: f32, limit: usize) -> i32 {
        assert!(limit <= area::RETAIL_LIST, "damage area: the frame holds {} victims, not {limit}", area::RETAIL_LIST);
        let c = GuestCall::new(QUERY).args([
            0,
            mode,
            self.record.wrapping_add(0x1c),
            self.record.wrapping_add(0x24),
            radius.to_bits(),
            self.scratch.at(LIST),
            limit as u32,
        ]);
        i32::from(self.go("damage area query bb050", c).await as u16 as i16)
    }

    fn list_get(&self, i: usize) -> Datum {
        Datum(word_of(&self.cx, self.scratch.at(LIST + 4 * i as u32)))
    }

    fn list_set(&mut self, i: usize, h: Datum) {
        let at = self.scratch.at(LIST + 4 * i as u32);
        fault("write", at, self.cx.write(|m| m.write(at, &h.raw().to_le_bytes())));
    }

    fn set_cursor(&mut self, slot: i32) {
        let at = self.scratch.at(CURSOR);
        fault("write", at, self.cx.write(|m| m.write(at, &slot.to_le_bytes())));
    }

    fn slot_count(&self) -> i32 {
        word_of(&self.cx, self.table().wrapping_add(0x38)) as i32
    }

    fn slot_live(&self, slot: i32) -> bool {
        let bits = word_of(&self.cx, self.table().wrapping_add(0x48));
        let word = word_of(&self.cx, bits.wrapping_add(((slot >> 5) as u32).wrapping_mul(4)));
        word & (1u32 << (slot & 31)) != 0
    }

    fn slot_object(&self, slot: i32) -> Option<Datum> {
        let table = self.table();
        let size = word_of(&self.cx, table.wrapping_add(0x24));
        let data = word_of(&self.cx, table.wrapping_add(0x44));
        let element = size.wrapping_mul(slot as u32).wrapping_add(data);
        (element != 0).then(|| Datum(word_of(&self.cx, element.wrapping_add(0x2c))))
    }

    fn parent(&self, h: Datum) -> Datum {
        Datum(word_of(&self.cx, body_of(&self.cx, h.raw()).wrapping_add(0x14)))
    }

    fn sphere(&self, h: Datum) -> ([f32; 3], f32) {
        let body = body_of(&self.cx, h.raw());
        let at = body.wrapping_add(0x30);
        ([self.f32_at(at), self.f32_at(at.wrapping_add(4)), self.f32_at(at.wrapping_add(8))], self.f32_at(body.wrapping_add(0x3c)))
    }

    async fn lookup(&mut self, h: Datum, mask: u32) -> u32 {
        self.go("damage area lookup badc0", GuestCall::new(LOOKUP).eax(h.raw()).args([mask])).await
    }

    fn has_slot(&self, found: u32) -> bool {
        word_of(&self.cx, found.wrapping_add(0x13c)) != u32::MAX
    }

    fn snapshot(&mut self) {
        let bytes = fault("read", self.record, self.cx.read(|m| m.bytes(self.record, RECORD_BYTES)));
        let at = self.scratch.at(COPY);
        fault("write", at, self.cx.write(|m| m.write(at, &bytes)));
    }

    async fn apply(&mut self, h: Datum) {
        // `d74e0` runs as Rust, entered below the frame as its call would.
        let mut rt = callees::Rt::new(&self.cx, self.scratch.base);
        let e = sections::entered_below(self.scratch.base, 3);
        sim_objects::damage::area_object::area_object(&mut rt, e, self.scratch.at(COPY), h.raw(), 0).await;
    }

    fn mode_is_silent(&self) -> bool {
        let record = word_of(&self.cx, MODE).wrapping_add(0x0c);
        fault("read", record, self.cx.read(|m| m.u8(record))) == MODE_SILENT
    }

    async fn after(&mut self) {
        self.go("damage area after 184250", GuestCall::new(AFTER).args([self.record])).await;
    }
}

/// `d6c80 (record: stack 0, skip: stack 1) -> eax`; `ret 8`.
pub(super) async fn entry(cx: Cx) -> EntryResult {
    let (record, skip) = (cx.arg(0)?, cx.arg(1)?);
    let esp = cx.entry().esp;
    let base = (esp.wrapping_sub(4) & !7).wrapping_sub(LOCALS);
    let scratch = Scratch { base, bytes: esp.wrapping_sub(base) };
    let mut host = AreaCalls { cx: cx.clone(), record, scratch };
    let answer = area::area(&mut host, &AreaLimits::RETAIL, Datum(skip)).await;
    Ok(Ret::new(answer.raw(), 8))
}

#[cfg(test)]
mod tests;
