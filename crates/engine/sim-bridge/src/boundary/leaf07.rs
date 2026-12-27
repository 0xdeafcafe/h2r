//! Guest boundary for leaderboard statistic updates.

use guest_callback::site::{add_flags, byte, logic_flags, read, ret, set_al, sub_flags, write};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_net::leaderboard_statistics::{self, StatisticSlot, Statistics};

const STATISTIC_MINIMUM: u32 = 0x0046_722c;
const STATISTIC_MAXIMUM: u32 = 0x0046_7230;
const STATISTIC_IS_SET: u32 = 0x0050_9478;
const STATISTIC_VALUE: u32 = 0x0050_947c;
const STATISTIC_STRIDE: u32 = 8;
const STATISTICS_PER_HOPPER: u32 = 19;
const PLAYER_STRIDE: u32 = 0x99c;

struct MaximumUpdate<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    observation: i32,
}

impl Statistics for MaximumUpdate<'_> {
    type Error = GuestFault;

    fn is_set(&mut self, slot: StatisticSlot) -> Result<bool, Self::Error> {
        let hopper_base = slot.hopper.wrapping_mul(STATISTICS_PER_HOPPER);
        add_flags(self.cpu, hopper_base, slot.statistic);
        self.cpu.eax = hopper_base.wrapping_add(slot.statistic);
        self.cpu.ecx = slot
            .player
            .wrapping_mul(PLAYER_STRIDE)
            .wrapping_add(self.cpu.eax.wrapping_mul(STATISTIC_STRIDE));

        let address = self.cpu.ecx.wrapping_add(STATISTIC_IS_SET);
        let flag = byte(self.cpu, self.mem, 0x0007_4a6e, address)?;
        set_al(self.cpu, flag);
        logic_flags(self.cpu, flag as i8 as i32 as u32);
        Ok(flag != 0)
    }

    fn minimum(&mut self, statistic: u32) -> Result<i32, Self::Error> {
        let address = STATISTIC_MINIMUM.wrapping_add(statistic.wrapping_mul(STATISTIC_STRIDE));
        self.cpu.eax = read(self.cpu, self.mem, 0x0007_4a78, address)?;
        Ok(self.cpu.eax as i32)
    }

    fn maximum(&mut self, statistic: u32) -> Result<i32, Self::Error> {
        let minimum = self.cpu.eax;
        sub_flags(self.cpu, self.observation as u32, minimum, 32);
        let address = STATISTIC_MAXIMUM.wrapping_add(statistic.wrapping_mul(STATISTIC_STRIDE));
        self.cpu.eax = read(self.cpu, self.mem, 0x0007_4a83, address)?;
        Ok(self.cpu.eax as i32)
    }

    fn value_before_update(
        &mut self,
        _slot: StatisticSlot,
        candidate: i32,
    ) -> Result<i32, Self::Error> {
        // The last bound is still in EAX. Its flags survive a fault on the
        // comparison against the recorded value.
        let bound = self.cpu.eax;
        sub_flags(self.cpu, self.observation as u32, bound, 32);
        self.cpu.eax = candidate as u32;

        let address = self.cpu.ecx.wrapping_add(STATISTIC_VALUE);
        let current = read(self.cpu, self.mem, 0x0007_4a90, address)?;
        sub_flags(self.cpu, candidate as u32, current, 32);
        Ok(current as i32)
    }

    fn set_value(&mut self, _slot: StatisticSlot, value: i32) -> Result<(), Self::Error> {
        let address = self.cpu.ecx.wrapping_add(STATISTIC_VALUE);
        write(self.cpu, self.mem, 0x0007_4a98, address, value as u32)
    }
}

