//! Driver clan record access for native menu handlers and lifted callers.

use crate::net_world::{MenuClan, online_menu_get_clan};
use guest_callback::site::{
    byte, pop_at, push_at, read, ret, set_al, set_word, sub_flags, word, write, zero,
};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_net::online_clan::{CLAN_WORDS, ClanBuffer};

const CLAN: u32 = 0x46_e814;
const STATUS: u32 = CLAN + CLAN_WORDS * 4 + 2;

pub(super) fn driver_clan(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> guest_callback::Result {
    let status = online_menu_get_clan(&mut MenuClan { cpu, mem })?;
    set_al(cpu, status);
    ret(cpu, mem, 0x1a_3293, 0)
}

fn stride(cpu: &CpuAbi, bytes: u32) -> u32 {
    if cpu.eflags & 0x400 == 0 { bytes } else { bytes.wrapping_neg() }
}

impl ClanBuffer for MenuClan<'_> {
    type Error = GuestFault;

    fn current_status(&mut self) -> Result<u8, GuestFault> {
        let status = byte(self.cpu, self.mem, 0x1a_3269, STATUS)?;
        sub_flags(self.cpu, status.into(), 0, 8);
        let saved = self.cpu.edi;
        push_at(self.cpu, self.mem, 0x1a_3270, saved)?;
        self.cpu.edi = self.cpu.eax;
        self.cpu.ecx = CLAN_WORDS;
        Ok(status)
    }

    fn begin_copy(&mut self) -> Result<(), GuestFault> {
        let saved = self.cpu.esi;
        push_at(self.cpu, self.mem, 0x1a_327a, saved)?;
        self.cpu.esi = CLAN;
        Ok(())
    }

    fn copy_word(&mut self) -> Result<(), GuestFault> {
        let (src, dst) = (self.cpu.esi, self.cpu.edi);
        let value = read(self.cpu, self.mem, 0x1a_3280, src)?;
        write(self.cpu, self.mem, 0x1a_3280, dst, value)?;
        let step = stride(self.cpu, 4);
        self.cpu.esi = src.wrapping_add(step);
        self.cpu.edi = dst.wrapping_add(step);
        self.cpu.ecx -= 1;
        Ok(())
    }

    fn copy_tail(&mut self) -> Result<(), GuestFault> {
        let (src, dst) = (self.cpu.esi, self.cpu.edi);
        let value = word(self.cpu, self.mem, 0x1a_3282, src)?;
        set_word(self.cpu, self.mem, 0x1a_3282, dst, value)?;
        let step = stride(self.cpu, 2);
        self.cpu.esi = src.wrapping_add(step);
        self.cpu.edi = dst.wrapping_add(step);
        self.cpu.esi = pop_at(self.cpu, self.mem, 0x1a_3284)?;
        Ok(())
    }

    fn begin_clear(&mut self) {
        self.cpu.eax = zero(self.cpu);
    }

    fn clear_word(&mut self) -> Result<(), GuestFault> {
        let dst = self.cpu.edi;
        write(self.cpu, self.mem, 0x1a_3289, dst, 0)?;
        self.cpu.edi = dst.wrapping_add(stride(self.cpu, 4));
        self.cpu.ecx -= 1;
        Ok(())
    }

    fn clear_tail(&mut self) -> Result<(), GuestFault> {
        let dst = self.cpu.edi;
        set_word(self.cpu, self.mem, 0x1a_328b, dst, 0)?;
        self.cpu.edi = dst.wrapping_add(stride(self.cpu, 2));
        Ok(())
    }

    fn final_status(&mut self) -> Result<u8, GuestFault> {
        let status = byte(self.cpu, self.mem, 0x1a_328d, STATUS)?;
        self.cpu.edi = pop_at(self.cpu, self.mem, 0x1a_3292)?;
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::{CLAN, STATUS};
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const ENTRY: u32 = 0x1a_3269;
    const BASE: u32 = 0x46_e000;
    const END: u32 = BASE + 0x3000;
    const OUT: u32 = BASE + 0x1900;
    const SP: u32 = END - 0x100;
    const STACK: u32 = 0x60_0f00;
    const DF: u32 = 0x400;

    fn site() -> &'static Site {
        SITES.iter().find(|s| s.entry == ENTRY).expect("driver clan")
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn driver_clan_matches_original() {
        compare(
            std::slice::from_ref(site()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, 0x3000), (0x60_0000, 0x1000)],
                sp: STACK,
                cases: 20,
                world: |_, case, cpu, put| {
                    let status = [0, 1, 0x80, 0xff][case as usize % 4];
                    put(STATUS, status);
                    put(STACK, HARNESS_EXIT);
                    cpu.eax = match case / 4 {
                        0 => OUT + 1,
                        1 => CLAN,
                        // The final halfword overwrites the status byte.
                        2 => CLAN + 2,
                        3 => STACK - 0x6a2, // Overwrite saved ESI and EDI.
                        _ => {
                            cpu.eflags |= DF;
                            OUT
                        }
                    };
                },
                answer: |_, _, _| unreachable!("leaf"),
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn driver_clan_faults_match_original() {
        let initial = |esp, eax, flags| CpuAbi {
            eip: ENTRY,
            esp,
            eax,
            ecx: 0x1234,
            esi: 0x4567,
            edi: 0x89ab,
            eflags: 0x8d7 | flags,
            ..CpuAbi::default()
        };
        // Missing initial status. The second status read and the register
        // restores use bytes already read or written in this fixed mapping.
        compare_leaf_faults(site(), BASE, &[0; 0x800], &[initial(BASE + 0x200, OUT, 0)]);

        for status in [0, 0x81] {
            let mut bytes = vec![0x5a; (END - BASE) as usize];
            bytes[(STATUS - BASE) as usize] = status;
            compare_leaf_faults(site(), BASE, &bytes, &[
                initial(BASE, OUT, 0),            // Save destination.
                initial(SP, END, 0),              // First output word.
                initial(SP, END - 4 * 173, 0),    // Partial output.
                initial(SP, END - 4 * 424, 0),    // Output tail.
                initial(END, OUT, 0),             // Return address.
            ]);
            if status != 0 {
                compare_leaf_faults(site(), BASE, &bytes, &[initial(BASE + 4, OUT, 0)]);
                // The status follows the record. A lower mapping bound can
                // cut off the first source word, or any reverse copy read.
                let first = std::iter::once((CLAN + 4, 0));
                let reverse = (0..424).map(|i| (CLAN - 4 * i, DF));
                for (start, flags) in first.chain(reverse) {
                    compare_leaf_faults(
                        site(), start, &bytes[(start - BASE) as usize..],
                        &[initial(SP, OUT, flags)],
                    );
                }
            }
        }
    }
}
