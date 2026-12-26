//! Register and memory bindings for the channel queries. Instruction
//! offsets identify individual fault sites relative to each entry.
use crate::behavior_math::cpu::{comiss, load_ss, set_low8, shl, shl1, test8};
use guest_callback::site::{
    DIVIDE_ERROR, SIMD_EXCEPTION, add_flags, byte, imul, logic_flags, pop_at, push_at, read, ret,
    set_al, stack, sub_flags, write,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_net::channel_state::{
    self as net, ChannelFlags, ChannelState, Endpoint, LinkHeader, LinkSize, MessageSpace,
    ObserverChannels, OutgoingPackets, PacketSlot, RingCursor, SendWindow, Sequence, SequenceRoom,
    Service,
};

type Step = Result<TransferAbi, GuestFault>;

pub(super) fn simulation_is_authority(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = read(c, g, pc, c.eax.wrapping_add(0x3c))?;
    logic_flags(c, c.eax);
    let flag = std::num::NonZeroU32::new(c.eax)
        .map(|interface| byte(c, g, pc + 7, interface.get().wrapping_add(0x30)))
        .transpose()?;
    if let Some(value) = flag {
        set_low8(&mut c.ecx, value.into());
    }
    let authority = net::simulation_is_authority(flag);
    c.eax = u32::from(authority);
    test8(c, flag.unwrap_or(0));
    ret(c, g, pc + if authority { 0x13 } else { 0x16 }, 0)
}

pub(super) fn get_remote_address(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    push_at(c, g, pc, c.esi)?;
    c.esi = c.eax;
    c.edx = read(c, g, pc + 3, c.esi.wrapping_add(0x54))?;
    set_al(c, 0);
    match ChannelState(c.edx).endpoint() {
        Endpoint::Inactive => logic_flags(c, c.edx),
        Endpoint::Opening => sub_flags(c, c.edx, 1, 32),
        Endpoint::Remote => {
            add_flags(c, c.esi, 0x70);
            c.esi = c.esi.wrapping_add(0x70);
            // The address is copied word by word, even if the buffers overlap.
            for (i, load, store) in [
                (0, 0x14, 0x16),
                (4, 0x18, 0x1b),
                (8, 0x1e, 0x21),
                (12, 0x24, 0x27),
                (16, 0x2a, 0x2d),
            ] {
                let value = read(c, g, pc + load, c.esi.wrapping_add(i))?;
                if i & 4 == 0 {
                    c.eax = value;
                } else {
                    c.edx = value;
                }
                write(c, g, pc + store, c.ecx.wrapping_add(i), value)?;
            }
            set_al(c, 1);
        }
    }
    c.esi = pop_at(c, g, pc + 0x32)?;
    ret(c, g, pc + 0x33, 0)
}

pub(super) fn valid_channel_flags(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let valid = ChannelFlags::validate(c.ecx).is_some();
    set_al(c, u8::from(valid));
    // The messages test can return directly, including on invalid input.
    let tested = c.ecx as u8 & Service::Messages as u8;
    test8(c, tested);
    ret(c, g, pc + if valid && tested == 0 { 0x59 } else { 0x5c }, 0)
}

pub(super) fn set_owner_secure_key(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    push_at(c, g, pc, c.esi)?;
    c.esi = stack(c, g, pc + 1, 8)?;
    sub_flags(c, c.esi, u32::MAX, 32);
    let scaled = c.eax.wrapping_mul(9);
    let record = c.edi.wrapping_add(scaled << 2);
    let restore = match net::OwnerKeyChange::for_session(c.esi as i32) {
        net::OwnerKeyChange::Unbind => {
            c.edx = scaled;
            write(c, g, pc + 0x46, record.wrapping_add(24), u32::MAX)?;
            0x4e
        }
        net::OwnerKeyChange::Bind { session } => {
            c.eax = scaled;
            write(c, g, pc + 13, record.wrapping_add(24), session as u32)?;
            c.esi = stack(c, g, pc + 0x11, 12)?;
            c.eax = record;
            write(c, g, pc + 0x18, record.wrapping_add(28), c.esi)?;
            c.esi = read(c, g, pc + 0x1b, c.edx)?;
            write(c, g, pc + 0x1d, record.wrapping_add(32), c.esi)?;
            c.edx = read(c, g, pc + 0x20, c.edx.wrapping_add(4))?;
            write(c, g, pc + 0x23, record.wrapping_add(36), c.edx)?;
            c.edx = read(c, g, pc + 0x26, c.ecx)?;
            add_flags(c, record, 40);
            c.eax = record.wrapping_add(40);
            write(c, g, pc + 0x2b, c.eax, c.edx)?;
            c.edx = read(c, g, pc + 0x2d, c.ecx.wrapping_add(4))?;
            write(c, g, pc + 0x30, c.eax.wrapping_add(4), c.edx)?;
            c.edx = read(c, g, pc + 0x33, c.ecx.wrapping_add(8))?;
            write(c, g, pc + 0x36, c.eax.wrapping_add(8), c.edx)?;
            c.ecx = read(c, g, pc + 0x39, c.ecx.wrapping_add(12))?;
            write(c, g, pc + 0x3c, c.eax.wrapping_add(12), c.ecx)?;
            0x3f
        }
    };
    c.esi = pop_at(c, g, pc + restore)?;
    ret(c, g, pc + restore + 1, 8)
}

const CONNECTIONS: u32 = 0x004d_87d8;
const MESSAGES: u32 = 0x004d_87dc;

fn channel_service(
    pc: u32,
    c: &mut CpuAbi,
    g: &Guest,
    service: Service,
) -> Result<net::ServiceAccess, GuestFault> {
    let channel = c.ecx;
    c.edx = read(c, g, pc, channel.wrapping_add(0x54))?;
    c.eax = 0;
    sub_flags(c, c.edx, 5, 32);
    ChannelState(c.edx).service(service, || {
        let flags = byte(c, g, pc + 10, channel.wrapping_add(0x48))?;
        test8(c, flags & service as u8);
        Ok::<_, GuestFault>(flags)
    })
}

pub(super) fn get_connection_window_size_bytes(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let channel = c.ecx;
    let access = channel_service(pc, c, g, Service::Connection)?;
    c.eax = access.measure(|| -> Result<i32, GuestFault> {
        c.eax = read(c, g, pc + 0x10, channel.wrapping_add(0x10))?;
        c.ecx = read(c, g, pc + 0x13, CONNECTIONS)?;
        c.eax = imul(c, c.eax, 0x97c);
        Ok(read(
            c,
            g,
            pc + 0x1f,
            c.ecx.wrapping_add(c.eax).wrapping_add(0x48),
        )? as i32)
    })? as u32;
    ret(c, g, pc + 0x23, 0)
}

fn window_sequences(
    pc: u32,
    c: &mut CpuAbi,
    g: &Guest,
    channel: u32,
    first: u32,
    second: u32,
) -> Result<(), GuestFault> {
    c.ecx = read(c, g, pc + 0x10, channel.wrapping_add(0x10))?;
    c.eax = read(c, g, pc + 0x13, CONNECTIONS)?;
    c.ecx = imul(c, c.ecx, 0x97c);
    let connection = c.ecx.wrapping_add(c.eax);
    c.edx = read(c, g, pc + 0x1e, connection.wrapping_add(first))?;
    add_flags(c, c.ecx, c.eax);
    c.ecx = connection;
    c.eax = read(c, g, pc + 0x24, connection.wrapping_add(second))?;
    Ok(())
}

pub(super) fn get_connection_window_size_packets(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let channel = c.ecx;
    let access = channel_service(pc, c, g, Service::Connection)?;
    c.eax = access.measure(|| -> Result<i32, GuestFault> {
        window_sequences(pc, c, g, channel, 0x44, 0x30)?;
        let window = SendWindow {
            newest: c.eax as i32,
            acknowledged: c.edx as i32,
        };
        sub_flags(c, c.eax, c.edx, 32);
        Ok(window.packets())
    })? as u32;
    ret(c, g, pc + 0x29, 0)
}

pub(super) fn get_connection_safe_sequence_range_remaining(
    pc: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
) -> Step {
    let channel = c.ecx;
    let access = channel_service(pc, c, g, Service::Connection)?;
    c.eax = access.measure(|| -> Result<i32, GuestFault> {
        window_sequences(pc, c, g, channel, 0x30, 0x94c)?;
        let room = SequenceRoom::new(c.edx as i32, c.eax as i32);
        add_flags(c, room.distance as u32, SequenceRoom::HALF_RANGE as u32);
        Ok(room.remaining())
    })? as u32;
    ret(c, g, pc + 0x31, 0)
}

pub(super) fn get_message_space_available(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let channel = c.ecx;
    let access = channel_service(pc, c, g, Service::Messages)?;
    c.eax = access.measure(|| -> Result<i32, GuestFault> {
        c.eax = read(c, g, pc + 0x10, channel.wrapping_add(0x14))?;
        c.ecx = read(c, g, pc + 0x13, MESSAGES)?;
        c.eax = imul(c, c.eax, 0x2850);
        let queue = c.ecx.wrapping_add(c.eax);
        c.edx = read(c, g, pc + 0x1f, queue.wrapping_add(0x18))?;
        c.ecx = queue.wrapping_add(0x10);
        let consumed = read(c, g, pc + 0x27, c.ecx.wrapping_add(12))?;
        let space = MessageSpace::new(c.edx as i32, consumed as i32);
        shl(c, space.slots as u32, MessageSpace::SLOT_SHIFT);
        Ok(space.bytes())
    })? as u32;
    ret(c, g, pc + 0x34, 0)
}

pub(super) fn has_data_to_transmit(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let base = c.ecx;
    let receiving = byte(c, g, pc, base.wrapping_add(12))?;
    set_low8(&mut c.edx, receiving.into());
    set_al(c, 0);
    test8(c, receiving);
    let pending = net::pending_acknowledgement(receiving != 0, |field| {
        let value = match field {
            Sequence::Received => {
                c.edx = read(c, g, pc + 9, base.wrapping_add(0x14))?;
                c.edx
            }
            Sequence::Sent | Sequence::Confirmed => {
                let (offset, field) = match field {
                    Sequence::Sent => (12, 0x950),
                    _ => (0x14, 0x954),
                };
                let value = read(c, g, pc + offset, base.wrapping_add(field))?;
                sub_flags(c, value, c.edx, 32);
                value
            }
        };
        Ok::<_, GuestFault>(value as i32)
    })?;
    set_al(c, u8::from(pending));
    let up_to_date = byte(c, g, pc + 0x1e, base.wrapping_add(0x959))?;
    set_low8(&mut c.edx, up_to_date.into());
    test8(c, up_to_date);
    set_al(
        c,
        u8::from(net::has_data_to_transmit(pending, up_to_date != 0)),
    );
    ret(c, g, pc + 0x2a, 4)
}

struct Observer<'a> {
    pc: u32,
    c: &'a mut CpuAbi,
    g: &'a Guest,
    base: u32,
    binding: ObserverBinding,
}

