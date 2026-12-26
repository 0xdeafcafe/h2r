//! Display and cache callbacks remaining in the lifted caller graph.

use guest_callback::site::{add_flags, dec, logic_flags, pop_at, push_at, read, ret, stack, write};
use guest_layout::handle::DatumHandle;
use runtime::{CpuAbi, Guest, GuestFault};
use sim_core::dirty_message::{self, Bounds, Display};
use sim_effects::{occlusion, vertex_shader_cache};

struct Notice<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl Display for Notice<'_> {
    type Error = GuestFault;

    fn select_image(&mut self, image: u32) -> Result<(), GuestFault> {
        write(self.cpu, self.mem, 0x13d55, 0x5093c8, image)
    }

    fn requested_scale(&mut self) -> Result<i32, GuestFault> {
        self.cpu.ecx = stack(self.cpu, self.mem, 0x13d5b, 4)?;
        Ok(self.cpu.ecx as i32)
    }

    fn set_bounds(&mut self, bounds: Bounds) -> Result<(), GuestFault> {
        write(self.cpu, self.mem, 0x13d5f, 0x5093c0, bounds.top_left)?;
        write(self.cpu, self.mem, 0x13d65, 0x5093c4, bounds.bottom_right)
    }

    fn set_scale(&mut self, scale: i32) -> Result<(), GuestFault> {
        write(self.cpu, self.mem, 0x13d6a, 0x5093cc, scale as u32)
    }
}

