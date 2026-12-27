//! Synchronous game clock query.

use guest_callback::site::{read, ret};
use guest_layout::{GameTime, global};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_game::time::{self, TickSource};

struct Inputs<'a> {
    entry: u32,
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl TickSource for Inputs<'_> {
    type Handle = u32;
    type Error = GuestFault;

    fn active_clock(&mut self) -> Result<u32, GuestFault> {
        self.cpu.eax = read(self.cpu, self.mem, self.entry, global::GAME_TIME.base)?;
        Ok(self.cpu.eax)
    }

    fn tick_count(&mut self, clock: u32) -> Result<u32, GuestFault> {
        read(self.cpu, self.mem, self.entry + 5, GameTime::TICK.at(clock))
    }
}

pub(super) fn game_time_get(entry: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> guest_callback::Result {
    cpu.eax = time::game_time_get(&mut Inputs { entry, cpu, mem })? as u32;
    ret(cpu, mem, entry + 8, 0)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const TIME: u32 = 0x0014_6650;
    const CLOCK: u32 = 0x0051_0c54;
    const DATA: u32 = 0x0060_0000;

    fn site() -> &'static Site {
        SITES.iter().find(|s| s.entry == TIME).unwrap()
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_clock_query() {
        compare(
            std::slice::from_ref(site()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(0x510000, 0x1000), (DATA, 0x2000)],
                sp: DATA + 0x1800,
                cases: 5,
                world: |_, k, c, put| {
                    put(c.esp, HARNESS_EXIT);
                    put(CLOCK, DATA);
                    put(DATA + 8, [0, 1, 0x7fff_ffff, 0x8000_0000, u32::MAX][k as usize]);
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn faults_at_clock_pointer_tick_and_return() {
        let base = 0x510000;
        let end = base + 0x1000;
        let fault = |limit: u32, esp: u32, words: &[(u32, u32)]| {
            let mut bytes = vec![0; (limit - base) as usize];
            for &(at, value) in words {
                let start = (at - base) as usize;
                bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
            let c = CpuAbi {
                eip: TIME,
                esp,
                eax: 7,
                ecx: 0x2345_6789,
                edx: 0x1223_3445,
                esi: 0x5667_7889,
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            compare_leaf_faults(site(), base, &bytes, &[c]);
        };
        fault(CLOCK, base, &[]);
        fault(end, base, &[(CLOCK, end)]);
        fault(end, end, &[(CLOCK, base), (base + 8, 0x8012_3456)]);
    }
}
