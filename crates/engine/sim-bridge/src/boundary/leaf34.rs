//! Guest frames for three leaves: the scripted control reset, the prop search
//! reset and the broad phase border's removal callback. Each reads its
//! arguments, runs the owner in `sim_ai` or `sim_havok` and writes the results,
//! leaving registers and flags as retail does.

use guest_callback::site::{
    add_flags, imul, logic_flags, pop_at, push_at, read, ret, set_byte, set_word, stack, sub_flags,
    write,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_ai::individual_control_reset::{self, CONTROL_WORDS, IndividualControl};
use sim_ai::prop_search_reset::{self, PropByte, SearchRecords, TrackByte, TrackWord};
use sim_havok::broad_phase_border::{self, LeavingCollidable};
use sim_havok::halo::callback::PropertyList;

#[cfg(test)]
mod tests;

/// The stores of tracks, prop references, props and physics components, and
/// where a store keeps its records.
const TRACKS: u32 = 0x50_2414;
const PROP_REFERENCES: u32 = 0x50_2418;
const PROPS: u32 = 0x50_241c;
const COMPONENTS: u32 = 0x51_e9b8;
const RECORDS: u32 = 0x44;

const REFERENCE_BYTES: u32 = 0x3c;
const TRACK_BYTES: u32 = 0x124;
/// A track's search block.
const TRACK_BLOCK: u32 = 0x70;
const PROP_BYTES: u32 = 0xc4;

type Outcome = Result<TransferAbi, GuestFault>;
type Step<T = ()> = Result<T, GuestFault>;

struct Frame<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl Frame<'_> {
    fn get(&mut self, pc: u32, at: u32) -> Step<u32> {
        read(self.cpu, self.mem, pc, at)
    }

    fn put(&mut self, pc: u32, at: u32, value: u32) -> Step {
        write(self.cpu, self.mem, pc, at, value)
    }

    fn put8(&mut self, pc: u32, at: u32, value: u8) -> Step {
        set_byte(self.cpu, self.mem, pc, at, value)
    }

    fn put16(&mut self, pc: u32, at: u32, value: u16) -> Step {
        set_word(self.cpu, self.mem, pc, at, value)
    }

    fn arg(&mut self, pc: u32, offset: u32) -> Step<u32> {
        stack(self.cpu, self.mem, pc, offset)
    }

    fn push(&mut self, pc: u32, value: u32) -> Step {
        push_at(self.cpu, self.mem, pc, value)
    }

    fn pop(&mut self, pc: u32) -> Step<u32> {
        pop_at(self.cpu, self.mem, pc)
    }

    fn ret(&mut self, pc: u32, pops: u32) -> Outcome {
        ret(self.cpu, self.mem, pc, pops)
    }

    fn zero(&mut self) -> u32 {
        logic_flags(self.cpu, 0);
        0
    }

    fn add(&mut self, a: u32, b: u32) -> u32 {
        add_flags(self.cpu, a, b);
        a.wrapping_add(b)
    }

    fn compare(&mut self, a: u32, b: u32) -> bool {
        sub_flags(self.cpu, a, b, 32);
        a == b
    }

    /// Where the record a handle's low half names starts in its store.
    fn record_offset(&mut self, handle: u32, bytes: u32) -> u32 {
        let index = handle & 0xffff;
        logic_flags(self.cpu, index);
        imul(self.cpu, index, bytes)
    }
}

impl IndividualControl for Frame<'_> {
    type Error = GuestFault;

    fn clear_word(&mut self, index: u32) -> Step {
        const STORES: [u32; CONTROL_WORDS as usize] = [
            0x25_8cc8, 0x25_8cca, 0x25_8ccd, 0x25_8cd0, 0x25_8cd3, 0x25_8cd6, 0x25_8cd9, 0x25_8cdc,
            0x25_8cdf,
        ];
        let at = self.cpu.edx.wrapping_add(4 * index);
        self.put(STORES[index as usize], at, 0)
    }

    fn clear_selector(&mut self) -> Step {
        let at = self.cpu.eax.wrapping_add(4);
        self.put16(0x25_8ce2, at, 0)
    }
}

