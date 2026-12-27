//! Synchronous adapters for lifted callers of AI path operations.

use crate::behavior_math::cpu;
use guest_callback::{Result as RunResult, site};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_ai::path::hints::{self, HintFamily, HintFlags, HintHeight, RiseSample};
use sim_ai::path::{build, discs};
use std::cmp::Ordering;

struct Links<'a> {
    c: &'a mut CpuAbi,
    g: &'a Guest,
}

impl build::PathErrors for Links<'_> {
    type Error = GuestFault;

    fn kind(&mut self, index: i16) -> Result<i16, GuestFault> {
        let c = &mut *self.c;
        c.esi = index as u32;
        c.ecx = c.esi;
        // The first iteration keeps TEST DI. Later ones keep CMP SI,DI.
        if index != 0 {
            cpu::cmp16(c, index as u16, c.edi as u16);
        }
        let at = c.edx.wrapping_add(4 + c.ecx * 8);
        let kind = site::word(c, self.g, 0x270613, at)?;
        cpu::cmp16(c, kind, u16::MAX);
        Ok(kind as i16)
    }

    fn link(&mut self, index: i16) -> Result<u32, GuestFault> {
        let c = &mut *self.c;
        let at = c.edx.wrapping_add(8 + index as u32 * 8);
        let key = site::read(c, self.g, 0x27061b, at)?;
        cpu::cmp(c, key, c.ebx);
        Ok(key)
    }

    fn active(&mut self, bit: u32) -> Result<i16, GuestFault> {
        let c = &mut *self.c;
        // A zero shift keeps the previous compare, and only a one-bit
        // shift defines overflow. The bit itself comes from the search.
        let shift = c.ecx & 31;
        if shift != 0 {
            site::logic_flags(c, bit);
            if shift > 1 {
                c.eflags_defined &= !0x800;
            }
        }
        c.eax = bit;
        c.ecx = site::word(c, self.g, 0x270628, c.edx)? as i16 as u32;
        Ok(c.ecx as i16)
    }
}

pub(super) fn path_error_info_contains_link(_: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    site::push_at(c, g, 0x270600, c.esi)?;
    site::push_at(c, g, 0x270601, c.edi)?;
    let count = site::word(c, g, 0x270602, c.edx.wrapping_add(2))?;
    c.edi = (c.edi & 0xffff_0000) | u32::from(count);
    site::set_al(c, 0);
    c.esi = 0;
    site::logic_flags(c, count as i16 as u32);

    let key = c.ebx;
    let result = build::active_link_bit(&mut Links { c, g }, count as i16, key)?;
    let (restore_di, restore_si) = match result {
        // JLE goes directly to the shared pops, preserving TEST DI,DI and AL.
        build::LinkSearch::Empty => (0x27063c, 0x27063d),
        build::LinkSearch::Found(bit) => {
            site::logic_flags(c, bit);
            site::set_al(c, 1);
            (0x27063c, 0x27063d)
        }
        build::LinkSearch::Exhausted => {
            site::logic_flags(c, 0);
            site::set_al(c, 0);
            (0x270635, 0x270638)
        }
    };
    c.edi = site::pop_at(c, g, restore_di)?;
    c.esi = site::pop_at(c, g, restore_si)?;
    site::ret(c, g, restore_si + 1, 0)
}

struct DiscSlot<'a> {
    c: &'a mut CpuAbi,
    g: &'a mut Guest,
}