pub(super) fn set_dirty_message(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> guest_callback::Result {
    let (rect, image) = (cpu.eax, cpu.ecx);
    cpu.edx = read(cpu, mem, pc, rect)?;
    cpu.eax = read(cpu, mem, 0x13d52, rect.wrapping_add(4))?;
    let bounds = Bounds { top_left: cpu.edx, bottom_right: cpu.eax };
    dirty_message::publish(&mut Notice { cpu, mem }, image, bounds)?;
    ret(cpu, mem, 0x13d70, 4)
}

pub(super) fn release_vertex_shader(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> guest_callback::Result {
    let block = DatumHandle(stack(cpu, mem, pc, 4)?);
    let eviction = vertex_shader_cache::release(block);
    let base = crate::sim_page_pool::SHADER_DIRECTORY;
    cpu.eax = base + eviction.offset;
    cpu.ecx = eviction.invalid;
    logic_flags(cpu, eviction.invalid);
    for (store, offset) in [0x1c804, 0x1c807, 0x1c80a].into_iter().zip(eviction.fields) {
        let at = cpu.eax + offset;
        write(cpu, mem, store, at, eviction.invalid)?;
    }
    ret(cpu, mem, 0x1c80d, 4)
}

const ENDED: u32 = 0x5233f0;
const ENTRIES: u32 = 0x51f40c;

struct Queries<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl occlusion::Store for Queries<'_> {
    type Error = GuestFault;

    fn ended(&mut self, offset: u32) -> Result<u32, GuestFault> {
        let at = ENDED.wrapping_add(offset);
        self.cpu.eax = at;
        read(self.cpu, self.mem, 0x20e80, at)
    }

    fn set_ended(&mut self, _: u32, offset: u32, bits: u32) -> Result<(), GuestFault> {
        let at = ENDED.wrapping_add(offset);
        write(self.cpu, self.mem, 0x20e80, at, bits)?;
        add_flags(self.cpu, at, 64);
        self.cpu.eax = at.wrapping_add(64);
        let remaining = self.cpu.ecx;
        self.cpu.ecx = dec(self.cpu, remaining);
        Ok(())
    }

    fn reset(&mut self, offset: u32, reset: occlusion::Reset) -> Result<(), GuestFault> {
        let entry = ENTRIES.wrapping_add(offset);
        self.cpu.eax = 0;
        self.cpu.ecx = entry;
        logic_flags(self.cpu, 0);
        // Keep the intermediate stores and reload visible on an aliased frame.
        let stores = [0x20e8c, 0x20e8e, 0x20e91, 0x20e94, 0x20e97, 0x20e9a, 0x20e9d, 0x20ea0];
        for (i, pc) in stores.into_iter().enumerate() {
            write(self.cpu, self.mem, pc, entry.wrapping_add(4 * i as u32), 0)?;
        }
        let at = entry.wrapping_add(4);
        let flags = reset.apply(read(self.cpu, self.mem, 0x20ea3, at)?);
        self.cpu.eax = flags;
        logic_flags(self.cpu, flags);
        write(self.cpu, self.mem, 0x20eab, at, flags)
    }
}

pub(super) fn clear_occlusion(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> guest_callback::Result {
    let (index, saved) = (cpu.eax, cpu.esi);
    push_at(cpu, mem, pc, saved)?;
    let query = occlusion::Query::new(index as i32);
    cpu.esi = ENTRIES.wrapping_add(query.entry_offset);
    cpu.edx = query.keep;
    cpu.ecx = occlusion::SETS;
    // SAR by five leaves the last shifted bit in CF and OF undefined.
    logic_flags(cpu, query.bitmap_word as u32);
    cpu.eflags |= (index >> 4) & 1;
    cpu.eflags_defined &= !0x800;
    query.clear(&mut Queries { cpu, mem })?;
    cpu.esi = pop_at(cpu, mem, 0x20eae)?;
    ret(cpu, mem, 0x20eaf, 0)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::{ENDED, ENTRIES};
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const NOTICE: u32 = 0x13d50;
    const RELEASE: u32 = 0x1c7f0;
    const CLEAR: u32 = 0x20e50;
    const STACK: u32 = 0x600800;
    const RECT: u32 = 0x600100;
    const IMAGE: u32 = 0x5093c8;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|site| site.entry == entry).expect("registered display callback")
    }

    fn leaf(_: u32, _: u32, _: &mut CpuAbi) -> Option<(u32, u32)> {
        unreachable!("unexpected call from a leaf")
    }

    fn cpu(eip: u32, esp: u32, eax: u32) -> CpuAbi {
        CpuAbi {
            eip,
            esp,
            eax,
            ecx: 0x1234_abcd,
            edx: 0x8765_4321,
            esi: 0x4321_7654,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn message_matches_original() {
        compare(
            std::slice::from_ref(site(NOTICE)), &[], &[],
            Fixture {
                virtuals: &[],
                regions: &[(0x509000, 0x1000), (0x600000, 0x1000)],
                sp: STACK,
                cases: 5,
                world: |_, case, cpu, put| {
                    cpu.eax = [RECT, RECT, IMAGE, IMAGE - 8, RECT + 1][case as usize];
                    cpu.ecx = [0, 0x602000, 0x602010, 0xffff_ffff, 1][case as usize];
                    put(cpu.eax, 0xfffc_0003);
                    put(cpu.eax + 4, 0x0280_01e0);
                    // The scale aliases the image, so it sees the new image value.
                    if case == 3 {
                        cpu.esp = IMAGE - 4;
                    }
                    put(cpu.esp, HARNESS_EXIT);
                    put(cpu.esp + 4, 0x55);
                },
                answer: leaf,
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn message_faults_match_original() {
        const BASE: u32 = 0x509000;
        const END: u32 = BASE + 0x1000;
        let bytes = [0x53; 0x1000];
        compare_leaf_faults(site(NOTICE), BASE, &bytes, &[
            cpu(NOTICE, BASE, END),           // First corner.
            cpu(NOTICE, BASE, END - 4),       // Second corner.
            cpu(NOTICE, END - 4, BASE),       // Scale after the image store.
            cpu(NOTICE, BASE - 4, BASE + 8),  // Return after all four stores.
        ]);
        // All four destination words are in one page.
        compare_leaf_faults(site(NOTICE), 0x600000, &bytes, &[cpu(NOTICE, STACK, RECT)]);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn shader_eviction_matches_original() {
        const HANDLES: [u32; 5] = [0, 1, 0xdead_0001, 0x8000_00f0, u32::MAX];
        compare(
            std::slice::from_ref(site(RELEASE)), &[], &[],
            Fixture {
                virtuals: &[],
                regions: &[(0x51f000, 0x1000), (0x600000, 0x1000), (0x61f000, 0x1000)],
                sp: STACK,
                cases: HANDLES.len() as u32,
                world: |_, case, _, put| {
                    put(STACK, HARNESS_EXIT);
                    put(STACK + 4, HANDLES[case as usize]);
                },
                answer: leaf,
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn shader_eviction_faults_match_original() {
        const BASE: u32 = 0x51f000;
        let mut bytes = [0; 0x1000];
        bytes[..4].copy_from_slice(&0xabcd_0003u32.to_le_bytes());
        compare_leaf_faults(site(RELEASE), BASE, &bytes, &[
            cpu(RELEASE, BASE + 0xffc, 7), // Handle.
            cpu(RELEASE, BASE - 4, 7),     // Return after clearing the salted slot.
        ]);
        // Directory records are aligned to 16 bytes, so all fields share a page.
        compare_leaf_faults(site(RELEASE), 0x600000, &bytes, &[cpu(RELEASE, STACK, 7)]);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn occlusion_clear_matches_original() {
        const INDICES: [u32; 9] = [0, 1, 31, 32, 63, 510, u32::MAX, 42, 33];
        compare(
            std::slice::from_ref(site(CLEAR)), &[], &[],
            Fixture {
                virtuals: &[],
                regions: &[(0x51f000, 0x5000), (0x600000, 0x1000)],
                sp: STACK,
                cases: INDICES.len() as u32,
                world: |_, case, cpu, put| {
                    cpu.eax = INDICES[case as usize];
                    // Exercise a spill overwritten by the entry or the first bitmap.
                    cpu.esp = match case {
                        7 => ENTRIES + 32 * cpu.eax + 32,
                        8 => ENDED + 8,
                        _ => STACK,
                    };
                    put(cpu.esp, HARNESS_EXIT);
                },
                answer: leaf,
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn occlusion_faults_match_original() {
        const PAGE: u32 = 0x523000;
        const SP: u32 = PAGE + 0x800;
        let bytes = [0xa5; 0x1000];
        compare_leaf_faults(site(CLEAR), PAGE, &bytes, &[
            cpu(CLEAR, PAGE, 0),        // Spill.
            cpu(CLEAR, SP, 0x6090),     // First bitmap, CF set by SAR.
            cpu(CLEAR, SP, 0x5e80),     // Second bitmap.
            cpu(CLEAR, SP, 0x5c80),     // Third bitmap.
            cpu(CLEAR, SP, 0),          // First entry store.
        ]);
        // Entry 607 starts 20 bytes below the page end. Its sixth store fails.
        compare_leaf_faults(site(CLEAR), PAGE, &bytes, &[cpu(CLEAR, SP, 607)]);
        // The flag reload and POP read words already written in the same mapping.
        compare_leaf_faults(site(CLEAR), 0x51f000, &[0xa5; 0x5000], &[cpu(CLEAR, PAGE + 0x1000, 0)]);
    }
}
