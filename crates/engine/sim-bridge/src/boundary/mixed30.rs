//! Guest ABI for scripted HUD message clearing.

use guest_callback::site::{add_flags, dec, pop_at, push_at, read, ret, set_byte};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_players::scripted_hud_messages::{
    LOCAL_USER_COUNT, MessageLists, SLOT_SIZE, SLOTS_PER_USER, USED_OFFSET, USER_SIZE,
    clear_scripted_messages,
};

const HUD_STATES: u32 = 0x0050_23f4;

pub(super) fn scripted_hud_messages_clear(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let base = read(cpu, mem, pc, HUD_STATES)?;
    cpu.eax = base;
    let saved_esi = cpu.esi;
    push_at(cpu, mem, pc + 5, saved_esi)?;
    push_at(cpu, mem, pc + 6, LOCAL_USER_COUNT)?;
    add_flags(cpu, base, USED_OFFSET);
    cpu.eax = base.wrapping_add(USED_OFFSET);
    cpu.esi = pop_at(cpu, mem, pc + 13)?;

    clear_scripted_messages(&mut Lists { cpu, mem, base, pc })?;

    cpu.esi = pop_at(cpu, mem, pc + 39)?;
    ret(cpu, mem, pc + 40, 0)
}

struct Lists<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    base: u32,
    pc: u32,
}

impl MessageLists for Lists<'_> {
    type Error = GuestFault;

    fn begin_list(&mut self) -> Result<(), Self::Error> {
        push_at(self.cpu, self.mem, self.pc + 14, SLOTS_PER_USER)?;
        self.cpu.ecx = self.cpu.eax;
        self.cpu.edx = pop_at(self.cpu, self.mem, self.pc + 18)?;
        Ok(())
    }

    fn mark_free(&mut self, offset: u32) -> Result<(), Self::Error> {
        let address = self.base.wrapping_add(offset);
        set_byte(self.cpu, self.mem, self.pc + 19, address, 0)?;
        add_flags(self.cpu, address, SLOT_SIZE);
        self.cpu.ecx = address.wrapping_add(SLOT_SIZE);
        let remaining = self.cpu.edx;
        self.cpu.edx = dec(self.cpu, remaining);
        Ok(())
    }

    fn end_list(&mut self) {
        let list = self.cpu.eax;
        add_flags(self.cpu, list, USER_SIZE);
        self.cpu.eax = list.wrapping_add(USER_SIZE);
        let remaining = self.cpu.esi;
        self.cpu.esi = dec(self.cpu, remaining);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::runner::HARNESS_EXIT;

    const ENTRY: u32 = 0x0024_cdaf;
    const BASE: u32 = 0x0060_0000;
    const STACK: u32 = BASE + 0x2000;
    const SIZE: usize = 0x4000;

    fn registered() -> &'static guest_callback::site::Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == ENTRY)
            .unwrap()
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn scripted_messages() {
        compare(
            std::slice::from_ref(registered()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(HUD_STATES, 4), (BASE, SIZE)],
                sp: STACK,
                cases: 4,
                world: |_, case, cpu, write| {
                    let huds = [BASE + 0x100, BASE + 0x203, BASE, STACK - 4 - 0x82]
                        [case as usize];
                    cpu.esi = 0x9876_54ff ^ case;
                    cpu.eflags = 0x8d7;
                    write(HUD_STATES, huds);
                    write(STACK, HARNESS_EXIT);
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn scripted_message_faults() {
        const LO: u32 = 0x0050_2000;
        const END: u32 = LO + SIZE as u32;
        let cpu = CpuAbi {
            eip: ENTRY,
            esp: LO + 0x200,
            eax: 0xcafe_beef,
            ecx: 0x7654_3210,
            edx: 0xaaaa_5555,
            esi: 0x1234_5678,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        let mut bytes = vec![0x5a; SIZE];
        compare_leaf_faults(
            registered(),
            BASE,
            &bytes,
            &[CpuAbi { esp: STACK, ..cpu.clone() }],
        );

        let global = (HUD_STATES - LO) as usize;
        let set_pointer = |bytes: &mut [u8], huds: u32| {
            bytes[global..global + 4].copy_from_slice(&huds.to_le_bytes());
        };
        set_pointer(&mut bytes, LO + 0x800);
        // Both saves and the final return-address read. Each POP reads a
        // word already written by a PUSH in this same writable mapping.
        compare_leaf_faults(
            registered(),
            LO,
            &bytes,
            &[
                CpuAbi { esp: LO, ..cpu.clone() },
                CpuAbi { esp: LO + 4, ..cpu.clone() },
                CpuAbi { esp: END, ..cpu.clone() },
            ],
        );

        // Make each occupied-byte write the first address outside the region.
        for user in 0..4 {
            for slot in 0..4 {
                set_pointer(&mut bytes, END - (user * 0x4e0 + slot * 0x88 + 0x82));
                compare_leaf_faults(registered(), LO, &bytes, std::slice::from_ref(&cpu));
            }
        }
    }
}
