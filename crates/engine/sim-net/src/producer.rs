//! Retail's control producer, on Rust-owned data (docs/live/netcode-options.md,
//! "Control producer"). After each tick the host copies every player's tick
//! record into the area of every client view, as a `0x34`-byte forwarded
//! record (the slots [`control`](crate::control) sends), and the host
//! drives a unit from the newest control that came, or from the last one for
//! up to two seconds.
//!
//! | Retail | Here |
//! |---|---|
//! | `0x823d0`, the packer of an entry (`esi = out`; push src, unit) | [`pack_entry`] |
//! | `0x824d0`, the packer of a control (`esi = src`, `edx = out`; push unit) | [`pack_control`] |
//! | `0x69a00`, the entries' forwarding | [`close_entries`] |
//! | `0x69b50`, the controls' forwarding | [`close_controls`] |
//! | `0x84990`, the newest control, reused for up to 2 s | [`newest`] |
//! | `0x825e0`, the forwarded record back into an entry (over `0x14d040`) | [`unpack`] |
//! | `0x14d0a0`, the entry's validity | [`valid`] |
//! | `0x69470`, the peer walk | [`walk`] |
//!
//! What stays behind a [`Units`] method is not here: the packers' tail
//! `0x82d20` (the unit's weapons and triggers), the unit-moving test
//! `0x1a1d55`, the player's unit, the unit's weapon words and the tied-handle
//! lookup `0xa58d0`. The bridge answers each from the `World`; one it has not
//! ported is a `logging::gap!` there, answering as an absent unit would.
//!
//! The forwarded record is retail's own bytes ([`Forwarded`]): the `+0x10`
//! flag byte, the weapon words at `+0x12` and `+0x16`, the marks from `+0x18`
//! and the tail from `+0x20`.

use crate::control::NONE;

/// A forwarded record's bytes.
pub const FORWARD_BYTES: usize = 0x34;
/// An entry of the tick record (`0x69a00`'s `eax + 0x5c * slot`).
pub const ENTRY_BYTES: usize = 0x5c;
/// A control of the tick record (`0x69b50`'s `eax + 0x7c * slot`).
pub const CONTROL_BYTES: usize = 0x7c;
/// A state record of a peer's area (`+0x720` of the area, `0x40` bytes a slot).
pub const STATE_BYTES: usize = 0x40;
/// Network slots a machine has (entries and controls alike).
pub const SLOTS: usize = 16;
/// Peers a network block holds.
pub const PEERS: usize = 15;
/// The peer kind that takes the forwarded records.
pub const KIND_CLIENT: u8 = 4;
/// The slot a forwarded control goes to is its index plus this.
pub const CONTROL_SLOT_BASE: u32 = 0x10;

/// A record kept as retail's bytes, with little-endian reads and writes at
/// an offset.
macro_rules! record {
    ($name:ident, $n:expr) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name(pub [u8; $n]);

        impl Default for $name {
            fn default() -> Self {
                Self([0; $n])
            }
        }

        #[allow(dead_code)]
        impl $name {
            pub fn u8(&self, at: usize) -> u8 {
                self.0[at]
            }
            pub fn u16(&self, at: usize) -> u16 {
                u16::from_le_bytes([self.0[at], self.0[at + 1]])
            }
            pub fn u32(&self, at: usize) -> u32 {
                u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
            }
            pub fn f32(&self, at: usize) -> f32 {
                f32::from_bits(self.u32(at))
            }
            pub fn set_u8(&mut self, at: usize, v: u8) {
                self.0[at] = v;
            }
            pub fn set_u16(&mut self, at: usize, v: u16) {
                self.0[at..at + 2].copy_from_slice(&v.to_le_bytes());
            }
            pub fn set_u32(&mut self, at: usize, v: u32) {
                self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    };
}

record!(Forwarded, FORWARD_BYTES);
record!(Entry, ENTRY_BYTES);
record!(Control, CONTROL_BYTES);
record!(State, STATE_BYTES);

impl Forwarded {
    /// Sets or clears bit `n` of the flag byte `+0x10`.
    fn flag(&mut self, n: u8, on: bool) {
        let b = self.0[0x10];
        self.0[0x10] = if on { b | 1 << n } else { b & !(1 << n) };
    }
}

impl Entry {
    /// `0x14d040`: a blank entry, its ids and words `-1`.
    pub fn blank() -> Self {
        let mut e = Self::default();
        e.set_u16(0x1e, 0xffff);
        e.set_u8(0x20, 0xff);
        e.set_u8(0x21, 0xff);
        e.set_u16(0x22, 0xffff);
        e.set_u16(0x24, 0xffff);
        e.set_u32(0x2c, NONE);
        e.set_u32(0x30, NONE);
        e.set_u32(0x34, NONE);
        e.set_u32(0x38, NONE);
        e.set_u32(0x3c, NONE);
        e
    }
}

/// What the packers read of a unit's object: the dword at `+0x210` (two
/// weapon words and two bytes) and the signed byte at `+0x240`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnitFacts {
    pub weapons: u32,
    pub aux: i8,
}