impl discs::DiscSink for DiscSlot<'_> {
    type Error = cpu::Stop;

    fn reserve(&mut self, count_a: bool) -> cpu::Fault {
        let c = &mut *self.c;
        let offset = (c.ecx as i16 as i32 * 20) as u32;
        c.eax = c.edx.wrapping_add(offset).wrapping_add(12);
        c.ecx = c.ecx.wrapping_add(1);
        site::logic_flags(c, u32::from(count_a));
        site::set_word(c, self.g, 0x2c0d1d, c.edx.wrapping_add(2), c.ecx as u16)?;
        // The second TEST clears the result unless increment_b runs.
        site::logic_flags(c, 0);
        Ok(())
    }

    fn increment_a(&mut self) -> cpu::Fault {
        let c = &mut *self.c;
        site::logic_flags(c, 1);
        c.eip = 0x2c0d23;
        cpu::inc_word(c, self.g, c.edx.wrapping_add(4))?;
        site::logic_flags(c, 0);
        Ok(())
    }

    fn increment_b(&mut self) -> cpu::Fault {
        let c = &mut *self.c;
        site::logic_flags(c, 8);
        c.eip = 0x2c0d2c;
        cpu::inc_word(c, self.g, c.edx.wrapping_add(6))
    }

    fn store(&mut self, flags: u16, sector: i16) -> cpu::Fault {
        let c = &mut *self.c;
        let g = &mut *self.g;
        let disc = c.eax;
        c.ecx = site::stack(c, g, 0x2c0d30, 4)?;
        site::set_word(c, g, 0x2c0d34, disc, flags)?;
        site::set_word(c, g, 0x2c0d37, disc.wrapping_add(2), sector as u16)?;
        site::write(c, g, 0x2c0d3d, disc.wrapping_add(4), c.ecx)?;
        let y = site::read(c, g, 0x2c0d40, c.esi.wrapping_add(4))?;
        cpu::load_ss(c, 0, y);
        c.edx = site::read(c, g, 0x2c0d45, c.esi)?;
        site::write(c, g, 0x2c0d47, disc.wrapping_add(12), y)?;
        let radius = site::stack(c, g, 0x2c0d4c, 8)?;
        cpu::load_ss(c, 0, radius);
        site::write(c, g, 0x2c0d52, disc.wrapping_add(8), c.edx)?;
        site::write(c, g, 0x2c0d55, disc.wrapping_add(16), radius)?;
        Ok(())
    }
}

fn finish(result: cpu::Step) -> RunResult {
    match result {
        Ok(t) => Ok(t),
        Err(cpu::Stop::Memory(fault)) => Err(fault),
        Err(cpu::Stop::Simd) => Ok(site::SIMD_EXCEPTION),
        Err(cpu::Stop::X87Pending) => Ok(site::X87_EXCEPTION),
        Err(cpu::Stop::Unmodelled) => Ok(site::X87_UNMODELLED),
    }
}

pub(super) fn obstacles_add_disc(_: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    let count = site::word(c, g, 0x2c0d00, c.edx.wrapping_add(2))?;
    cpu::set_low16(&mut c.ecx, u32::from(count));
    let flags = c.ebx as u16;
    site::logic_flags(c, 0);
    let result = discs::append_disc(&mut DiscSlot { c, g }, usize::from(count), 64, flags);
    finish(result.and_then(|added| {
        site::set_al(c, added as u8);
        Ok(site::ret(c, g, [0x2c0d0c, 0x2c0d5c][usize::from(added)], 8)?)
    }))
}

struct Bands<'a> {
    c: &'a mut CpuAbi,
    g: &'a Guest,
    // Both entry points have the same instruction layout from the
    // globals pointer load onward.
    load: u32,
    base: u32,
}

impl hints::HeightBands for Bands<'_> {
    type Error = cpu::Stop;

    fn row_count(&mut self, height: HintHeight, enabled: u32) -> cpu::Fault<i32> {
        let c = &mut *self.c;
        c.esi = enabled;
        c.ecx = height.index();
        c.edx = c.ecx;
        c.ebp = 1 << c.ecx;
        site::set_al(c, 0);
        site::logic_flags(c, c.edi);
        c.ebp = site::read(c, self.g, self.load + 0x2a, c.edi.wrapping_add(0xc8))?;
        site::logic_flags(c, c.ebp);
        Ok(c.ebp as i32)
    }

    fn sample(&mut self, height: HintHeight) -> cpu::Fault<RiseSample> {
        let c = &mut *self.c;
        let g = self.g;
        let pc = self.load;
        c.eax = site::read(c, g, pc + 0x34, c.edi.wrapping_add(0xcc))?;
        let band = c.eax.wrapping_add(self.base + 8 * height.index());
        let minimum = site::read(c, g, pc + 0x3a, band)?;
        cpu::load_ss(c, 1, minimum);
        let maximum = site::read(c, g, pc + 0x43, band.wrapping_add(4))?;
        cpu::load_ss(c, 2, maximum);
        c.eax = site::stack(c, g, pc + 0x4c, 16)?;
        let to = site::read(c, g, pc + 0x50, c.ebx.wrapping_add(8))?;
        cpu::load_ss(c, 0, to);
        let from = site::read(c, g, pc + 0x55, c.eax.wrapping_add(8))?;
        cpu::subss(c, pc + 0x55, 0, from)?;
        Ok(RiseSample {
            minimum: f32::from_bits(minimum),
            maximum: f32::from_bits(maximum),
            rise: f32::from_bits(cpu::low_ss(c, 0)),
        })
    }

    fn compare_minimum(&mut self, sample: RiseSample) -> cpu::Fault<Option<Ordering>> {
        cpu::comiss(self.c, self.load + 0x5a, 0, sample.minimum.to_bits())?;
        Ok(comparison(self.c))
    }

    fn compare_maximum(&mut self, sample: RiseSample) -> cpu::Fault<Option<Ordering>> {
        cpu::comiss(self.c, self.load + 0x5f, 2, sample.rise.to_bits())?;
        Ok(comparison(self.c))
    }
}

