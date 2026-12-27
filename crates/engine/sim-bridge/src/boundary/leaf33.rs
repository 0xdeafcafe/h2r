use guest_callback::site::{
    add_flags, byte, dec, logic_flags, pop_at, push_at, read, ret, set_al, sub_flags, word, write,
};
use guest_layout::global::HUD_GLOBALS_TAG;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::waypoint_occlusion::{self, ArrowGroup, Symbols};

pub(super) fn rasterizer_particle_group_setup(
    entry: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let r = sim_effects::particle_registers::group_registers();
    let inputs = [
        r.direction,
        r.frame_fade,
        r.primary_texcoord,
        r.center,
        r.scale_and_rotation,
        r.corner_expand,
        r.secondary_texcoord,
        r.color,
    ];
    for (i, value) in inputs.into_iter().enumerate() {
        let slot = i as u32;
        write(c, m, entry + 10 * slot, 0x0047_0a3c + 4 * slot, value)?;
    }
    ret(c, m, entry + 80, 0)
}

pub(super) fn static_string_is_equal(
    entry: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let (argument, stored) = (c.eax, c.ecx);
    let saved = c.esi;
    push_at(c, m, entry, saved)?;
    // The two unrolled loads use the same base registers for each byte pair.
    let order = sim_core::static_string::compare(|index| {
        let lane = (index & 1) as usize;
        c.eax = argument.wrapping_add(index & !1);
        c.esi = stored.wrapping_add(index & !1);
        let a = byte(c, m, entry + [3, 15][lane], argument.wrapping_add(index))?;
        c.edx = (c.edx & !0xff) | u32::from(a);
        c.ecx = (c.ecx & !0xff) | u32::from(a);
        let b = byte(c, m, entry + [7, 20][lane], stored.wrapping_add(index))?;
        logic_flags(c, a as i8 as u32);
        Ok::<_, GuestFault>((a, b))
    })?;
    c.eax = order as i32 as u32;
    logic_flags(c, order as i32 as u32);
    set_al(c, u8::from(order.is_eq()));
    c.esi = pop_at(c, m, entry + 47)?;
    ret(c, m, entry + 48, 0)
}

struct DrawList<'a> {
    cpu: &'a mut CpuAbi,
    memory: &'a mut Guest,
}

impl ArrowGroup for DrawList<'_> {
    type Error = GuestFault;

    fn begin(&mut self) -> Result<bool, GuestFault> {
        let c = &mut *self.cpu;
        let (bx, si, di) = (c.ebx, c.esi, c.edi);
        push_at(c, self.memory, 0x0024_e55d, bx)?;
        push_at(c, self.memory, 0x0024_e55e, si)?;
        push_at(c, self.memory, 0x0024_e55f, di)?;
        c.edi = c.edx;
        c.edx = read(c, self.memory, 0x0024_e562, HUD_GLOBALS_TAG.base)?;
        c.esi = c.ecx.wrapping_add(72);
        Ok(c.edx != 0)
    }

    fn style_index(&mut self) -> Result<i32, GuestFault> {
        let c = &mut *self.cpu;
        logic_flags(c, c.edx);
        c.ecx = read(c, self.memory, 0x0024_e56d, c.esi)?;
        Ok(c.ecx as i32)
    }

    fn style_count(&mut self) -> Result<i32, GuestFault> {
        let c = &mut *self.cpu;
        logic_flags(c, c.ecx);
        let count = read(c, self.memory, 0x0024_e575, c.edx.wrapping_add(0x410))?;
        sub_flags(c, c.ecx, count, 32);
        Ok(count as i32)
    }

    fn symbols(&mut self, style: u32) -> Result<Symbols, GuestFault> {
        let c = &mut *self.cpu;
        c.ebx = read(c, self.memory, 0x0024_e57d, c.edx.wrapping_add(0x414))?;
        c.ecx = c.ebx.wrapping_add(style.wrapping_mul(24));
        let occluded = word(c, self.memory, 0x0024_e589, c.ecx.wrapping_add(18))?;
        c.ebx = (c.ebx & !0xffff) | u32::from(occluded);
        let visible = word(c, self.memory, 0x0024_e58d, c.ecx.wrapping_add(16))?;
        Ok(Symbols { visible, occluded })
    }

    fn advance(&mut self, group_needs_occlusion: bool) {
        let c = &mut *self.cpu;
        set_al(c, u8::from(group_needs_occlusion));
        add_flags(c, c.esi, 36);
        c.esi = c.esi.wrapping_add(36);
        c.edi = dec(c, c.edi);
    }
}

pub(super) fn waypoint_group_cares_about_occlusion(
    entry: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let sp = c.esp;
    c.edx = read(c, m, entry, c.ecx.wrapping_add(68))?;
    set_al(c, 0);
    logic_flags(c, c.edx);
    let cares = waypoint_occlusion::cares_about_occlusion(
        c.edx as i32,
        &mut DrawList { cpu: c, memory: m },
    )?;
    set_al(c, u8::from(cares));
    if c.esp != sp {
        c.edi = pop_at(c, m, 0x0024_e59b)?;
        c.esi = pop_at(c, m, 0x0024_e59c)?;
        c.ebx = pop_at(c, m, 0x0024_e59d)?;
    }
    ret(c, m, 0x0024_e59e, 0)
}