/// The world the producer reads, per unit (entity ids, `NONE` for none).
pub trait Units {
    /// `object + 0x210`, `object + 0x240` of the unit.
    fn facts(&self, unit: u32) -> UnitFacts;
    /// `0x1a1d55`.
    fn moving(&mut self, unit: u32) -> bool;
    /// `0x82d20(eax = unit; push src, out)`: clears the out record's
    /// `+0x18..0x1c`, `+0x20`, `+0x24`, `+0x30`, `+0x31`, sets `+0x28`,
    /// `+0x2c` to `-1`, and for a unit marks the weapons' flags. `src` is the
    /// input from its tail (`+0x34` of an entry, `+0x58` of a control).
    fn tail(&mut self, unit: u32, src: &[u8], out: &mut Forwarded);
    /// The unit a player datum holds (`player + 0x2c`), `NONE` for none.
    fn player_unit(&self, datum: u32) -> u32;
    /// `0xa58d0(handle)`: the id a tied handle names, `NONE` for none.
    fn tied(&mut self, handle: u32) -> u32;
}

/// `0x823d0`: an entry packed with its unit's state.
pub fn pack_entry(src: &Entry, unit: u32, units: &mut dyn Units) -> Forwarded {
    let mut out = Forwarded::default();
    for k in 0..4 {
        out.set_u32(4 * k, src.u32(4 + 4 * k));
    }
    let buttons = src.u32(0);
    out.flag(0, buttons & 1 != 0);
    out.flag(1, buttons & 2 != 0);
    out.flag(2, buttons & 0x800 != 0);
    out.flag(3, buttons & 0x4000 != 0);
    if unit != NONE {
        let f = units.facts(unit);
        out.set_u32(0x12, f.weapons);
        out.set_u16(0x16, i16::from(f.aux) as u16);
        out.set_u8(0x32, u8::from(units.moving(unit)));
    } else {
        out.set_u16(0x12, 0xffff);
        out.set_u8(0x14, 0xff);
        out.set_u8(0x15, 0xff);
        out.set_u16(0x16, 0xffff);
    }
    if src.u16(0x1e) == out.u16(0x12) {
        out.set_u32(0x12, src.u32(0x1e));
    }
    let word = src.u16(0x24);
    if word != 0xffff {
        out.set_u16(0x16, word);
    }
    if out.u8(0x14) != 0xff && out.u8(0x14) == out.u8(0x15) {
        out.set_u8(0x15, 0xff);
    }
    units.tail(unit, &src.0[0x34..], &mut out);
    out
}

/// `2 pi`, `[0x43f17c]`.
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);

/// A control's facing: the two angles retail computes from the vector at
/// `+0x34` with `fpatan` under the tick's control word, `atan2(y, x)` and
/// `atan2(z, sqrt(y y + x x))`, each rounded to binary32.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facing {
    pub yaw: f32,
    pub pitch: f32,
}

impl Facing {
    /// The angles in f64 and rounded (the host's `atan2`; a last-bit
    /// difference from the x87 is the host's transcendental).
    pub fn of(src: &Control) -> Self {
        let (x, y, z) = (f64::from(src.f32(0x34)), f64::from(src.f32(0x38)), f64::from(src.f32(0x3c)));
        Self { yaw: y.atan2(x) as f32, pitch: z.atan2((y * y + x * x).sqrt()) as f32 }
    }
}