fn read_movement(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<HintFlags, GuestFault> {
    site::push_at(c, g, pc, c.ebp)?;
    site::push_at(c, g, pc + 1, c.esi)?;
    c.esi = site::read(c, g, pc + 2, c.ecx.wrapping_add(4))?;
    Ok(HintFlags(c.esi))
}

fn range_result(
    c: &mut CpuAbi,
    g: &mut Guest,
    load: u32,
    base: u32,
    family: HintFamily,
    flags: HintFlags,
) -> cpu::Step {
    site::push_at(c, g, load - 1, c.edi)?;
    c.edi = site::read(c, g, load, 0x4e034c)?;
    let loaded = c.edi != 0;
    let mut table = Bands { c, g, load, base };
    let height = hints::matching_height(family, flags, loaded.then_some(&mut table))?;

    // A hit returns with the last floating comparison. Exhaustion leaves
    // the loop index one past the last height and the final integer CMP.
    let exit = match height {
        Some(_) => load + 0x73,
        None => {
            c.ecx = family.groups().last().unwrap().height.index();
            c.edx = c.ecx + 1;
            cpu::cmp16(c, c.edx as u16, c.edx as u16);
            load + 0x6d
        }
    };
    c.edi = site::pop_at(c, g, exit)?;
    c.esi = site::pop_at(c, g, exit + 1)?;
    site::set_al(c, u8::from(height.is_some()));
    let restore = exit + 2 + 2 * u32::from(height.is_some());
    c.ebp = site::pop_at(c, g, restore)?;
    Ok(site::ret(c, g, restore + 1, 4)?)
}

pub(super) fn ai_hint_hoist_range_valid(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    let flags = read_movement(c, g, pc)?;
    c.esi = cpu::shr(c, c.esi, 10);
    finish(range_result(c, g, pc + 9, 0xb0, HintFamily::Hoist, flags))
}

pub(super) fn ai_hint_vault_range_valid(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    let flags = read_movement(c, g, pc)?;
    finish(range_result(c, g, pc + 6, 0xe0, HintFamily::Vault, flags))
}

struct MarkerNormal<'a> {
    c: &'a mut CpuAbi,
    g: &'a Guest,
}

impl hints::SurfaceProjection for MarkerNormal<'_> {
    type Error = cpu::Stop;

    fn product(&mut self, axis: usize) -> cpu::Fault<f32> {
        let c = &mut *self.c;
        // The X pair is read in the opposite order from Y and Z.
        let (load, mul, dst, left, right) = [
            (0x26f90e, 0x26f913, 1, c.ecx.wrapping_add(0x3c), c.edx),
            (0x26f900, 0x26f905, 1, c.edx.wrapping_add(4), c.ecx.wrapping_add(0x40)),
            (0x26f8f6, 0x26f8fb, 0, c.edx.wrapping_add(8), c.ecx.wrapping_add(0x44)),
        ][axis];
        let value = site::read(c, self.g, load, left)?;
        cpu::load_ss(c, dst, value);
        let factor = site::read(c, self.g, mul, right)?;
        cpu::mulss(c, mul, dst, factor)?;
        Ok(f32::from_bits(cpu::low_ss(c, dst)))
    }

    fn sum(&mut self, axis: usize, _: f32, term: f32) -> cpu::Fault<f32> {
        let c = &mut *self.c;
        if axis == 0 {
            site::set_al(c, 0);
            site::logic_flags(c, 0);
        }
        cpu::addss(c, [0x26f919, 0x26f90a][axis], 0, term.to_bits())?;
        Ok(f32::from_bits(cpu::low_ss(c, 0)))
    }

    fn compare_threshold(&mut self, _: f32) -> cpu::Fault<Option<Ordering>> {
        let c = &mut *self.c;
        let threshold = site::read(c, self.g, 0x26f91d, 0x45ddac)?;
        cpu::comiss(c, 0x26f91d, 0, threshold)?;
        Ok(comparison(c))
    }
}