#[derive(Clone, Copy)]
enum ObserverBinding {
    ByOwner,
    Notification,
}

impl Observer<'_> {
    fn address(&self, slot: u32) -> u32 {
        self.base.wrapping_add(0xa8).wrapping_add(slot * 0x528)
    }

    fn cursor(&mut self, slot: u32) {
        let at = self.address(slot);
        match self.binding {
            ObserverBinding::ByOwner => {
                self.c.esi = slot;
                self.c.edx = at.wrapping_add(9);
            }
            ObserverBinding::Notification => {
                self.c.edx = slot;
                self.c.eax = at;
            }
        }
        if slot != 0 {
            sub_flags(self.c, slot, net::OBSERVER_SLOTS, 32);
        }
    }
}

impl ObserverChannels for Observer<'_> {
    type Error = GuestFault;

    fn active(&mut self, slot: u32) -> Result<bool, GuestFault> {
        self.cursor(slot);
        let at = self.address(slot);
        let state = read(self.c, self.g, self.pc + 0x10, at)?;
        match self.binding {
            ObserverBinding::ByOwner => {
                self.c.ecx = state;
                logic_flags(self.c, state);
            }
            ObserverBinding::Notification => sub_flags(self.c, state, 0, 32),
        }
        Ok(state != 0)
    }

    fn channel(&mut self, slot: u32) -> Result<i32, GuestFault> {
        let at = self.address(slot).wrapping_add(12);
        let (offset, wanted) = match self.binding {
            ObserverBinding::ByOwner => (0x17, self.c.eax),
            ObserverBinding::Notification => (0x15, self.c.ecx),
        };
        let id = read(self.c, self.g, self.pc + offset, at)?;
        sub_flags(self.c, id, wanted, 32);
        Ok(id as i32)
    }

    fn owners(&mut self, slot: u32, owner: u32) -> Result<u8, GuestFault> {
        let at = self.address(slot).wrapping_add(9);
        let c = &mut *self.c;
        c.ecx = owner;
        c.ebx = match owner & 31 {
            0 => 1,
            1 => shl1(c, 1),
            n => shl(c, 1, n),
        };
        let owners = byte(c, self.g, self.pc + 0x25, at)?;
        set_low8(&mut c.ecx, owners.into());
        test8(c, owners & c.ebx as u8);
        Ok(owners)
    }
}