pub(super) fn reset_individual_control(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    f.cpu.eax = f.arg(0x25_8cc0, 0xc)?;
    f.cpu.ecx = f.zero();
    f.cpu.edx = f.cpu.eax;
    let answer = u32::from(individual_control_reset::reset_individual_control(&mut f)? as u16);
    logic_flags(f.cpu, answer);
    f.cpu.eax = f.cpu.eax & !0xffff | answer;
    f.ret(0x25_8ce9, 0x10)
}

impl SearchRecords for Frame<'_> {
    type Error = GuestFault;

    fn track(&mut self) -> Step<u32> {
        self.cpu.ecx = self.get(0x25_c4e0, PROP_REFERENCES)?;
        let records = self.cpu.ecx.wrapping_add(RECORDS);
        self.cpu.edx = self.get(0x25_c4e6, records)?;
        let reference = self.cpu.eax;
        self.cpu.eax = self.record_offset(reference, REFERENCE_BYTES);
        let (offset, records) = (self.cpu.eax, self.cpu.edx);
        let track = self.get(0x25_c4f1, offset.wrapping_add(records).wrapping_add(0x14))?;
        self.cpu.ecx = track;
        self.cpu.eax = self.add(offset, records);
        self.cpu.edx = 0;
        self.compare(track, u32::MAX);
        let saved = self.cpu.esi;
        self.push(0x25_c4fc, saved)?;
        Ok(track)
    }

    fn open_track(&mut self, track: u32) -> Step<bool> {
        self.cpu.esi = self.get(0x25_c4ff, TRACKS)?;
        let offset = self.record_offset(track, TRACK_BYTES);
        self.cpu.ecx = offset;
        let records = self.get(0x25_c511, self.cpu.esi.wrapping_add(RECORDS))?;
        self.cpu.ecx = self.add(offset, records);
        Ok(self.cpu.ecx != 0)
    }

    fn open_track_block(&mut self) -> bool {
        self.cpu.ecx = self.cpu.ecx.wrapping_add(TRACK_BLOCK);
        let block = self.cpu.ecx;
        !self.compare(block, 0)
    }

    fn store_track_byte(&mut self, field: TrackByte, value: u8) -> Step {
        let pc = match field {
            TrackByte::At68 => 0x25_c51d,
            TrackByte::At69 => 0x25_c520,
            TrackByte::At4c => 0x25_c523,
            TrackByte::At6c => 0x25_c52a,
            TrackByte::At6d => 0x25_c52e,
            TrackByte::At88 => 0x25_c532,
        };
        let at = self.cpu.ecx.wrapping_add(field as u32);
        self.put8(pc, at, value)
    }

    fn clear_track_word(&mut self, field: TrackWord) -> Step {
        let pc = match field {
            TrackWord::At70 => 0x25_c526,
            TrackWord::At90 => 0x25_c538,
            TrackWord::At8a => 0x25_c53f,
        };
        let at = self.cpu.ecx.wrapping_add(field as u32);
        self.put16(pc, at, 0)
    }

    fn prop(&mut self) -> Step<u32> {
        let at = self.cpu.eax.wrapping_add(8);
        self.cpu.eax = self.get(0x25_c546, at)?;
        Ok(self.cpu.eax)
    }

    fn open_prop(&mut self, prop: u32) -> Step {
        self.cpu.ecx = self.get(0x25_c549, PROPS)?;
        let records = self.cpu.ecx.wrapping_add(RECORDS);
        self.cpu.esi = self.get(0x25_c54f, records)?;
        let (offset, records) = (self.record_offset(prop, PROP_BYTES), self.cpu.esi);
        self.cpu.eax = self.add(offset, records);
        Ok(())
    }

    fn clear_prop_byte(&mut self, field: PropByte) -> Step {
        let pc = match field {
            PropByte::At32 => 0x25_c55f,
            PropByte::At33 => 0x25_c562,
            PropByte::At34 => 0x25_c565,
        };
        let at = self.cpu.eax.wrapping_add(field as u32);
        self.put8(pc, at, 0)
    }
}

pub(super) fn reset_prop_search(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    prop_search_reset::reset_prop_search(&mut f)?;
    f.cpu.esi = f.pop(0x25_c568)?;
    f.ret(0x25_c569, 0)
}

