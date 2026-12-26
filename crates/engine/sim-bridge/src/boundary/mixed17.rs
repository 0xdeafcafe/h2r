//! Model access for callers that still enter through the image.
use guest_callback::{Result as RunResult, site};
use guest_layout::tags::{TAG_ENTRIES_GLOBAL, entry_layout};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_anim::model_nodes::{self, NodeNames, NodeSearch};

struct Model<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    names: u32,
}

impl NodeNames for Model<'_> {
    type Error = GuestFault;

    fn count(&mut self, index: u16) -> Result<i32, GuestFault> {
        let c = &mut *self.cpu;
        c.edx = site::read(c, self.mem, 0x16da98, TAG_ENTRIES_GLOBAL)?;
        c.ecx = crate::behavior_math::cpu::shl(c, u32::from(index), 4);
        let field = entry_layout::data_field(c.edx, index.into());
        c.ecx = site::read(c, self.mem, 0x16daa7, field)?;
        site::push_at(c, self.mem, 0x16daab, c.esi)?;
        c.esi = site::read(c, self.mem, 0x16daac, c.ecx.wrapping_add(0x78))?;
        c.edx = 0;
        site::logic_flags(c, c.esi);
        Ok(c.esi as i32)
    }

    fn open(&mut self) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        self.names = site::read(c, self.mem, 0x16dab5, c.ecx.wrapping_add(0x7c))?;
        Ok(())
    }

    fn name(&mut self, index: u32) -> Result<u32, GuestFault> {
        let c = &mut *self.cpu;
        c.ecx = self.names.wrapping_add(index.wrapping_mul(0x5c));
        c.edx = index;
        // The first access keeps TEST ESI. Later reads follow CMP EDX,ESI.
        if index != 0 {
            site::sub_flags(c, index, c.esi, 32);
        }
        let name = site::read(c, self.mem, 0x16dab8, c.ecx)?;
        site::sub_flags(c, name, c.edi, 32);
        Ok(name)
    }
}

pub(super) fn model_find_node(_: u32, c: &mut CpuAbi, g: &mut Guest) -> RunResult {
    let (model, name) = (c.ecx, c.edi);
    c.eax = u32::MAX;
    site::sub_flags(c, model, u32::MAX, 32);
    let mut source = Model { cpu: c, mem: g, names: 0 };
    let result = model_nodes::find_node(&mut source, model, name)?;
    c.eax = result.index() as u32;
    let (restore, exit) = match result {
        NodeSearch::NoModel => return site::ret(c, g, 0x16dac9, 0),
        NodeSearch::Found(_) => (0x16dac8, 0x16dac9),
        NodeSearch::Empty => (0x16dac4, 0x16dac5),
        NodeSearch::Exhausted(count) => {
            c.ecx = c.ecx.wrapping_add(0x5c);
            c.edx = count;
            site::sub_flags(c, count, c.esi, 32);
            (0x16dac4, 0x16dac5)
        }
    };
    c.esi = site::pop_at(c, g, restore)?;
    site::ret(c, g, exit, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::runner::HARNESS_EXIT;

    const FIND: u32 = 0x16da90;
    const RAM: u32 = 0x600000;
    const SP: u32 = RAM + 0x800;

    fn registered(entry: u32) -> &'static site::Site {
        super::super::SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn initial(entry: u32, sp: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp: sp,
            eax: 0x1234_abcd,
            ecx: 0xfedc_0003,
            edx: 0x4444_5555,
            ebx: 0x1111_2222,
            esi: 0x3333_4444,
            edi: 0x5566_7788,
            ebp: 0x7777_9999,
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
    fn find_node() {
        compare(
            std::slice::from_ref(registered(FIND)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(TAG_ENTRIES_GLOBAL, 4), (RAM, 0x1000)],
                sp: SP,
                cases: 8,
                world: |_, k, c, write| {
                    c.ecx = if k == 0 { u32::MAX } else { 0x99ab_0003 };
                    c.edi = [1, 1, 1, 11, 12, 13, 14, u32::MAX][k as usize];
                    write(SP, HARNESS_EXIT);
                    write(TAG_ENTRIES_GLOBAL, RAM);
                    write(RAM + 0x38, RAM + 0x100);
                    write(RAM + 0x178, [0, u32::MAX, 0, 4, 4, 4, 4, 5][k as usize]);
                    write(RAM + 0x17c, RAM + 0x300);
                    for (n, name) in [11, 12, 12, 13, u32::MAX].into_iter().enumerate() {
                        write(RAM + 0x300 + n as u32 * 0x5c, name);
                    }
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn find_node_faults() {
        const LO: u32 = 0x4e3000;
        const HI: u32 = LO + 0x1000;
        let s = registered(FIND);
        let c = initial(FIND, LO + 0x800);
        let mut bytes = [0; 0x1000];
        // Table global, then the selected entry's data field.
        compare_leaf_faults(s, RAM, &bytes, &[c]);
        put(&mut bytes, 0xb44, HI - 0x38);
        compare_leaf_faults(s, LO, &bytes, &[c]);
        put(&mut bytes, 0xb44, LO);
        put(&mut bytes, 0x38, HI - 0x78);
        compare_leaf_faults(s, LO, &bytes, &[CpuAbi { esp: LO, ..c }, c]);
        put(&mut bytes, 0x38, HI - 0x7c);
        put(&mut bytes, 0xffc, 2);
        compare_leaf_faults(s, LO, &bytes, &[c]);
        put(&mut bytes, 0x38, LO + 0x100);
        put(&mut bytes, 0x178, 2);
        for names in [HI, HI - 0x5c] {
            put(&mut bytes, 0x17c, names);
            compare_leaf_faults(s, LO, &bytes, &[c]);
        }
        // Both RETs and the no-model path. The saved ESI slot was just written.
        put(&mut bytes, 0x17c, LO + 0x300);
        let end = CpuAbi { esp: HI, ..c };
        compare_leaf_faults(s, LO, &bytes, &[
            end,
            CpuAbi { edi: 0, ..end },
            CpuAbi { ecx: u32::MAX, ..end },
        ]);
    }
}