pub(super) fn observer_channel_find_by_network_channel(
    pc: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
) -> Step {
    push_at(c, g, pc, c.ebx)?;
    push_at(c, g, pc + 1, c.ebp)?;
    push_at(c, g, pc + 2, c.esi)?;
    c.ebp = u32::MAX;
    let (base, channel, owner) = (c.edx, c.eax as i32, c.edi);
    add_flags(c, base, 0xb1);
    let mut observer = Observer {
        pc,
        c,
        g,
        base,
        binding: ObserverBinding::ByOwner,
    };
    let slot = net::find_channel(&mut observer, channel, Some(owner))?;
    let (restore, exit) = match slot {
        Some(index) => {
            observer.c.eax = index;
            (0x3f, 0x42)
        }
        None => {
            observer.cursor(net::OBSERVER_SLOTS);
            (0x37, 0x3c)
        }
    };
    c.esi = pop_at(c, g, pc + restore)?;
    c.eax = slot.unwrap_or(u32::MAX);
    c.ebp = pop_at(c, g, pc + exit - 2)?;
    c.ebx = pop_at(c, g, pc + exit - 1)?;
    ret(c, g, pc + exit, 0)
}

pub(super) fn notify_channel_packet_received(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let base = c.ecx;
    c.eax = base.wrapping_add(0xa8);
    c.ecx = stack(c, g, pc + 6, 4)?;
    let channel = c.ecx as i32;
    logic_flags(c, 0);
    let mut observer = Observer {
        pc,
        c,
        g,
        base,
        binding: ObserverBinding::Notification,
    };
    if net::find_channel(&mut observer, channel, None)?.is_none() {
        observer.cursor(net::OBSERVER_SLOTS);
    }
    ret(c, g, pc + 0x25, 8)
}