fn comparison(c: &CpuAbi) -> Option<Ordering> {
    match (cpu::below(c), cpu::equal(c)) {
        (false, false) => Some(Ordering::Greater),
        (false, true) => Some(Ordering::Equal),
        (true, false) => Some(Ordering::Less),
        (true, true) => None,
    }
}

pub(super) fn ai_hint_marker_valid(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    c.edx = site::read(c, g, pc, 0x4687b0)?;
    let result = hints::marker_faces_up(&mut MarkerNormal { c, g });
    finish(result.and_then(|valid| {
        site::set_al(c, valid as u8);
        Ok(site::ret(c, g, 0x26f928, 0)?)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::runner::HARNESS_EXIT;

    const BASE: u32 = 0x600000;
    const END: u32 = BASE + 0x1000;
    const SP: u32 = BASE + 0x800;
    const SET: u32 = BASE + 0x100;
    const POINT: u32 = BASE + 0x700;
    const LINKS: u32 = 0x270600;
    const DISC: u32 = 0x2c0d00;

    fn registered(entry: u32) -> &'static site::Site {
        super::super::SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn normal(
        entry: u32,
        cases: u32,
        regions: &'static [(u32, usize)],
        world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32)),
    ) {
        compare(
            std::slice::from_ref(registered(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions,
                sp: SP,
                cases,
                world,
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    fn initial(entry: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp: SP,
            eax: 0x9876_54ff,
            ecx: 0x1234_5678,
            edx: SET,
            ebx: 9,
            esi: POINT,
            edi: 0x7654_3210,
            ebp: 0xabcd_efab,
            eflags: 0x8d7,
            mxcsr: 0x1f80,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        }
    }

    fn put(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn path_links() {
        normal(LINKS, 10, &[(BASE, 0x1000)], |_, k, c, write| {
            c.eax = 0xabcd_efff;
            c.edx = SET;
            write(SP, HARNESS_EXIT);
            let (count, mask, target) = [
                (-1, 0xffff, 0),
                (0, 0, 0),
                (1, 1, 0),
                (2, 0, 0),
                (4, 8, 3),
                (9, 0x100, 8),
                (17, 0x8000, 16),
                (32, 0x8000, 31),
                (33, 1, 32),
                (10, 0, 8),
            ][k as usize];
            write(SET, ((count as u32) << 16) | mask);
            for i in 0..count {
                let at = SET + 8 * i as u32;
                write(at + 4, if i == target || i & 1 == 0 { 0xffff } else { 3 });
                write(at + 8, if i == target || i == 1 { c.ebx } else { 0 });
            }
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn path_link_faults() {
        let c = initial(LINKS);
        let mut bytes = [0; 0x1000];
        // Unmapped count, first and subsequent kinds, key, then mask
        // (only the mask precedes the mapped region).
        put(&mut bytes, 0xffc, 1 << 16);
        put(&mut bytes, 0xff4, 2 << 16);
        put(&mut bytes, 0, 1);
        put(&mut bytes, 2, 0xffff);
        put(&mut bytes, 6, c.ebx);
        compare_leaf_faults(
            registered(LINKS),
            BASE,
            &bytes,
            &[
                CpuAbi { edx: END, ..c },
                CpuAbi { edx: END - 4, ..c },
                CpuAbi { edx: END - 12, ..c },
                CpuAbi { edx: BASE - 2, ..c },
                CpuAbi { esp: BASE, ..c },
                CpuAbi { esp: BASE + 4, ..c },
                CpuAbi { esp: END, ..c },
            ],
        );
        put(&mut bytes, 0xff8, 1 << 16);
        put(&mut bytes, 0xffc, 0xffff);
        put(&mut bytes, 0x100, 0x10001);
        put(&mut bytes, 0x104, 0xffff);
        put(&mut bytes, 0x108, c.ebx);
        compare_leaf_faults(
            registered(LINKS),
            BASE,
            &bytes,
            &[CpuAbi { edx: END - 8, ..c }, CpuAbi { esp: END, ..c }],
        );
        for index in [1, 9, 31, 32] {
            let mut bytes = [0; 0x1000];
            put(&mut bytes, 0, index as u32 + 1);
            put(&mut bytes, 2 + index * 8, 0xffff);
            put(&mut bytes, 6 + index * 8, c.ebx);
            compare_leaf_faults(registered(LINKS), BASE, &bytes, &[CpuAbi { edx: BASE - 2, ..c }]);
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn disc_append() {
        normal(DISC, 8, &[(BASE, 0x1000)], |_, k, c, write| {
            c.eax = 0xfeed_beef;
            c.ecx = 0x5555_ffff;
            c.edx = SET;
            c.esi = POINT;
            c.ebx = 0xa5a5_8000 | [0, 1, 8, 9, 9, 9, 9, 9][k as usize];
            let count = [0, 1, 2, 3, 63, 64, 65, 0xffff][k as usize];
            write(SET, count << 16);
            write(SET + 4, 0x7fff_ffff);
            write(POINT, 4.5f32.to_bits());
            write(POINT + 4, (-1.5f32).to_bits());
            write(SP, HARNESS_EXIT);
            write(SP + 4, 0xfeed_f00d);
            write(SP + 8, 0.75f32.to_bits());
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn disc_faults() {
        let c = initial(DISC);
        let mut bytes = [0; 0x1000];
        put(&mut bytes, 0, 0x4040_0000);
        // Count, both counters, tag, Y, X, radius and the return address.
        compare_leaf_faults(
            registered(DISC),
            BASE,
            &bytes,
            &[
                CpuAbi { edx: END, ..c },
                CpuAbi { edx: END - 4, ..c },
                CpuAbi { edx: END - 6, ..c },
                CpuAbi { esp: END - 4, ..c },
                CpuAbi { esi: END - 4, ..c },
                CpuAbi { esi: BASE - 4, ..c },
                CpuAbi { esp: END - 8, ..c },
                CpuAbi { esp: BASE - 4, ..c },
            ],
        );
        // Each first inaccessible field after a successful reservation.
        for space in [12, 14, 16, 24, 28] {
            compare_leaf_faults(registered(DISC), BASE, &bytes, &[CpuAbi { edx: END - space, ..c }]);
        }
        put(&mut bytes, 0x100, 64 << 16);
        compare_leaf_faults(registered(DISC), BASE, &bytes, &[CpuAbi { esp: END, ..c }]);
    }

    const HOIST: u32 = 0x26f2d0;
    const VAULT: u32 = 0x26f360;
    const GLOBALS: u32 = 0x4e034c;

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn height_bands() {
        for entry in [HOIST, VAULT] {
            normal(entry, 13, &[(GLOBALS, 4), (BASE, 0x1000)], |entry, k, c, write| {
                let (flags, first) = if entry == HOIST { (0x800, 0xb8) } else { (1, 0xe0) };
                let row = SET + 0x200;
                c.ecx = BASE;
                c.ebx = POINT;
                c.eax = 0xcafe_beef;
                write(SP, HARNESS_EXIT);
                write(SP + 4, POINT + 0x10);
                write(
                    BASE + 4,
                    match k {
                        0 => 0x400,
                        1..=4 => flags,
                        5 => flags << 1,
                        _ => u32::MAX,
                    },
                );
                write(GLOBALS, if k == 1 { 0 } else { SET });
                write(
                    SET + 0xc8,
                    match k {
                        2 => 0,
                        3 => u32::MAX,
                        _ => 1,
                    },
                );
                write(SET + 0xcc, row);
                write(row + first, 1.0f32.to_bits());
                write(row + first + 4, 2.0f32.to_bits());
                write(row + first + 8, 3.0f32.to_bits());
                write(row + first + 12, if k == 12 { f32::NAN } else { 4.0 }.to_bits());
                write(POINT + 0x18, 2.0f32.to_bits());
                let to: f32 = match k {
                    4 => 3.0,
                    5 => 6.0,
                    6 => 4.0,
                    7 => 5.5,
                    8 => 4.5,
                    9 => -1.0,
                    10 => f32::NAN,
                    11 => f32::INFINITY,
                    _ => 5.0,
                };
                write(POINT + 8, to.to_bits());
            });
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn height_band_faults() {
        const LO: u32 = 0x4e0000;
        const HI: u32 = LO + 0x1000;
        for (entry, flag, first) in [(HOIST, 0x800, 0xb8), (VAULT, 1, 0xe0)] {
            let mut c = initial(entry);
            c.ecx = LO;
            c.ebx = LO + 0x400;
            c.esp = LO + 0x800;
            let mut bytes = [0; 0x1000];
            put(&mut bytes, 4, 0xf000_0000 | flag);
            put(&mut bytes, 0x34c, LO);
            put(&mut bytes, 0xc8, 1);
            put(&mut bytes, 0xcc, LO + 0x500);
            put(&mut bytes, 0x804, LO + 0x300);
            // The flags, each saved register, the stack argument, destination
            // and source Z.
            compare_leaf_faults(
                registered(entry),
                LO,
                &bytes,
                &[
                    CpuAbi { ecx: HI - 4, ..c },
                    CpuAbi { esp: LO, ..c },
                    CpuAbi { esp: LO + 4, ..c },
                    CpuAbi { esp: LO + 8, ..c },
                    CpuAbi { esp: HI - 4, ..c },
                    CpuAbi { ebx: HI - 8, ..c },
                ],
            );
            put(&mut bytes, 0x804, HI - 8);
            compare_leaf_faults(registered(entry), LO, &bytes, std::slice::from_ref(&c));
            put(&mut bytes, 0x804, LO + 0x300);
            put(&mut bytes, 4, 0);
            compare_leaf_faults(registered(entry), LO, &bytes, &[CpuAbi { esp: HI, ..c }]);
            put(&mut bytes, 4, flag);
            for row in [HI - first, HI - first - 4] {
                put(&mut bytes, 0xcc, row);
                compare_leaf_faults(registered(entry), LO, &bytes, std::slice::from_ref(&c));
            }
            put(&mut bytes, 0xffc, 1);
            for globals in [HI - 0xc8, HI - 0xcc] {
                put(&mut bytes, 0x34c, globals);
                compare_leaf_faults(registered(entry), LO, &bytes, std::slice::from_ref(&c));
            }
            // The global pointer itself is outside this mapping.
            put(&mut bytes, 4, 0xf000_0000 | flag);
            c.ecx = BASE;
            c.esp = SP;
            compare_leaf_faults(registered(entry), BASE, &bytes, &[c]);
        }
    }

    const MARKER: u32 = 0x26f8f0;
    const UP: u32 = 0x4687b0;
    const THRESHOLD: u32 = 0x45ddac;

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn marker_normals() {
        normal(
            MARKER,
            7,
            &[(THRESHOLD, 4), (UP, 4), (BASE, 0x1000)],
            |_, k, c, write| {
                c.ecx = SET;
                c.eax = 0xabcd_eff0;
                write(SP, HARNESS_EXIT);
                write(UP, POINT);
                write(THRESHOLD, 0.95f32.to_bits());
                let (up, normal): ([f32; 3], [f32; 3]) = match k {
                    0 => ([0., 0., 1.], [0., 0., 1.]),
                    1 => ([0., 0., 1.], [0., 0., 0.95]),
                    2 => ([0., 0., 1.], [0., 0., -1.]),
                    3 => ([0., 1., 0.], [f32::NAN, 1., 0.]),
                    4 => ([1., 1., 1.], [1., -1e20, 1e20]),
                    5 => ([0.25, 0.5, 0.75], [0.2, 0.7, 0.8]),
                    _ => ([1., 0., 0.], [1., 0., 0.]),
                };
                for i in 0..3 {
                    write(POINT + i as u32 * 4, up[i].to_bits());
                    write(SET + 0x3c + i as u32 * 4, normal[i].to_bits());
                }
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn marker_faults() {
        const LO: u32 = 0x468000;
        const HI: u32 = LO + 0x1000;
        let mut c = initial(MARKER);
        c.ecx = LO + 0x100;
        c.esp = LO + 0x800;
        let mut bytes = [0; 0x1000];
        // Pointer, then Z, Y and X of the up vector.
        compare_leaf_faults(registered(MARKER), BASE, &bytes, std::slice::from_ref(&c));
        for up in [HI - 8, LO - 8, LO - 4] {
            put(&mut bytes, 0x7b0, up);
            compare_leaf_faults(registered(MARKER), LO, &bytes, std::slice::from_ref(&c));
        }
        // Z, Y and X of the normal, then the comparison threshold.
        put(&mut bytes, 0x7b0, LO + 0x400);
        compare_leaf_faults(
            registered(MARKER),
            LO,
            &bytes,
            &[
                CpuAbi { ecx: HI - 0x44, ..c },
                CpuAbi { ecx: LO - 0x44, ..c },
                CpuAbi { ecx: LO - 0x40, ..c },
                c,
            ],
        );
        let mut both = vec![0; 0xc000];
        put(&mut both, (UP - 0x45d000) as usize, LO + 0x400);
        c.esp = HI;
        compare_leaf_faults(registered(MARKER), 0x45d000, &both, &[c]);
    }
}
