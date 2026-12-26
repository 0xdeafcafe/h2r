//! Guest ABI for HUD message ordering and motion sensor tracking.

use guest_callback::site::{byte, inc_flags, pop_at, push_at, read, ret, stack, sub_flags, write};
use guest_layout::Datum;
use runtime::{CpuAbi, Guest, GuestFault};
use sim_players::{hud_message_order, motion_sensor_tracking};

const TRACKS: u32 = 0x2a8;
const PLAYER_COUNT: u32 = 0x2e8;
const NON_PLAYER_COUNT: u32 = 0x2ec;

pub(super) fn add_non_player_object(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let sensor = cpu.ecx;
    let players = read(cpu, mem, pc, sensor.wrapping_add(PLAYER_COUNT))?;
    cpu.edx = players;
    cpu.eax = sensor.wrapping_add(NON_PLAYER_COUNT);
    let saved_esi = cpu.esi;
    push_at(cpu, mem, 0x1a1c9a, saved_esi)?;
    let count_at = cpu.eax;
    let non_players = read(cpu, mem, 0x1a1c9b, count_at)?;
    cpu.esi = non_players;
    let slot = motion_sensor_tracking::next_non_player_slot(players as i32, non_players as i32);
    cpu.edx = slot as u32;
    sub_flags(
        cpu,
        slot as u32,
        motion_sensor_tracking::TRACK_CAPACITY as u32,
        32,
    );

    motion_sensor_tracking::add_non_player_object(&mut SensorTracks { cpu, mem }, slot)?;

    cpu.esi = pop_at(cpu, mem, 0x1a1cb1)?;
    ret(cpu, mem, 0x1a1cb2, 4)
}

struct SensorTracks<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl motion_sensor_tracking::NonPlayerTracks for SensorTracks<'_> {
    type Error = GuestFault;

    fn candidate(&mut self) -> Result<Datum, GuestFault> {
        let object = stack(self.cpu, self.mem, 0x1a1ca4, 8)?;
        self.cpu.esi = object;
        Ok(Datum(object))
    }

    fn set_track(&mut self, slot: i32, object: Datum) -> Result<(), GuestFault> {
        let at = self
            .cpu
            .ecx
            .wrapping_add(TRACKS)
            .wrapping_add((slot as u32).wrapping_mul(4));
        write(self.cpu, self.mem, 0x1a1ca8, at, object.0)
    }

    fn non_player_count(&mut self) -> Result<i32, GuestFault> {
        let at = self.cpu.eax;
        Ok(read(self.cpu, self.mem, 0x1a1caf, at)? as i32)
    }

    fn set_non_player_count(&mut self, count: i32) -> Result<(), GuestFault> {
        let at = self.cpu.eax;
        inc_flags(self.cpu, count.wrapping_sub(1) as u32);
        write(self.cpu, self.mem, 0x1a1caf, at, count as u32)
    }
}

const MESSAGE_USED: u32 = 0x82;
const MESSAGE_ORDER: u32 = 0x83;

pub(super) fn compare_messages(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    cpu.ecx = stack(cpu, mem, pc, 8)?;
    let mut messages = Messages {
        cpu,
        mem,
        return_site: 0x24cd97,
    };
    let comparison = hud_message_order::compare_messages(&mut messages)?;
    let return_site = messages.return_site;
    sub_flags(
        cpu,
        comparison.minuend as u32,
        comparison.subtrahend as u32,
        32,
    );
    cpu.eax = comparison.difference() as u32;
    ret(cpu, mem, return_site, 0)
}

struct Messages<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a Guest,
    return_site: u32,
}