/// `0x824d0`: a control packed with its unit's state. A yaw below zero gets
/// a turn added.
pub fn pack_control(src: &Control, unit: u32, facing: Facing, units: &mut dyn Units) -> Forwarded {
    let mut out = Forwarded::default();
    let yaw = if 0.0 > facing.yaw { facing.yaw + TWO_PI } else { facing.yaw };
    out.set_u32(0, yaw.to_bits());
    out.set_u32(4, facing.pitch.to_bits());
    out.set_u32(8, src.u32(0x14));
    out.set_u32(0xc, src.u32(0x18));
    let flags = src.u8(0x10);
    out.flag(0, flags & 1 != 0);
    out.flag(1, flags & 2 != 0);
    let word = src.u32(0x10);
    out.flag(2, word & 0x800 != 0);
    out.flag(3, word & 0x4000 != 0);
    let weapon = units.facts(unit).weapons;
    out.set_u32(0x12, weapon);
    if src.u16(6) == weapon as u16 {
        out.set_u32(0x12, src.u32(6));
    }
    out.set_u16(0x16, src.u16(0xc));
    units.tail(unit, &src.0[0x58..], &mut out);
    out
}

/// A peer's area: the pending mask the producer sets (`+0x10`), the mask the
/// reader takes by (`+0x14`) and 32 forwarded records from `+0x18`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub pending: u32,
    pub received: u32,
    pub records: [Forwarded; 32],
    /// The mask of state records received (`+0x71c`).
    pub states_received: u32,
    /// The 32 state records from `+0x720`, `0x40` bytes each.
    pub states: [State; 32],
}

impl Area {
    /// `0x69a00`'s copy: the record and its pending bit.
    fn store(&mut self, slot: u32, record: &Forwarded) {
        self.records[(slot & 31) as usize] = *record;
        self.pending |= 1u32.wrapping_shl(slot);
    }

    /// What `0x69110` does to a state record before applying it: the record
    /// when its bit in the mask at `+0x71c` is set, the bit then cleared.
    pub fn take_state(&mut self, slot: u32) -> Option<State> {
        let bit = 1u32.wrapping_shl(slot);
        if self.states_received & bit == 0 {
            return None;
        }
        self.states_received &= !bit;
        Some(self.states[(slot & 31) as usize])
    }

    /// `0x8b7f0(ebx = area, ecx = slot; push out)`: the record when its
    /// received bit is set, the bit then cleared.
    pub fn take(&mut self, slot: u32) -> Option<Forwarded> {
        let bit = 1u32.wrapping_shl(slot);
        if self.received & bit == 0 {
            return None;
        }
        let record = self.records[(slot & 31) as usize];
        self.received &= !bit;
        Some(record)
    }
}

/// A network block's peer: its kind (`+2`), address (`+0x14`, six bytes) and
/// area (`[+8] + 0x5098`; `None` where retail's pointer makes it zero).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    pub kind: u8,
    pub address: [u8; 6],
    pub area: Option<Area>,
}

/// A machine's network slot: `index` (`NONE` when unused), the player datum
/// (for a control, the unit) and the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetSlot {
    pub index: u32,
    pub player: u32,
    pub address: [u8; 6],
}

impl Default for NetSlot {
    fn default() -> Self {
        Self { index: NONE, player: NONE, address: [0; 6] }
    }
}

/// `0x69470`: the next peer from `*at` on whose kind has its bit in `mask`;
/// `*at` moves past it. `at` starts at 0.
pub fn walk(peers: &[Option<Peer>; PEERS], mask: u32, at: &mut i32) -> Option<usize> {
    while *at >= 0 && (*at as usize) < PEERS {
        let i = *at as usize;
        *at += 1;
        if let Some(p) = &peers[i]
            && mask & 1u32.wrapping_shl(u32::from(p.kind)) != 0
        {
            return Some(i);
        }
    }
    None
}

/// `0x69a00(eax = entries; push network, mask)`: each slot in use whose bit
/// is in `mask` packs its entry with its player's unit; a player without a
/// unit is passed over (after the pack, whose tail has its effects), else
/// every client whose address is not the slot's own is given the record.
pub fn close_entries(slots: &[NetSlot; SLOTS], entries: &[Entry; SLOTS], mask: u32, peers: &mut [Option<Peer>; PEERS], units: &mut dyn Units) {
    for i in 0..SLOTS {
        let slot = &slots[i];
        if slot.index == NONE || mask & (1 << i) == 0 {
            continue;
        }
        let unit = units.player_unit(slot.player);
        let packed = pack_entry(&entries[i], unit, units);
        if units.player_unit(slot.player) == NONE {
            continue;
        }
        let mut at = 0;
        while let Some(p) = walk(peers, 1 << KIND_CLIENT, &mut at) {
            let peer = peers[p].as_mut().expect("the walk names a peer");
            if peer.address != slot.address
                && let Some(area) = peer.area.as_mut()
            {
                area.store(slot.index, &packed);
            }
        }
    }
}