struct Collidable<'a> {
    f: Frame<'a>,
    /// Whether ESI was saved, which the search does first.
    saved: bool,
}

/// The entity's property list: ECX the entity, then the pair the search is at.
impl PropertyList for Collidable<'_> {
    type Error = GuestFault;

    fn count(&mut self) -> Step<i32> {
        let f = &mut self.f;
        f.cpu.edx = f.get(0x27_8a84, f.cpu.ecx.wrapping_add(0x34))?;
        f.push(0x27_8a87, f.cpu.esi)?;
        self.saved = true;
        f.cpu.eax = 0;
        let count = f.cpu.edx;
        logic_flags(f.cpu, count);
        Ok(count as i32)
    }

    fn open(&mut self) -> Step {
        let f = &mut self.f;
        f.cpu.esi = f.get(0x27_8a8e, f.cpu.ecx.wrapping_add(0x30))?;
        f.cpu.ecx = f.cpu.esi;
        Ok(())
    }

    fn key_is(&mut self, _: u32, key: u32) -> Step<bool> {
        let held = self.f.get(0x27_8a93, self.f.cpu.ecx)?;
        Ok(self.f.compare(held, key))
    }

    fn value(&mut self, index: u32) -> Step<u32> {
        let f = &mut self.f;
        let at = f
            .cpu
            .esi
            .wrapping_add(index.wrapping_mul(8))
            .wrapping_add(4);
        let value = f.get(0x27_8aa7, at)?;
        f.cpu.eax = value;
        f.compare(value, u32::MAX);
        Ok(value)
    }

    fn advance(&mut self, next: u32, count: i32) -> Step {
        let f = &mut self.f;
        f.cpu.eax = next;
        f.cpu.ecx = f.cpu.ecx.wrapping_add(8);
        f.compare(next, count as u32);
        Ok(())
    }
}

impl LeavingCollidable for Collidable<'_> {
    fn kind_is(&mut self, kind: u32) -> Step<bool> {
        let held = self.f.get(0x27_8a77, self.f.cpu.eax.wrapping_add(0x18))?;
        Ok(self.f.compare(held, kind))
    }

    fn open_entity(&mut self) -> Step<bool> {
        let f = &mut self.f;
        let entity = f.get(0x27_8a7d, f.cpu.eax.wrapping_add(0x20))?;
        f.cpu.ecx = entity;
        logic_flags(f.cpu, entity);
        Ok(entity != 0)
    }

    fn take_first_component(&mut self) {
        self.f.cpu.eax = self.f.zero();
    }

    fn component_flags(&mut self, component: u32) -> Step<u32> {
        let f = &mut self.f;
        f.cpu.ecx = f.get(0x27_8ab0, COMPONENTS)?;
        f.cpu.edx = f.get(0x27_8ab6, f.cpu.ecx.wrapping_add(RECORDS))?;
        // `shl eax, 5` of five times a 16-bit index: CF clear, OF and AF
        // undefined.
        let (offset, records) = (((component & 0xffff) * 5) << 5, f.cpu.edx);
        f.cpu.eax = offset;
        logic_flags(f.cpu, offset);
        f.cpu.eflags_defined &= !0x800;
        f.cpu.ecx = f.get(0x27_8ac4, offset.wrapping_add(records).wrapping_add(4))?;
        f.cpu.eax = f.add(offset, records);
        Ok(f.cpu.ecx)
    }

    fn store_component_flags(&mut self, flags: u32) -> Step {
        let f = &mut self.f;
        f.cpu.ecx = flags;
        logic_flags(f.cpu, flags);
        f.put(0x27_8ad0, f.cpu.eax.wrapping_add(4), flags)
    }
}

pub(super) fn leave_broad_phase_border(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    f.cpu.eax = f.arg(0x27_8a70, 4)?;
    f.cpu.eax = f.get(0x27_8a74, f.cpu.eax.wrapping_add(4))?;
    let mut collidable = Collidable { f, saved: false };
    broad_phase_border::collidable_left_border(&mut collidable)?;
    let Collidable { mut f, saved } = collidable;
    if saved {
        f.cpu.esi = f.pop(0x27_8ad3)?;
    }
    f.ret(0x27_8ad4, 4)
}