impl hud_message_order::MessagePair for Messages<'_> {
    type Error = GuestFault;

    fn second_is_used(&mut self) -> Result<bool, GuestFault> {
        let at = self.cpu.ecx.wrapping_add(MESSAGE_USED);
        let used = byte(self.cpu, self.mem, 0x24cd7e, at)?;
        sub_flags(self.cpu, u32::from(used), 0, 8);
        self.cpu.edx = stack(self.cpu, self.mem, 0x24cd85, 4)?;
        Ok(used != 0)
    }

    fn first_is_used(&mut self) -> Result<bool, GuestFault> {
        let at = self.cpu.edx.wrapping_add(MESSAGE_USED);
        let used = byte(self.cpu, self.mem, 0x24cd8b, at)?;
        sub_flags(self.cpu, u32::from(used), 0, 8);
        Ok(used != 0)
    }

    fn second_tick(&mut self) -> Result<i32, GuestFault> {
        self.return_site = 0x24cdae;
        let at = self.cpu.ecx;
        let tick = read(self.cpu, self.mem, 0x24cd98, at)?;
        self.cpu.eax = tick;
        Ok(tick as i32)
    }

    fn first_tick(&mut self) -> Result<i32, GuestFault> {
        let at = self.cpu.edx;
        Ok(read(self.cpu, self.mem, 0x24cd9a, at)? as i32)
    }

    fn first_insertion_order(&mut self) -> Result<u8, GuestFault> {
        // A tie leaves the result of subtracting equal ticks in EAX and FLAGS.
        sub_flags(self.cpu, 0, 0, 32);
        self.cpu.eax = 0;
        let at = self.cpu.edx.wrapping_add(MESSAGE_ORDER);
        let order = byte(self.cpu, self.mem, 0x24cd9e, at)?;
        self.cpu.edx = u32::from(order);
        Ok(order)
    }

    fn second_insertion_order(&mut self) -> Result<u8, GuestFault> {
        let at = self.cpu.ecx.wrapping_add(MESSAGE_ORDER);
        byte(self.cpu, self.mem, 0x24cda5, at)
    }
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::{MESSAGE_ORDER, MESSAGE_USED, NON_PLAYER_COUNT, PLAYER_COUNT};
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const ADD_NON_PLAYER: u32 = 0x1a1c8e;
    const COMPARE_MESSAGES: u32 = 0x24cd7a;
    const BASE: u32 = 0x60_0000;
    const LENGTH: usize = 0x1000;
    const END: u32 = BASE + LENGTH as u32;
    const STACK: u32 = BASE + 0xd00;
    const SENSOR: u32 = BASE + 0x100;
    const FIRST: u32 = BASE + 0x100;
    const SECOND: u32 = BASE + 0x200;
    const REGIONS: &[(u32, usize)] = &[(BASE, LENGTH)];

    fn site(entry: u32) -> &'static Site {
        SITES
            .iter()
            .find(|site| site.entry == entry)
            .expect("registered HUD leaf")
    }

    fn no_callee(_: u32, _: u32, _: &mut CpuAbi) -> Option<(u32, u32)> {
        unreachable!("HUD leaf called another routine")
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn tracking_append_matches_original() {
        const COUNTS: [(i32, i32); 11] = [
            (0, 0),
            (3, 1),
            (12, 3),
            (12, 4),
            (16, 0),
            (0, 16),
            (2, -2),
            (i32::MIN, i32::MIN + 15),
            (i32::MAX, -i32::MAX),
            (0, -1),
            // The scaled slot address wraps onto the count field.
            (i32::MIN, 17),
        ];
        compare(
            std::slice::from_ref(site(ADD_NON_PLAYER)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: REGIONS,
                sp: STACK,
                cases: COUNTS.len() as u32,
                world: |_, case, cpu, put| {
                    let (players, non_players) = COUNTS[case as usize];
                    cpu.ecx = SENSOR;
                    put(STACK, HARNESS_EXIT);
                    put(STACK + 4, 0xa53c_1024 + case);
                    put(SENSOR + PLAYER_COUNT, players as u32);
                    put(SENSOR + NON_PLAYER_COUNT, non_players as u32);
                },
                answer: no_callee,
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn message_comparison_matches_original() {
        const MESSAGES: [(u8, u8, u32, u32, u8, u8); 12] = [
            (0, 1, 17, 15, 0, 0),
            (0, 0x80, 17, 15, 0, 0),
            (1, 0, 15, 17, 2, 1),
            (0, 0, 17, 15, 1, 2),
            (1, 1, 17, 15, 1, 2),
            (1, 1, 15, 17, 2, 1),
            (1, 1, 17, 17, 2, 1),
            (1, 1, 17, 17, 0, 255),
            (1, 1, 17, 17, 255, 0),
            (0, 0, 17, 17, 9, 9),
            (1, 1, 0x7fff_ffff, 0x8000_0000, 0, 0),
            (0, 0, 0x8000_0000, 1, 0, 0),
        ];
        compare(
            std::slice::from_ref(site(COMPARE_MESSAGES)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: REGIONS,
                sp: STACK,
                cases: MESSAGES.len() as u32,
                world: |_, case, _, put| {
                    let (
                        first_used,
                        second_used,
                        first_tick,
                        second_tick,
                        first_order,
                        second_order,
                    ) = MESSAGES[case as usize];
                    put(STACK, HARNESS_EXIT);
                    put(STACK + 4, FIRST);
                    put(STACK + 8, SECOND);
                    put(FIRST, first_tick);
                    put(SECOND, second_tick);
                    put(
                        FIRST + MESSAGE_USED,
                        u32::from(first_used) | u32::from(first_order) << 8,
                    );
                    put(
                        SECOND + MESSAGE_USED,
                        u32::from(second_used) | u32::from(second_order) << 8,
                    );
                },
                answer: no_callee,
            },
        );
    }

    fn cpu(entry: u32, esp: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp,
            eax: 0x1122_3344,
            ecx: 0x2233_4455,
            edx: 0x3344_5566,
            esi: 0x4455_6677,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        }
    }

    fn put(bytes: &mut [u8], at: u32, value: u32) {
        let start = (at - BASE) as usize;
        bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn tracking_append_fault_prefixes_match_original() {
        let entry = site(ADD_NON_PLAYER);
        let mut bytes = [0; LENGTH];
        put(&mut bytes, SENSOR + PLAYER_COUNT, 2);
        put(&mut bytes, SENSOR + NON_PLAYER_COUNT, 3);
        let initial = |sensor, sp| CpuAbi {
            ecx: sensor,
            ..cpu(entry.entry, sp)
        };

        compare_leaf_faults(
            entry,
            BASE,
            &bytes,
            &[
                initial(END - PLAYER_COUNT, STACK),     // Read the player count.
                initial(SENSOR, BASE),                  // Spill ESI.
                initial(END - NON_PLAYER_COUNT, STACK), // Read the non-player count.
                initial(SENSOR, END - 4),               // Read the candidate.
            ],
        );

        put(&mut bytes, SENSOR + PLAYER_COUNT, 16);
        compare_leaf_faults(entry, BASE, &bytes, &[initial(SENSOR, END)]); // Read the return.
        // INC and POP read the count and spill that have already been
        // accessed successfully in this fixed mapping.
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn message_comparison_fault_prefixes_match_original() {
        let entry = site(COMPARE_MESSAGES);
        let fault = |sp, words: &[(u32, u32)]| {
            let mut bytes = [0; LENGTH];
            for &(at, value) in words {
                put(&mut bytes, at, value);
            }
            compare_leaf_faults(entry, BASE, &bytes, &[cpu(entry.entry, sp)]);
        };
        let args = |first, second| [(STACK + 4, first), (STACK + 8, second)];

        fault(END - 8, &[]); // Read the second argument.
        fault(STACK, &args(FIRST, END - MESSAGE_USED)); // Read the second used byte.
        fault(BASE - 8, &[(BASE, SECOND), (SECOND + MESSAGE_USED, 1)]); // Read the first argument.
        fault(
            STACK,
            &[
                (STACK + 4, END - MESSAGE_USED),
                (STACK + 8, SECOND),
                (SECOND + MESSAGE_USED, 1),
            ],
        ); // Read the first used byte.

        fault(STACK, &args(FIRST, BASE - 4)); // Read the second tick.
        fault(
            STACK,
            &[(STACK + 4, BASE - 4), (STACK + 8, SECOND), (SECOND, 17)],
        ); // Read the first tick.
        fault(STACK, &args(END - MESSAGE_ORDER, SECOND)); // Read the first insertion order.
        fault(STACK, &args(FIRST, END - MESSAGE_ORDER)); // Read the second insertion order.

        fault(
            BASE - 4,
            &[
                (BASE, FIRST),
                (BASE + 4, SECOND),
                (SECOND + MESSAGE_USED, 1),
            ],
        ); // Read the early return.
        fault(BASE - 4, &[(BASE, FIRST), (BASE + 4, SECOND), (SECOND, 17)]); // Read the usual return.
        fault(
            BASE - 4,
            &[
                (BASE, FIRST),
                (BASE + 4, SECOND),
                (FIRST + MESSAGE_USED, 7 << 8),
            ],
        ); // Read the usual return after breaking a tie.
    }
}