pub(super) fn set_maximum_statistic(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let slot = StatisticSlot {
        player: cpu.ecx,
        hopper: cpu.eax,
        statistic: cpu.edx,
    };
    let observation = cpu.esi as i32;
    let mut store = MaximumUpdate {
        cpu,
        mem,
        observation,
    };
    leaderboard_statistics::set_maximum(&mut store, slot, observation)?;
    ret(store.cpu, store.mem, 0x0007_4a9e, 0)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::runner::HARNESS_EXIT;

    const ENTRY: u32 = 0x0007_4a60;
    const SP: u32 = 0x0060_0100;
    const CASES: [(u32, i32, i32, i32, i32); 9] = [
        (0, 100, -10, 30, -99),
        (0x80, -100, -10, 30, -99),
        (1, -100, -10, 30, -10),
        (1, -10, -10, 30, 30),
        (1, 15, -10, 30, 10),
        (1, 30, -10, 30, 30),
        (1, 100, -10, 30, 20),
        (1, i32::MIN, i32::MIN, i32::MAX, i32::MAX),
        (1, -5, 10, -10, -8),
    ];

    #[test]
    #[ignore = "needs H2_XBE"]
    fn statistic_maximum_matches_original() {
        let site = SITES.iter().find(|site| site.entry == ENTRY).unwrap();

        compare(
            std::slice::from_ref(site),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[
                    (0x0046_7000, 0x1000),
                    (0x0050_9000, 0x1000),
                    (0x0060_0000, 0x1000),
                ],
                sp: SP,
                cases: CASES.len() as u32,
                world: maximum_world,
                answer: |_, _, _| None,
            },
        );

        fn maximum_world(_: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
            let (flag, observation, minimum, maximum, current) = CASES[case as usize];
            cpu.eax = 2;
            cpu.ecx = 1;
            cpu.edx = 3;
            cpu.esi = observation as u32;
            put(SP, HARNESS_EXIT);
            put(0x0046_7244, minimum as u32);
            put(0x0046_7248, maximum as u32);
            put(0x0050_9f5c, flag | 0x53_12_ae_00);
            put(0x0050_9f60, current as u32);
        }
    }

    #[test]
    #[ignore = "needs H2_XBE"]
    fn statistic_maximum_matches_each_read_fault() {
        let site = SITES.iter().find(|site| site.entry == ENTRY).unwrap();

        // No presence byte.
        fault(site, SP, SP + 4, &[], 0, 0, SP);
        // Presence is readable, minimum is absent.
        fault(
            site,
            STATISTIC_IS_SET,
            STATISTIC_VALUE,
            &[(STATISTIC_IS_SET, 1)],
            0,
            0,
            SP,
        );
        // Place the record before the adjacent bounds so only the maximum
        // can be absent while the presence byte and minimum are readable.
        let earlier_player = (-300_i32) as u32;
        let earlier_flag = 0x0045_51a8;
        fault(
            site,
            earlier_flag,
            STATISTIC_MAXIMUM,
            &[(earlier_flag, 1), (STATISTIC_MINIMUM, (-10_i32) as u32)],
            earlier_player,
            0,
            SP,
        );
        // Absent current value, reached both with and without reading max.
        for observation in [-20, 0, 40] {
            fault(
                site,
                STATISTIC_MINIMUM,
                STATISTIC_VALUE,
                &[
                    (STATISTIC_MINIMUM, (-10_i32) as u32),
                    (STATISTIC_MAXIMUM, 30),
                    (STATISTIC_IS_SET, 1),
                ],
                0,
                observation,
                SP,
            );
        }
        // The return-address read can fault after an unchanged or a raised
        // statistic, or after the early exit for an unset statistic.
        for (flag, current) in [(0, 0), (1, 10), (1, -1_i32)] {
            fault(
                site,
                STATISTIC_MINIMUM,
                STATISTIC_VALUE + 4,
                &[
                    (STATISTIC_MINIMUM, (-10_i32) as u32),
                    (STATISTIC_MAXIMUM, 30),
                    (STATISTIC_IS_SET, flag),
                    (STATISTIC_VALUE, current as u32),
                ],
                0,
                0,
                SP,
            );
        }
    }

    fn fault(
        site: &guest_callback::site::Site,
        base: u32,
        end: u32,
        words: &[(u32, u32)],
        player: u32,
        observation: i32,
        sp: u32,
    ) {
        let mut bytes = vec![0; (end - base) as usize];
        for &(address, value) in words {
            let at = (address - base) as usize;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        let initial = CpuAbi {
            eip: ENTRY,
            esp: sp,
            ecx: player,
            esi: observation as u32,
            eflags: 0x202,
            ..CpuAbi::default()
        };
        compare_leaf_faults(site, base, &bytes, &[initial]);
    }
}