pub(super) fn stream_expansion_compare_candidates(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = stack(c, g, pc, 12)?;
    c.ecx = stack(c, g, pc + 4, 8)?;
    c.edx = stack(c, g, pc + 8, 4)?;
    let second = read(c, g, pc + 12, c.eax.wrapping_add(c.ecx << 2))?;
    load_ss(c, 0, second);
    let first = read(c, g, pc + 0x11, c.eax.wrapping_add(c.edx << 2))?;
    if comiss(c, pc + 0x11, 0, first).is_err() {
        return Ok(SIMD_EXCEPTION);
    }
    let before = net::expansion_precedes(f32::from_bits(first), f32::from_bits(second));
    c.eax = u32::from(before);
    if !before {
        logic_flags(c, 0);
    }
    ret(c, g, pc + if before { 0x1c } else { 0x21 }, 12)
}

pub(super) fn compute_size_on_wire(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = read(c, g, pc, c.edi)?;
    c.ecx = read(c, g, pc + 2, c.edi.wrapping_add(0x1c))?;
    let size = LinkSize::new(c.edx, c.ecx as i32);
    c.eax = u32::from(matches!(size.header, LinkHeader::Tagged));
    sub_flags(c, c.edx, 3, 32);
    push_at(c, g, pc + 13, c.esi)?;
    c.ecx = size.padded as u32;
    let tagged = c.eax;
    c.eax = 0;
    c.edx = 0;
    sub_flags(c, tagged + 2, 2, 32);
    c.esi = pop_at(c, g, pc + 0x35)?;
    let (load, exit) = match size.header {
        LinkHeader::Plain => {
            c.edx = size.header.bytes() as u32;
            (0x63, 0x6d)
        }
        LinkHeader::Tagged => {
            sub_flags(c, tagged, 1, 32);
            (0x4e, 0x5d)
        }
    };
    let extra = read(c, g, pc + load, c.edi.wrapping_add(0x620))?;
    c.edx = size.header.bytes() as u32;
    add_flags(c, size.with_header(extra as i32) as u32, c.ecx);
    c.eax = size.on_wire(extra as i32) as u32;
    ret(c, g, pc + exit, 0)
}

struct Ring<'a> {
    pc: u32,
    c: &'a mut CpuAbi,
    g: &'a Guest,
}

