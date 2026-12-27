//! Network leaf calling conventions. Instruction offsets identify faulting
//! accesses and the return selected by the result.
use guest_callback::site::{
    add_flags, byte, dec, inc_flags, logic_flags, read, ret, set_al, set_byte, set_word, stack,
    sub_flags, word, write,
};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_net::{
    control,
    friend_presence::{FriendState, Presence},
    online_messages,
    stream::Stream,
    transport_transitions::{self, Registration},
};

pub(super) fn initialize_control_view(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    let view = c.eax;
    let start = control::initialize_view(c.ecx);
    write(c, m, pc, view.wrapping_add(12), start.provider)?;
    set_byte(c, m, pc + 3, view.wrapping_add(8), u8::from(start.active))?;
    c.eax = view.wrapping_add(0x698);
    c.edx = 0;
    c.ecx = 0;
    logic_flags(c, 0);
    write(
        c,
        m,
        pc + 0x10,
        view.wrapping_add(0x10),
        start.pending_control,
    )?;
    write(
        c,
        m,
        pc + 0x16,
        view.wrapping_add(0x14),
        start.received_control,
    )?;
    write(
        c,
        m,
        pc + 0x1c,
        view.wrapping_add(0x718),
        start.pending_state,
    )?;
    write(
        c,
        m,
        pc + 0x22,
        view.wrapping_add(0x71c),
        start.received_state,
    )?;
    // The first timestamp store has no displacement byte.
    for (slot, time) in start.sent_at.into_iter().enumerate() {
        let i = slot as u32;
        let store = pc + 0x28 + 3 * i - u32::from(i != 0);
        write(c, m, store, c.eax.wrapping_add(i * 4), time as u32)?;
    }
    ret(c, m, pc + 0x87, 0)
}

pub(super) fn control_has_data(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> guest_callback::Result {
    c.eax = read(c, m, pc, c.ecx.wrapping_add(0x10))?;
    logic_flags(c, c.eax);
    let pending = control::first_pending(c.eax, || read(c, m, pc + 7, c.ecx.wrapping_add(0x718)))?;
    logic_flags(c, pending.map_or(0, |mask| mask.get()));
    c.eax = u32::from(pending.is_some());
    ret(c, m, pc + [0x13, 0x19][c.eax as usize], 0)
}

pub(super) fn write_packet_terminator(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    c.eax = stack(c, m, pc, 8)?;
    let cursor = c.eax.wrapping_add(0x10);
    let before = read(c, m, pc + 4, cursor)?;
    let after = Stream::advance_one_bit(before as i32);
    write(c, m, pc + 4, cursor, after as u32)?;
    inc_flags(c, before);
    ret(c, m, pc + 7, 8)
}

const DAILY_FLAGS: u32 = 0x0047_9784;
const DAILY_TEXT: u32 = DAILY_FLAGS + 4;

pub(super) fn daily_message_ready(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    let first = word(c, m, pc, DAILY_TEXT)?;
    sub_flags(c, u32::from(first), 0, 16);
    let ready =
        online_messages::message_of_the_day_ready(first, || byte(c, m, pc + 10, DAILY_FLAGS))?;
    set_al(c, u8::from(ready));
    // Successful TEST leaves 2, the false exit clears AL with XOR.
    logic_flags(c, u32::from(ready) << 1);
    ret(c, m, pc + [0x18, 0x15][usize::from(ready)], 0)
}

pub(super) fn initialize_match_faq(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    let first = c.eax.wrapping_add(4);
    let stride = online_messages::FAQ_UNITS * 2;
    c.edx = online_messages::FAQ_COUNT;
    online_messages::clear_match_faq(|index, unit| {
        c.ecx = first.wrapping_add(index * stride);
        set_word(c, m, pc + 0x10, c.ecx, unit)?;
        add_flags(c, c.ecx, stride);
        c.ecx = c.ecx.wrapping_add(stride);
        c.edx = dec(c, c.edx);
        Ok::<_, GuestFault>(())
    })?;
    ret(c, m, pc + 0x1e, 0)
}

pub(super) fn friend_state_from_presence(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    c.eax = FriendState::from(Presence(c.ecx)).0;
    // The last flag producer is TEST CL,2 (zero) or the final OR (EAX).
    logic_flags(c, [0, c.eax][((c.ecx >> 1) & 1) as usize]);
    ret(c, m, pc + 0x50, 0)
}

const LISTENERS: u32 = 0x004d_8b1c;

struct Listener<'a> {
    pc: u32,
    cpu: &'a mut CpuAbi,
    memory: &'a mut Guest,
}