/// `0x69b50(eax = controls; push network, set)`: each control slot in use
/// whose bit is in `set` packs its control with the unit at the slot's `+4`
/// (`NetSlot::player` here) and gives it to every client at index `slot
/// dword + 0x10`.
pub fn close_controls(slots: &[NetSlot; SLOTS], controls: &[Control; SLOTS], set: u32, peers: &mut [Option<Peer>; PEERS], units: &mut dyn Units) {
    for i in 0..SLOTS {
        let slot = &slots[i];
        if slot.index == NONE || set & (1 << i) == 0 {
            continue;
        }
        let packed = pack_control(&controls[i], slot.player, Facing::of(&controls[i]), units);
        let index = slot.index.wrapping_add(CONTROL_SLOT_BASE);
        let mut at = 0;
        while let Some(p) = walk(peers, 1 << KIND_CLIENT, &mut at) {
            if let Some(area) = peers[p].as_mut().and_then(|p| p.area.as_mut()) {
                area.store(index, &packed);
            }
        }
    }
}

/// `0x825e0(esi = out, edi = packed)` over a blank entry (`0x14d040`): the
/// forwarded record back into an entry.
pub fn unpack(packed: &Forwarded, units: &mut dyn Units) -> Entry {
    let mut e = Entry::blank();
    e.set_u32(4, packed.u32(0));
    e.set_u32(8, packed.u32(4));
    e.set_u32(0xc, packed.u32(8));
    e.set_u32(0x10, packed.u32(0xc));
    let mut buttons = 0u32;
    let mut set = |on: bool, bit: u32| {
        if on {
            buttons |= bit;
        }
    };
    let f = packed.u8(0x10);
    set(f & 1 != 0, 1);
    set(f & 2 != 0, 2);
    set(f & 4 != 0, 0x800);
    set(f & 8 != 0, 0x4000);
    set(packed.u8(0x18) != 0, 0x4_0000);
    set(packed.u8(0x19) != 0, 0x8_0000);
    set(packed.u8(0x1a) != 0, 0x80_0000);
    set(packed.u8(0x1b) != 0, 0x100_0000);
    e.set_u32(0x1e, packed.u32(0x12));
    e.set_u16(0x24, packed.u16(0x16));
    if packed.f32(0x20) > 0.0 || packed.f32(0x24) > 0.0 {
        let handle = packed.u32(0x28);
        if handle != NONE {
            let id = units.tied(handle);
            if id != NONE {
                e.set_u32(0x34, id);
                e.set_u32(0x38, packed.u32(0x2c));
                e.set_u32(0x50, packed.u32(0x20));
                e.set_u32(0x54, packed.u32(0x24));
            }
        }
    }
    set(packed.u8(0x30) != 0, 0x4000_0000);
    set(packed.u8(0x31) != 0, 0x8000_0000);
    e.set_u32(0, buttons);
    e.set_u8(0x58, packed.u8(0x32));
    e
}