#[cfg(test)]
use super::SITES;

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const PARTICLES: u32 = 0x0023_ecd0;
    const EQUAL: u32 = 0x0024_b5bc;
    const WAYPOINT: u32 = 0x0024_e554;
    const BASE: u32 = 0x0051_0000;
    const END: u32 = BASE + 0x2000;
    const SP: u32 = END - 0x200;
    const A: u32 = BASE + 0x100;
    const B: u32 = BASE + 0x200;
    const HUD: u32 = BASE + 0x400;
    const STYLES: u32 = BASE + 0x900;
    const REGISTERS: u32 = 0x0047_0a3c;

    fn site(entry: u32) -> &'static Site {
        super::SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn initial(entry: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp: SP,
            eax: 0x89ab_cdef,
            ebx: 0xfedc_ba98,
            ecx: A,
            edx: 0x6543_2100,
            esi: 0x7788_99aa,
            edi: 0x1122_3344,
            eflags: 0x8d7,
            ..CpuAbi::default()
        }
    }

    fn put(bytes: &mut [u8], at: u32, value: u32) {
        let i = (at - BASE) as usize;
        bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
    }

    type World = fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32));

    fn ordinary(entry: u32, cases: u32, world: World) {
        compare(
            std::slice::from_ref(site(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(REGISTERS, 32), (BASE, 0x2000), (0x0060_0000, 0x1000)],
                sp: 0x0060_0800,
                cases,
                world,
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn particle_group_registers() {
        ordinary(PARTICLES, 2, |_, _, c, write| write(c.esp, HARNESS_EXIT));
        // Cut the mapping before each store, then after the final store so
        // the return address is the first inaccessible word.
        for n in 0..=8 {
            compare_leaf_faults(
                site(PARTICLES),
                REGISTERS - 4,
                &vec![0x55; 4 + n * 4],
                &[initial(PARTICLES)],
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn static_string_comparison() {
        ordinary(EQUAL, 9, |_, k, c, write| {
            let (a, b) = [
                (0, 0),
                (0x61, 0x61),
                (0x6261, 0x6261),
                (0x0063_6261, 0x0063_6261),
                (0x80, 0x7f),
                (0x7f, 0x80),
                (0x8061, 0xff61),
                (0xff61, 0x0061),
                (0x1122_0041, 0x2233_0041),
            ][k as usize];
            c.eax = A;
            c.ecx = B;
            write(A, a);
            write(B, b);
            write(c.esp, HARNESS_EXIT);
        });

        let mut bytes = vec![0x81; 0x2000];
        let mut faults = Vec::new();
        // Both operands in both lanes, including the next iteration.
        for valid in 0..4 {
            for (eax, ecx) in [(END - valid, B), (A, END - valid)] {
                faults.push(CpuAbi {
                    eax,
                    ecx,
                    ..initial(EQUAL)
                });
            }
        }
        faults.push(CpuAbi {
            esp: BASE,
            ..initial(EQUAL)
        });
        put(&mut bytes, A + 4, 0);
        faults.push(CpuAbi {
            esp: END,
            eax: A,
            ecx: A,
            ..initial(EQUAL)
        });
        compare_leaf_faults(site(EQUAL), BASE, &bytes, &faults);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn waypoint_group_lookup() {
        ordinary(WAYPOINT, 9, |_, k, c, write| {
            c.ecx = A;
            c.eax = 0xabcd_ef55;
            write(c.esp, HARNESS_EXIT);
            write(A + 68, [0, u32::MAX, 1, 1, 1, 1, 1, 3, 3][k as usize]);
            write(HUD_GLOBALS_TAG.base, if k == 2 { 0 } else { HUD });
            write(HUD + 0x410, if k == 5 { u32::MAX } else { 2 });
            write(HUD + 0x414, STYLES);
            write(A + 72, [0, 0, 0, u32::MAX, 2, 0, 0, 1, 0][k as usize]);
            write(A + 108, 0);
            write(A + 144, if k == 7 { u32::MAX } else { 1 });
            write(STYLES + 16, 0x1234_1234);
            write(STYLES + 40, 0x1234_abcd);
        });

        let s = site(WAYPOINT);
        let mut bytes = vec![0; 0x2000];
        put(&mut bytes, A + 68, 1);
        put(&mut bytes, HUD_GLOBALS_TAG.base, HUD);
        put(&mut bytes, HUD + 0x410, 1);
        put(&mut bytes, HUD + 0x414, STYLES);
        put(&mut bytes, STYLES + 16, 0xffff_0001);
        let c = initial(WAYPOINT);
        // Group count, three register saves and the shared return.
        compare_leaf_faults(
            s,
            BASE,
            &bytes,
            &[
                CpuAbi { ecx: END - 68, ..c },
                CpuAbi { esp: BASE, ..c },
                CpuAbi { esp: BASE + 4, ..c },
                CpuAbi { esp: BASE + 8, ..c },
                CpuAbi { esp: END, ..c },
            ],
        );
        // The global lies beyond this shorter mapping.
        compare_leaf_faults(s, BASE, &bytes[..0x400], &[CpuAbi { esp: B, ..c }]);
        // First style index, then the index after a matching pair of
        // different symbols. The latter must still be read.
        for valid in 0..2 {
            let group = END - 72 - valid * 36;
            put(&mut bytes, group + 68, valid + 1);
            if valid != 0 {
                put(&mut bytes, group + 72, 0);
            }
            compare_leaf_faults(s, BASE, &bytes, &[CpuAbi { ecx: group, ..c }]);
        }
        // Style count and table pointer.
        for hud in [END - 0x410, END - 0x414] {
            put(&mut bytes, HUD_GLOBALS_TAG.base, hud);
            put(&mut bytes, END - 4, 1);
            compare_leaf_faults(s, BASE, &bytes, std::slice::from_ref(&c));
        }
        put(&mut bytes, HUD_GLOBALS_TAG.base, HUD);
        // The high half is read first. Leave just that half mapped to
        // fault on the subsequent low half.
        for table in [END - 18, BASE - 18] {
            put(&mut bytes, HUD + 0x414, table);
            compare_leaf_faults(s, BASE, &bytes, std::slice::from_ref(&c));
        }
    }
}