impl Listener<'_> {
    fn column(&mut self, offset: u32, base: u32, slot: u32, value: u32) -> Result<(), GuestFault> {
        let address = base.wrapping_add(slot.wrapping_mul(4));
        write(self.cpu, self.memory, self.pc + offset, address, value)?;
        self.cpu.eip = self.pc + offset + 7;
        Ok(())
    }
}

impl Registration for Listener<'_> {
    type Error = GuestFault;

    fn count(&mut self) -> Result<u32, GuestFault> {
        self.memory.u32(LISTENERS)
    }

    fn store_startup(&mut self, slot: u32) -> Result<(), GuestFault> {
        self.cpu.eax = slot;
        self.column(5, 0x004d_8b20, slot, self.cpu.ecx)
    }

    fn store_shutdown(&mut self, slot: u32) -> Result<(), GuestFault> {
        self.cpu.edx = slot;
        self.cpu.eax = stack(self.cpu, self.memory, self.pc + 0x12, 4)?;
        self.column(0x16, 0x004d_8b40, slot, self.cpu.eax)
    }

    fn store_reset(&mut self, slot: u32) -> Result<(), GuestFault> {
        self.cpu.ecx = slot;
        self.cpu.edx = stack(self.cpu, self.memory, self.pc + 0x23, 8)?;
        self.column(0x27, 0x004d_8b60, slot, self.cpu.edx)
    }

    fn store_context(&mut self, slot: u32) -> Result<(), GuestFault> {
        self.cpu.eax = slot;
        self.cpu.ecx = stack(self.cpu, self.memory, self.pc + 0x33, 12)?;
        self.column(0x37, 0x004d_8b80, slot, self.cpu.ecx)
    }

    fn publish(&mut self, count: u32) -> Result<(), GuestFault> {
        self.memory.set_u32(LISTENERS, count)?;
        inc_flags(self.cpu, count.wrapping_sub(1));
        Ok(())
    }
}