/// `0x14d0a0(ecx = entry)`: whether the entry's values are ones the host may
/// drive a unit with: floats finite, the fraction and the axes in range, the
/// weapon indices in range, the trigger values in `0..=1`.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn valid(e: &Entry) -> bool {
    let finite = |at: usize| e.u32(at) & 0x7f80_0000 != 0x7f80_0000;
    if !(finite(8) && finite(4) && finite(0x14) && finite(0x18)) {
        return false;
    }
    let f14 = e.f32(0x14);
    if !(f14 >= 0.0) || 1.0 < f14 {
        return false;
    }
    if !(finite(0xc) && finite(0x10)) {
        return false;
    }
    for at in [0xc, 0x10] {
        let v = e.f32(at);
        if v < -1.0 || 1.0 < v {
            return false;
        }
    }
    // Two bytes: -1, or 0 to 3, and not the same index.
    let (a, b) = (e.u8(0x20) as i8, e.u8(0x21) as i8);
    for v in [a, b] {
        if v != -1 && !(0..4).contains(&v) {
            return false;
        }
    }
    if a != -1 && a == b {
        return false;
    }
    let w = e.u16(0x22) as i16;
    if w != -1 && !(0..2).contains(&w) {
        return false;
    }
    let w = e.u16(0x24) as i16;
    if w != -1 && !(0..4).contains(&w) {
        return false;
    }
    if e.u8(0x1d) & 0xfe != 0 {
        return false;
    }
    let (t0, t1) = (e.f32(0x50), e.f32(0x54));
    let in_range = |v: f32| (0.0..=1.0).contains(&v);
    if !(in_range(t0) && in_range(t1)) {
        return false;
    }
    let zero = t0 == 0.0 && t1 == 0.0;
    if !(zero && e.u8(0x4c) & 1 == 0) && e.u32(0x34) == NONE {
        return false;
    }
    let kind = e.u16(0x28) as i16;
    if !(0..9).contains(&kind) {
        return false;
    }
    !(kind != 0 && e.u32(0x2c) == NONE)
}

/// What `0x84990` is asked: a machine's control (`req + 0` its slot, `+8`
/// its kind, `+0x18` the address, `[+0x20] + 8` the network block's mode, `+0x28`
/// the tick of the last record, `+0x2c` the entry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub slot: u32,
    pub kind: i32,
    pub address: [u8; 6],
    /// The network block's mode (`[req + 0x20] + 8`).
    pub source_kind: i32,
    /// `-1` for none.
    pub stamp: i32,
    pub entry: Entry,
}

/// The game time `[0x510c54]`: `+4` seconds a tick, `+8` the tick.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    pub seconds_per_tick: f32,
    pub tick: i32,
}

/// `[0x4ced44]`, the age past which the last control is not reused: 2 s.
pub const REUSE_SECONDS: f32 = 2.0;