impl OutgoingPackets for Ring<'_> {
    type Error = GuestFault;

    fn retired(&mut self) -> Result<i32, GuestFault> {
        let c = &mut *self.c;
        c.esi = read(c, self.g, self.pc + 1, c.ecx.wrapping_add(0x34))?;
        c.edx = u32::MAX;
        sub_flags(c, c.eax, c.esi, 32);
        Ok(c.esi as i32)
    }

    fn newest(&mut self) -> Result<i32, GuestFault> {
        let c = &mut *self.c;
        let newest = read(c, self.g, self.pc + 11, c.ecx.wrapping_add(0x30))?;
        sub_flags(c, c.eax, newest, 32);
        Ok(newest as i32)
    }

    fn count(&mut self) -> Result<i32, GuestFault> {
        let c = &mut *self.c;
        c.edx = read(c, self.g, self.pc + 0x10, c.ecx.wrapping_add(0x40))?;
        logic_flags(c, c.edx);
        Ok(c.edx as i32)
    }

    fn head(&mut self, offset: i32) -> Result<i32, GuestFault> {
        let c = &mut *self.c;
        c.eax = offset as u32;
        c.edx = read(c, self.g, self.pc + 0x1f, c.ecx.wrapping_add(0x3c))?;
        Ok(c.edx as i32)
    }

    fn capacity(&mut self, cursor: RingCursor) -> Result<i32, GuestFault> {
        let c = &mut *self.c;
        add_flags(c, cursor.offset as u32, cursor.head as u32);
        c.eax = cursor.position() as u32;
        c.edx = ((c.eax as i32) >> 31) as u32;
        Ok(read(c, self.g, self.pc + 0x25, c.ecx.wrapping_add(0x2c))? as i32)
    }
}