pub(super) fn register_transport_listener(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    c.eip = pc;
    transport_transitions::register(&mut Listener {
        pc,
        cpu: c,
        memory: m,
    })?;
    ret(c, m, pc + 0x44, 12)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::{DAILY_FLAGS, DAILY_TEXT, LISTENERS};
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const INIT: u32 = 0x8b760;
    const PENDING: u32 = 0x8b870;
    const TERMINATOR: u32 = 0x8bbc0;
    const DAILY: u32 = 0x8ca50;
    const FAQ: u32 = 0x8cc00;
    const FRIEND: u32 = 0x8cf80;
    const REGISTER: u32 = 0x8d770;
    const BASE: u32 = 0x0060_0000;
    const SP: u32 = BASE + 0x4400;

    fn site(entry: u32) -> &'static Site {
        SITES
            .iter()
            .find(|s| s.entry == entry)
            .expect("registered network leaf")
    }

    fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(SP, HARNESS_EXIT);
        cpu.eax = 0xabcd_12ff;
        match entry {
            INIT => {
                cpu.eax = BASE + k;
                cpu.ecx = k.wrapping_mul(0x8765_4321);
            }
            PENDING => {
                cpu.ecx = BASE;
                put(BASE + 0x10, [0, 0, 1, 0x8000_0000, 0xff][k as usize]);
                put(BASE + 0x718, [0, 0x8000_0001, 2, 0, 7][k as usize]);
            }
            TERMINATOR => {
                put(SP + 8, BASE);
                put(
                    BASE + 0x10,
                    [0, 15, 0x7fff_ffff, u32::MAX, 0xff][k as usize],
                );
            }
            DAILY => {
                put(DAILY_TEXT, [0, 0x10000, 0x8000, 1, 0xffff][k as usize]);
                put(DAILY_FLAGS, [2, 2, 1, 2, 0xff][k as usize]);
            }
            FAQ => cpu.eax = BASE + k,
            FRIEND => {
                cpu.ecx = match k {
                    0..=10 => 1 << k,
                    11 => 0,
                    12 => 0x410,
                    13 => 0xffff_f800,
                    14 => 0x412,
                    _ => u32::MAX,
                };
            }
            REGISTER => {
                put(LISTENERS, [0, 1, 7, u32::MAX, 3][k as usize]);
                cpu.ecx = k;
                put(SP + 4, 0x5555_5555);
                put(SP + 8, 0x7777_7777);
                put(SP + 12, 0x9999_9999);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn network_leaves_match_the_image() {
        for entry in [INIT, PENDING, TERMINATOR, DAILY, FAQ, FRIEND, REGISTER] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[],
                Fixture {
                    virtuals: &[],
                    regions: &[(DAILY_FLAGS, 8), (LISTENERS, 0x90), (BASE, 0x4800)],
                    sp: SP,
                    cases: if entry == FRIEND { 16 } else { 5 },
                    world,
                    answer: |_, _, _| unreachable!(),
                },
            );
        }
    }

    fn fault_cpu(entry: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp: SP,
            eax: BASE,
            ecx: BASE,
            edx: 0x1122_3344,
            eflags: 0x8d7,
            ..CpuAbi::default()
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn initialization_stores_and_return() {
        let c = fault_cpu(INIT);
        for size in [12, 16, 20, 0x718, 0x71c, 0x720] {
            compare_leaf_faults(site(INIT), BASE, &vec![0xa5; size], &[c]);
        }
        compare_leaf_faults(site(INIT), BASE + 12, &[0; 4], &[c]);
        for slot in 0..32 {
            compare_leaf_faults(
                site(FAQ),
                BASE,
                &vec![0xa5; 4 + slot * 512],
                &[fault_cpu(FAQ)],
            );
        }
        compare_leaf_faults(site(FAQ), BASE, &[0xa5; 0x4004], &[fault_cpu(FAQ)]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn control_masks_and_both_returns() {
        let c = fault_cpu(PENDING);
        compare_leaf_faults(site(PENDING), BASE, &[0; 16], &[c]);
        compare_leaf_faults(site(PENDING), BASE, &[0; 20], &[c]);
        compare_leaf_faults(site(PENDING), BASE, &[1; 20], &[c]);
        for state in [0, 0x80] {
            let mut data = [0; 0x71c];
            data[0x71b] = state;
            compare_leaf_faults(site(PENDING), BASE, &data, &[c]);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn terminator_argument_cursor_and_return() {
        let mut c = fault_cpu(TERMINATOR);
        compare_leaf_faults(site(TERMINATOR), BASE, &[0; 4], &[c]);
        c.esp = BASE - 8;
        compare_leaf_faults(site(TERMINATOR), BASE, &BASE.to_le_bytes(), &[c]);
        let mut data = [0xff; 20];
        data[..4].copy_from_slice(&BASE.to_le_bytes());
        compare_leaf_faults(site(TERMINATOR), BASE, &data, &[c]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn announcement_text_flags_and_both_returns() {
        let c = fault_cpu(DAILY);
        compare_leaf_faults(site(DAILY), DAILY_FLAGS, &[2; 4], &[c]);
        compare_leaf_faults(site(DAILY), DAILY_TEXT, &[0, 0x80], &[c]);
        compare_leaf_faults(site(DAILY), DAILY_TEXT, &[0; 2], &[c]);
        for flags in [1, 2] {
            compare_leaf_faults(site(DAILY), DAILY_FLAGS, &[flags, 0, 0, 0, 1, 0], &[c]);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn friend_state_return() {
        let cases = [0, 2, 0x410, u32::MAX].map(|ecx| CpuAbi {
            ecx,
            ..fault_cpu(FRIEND)
        });
        compare_leaf_faults(site(FRIEND), BASE, &[0; 4], &cases);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn listener_count_arguments_columns_and_return() {
        let mut c = fault_cpu(REGISTER);
        compare_leaf_faults(site(REGISTER), BASE, &[0; 4], &[c]);
        // Position each successive stack argument just beyond the table.
        for offset in [4, 8, 12] {
            c.esp = LISTENERS + 0x90 - offset;
            compare_leaf_faults(site(REGISTER), LISTENERS, &[0; 0x90], &[c]);
        }
        c.esp = LISTENERS - 4;
        for size in [4, 0x24, 0x44, 0x64, 0x90] {
            compare_leaf_faults(site(REGISTER), LISTENERS, &vec![0; size], &[c]);
        }
    }
}