/// `0x84990(req; push out)`: for a request of kind 4 or 5 the view is found
/// by the address (`0x6ad40`: the first of kinds 2 and 4 with it), or, in a
/// network mode of 3 or 5, the first of kinds 1 and 3 (`0x6acb0`); a record
/// received in its area ([`Area::take`]) is unpacked into the request's
/// entry and stamped with the tick. Then, unless the request's kind is 2,
/// while it holds a stamp younger than [`REUSE_SECONDS`] and a [`valid`]
/// entry, the entry is the answer: the host reuses the newest control.
pub fn newest(req: &mut Request, peers: &mut [Option<Peer>; PEERS], time: Time, units: &mut dyn Units) -> Option<Entry> {
    if (4..=5).contains(&req.kind) {
        let by_source = matches!(req.source_kind, 3 | 5);
        let mask = if by_source { 0xa } else { 0x14 };
        let mut at = 0;
        let mut found = None;
        while let Some(p) = walk(peers, mask, &mut at) {
            if by_source || peers[p].as_ref().is_some_and(|p| p.address == req.address) {
                found = Some(p);
                break;
            }
        }
        if let Some(area) = found.and_then(|p| peers[p].as_mut()).and_then(|p| p.area.as_mut())
            && let Some(record) = area.take(req.slot)
        {
            req.entry = unpack(&record, units);
            req.stamp = time.tick;
        }
    }
    if req.kind != 2 && req.stamp != -1 {
        let age = time.tick.wrapping_sub(req.stamp) as f32 * time.seconds_per_tick;
        if REUSE_SECONDS > age && valid(&req.entry) {
            return Some(req.entry);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Stub {
        tails: u32,
    }

    impl Units for Stub {
        fn facts(&self, _: u32) -> UnitFacts {
            UnitFacts { weapons: 0x0302_0001, aux: -2 }
        }
        fn moving(&mut self, _: u32) -> bool {
            true
        }
        fn tail(&mut self, _: u32, _: &[u8], out: &mut Forwarded) {
            self.tails += 1;
            out.set_u32(0x28, NONE);
            out.set_u32(0x2c, NONE);
        }
        fn player_unit(&self, datum: u32) -> u32 {
            if datum == 7 { NONE } else { 0x1000_0001 }
        }
        fn tied(&mut self, _: u32) -> u32 {
            NONE
        }
    }

    fn client(address: u8) -> Option<Peer> {
        Some(Peer { kind: KIND_CLIENT, address: [address; 6], area: Some(Area::default()) })
    }

    #[test]
    fn an_entry_forwards_to_every_client_but_its_own_machine() {
        let mut slots = [NetSlot::default(); SLOTS];
        slots[2] = NetSlot { index: 2, player: 1, address: [1; 6] };
        let mut entries = [Entry::default(); SLOTS];
        entries[2].set_u32(0, 0x4001);
        let mut peers: [Option<Peer>; PEERS] = Default::default();
        peers[0] = client(1);
        peers[3] = client(2);
        close_entries(&slots, &entries, 1 << 2, &mut peers, &mut Stub::default());
        assert_eq!(peers[0].as_ref().unwrap().area.as_ref().unwrap().pending, 0);
        let area = peers[3].as_ref().unwrap().area.as_ref().unwrap();
        assert_eq!(area.pending, 1 << 2);
        assert_eq!(area.records[2].u8(0x10), 0b1001);
        assert_eq!(area.records[2].u8(0x32), 1);
    }

    #[test]
    fn a_player_without_a_unit_is_packed_and_not_forwarded() {
        let mut slots = [NetSlot::default(); SLOTS];
        slots[0] = NetSlot { index: 0, player: 7, address: [1; 6] };
        let mut peers: [Option<Peer>; PEERS] = Default::default();
        peers[1] = client(2);
        let mut units = Stub::default();
        close_entries(&slots, &[Entry::default(); SLOTS], 1, &mut peers, &mut units);
        assert_eq!(units.tails, 1);
        assert_eq!(peers[1].as_ref().unwrap().area.as_ref().unwrap().pending, 0);
    }

    #[test]
    fn a_control_goes_to_the_slot_sixteen_on() {
        let mut slots = [NetSlot::default(); SLOTS];
        slots[1] = NetSlot { index: 1, player: 5, address: [0; 6] };
        let controls = [Control::default(); SLOTS];
        let mut peers: [Option<Peer>; PEERS] = Default::default();
        peers[0] = client(9);
        close_controls(&slots, &controls, 2, &mut peers, &mut Stub::default());
        let area = peers[0].as_ref().unwrap().area.as_ref().unwrap();
        assert_eq!(area.pending, 1 << 17);
    }

    #[test]
    fn a_blank_entry_is_valid_and_a_nan_is_not() {
        assert!(valid(&Entry::blank()));
        let mut e = Entry::blank();
        e.set_u32(8, f32::NAN.to_bits());
        assert!(!valid(&e));
    }

    fn request(stamp: i32) -> Request {
        Request { slot: 3, kind: 4, address: [2; 6], source_kind: 1, stamp, entry: Entry::blank() }
    }

    #[test]
    fn the_last_control_is_reused_for_two_seconds() {
        let mut peers: [Option<Peer>; PEERS] = Default::default();
        let t = |tick| Time { seconds_per_tick: 1.0 / 30.0, tick };
        let mut units = Stub::default();
        assert!(newest(&mut request(100), &mut peers, t(159), &mut units).is_some());
        assert!(newest(&mut request(100), &mut peers, t(160), &mut units).is_none());
        assert!(newest(&mut request(-1), &mut peers, t(10), &mut units).is_none());
        let mut host = request(100);
        host.kind = 2;
        assert!(newest(&mut host, &mut peers, t(101), &mut units).is_none());
    }

    #[test]
    fn a_received_record_is_taken_once_and_stamped() {
        let mut peers: [Option<Peer>; PEERS] = Default::default();
        peers[4] = client(2);
        let area = peers[4].as_mut().unwrap().area.as_mut().unwrap();
        area.received = 1 << 3;
        area.records[3].set_u32(0, 0.5f32.to_bits());
        // A blank entry's packed `+0x1e` dword (0xffff, and no weapon at
        // `+0x20` or `+0x21`): two zero indices would be the same weapon,
        // which `valid` refuses.
        area.records[3].set_u32(0x12, NONE);
        let mut req = request(-1);
        let time = Time { seconds_per_tick: 1.0 / 30.0, tick: 50 };
        let got = newest(&mut req, &mut peers, time, &mut Stub::default()).expect("a fresh record");
        assert_eq!(got.f32(4), 0.5);
        assert_eq!(req.stamp, 50);
        assert_eq!(peers[4].as_ref().unwrap().area.as_ref().unwrap().received, 0);
    }
}