fn packet_pointer(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Result<Option<u32>, GuestFault> {
    push_at(c, g, pc, c.esi)?;
    let sequence = c.eax as i32;
    let slot = net::outgoing_packet(&mut Ring { pc, c, g }, sequence)?;
    let index = match slot {
        PacketSlot::InvalidDivision => return Ok(None),
        PacketSlot::Missing => None,
        PacketSlot::Found(index) => Some(index as u32),
    };
    c.eax = 0;
    c.edx = index.unwrap_or(u32::MAX);
    sub_flags(c, c.edx, u32::MAX, 32);
    c.esi = pop_at(c, g, pc + 0x2d)?;
    if let Some(index) = index {
        c.edx = shl(c, index, 4);
        c.eax = c.ecx.wrapping_add(c.edx).wrapping_add(0x14c);
    }
    Ok(Some(c.eax))
}

pub(super) fn get_outgoing_packet(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let Some(_) = packet_pointer(pc, c, g)? else {
        return Ok(DIVIDE_ERROR);
    };
    ret(c, g, pc + 0x3a, 0)
}

pub(super) fn notify_packet_sent(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    let Some(packet) = packet_pointer(pc, c, g)? else {
        return Ok(DIVIDE_ERROR);
    };
    write(c, g, pc + 0x3a, packet.wrapping_add(4), c.edi)?;
    let at = c.ecx.wrapping_add(0x48);
    let outstanding = read(c, g, pc + 0x3d, at)?;
    let total = net::notify_packet_sent(outstanding as i32, c.edi as i32);
    add_flags(c, outstanding, c.edi);
    write(c, g, pc + 0x3d, at, total as u32)?;
    ret(c, g, pc + 0x40, 0)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::{CONNECTIONS, MESSAGES};
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const BASE: u32 = 0x60_0000;
    const END: u32 = BASE + 0x8000;
    const SP: u32 = END - 0x100;
    const TABLES: u32 = 0x4d_8000;
    const WINDOWS: [u32; 4] = [0x88fd0, 0x89000, 0x89030, 0x89070];

    fn site(entry: u32) -> &'static Site {
        SITES
            .iter()
            .find(|s| s.entry == entry)
            .expect("registered channel")
    }

    fn normal(entry: u32, cases: u32, world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        compare(
            std::slice::from_ref(site(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(TABLES, 0x1000), (BASE, 0x8000)],
                sp: SP,
                cases,
                world,
                answer: |_, _, _| unreachable!("leaf"),
            },
        );
    }

    fn fault_at(entry: u32, base: u32, setup: impl FnOnce(&mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        let mut bytes = vec![0u8; 0x8000];
        let mut c = CpuAbi {
            eip: entry,
            eax: 0x1234_5678,
            ebx: 0x1122_3344,
            ecx: base,
            edx: 0x4567_89ab,
            esi: 0x7788_99aa,
            edi: 0xaabb_ccdd,
            ebp: 0x5566_7788,
            esp: base + 0x7f00,
            eflags: 0x8d7,
            mxcsr: 0x1f80,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        c.x87.tag = 0xffff;
        setup(&mut c, &mut |at, value| {
            let i = (at - base) as usize;
            bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
        });
        compare_leaf_faults(site(entry), base, &bytes, &[c]);
    }

    fn fault(entry: u32, setup: impl FnOnce(&mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        fault_at(entry, BASE, setup);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn channel_identity_and_flags() {
        normal(0x75910, 4, |_, k, c, put| {
            put(SP, HARNESS_EXIT);
            c.eax = BASE;
            c.ecx = 0xdead_beef;
            put(BASE + 0x3c, if k == 0 { 0 } else { BASE + 0x100 });
            put(BASE + 0x130, [0, 0, 1, 0x80][k as usize]);
        });
        normal(0x75930, 5, |_, k, c, put| {
            put(SP, HARNESS_EXIT);
            c.eax = BASE + 0x120;
            c.ecx = if k == 4 { c.eax + 0x74 } else { BASE };
            put(c.eax + 0x54, [0, 1, 5, u32::MAX, 2][k as usize]);
        });
        normal(0x880b0, 18, |_, k, c, put| {
            put(SP, HARNESS_EXIT);
            c.eax = 0x1234_56ab;
            c.ecx = [
                0,
                1,
                2,
                3,
                4,
                8,
                12,
                16,
                24,
                32,
                40,
                56,
                64,
                128,
                192,
                256,
                0x8000_0010,
                0xff,
            ][k as usize];
        });

        fault(0x75910, |c, _| c.eax = END - 0x3c);
        fault(0x75910, |c, put| {
            c.eax = BASE;
            put(BASE + 0x3c, END - 0x30);
        });
        for value in [0, 0x81] {
            fault(0x75910, |c, put| {
                c.eax = BASE;
                c.esp = END;
                put(BASE + 0x3c, BASE);
                put(BASE + 0x30, value);
            });
        }
        fault(0x75930, |c, _| c.esp = BASE);
        fault(0x75930, |c, _| c.eax = END - 0x54);
        for offset in (0..20).step_by(4) {
            fault(0x75930, |c, put| {
                c.eax = END - 0x70 - offset;
                put(c.eax + 0x54, 2);
            });
            fault(0x75930, |c, put| {
                c.eax = BASE;
                c.ecx = END - offset;
                put(BASE + 0x54, 2);
            });
        }
        fault(0x75930, |c, put| {
            c.eax = BASE;
            c.esp = END;
            put(BASE + 0x54, 5);
        });
        for flags in [0, 3, 16, 24] {
            fault(0x880b0, |c, _| {
                c.ecx = flags;
                c.esp = END;
            });
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn connected_window_fields() {
        for entry in WINDOWS {
            normal(entry, 6, |_, k, c, put| {
                put(SP, HARNESS_EXIT);
                c.ecx = BASE;
                put(BASE + 0x54, if k == 0 { 4 } else { 5 });
                put(BASE + 0x48, [24, 0, 8, 16, 24, 24][k as usize]);
                put(BASE + 0x10, 1);
                put(BASE + 0x14, 1);
                put(CONNECTIONS, BASE + 0x100);
                put(MESSAGES, BASE + 0x100);
                let connection = BASE + 0x100 + 0x97c;
                let queue = BASE + 0x100 + 0x2850;
                let n = if k == 5 { 0x7fff_ffff } else { 37 };
                put(connection + 0x30, n);
                put(connection + 0x44, 12);
                put(connection + 0x48, 721);
                put(connection + 0x94c, 34);
                put(queue + 0x18, n);
                put(queue + 0x1c, 12);
            });

            let (index, table, first, second) = match entry {
                0x88fd0 => (0x10, CONNECTIONS, 0x48, None),
                0x89000 => (0x10, CONNECTIONS, 0x44, Some(0x30)),
                0x89030 => (0x10, CONNECTIONS, 0x30, Some(0x94c)),
                0x89070 => (0x14, MESSAGES, 0x18, Some(0x1c)),
                _ => unreachable!(),
            };
            fault(entry, |c, _| c.ecx = END - 0x54);
            fault(entry, |c, put| {
                c.ecx = BASE - 0x4c;
                put(c.ecx + 0x54, 5);
            });
            fault(entry, |c, put| {
                c.ecx = BASE - index - 4;
                put(c.ecx + 0x54, 5);
                put(c.ecx + 0x48, 24);
            });
            fault(entry, |c, put| {
                put(c.ecx + 0x54, 5);
                put(c.ecx + 0x48, 24);
                put(c.ecx + index, 2);
            });
            for field in [Some(first), second].into_iter().flatten() {
                fault_at(entry, TABLES, |c, put| {
                    put(c.ecx + 0x54, 5);
                    put(c.ecx + 0x48, 24);
                    let record = if field < first {
                        TABLES - field - 4
                    } else {
                        TABLES + 0x8000 - field
                    };
                    put(table, record);
                });
            }
            fault_at(entry, TABLES, |c, put| {
                c.esp = TABLES + 0x8000;
                put(c.ecx + 0x54, 5);
                put(c.ecx + 0x48, 24);
                put(table, TABLES + 0x1000);
            });
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn transmission_and_acknowledgements() {
        normal(0x95dc0, 8, |_, k, c, put| {
            put(SP, HARNESS_EXIT);
            c.ecx = BASE;
            c.eax = 0xabc0_00fe;
            put(BASE + 12, if k & 1 == 0 { 0 } else { 0x80 });
            put(BASE + 0x14, 10);
            put(BASE + 0x950, if k == 3 { u32::MAX } else { 10 });
            put(BASE + 0x954, if k == 5 { 9 } else { 11 });
            put(BASE + 0x959, if k < 2 { 0 } else { 0xff });
        });
        for offset in [12, 0x14, 0x950, 0x954, 0x959] {
            fault(0x95dc0, |c, put| {
                c.ecx = END - offset;
                if offset > 12 {
                    put(c.ecx + 12, 1);
                }
            });
        }
        fault(0x95dc0, |c, put| {
            c.ecx = END - 0x959;
            put(c.ecx + 12, 1);
            put(c.ecx + 0x14, 1);
        });
        fault(0x95dc0, |c, _| c.esp = END);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn observer_search_and_notification() {
        for entry in [0x75ce0, 0x76640] {
            normal(entry, 7, |_, k, c, put| {
                put(SP, HARNESS_EXIT);
                c.edx = BASE;
                c.ecx = BASE;
                c.eax = 73;
                c.edi = [0, 1, 2, 7, 8, 33, 31][k as usize];
                put(SP + 4, c.eax);
                for slot in 0..15 {
                    let at = BASE + 0xa8 + slot * 0x528;
                    put(at, u32::from(k != 0 && (slot != 0 || k == 1)));
                    put(at + 9, if slot == 14 || slot == 0 { 0xff } else { 4 });
                    // The unaligned owner word shares its high byte with the ID.
                    put(at + 12, if slot == 1 || k == 6 { 72 } else { 73 });
                }
            });
            for slot in [0, 1, 14] {
                for field in [0, 12] {
                    fault(entry, |c, put| {
                        let base = END - 0xa8 - slot * 0x528 - field;
                        c.edx = base;
                        c.ecx = base;
                        if field != 0 {
                            put(END - 12, 1);
                        }
                    });
                }
            }
        }
        for saved in [0, 4, 8] {
            fault(0x75ce0, |c, _| c.esp = BASE + saved);
        }
        // A single mapped span containing the state and ID necessarily
        // contains the intervening owner byte. Exercise its two outcomes
        // at the following read and at both returns.
        for mask in [0, 4] {
            fault(0x75ce0, |c, put| {
                c.edx = BASE;
                c.edi = 2;
                c.esp = END;
                put(BASE + 0xa8, 1);
                put(BASE + 0xb1, mask);
                put(BASE + 0xb4, c.eax);
            });
        }
        fault(0x75ce0, |c, put| {
            c.edx = END - 0x100;
            c.edi = 3;
            put(c.edx + 0xa8, 1);
            put(c.edx + 0xb4, c.eax);
        });
        fault(0x76640, |c, _| c.esp = END - 4);
        fault(0x76640, |c, _| c.esp = BASE - 4);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn stream_candidate_order() {
        normal(0x78a90, 6, |_, k, _, put| {
            put(SP, HARNESS_EXIT);
            put(SP + 4, 1);
            put(SP + 8, 2);
            put(SP + 12, BASE);
            put(
                BASE + 4,
                [
                    1.0_f32,
                    -2.0,
                    0.0,
                    f32::NAN,
                    f32::INFINITY,
                    f32::from_bits(1),
                ][k as usize]
                    .to_bits(),
            );
            put(
                BASE + 8,
                [0.0_f32, 0.0, -0.0, 2.0, f32::NAN, 1.0][k as usize].to_bits(),
            );
        });
        for sp in [END - 12, BASE - 12, BASE - 8] {
            fault(0x78a90, |c, _| c.esp = sp);
        }
        for arg in [4, 8] {
            fault(0x78a90, |_, put| {
                put(SP + 12, BASE);
                put(SP + arg, (END - BASE) / 4);
            });
        }
        for value in [0, 1.0_f32.to_bits()] {
            fault(0x78a90, |c, put| {
                c.esp = BASE - 4;
                put(BASE + 4, 1);
                put(BASE + 8, BASE + 16);
                put(BASE + 20, value);
            });
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn packet_size() {
        normal(0x936c0, 8, |_, k, c, put| {
            put(SP, HARNESS_EXIT);
            c.edi = BASE;
            put(BASE, if k & 1 == 0 { 3 } else { 1 });
            put(
                BASE + 0x1c,
                [0, 1, 7, 8, 9, 0xffff_fff9, u32::MAX, 0x7fff_ffff][k as usize],
            );
            put(BASE + 0x620, 0x7fff_ffe0);
        });
        fault(0x936c0, |c, _| c.edi = END);
        fault(0x936c0, |c, _| c.edi = END - 0x1c);
        for kind in [1, 3] {
            fault(0x936c0, |c, put| {
                c.edi = BASE;
                c.esp = BASE;
                put(BASE, kind);
            });
            fault(0x936c0, |c, put| {
                c.edi = END - 0x620;
                put(c.edi, kind);
                put(c.edi + 0x1c, 5);
            });
            fault(0x936c0, |c, put| {
                c.edi = BASE;
                c.esp = END;
                put(BASE, kind);
            });
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn outgoing_ring_and_sent_size() {
        for entry in [0x966d0, 0x96810] {
            normal(
                entry,
                if entry == 0x966d0 { 8 } else { 5 },
                |_, k, c, put| {
                    put(SP, HARNESS_EXIT);
                    c.ecx = BASE;
                    c.eax = [11, 12, 15, 16, 13, 10, 17, 11][k as usize];
                    c.edi = 411;
                    put(BASE + 0x2c, 8);
                    put(BASE + 0x30, 16);
                    put(BASE + 0x34, 10);
                    put(BASE + 0x3c, if k == 4 { 0xffff_fffc } else { 6 });
                    put(BASE + 0x40, if k == 1 || k == 7 { 0 } else { 6 });
                    put(BASE + 0x48, 0x7fff_ffff);
                },
            );
            fault(entry, |c, _| c.esp = BASE);
            fault(entry, |c, _| c.ecx = END - 0x34);
            fault(entry, |c, _| c.ecx = BASE - 0x34);
            fault(entry, |c, put| {
                c.ecx = END - 0x40;
                put(c.ecx + 0x30, c.eax);
            });
            // The ring head lies between the already-read count and
            // retired sequence. Exercise both head paths at the divisor.
            for count in [0, 1] {
                fault(entry, |c, put| {
                    c.ecx = BASE - 0x30;
                    c.eax = 3;
                    put(BASE, 4);
                    put(BASE + 12, 0x7fff_ffff);
                    put(BASE + 16, count);
                });
            }
            fault(entry, |c, put| {
                c.esp = END;
                c.eax = 1;
                put(BASE + 0x30, 1);
                put(BASE + 0x40, 1);
                put(BASE + 0x2c, 8);
            });
        }
        fault(0x966d0, |c, _| {
            c.esp = END;
            c.eax = 0;
        });
        fault(0x96810, |c, _| c.eax = 0);
        fault(0x96810, |c, put| {
            c.ecx = END - 0x100;
            c.eax = 1;
            put(c.ecx + 0x30, 1);
            put(c.ecx + 0x40, 1);
            put(c.ecx + 0x2c, 8);
        });
        fault(0x96810, |c, put| {
            // A negative signed remainder brings the packet into the
            // mapped span while the trailing byte counter stays outside.
            c.ecx = END - 0x48;
            c.eax = 1;
            put(c.ecx + 0x30, 1);
            put(c.ecx + 0x40, 1);
            put(c.ecx + 0x3c, (-32_i32) as u32);
            put(c.ecx + 0x2c, 64);
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn owner_binding_and_removal() {
        normal(0x75a90, 4, |_, k, c, put| {
            put(SP, HARNESS_EXIT);
            c.eax = k;
            c.edi = BASE;
            c.edx = BASE + 0x300;
            c.ecx = if k == 3 {
                BASE + 36 * k + 36
            } else {
                BASE + 0x400
            };
            put(SP + 4, if k == 1 { u32::MAX } else { k });
            put(SP + 8, 77);
        });
        fault(0x75a90, |c, _| c.esp = BASE);
        for arg in [4, 8] {
            fault(0x75a90, |c, _| {
                c.eax = 0;
                c.edi = BASE;
                c.esp = END - arg;
            });
        }
        for word in 0..2 {
            fault(0x75a90, |c, _| {
                c.eax = 0;
                c.edi = BASE;
                c.edx = END - word * 4;
            });
        }
        for word in 0..4 {
            fault(0x75a90, |c, _| {
                c.eax = 0;
                c.edi = BASE;
                c.edx = BASE;
                c.ecx = END - word * 4;
            });
        }
        for word in 0..8 {
            fault(0x75a90, |c, _| {
                c.eax = 0;
                c.edi = END - 24 - word * 4;
                c.edx = BASE;
            });
        }
        fault(0x75a90, |c, put| {
            c.eax = 0;
            c.edi = END - 24;
            put(SP + 4, u32::MAX);
        });
    }
}
