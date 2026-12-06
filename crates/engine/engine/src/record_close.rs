//! The close's peer callees that are Rust (`h2 disasm` for each address;
//! their differentials are `tests/record_differential.rs`):
//!
//! | Function | Port |
//! |---|---|
//! | `0x69470`, the peer walk | [`PeerWalk`] |
//! | `0x69a00`, the entries' forwarding, with the packer `0x823d0` | [`close_entries`] |
//! | `0x69b50`, the controls' forwarding, with the packer `0x824d0` | [`close_controls`] |
//! | `0x82d20`, the packers' tail, with `0x82b70`, `0x82c10`, `0x82ac0` and the leaves `0xc7100`, `0xa5930`, `0xa5980` | `pack_tail` |
//! | `0x1a1d55`, the unit-moving test | [`unit_moving`] |
//!
//! `0x69880` is the walk over the peers of kind 2 in Rust ([`PeerWalk`]) and
//! one guest call a peer, the update's send `0x860b0` (the network send
//! stack `0x75e80`, `0x7b140` and `0x95580` below it is not Rust).
//!
//! Each reads and writes guest memory only through the [`GuestMemory`] it is
//! given. The x87 steps (the controls' facing, `fpatan` over a
//! `sqrt`) run on [`x87::F80`] under the tick's control word `0x27f`, the
//! way the retail code's sequence leaves each stack value.

use guest_layout::memory::{GuestMemory, MemFault};
use x87::{F80, Mode};

use crate::envelope::NETWORK;
use crate::players_phases::{object_of, slot_id};
use crate::render::object_lighting::blend::{typed_body, velocity};

/// `[0x4e8c24]`: the players' header; `+0x44` the data, `0x21c` bytes a player.
const PLAYERS: u32 = 0x004e_8c24;
const PLAYER_BYTES: u32 = 0x21c;
/// A player's unit handle.
const PLAYER_UNIT: u32 = 0x2c;
/// `[0x4e3b44]`: the tag table, 16 bytes an entry with the data at `+8`.
const TAGS: u32 = 0x004e_3b44;
/// `[0x4e034c]` and `[0x510c94]`: the two records the moving test's
/// threshold comes from.
const MOVING_A: u32 = 0x004e_034c;
const MOVING_B: u32 = 0x0051_0c94;
/// The moving test's two scales and the full turn.
const SCALE_Z: u32 = 0x0045_e1f4;
const SCALE_THRESHOLD: u32 = 0x0045_e1f0;
const TURN: u32 = 0x0043_f17c;

/// The peers: `+0x40` of the network block, fifteen view pointers.
const PEERS: u32 = 0x40;
const PEER_COUNT: i32 = 15;
/// A view's kind byte, address (six bytes) and record area pointer.
const VIEW_KIND: u32 = 2;
const VIEW_ADDRESS: u32 = 0x14;
const VIEW_AREA: u32 = 8;
/// The area's offset to the forwarded records: `0x5098`, a mask word at
/// `+0x10` and `0x34` bytes a slot from `+0x18`.
const AREA: u32 = 0x5098;
const MASK_AT: u32 = 0x10;
const SLOTS_AT: u32 = 0x18;
const SLOT_BYTES: u32 = 0x34;
/// The forwarded record's size in dwords.
const PACKED: usize = 13;
/// The network slots: the entries' (`+0x7c`, `0x88` bytes) and the
/// controls' (`+0x8fc`, `0x90` bytes), sixteen each.
const ENTRY_SLOTS: u32 = 0x7c;
const ENTRY_SLOT_BYTES: u32 = 0x88;
const CONTROL_SLOTS: u32 = 0x8fc;
const CONTROL_SLOT_BYTES: u32 = 0x90;
/// The tick record's entries' and controls' strides.
const ENTRY_BYTES: u32 = 0x5c;
const CONTROL_BYTES: u32 = 0x7c;
/// Peers of kind 4 (the clients) take the forwarded records.
const CLIENTS: u32 = 0x10;

const NONE: u32 = u32::MAX;

fn bit(i: u32) -> u32 {
    1u32.wrapping_shl(i)
}

/// The control word the tick runs the x87 under: 53-bit precision.
fn mode() -> Mode {
    Mode::from_cw(0x027f)
}

/// `0x69470(esi = {mask, index}, edi = network; push out)`: the next peer
/// view whose kind byte (`+2`) has its bit in `mask`, from `index` on. The
/// walk reads fifteen pointers and keeps its place in `index`.
#[derive(Clone, Copy, Debug)]
pub struct PeerWalk {
    mask: u32,
    index: i32,
}

impl PeerWalk {
    pub fn new(mask: u32) -> Self {
        PeerWalk { mask, index: 0 }
    }

    pub fn next(&mut self, m: &dyn GuestMemory, network: u32) -> Result<Option<u32>, MemFault> {
        if self.index < 0 {
            return Ok(None);
        }
        loop {
            if self.index >= PEER_COUNT {
                return Ok(None);
            }
            let view = m.u32(network.wrapping_add(PEERS).wrapping_add((self.index as u32).wrapping_mul(4)))?;
            self.index += 1;
            if view != 0 {
                let kind = m.u8(view.wrapping_add(VIEW_KIND))?;
                if self.mask & bit(u32::from(kind)) != 0 {
                    return Ok(Some(view));
                }
            }
            if self.index < 0 {
                return Ok(None);
            }
        }
    }
}

/// The forwarded record, `0x34` bytes the packers build on the stack.
struct Packed([u8; PACKED * 4]);

impl Packed {
    fn new() -> Self {
        Packed([0; PACKED * 4])
    }

    fn u32(&mut self, at: usize, v: u32) {
        self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn u16(&mut self, at: usize, v: u16) {
        self.0[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn get_u16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.0[at..at + 2].try_into().expect("two bytes"))
    }

    /// Sets (`on`) or clears bit `n` of the flags byte `+0x10`.
    fn flag(&mut self, n: u8, on: bool) {
        if on {
            self.0[0x10] |= 1 << n;
        } else {
            self.0[0x10] &= !(1 << n);
        }
    }
}

/// The players' array: the player's datum `index` names.
fn player(m: &dyn GuestMemory, index: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
    Ok(data.wrapping_add((index & 0xffff).wrapping_mul(PLAYER_BYTES)))
}

/// Stores a forwarded record in the view's area at `slot` and marks it:
/// `0x69a00`'s and `0x69b50`'s copy (`rep movsd` of thirteen dwords, then
/// `or [area + 0x10], 1 << slot`). An area pointer that makes the area's
/// address zero is skipped, as retail's `je`.
fn store(m: &mut dyn GuestMemory, view: u32, slot: u32, packed: &Packed) -> Result<(), MemFault> {
    let area = m.u32(view.wrapping_add(VIEW_AREA))?.wrapping_add(AREA);
    if area == 0 {
        return Ok(());
    }
    m.write(area.wrapping_add(SLOTS_AT).wrapping_add(slot.wrapping_mul(SLOT_BYTES)), &packed.0)?;
    let mask = m.u32(area.wrapping_add(MASK_AT))?;
    m.set_u32(area.wrapping_add(MASK_AT), mask | bit(slot))
}

/// `0x69a00(eax = entries; push network, mask)`: each of the sixteen
/// network slots (`+0x7c` of the network block, `0x88` bytes, in use when
/// its first dword is not `-1`) whose bit is in `mask` packs its record's
/// entry (`entries + 0x5c * slot`, [`pack_entry`]) with the unit of the
/// slot's player (the datum at slot `+4`); a player without a unit is
/// passed over, else every client peer (kind 4) whose address is not the
/// slot's own address (six bytes at slot `+0x18`) is given the record.
pub fn close_entries(m: &mut dyn GuestMemory, network: u32, entries: u32, mask: u32) -> Result<(), MemFault> {
    for i in 0..16u32 {
        let slot = network.wrapping_add(ENTRY_SLOTS).wrapping_add(ENTRY_SLOT_BYTES.wrapping_mul(i));
        let entry = entries.wrapping_add(ENTRY_BYTES.wrapping_mul(i));
        if m.u32(slot)? == NONE || mask & bit(i) == 0 {
            continue;
        }
        let at = player(m, m.u32(slot.wrapping_add(4))?)?;
        let unit = m.u32(at.wrapping_add(PLAYER_UNIT))?;
        let packed = pack_entry(m, entry, unit)?;
        if m.u32(at.wrapping_add(PLAYER_UNIT))? == NONE {
            continue;
        }
        let index = m.u32(slot)?;
        let address = m.bytes(slot.wrapping_add(0x18), 6)?;
        let mut walk = PeerWalk::new(CLIENTS);
        while let Some(view) = walk.next(m, network)? {
            if m.bytes(view.wrapping_add(VIEW_ADDRESS), 6)? != address {
                store(m, view, index, &packed)?;
            }
        }
    }
    Ok(())
}

/// `0x69b50(eax = controls; push network, set)`: each of the sixteen
/// control slots (`+0x8fc`, `0x90` bytes, in use when the first dword is not
/// `-1`) whose bit is in `set` packs its record (`controls + 0x7c * slot`,
/// [`pack_control`]) with the unit at slot `+4`, and gives it to every
/// client peer at index `slot dword + 0x10`.
pub fn close_controls(m: &mut dyn GuestMemory, network: u32, controls: u32, set: u32) -> Result<(), MemFault> {
    for i in 0..16u32 {
        let slot = network.wrapping_add(CONTROL_SLOTS).wrapping_add(CONTROL_SLOT_BYTES.wrapping_mul(i));
        let control = controls.wrapping_add(CONTROL_BYTES.wrapping_mul(i));
        if m.u32(slot)? == NONE || set & bit(i) == 0 {
            continue;
        }
        let unit = m.u32(slot.wrapping_add(4))?;
        let packed = pack_control(m, control, unit)?;
        let index = m.u32(slot)?.wrapping_add(0x10);
        let mut walk = PeerWalk::new(CLIENTS);
        while let Some(view) = walk.next(m, network)? {
            store(m, view, index, &packed)?;
        }
    }
    Ok(())
}

/// `0x823d0(esi = out; push src, unit)`: an entry's record packed with its
/// unit's state: the four floats `+4..+0x14` of `src`, the button flags
/// (`src` word bits 0, 1, 11 and 14 into the flag byte `+0x10`), the unit's
/// weapon words, then [`pack_tail`] over `src + 0x34`.
fn pack_entry(m: &mut dyn GuestMemory, src: u32, unit: u32) -> Result<Packed, MemFault> {
    let mut out = Packed::new();
    for k in 0..4 {
        out.u32(4 * k, m.u32(src.wrapping_add(4 + 4 * k as u32))?);
    }
    let buttons = m.u32(src)?;
    out.flag(0, buttons & 1 != 0);
    out.flag(1, buttons & 2 != 0);
    out.flag(2, buttons & 0x800 != 0);
    out.flag(3, buttons & 0x4000 != 0);
    if unit != NONE {
        let object = object_of(m, unit)?;
        out.u32(0x12, m.u32(object.wrapping_add(0x210))?);
        out.u16(0x16, i16::from(m.u8(object.wrapping_add(0x240))? as i8) as u16);
        out.0[0x32] = u8::from(unit_moving(m, unit)?);
    } else {
        out.u16(0x12, 0xffff);
        out.0[0x14] = 0xff;
        out.0[0x15] = 0xff;
        out.u16(0x16, 0xffff);
    }
    if m.u16(src.wrapping_add(0x1e))? == out.get_u16(0x12) {
        out.u32(0x12, m.u32(src.wrapping_add(0x1e))?);
    }
    let word = m.u16(src.wrapping_add(0x24))?;
    if word != 0xffff {
        out.u16(0x16, word);
    }
    if out.0[0x14] != 0xff && out.0[0x14] == out.0[0x15] {
        out.0[0x15] = 0xff;
    }
    pack_tail(m, unit, src.wrapping_add(0x34), &mut out)?;
    Ok(out)
}

/// `0x824d0(esi = src, edx = out; push unit)`: a control's record packed
/// with its unit's state: the facing's two angles from the vector at `src +
/// 0x34` (yaw `atan2(y, x)` raised by a turn when below zero, pitch
/// `atan2(z, sqrt(y*y + x*x))`, each rounded to binary32 from the x87), two
/// floats, the flags, the unit's two words, then [`pack_tail`] over `src +
/// 0x58`.
fn pack_control(m: &mut dyn GuestMemory, src: u32, unit: u32) -> Result<Packed, MemFault> {
    let object = object_of(m, unit)?;
    let mut out = Packed::new();
    let mode = mode();
    let at = |o: u32| src.wrapping_add(o);
    let single = |m: &dyn GuestMemory, o: u32| -> Result<F80, MemFault> { Ok(F80::from_f32_bits(m.u32(at(o))?)) };
    let (x, y, z) = (single(&*m, 0x34)?, single(&*m, 0x38)?, single(&*m, 0x3c)?);
    let yaw = x87::patan(y, x).0.to_f32_bits(mode).0;
    let flat = x87::sqrt(x87::add(x87::mul(y, y, mode).0, x87::mul(x, x, mode).0, mode).0, mode).0;
    let pitch = x87::patan(z, flat).0.to_f32_bits(mode).0;
    // `comiss 0, yaw; jbe`: a negative yaw (ordered) gets a turn.
    let yaw = if 0.0 > f32::from_bits(yaw) { (f32::from_bits(yaw) + m.f32(TURN)?).to_bits() } else { yaw };
    out.u32(0, yaw);
    out.u32(4, pitch);
    out.u32(8, m.u32(at(0x14))?);
    out.u32(0xc, m.u32(at(0x18))?);
    let flags = m.u8(at(0x10))?;
    out.flag(0, flags & 1 != 0);
    out.flag(1, flags & 2 != 0);
    let word = m.u32(at(0x10))?;
    out.flag(2, word & 0x800 != 0);
    out.flag(3, word & 0x4000 != 0);
    let weapon = m.u32(object.wrapping_add(0x210))?;
    out.u32(0x12, weapon);
    if m.u16(at(6))? == weapon as u16 {
        out.u32(0x12, m.u32(at(6))?);
    }
    out.u16(0x16, m.u16(at(0xc))?);
    pack_tail(m, unit, src.wrapping_add(0x58), &mut out)?;
    Ok(out)
}

/// The most links `0xc7100` follows before the chain is a cycle.
const CHAIN: u32 = 1 << 16;

/// `0xc7100(ecx = object)`: the last handle on the chain of `+0x24c` links
/// from the object (`-1` when the object has none).
fn chain_end(m: &dyn GuestMemory, object: u32) -> Result<u32, MemFault> {
    let mut last = NONE;
    let mut at = object;
    for _ in 0..CHAIN {
        let next = m.u32(object_of(m, at)?.wrapping_add(0x24c))?;
        if next == NONE {
            return Ok(last);
        }
        last = next;
        at = next;
    }
    panic!("the +0x24c chain from {object:#x} did not end in {CHAIN} links: a cycle")
}

/// Whether an object's type byte (`+0xaa`) is one of the two types (0 and 1)
/// that carry weapons (`1 << type`, tested in its low byte).
fn carries(m: &dyn GuestMemory, object: u32) -> Result<bool, MemFault> {
    Ok(bit(u32::from(m.u8(object.wrapping_add(0xaa))?)) & 3 != 0)
}

/// `0x82b70(ebx = weapons; push unit)`: when the unit's root (the top of
/// its `+0x14` parents) carries weapons and holds the unit in `+0x24c`, its
/// two slot weapons.
fn weapons_up(m: &dyn GuestMemory, unit: u32, weapons: &mut [u32; 2]) -> Result<(), MemFault> {
    if unit == NONE {
        return Ok(());
    }
    let mut root = unit;
    loop {
        let parent = m.u32(object_of(m, root)?.wrapping_add(0x14))?;
        if parent == NONE {
            break;
        }
        root = parent;
    }
    let object = object_of(m, root)?;
    if !carries(m, object)? || m.u32(object.wrapping_add(0x24c))? != unit {
        return Ok(());
    }
    weapons[0] = slot_id(m, root, m.u8(object.wrapping_add(0x212))?)?;
    weapons[1] = slot_id(m, root, m.u8(object.wrapping_add(0x213))?)?;
    Ok(())
}

/// `0x82c10(push unit, weapons)`: each child (`+0x10`, then `+0xc`
/// siblings) of the unit's root that carries weapons and whose `+0x24c`
/// chain ends at the unit fills a slot of `weapons` still empty with its
/// own.
fn weapons_down(m: &dyn GuestMemory, unit: u32, weapons: &mut [u32; 2]) -> Result<(), MemFault> {
    if unit == NONE {
        return Ok(());
    }
    let mut root = unit;
    loop {
        let parent = m.u32(object_of(m, root)?.wrapping_add(0x14))?;
        if parent == NONE {
            break;
        }
        root = parent;
    }
    let mut child = m.u32(object_of(m, root)?.wrapping_add(0x10))?;
    while child != NONE {
        let object = object_of(m, child)?;
        if carries(m, object)? && m.u32(object.wrapping_add(0x24c))? != NONE && chain_end(m, child)? == unit {
            if weapons[0] == NONE {
                weapons[0] = slot_id(m, child, m.u8(object.wrapping_add(0x212))?)?;
            }
            if weapons[1] == NONE {
                weapons[1] = slot_id(m, child, m.u8(object.wrapping_add(0x213))?)?;
            }
        }
        child = m.u32(object.wrapping_add(0xc))?;
    }
    Ok(())
}

/// `0xa5930(ecx = unit)` (`want_set`) and `0xa5980` (not): the unit's
/// handle at `+0xd4` when the session's table entry for it (`[[[0x4cf77c] +
/// 4] + 0x20a4] + 8 * (handle & 0x3ff) + 0x44`) has bit 2 set (or clear for
/// the second); `-1` otherwise.
fn tied(m: &dyn GuestMemory, unit: u32, want_set: bool) -> Result<u32, MemFault> {
    if unit == NONE {
        return Ok(NONE);
    }
    let handle = m.u32(object_of(m, unit)?.wrapping_add(0xd4))?;
    if handle == NONE {
        return Ok(NONE);
    }
    let table = m.u32(m.u32(m.u32(NETWORK)?.wrapping_add(4))?.wrapping_add(0x20a4))?;
    let byte = m.u8(table.wrapping_add((handle & 0x3ff).wrapping_mul(8)).wrapping_add(0x44))?;
    Ok(if (byte & 4 != 0) == want_set { handle } else { NONE })
}

/// `0x82ac0(edi = src, ebx = out + 0x20)`: a record with a positive timer
/// (floats `+0x1c` or `+0x20`) naming an object (`+0`, answered by
/// `0xbadc0` with a mask of `-1`) whose tied handle ([`tied`]: the first
/// form in engine types 3 and 5, the second elsewhere) is not `-1` fills
/// the out record's tail: the handle (`+0x28`), `src +4` (`+0x2c`) and the
/// two timers (`+0x20`, `+0x24`).
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn trigger(m: &dyn GuestMemory, src: u32, out: &mut Packed) -> Result<(), MemFault> {
    let (a, b) = (m.f32(src.wrapping_add(0x1c))?, m.f32(src.wrapping_add(0x20))?);
    if !(a > 0.0) && !(b > 0.0) {
        return Ok(());
    }
    let handle = m.u32(src)?;
    if handle == NONE || typed_body(m, handle, NONE).map_err(fault)? == 0 {
        return Ok(());
    }
    let mode = m.u32(m.u32(NETWORK)?.wrapping_add(8))?;
    let tied = tied(m, handle, !(mode == 3 || mode == 5))?;
    if tied == NONE {
        return Ok(());
    }
    out.u32(0x28, tied);
    out.u32(0x2c, m.u32(src.wrapping_add(4))?);
    out.u32(0x20, m.u32(src.wrapping_add(0x1c))?);
    out.u32(0x24, m.u32(src.wrapping_add(0x20))?);
    Ok(())
}

/// The memory fault in a light-constants error (the only kind the object
/// helpers raise over guest memory).
fn fault(e: crate::light_constants::Error) -> MemFault {
    match e {
        crate::light_constants::Error::Memory(f) => f,
        other => panic!("an object helper stopped on {other:?}, which a read of guest memory does not raise"),
    }
}

/// The most trigger or magazine records a weapon definition lists before
/// the packed record's flag bytes (`+0x18 + 2 * weapon + i`) would run out.
const LIMIT: u32 = 0x34 - 0x18 - 2;

/// `0x82d20(eax = unit; push src, out)`: the packers' tail. The out
/// record's `+0x18..0x1c`, `+0x20`, `+0x24`, `+0x30`, `+0x31` are cleared
/// and its `+0x28`, `+0x2c` set to `-1`; for a unit, its two weapons (its
/// slots', else those of the unit it rides in, [`weapons_up`], else of the
/// ones riding it, [`weapons_down`]) are walked through their definitions'
/// records (the block at `+0x2c8`, `0x40` bytes an entry): a record whose
/// weapon object's state word (`+0x1a4 + 0x34 * index`, word `+4`) has bit
/// 7 set clears it and marks `+0x30 + weapon`; a record of kind 2 whose
/// state byte is 1 or 2 marks `+0x18 + 2 * weapon + record`, and one of
/// kind 1 whose state flag (`+4`, bit 5) is set and whose magazine entry's
/// word (`+0x34` of `0xec`) is 1 marks the same and `+0x1c`; with `+0x1c`
/// set [`trigger`] fills the rest.
fn pack_tail(m: &mut dyn GuestMemory, unit: u32, src: u32, out: &mut Packed) -> Result<(), MemFault> {
    out.u32(0x28, NONE);
    out.u32(0x2c, NONE);
    out.u32(0x20, 0);
    out.u32(0x24, 0);
    out.0[0x18..0x1c].fill(0);
    out.0[0x30] = 0;
    out.0[0x31] = 0;
    out.0[0x1c] = 0;
    if unit == NONE {
        return Ok(());
    }
    let object = object_of(m, unit)?;
    let mut weapons = [slot_id(m, unit, m.u8(object.wrapping_add(0x212))?)?, slot_id(m, unit, m.u8(object.wrapping_add(0x213))?)?];
    if weapons == [NONE, NONE] {
        weapons_up(m, unit, &mut weapons)?;
        if weapons == [NONE, NONE] {
            weapons_down(m, unit, &mut weapons)?;
        }
    }
    for (i, &weapon) in weapons.iter().enumerate() {
        if weapon == NONE {
            continue;
        }
        let held = object_of(m, weapon)?;
        let definition = m.u32(m.u32(TAGS)?.wrapping_add((m.u32(held)? & 0xffff) << 4).wrapping_add(8))?;
        let mut j = 0u32;
        // The count is read again each pass, as retail's loop does.
        while (j as i32) < m.u32(definition.wrapping_add(0x2c8))? as i32 {
            let record = m.u32(definition.wrapping_add(0x2cc))?.wrapping_add(j.wrapping_mul(0x40));
            let state = held.wrapping_add(0x20c).wrapping_add(j.wrapping_mul(0xc));
            let index = i32::from(m.u16(record.wrapping_add(8))? as i16);
            let count = m.u32(definition.wrapping_add(0x2d0))? as i32;
            if index >= 0 && index <= count.wrapping_sub(1) {
                let at = held.wrapping_add(0x1a4).wrapping_add((index as u32).wrapping_mul(0x34)).wrapping_add(4);
                let flags = m.u16(at)?;
                if flags as u8 & 0x80 != 0 {
                    m.set_u16(at, flags & 0xff7f)?;
                    out.0[0x30 + i] = 1;
                }
            }
            let mark = |out: &mut Packed| {
                assert!(j < LIMIT, "a weapon definition lists {} records; the forwarded record holds {LIMIT}", j + 1);
                out.0[0x18 + 2 * i + j as usize] = 1;
            };
            match i32::from(m.u16(record.wrapping_add(0xc))? as i16) {
                1 => {
                    let magazine = m.u16(record.wrapping_add(8))?;
                    if m.u8(state.wrapping_add(4))? & 0x20 != 0 && magazine != 0xffff {
                        let table = m.u32(definition.wrapping_add(0x2d4))?;
                        let entry = (i32::from(magazine as i16) as u32).wrapping_mul(0xec);
                        if m.u16(table.wrapping_add(entry).wrapping_add(0x34))? == 1 {
                            mark(out);
                            out.0[0x1c] = 1;
                        }
                    }
                }
                2 => {
                    let kind = m.u8(state)?;
                    if kind == 1 || kind == 2 {
                        mark(out);
                    }
                }
                _ => {}
            }
            j += 1;
        }
    }
    if out.0[0x1c] != 0 {
        trigger(m, src, out)?;
    }
    Ok(())
}

/// `0x1a1d55(unit)`: whether the unit moves fast enough. The unit's root
/// velocity (`0xba1d0`) with its `z` scaled by `[0x45e1f4]` has a length
/// (`0x24590`, as binary32) that is not below a threshold: for a unit of
/// type 0 or 1 whose `+0x13c` is not `-1`, `[[[0x4e034c] + 0x134] + 0x3c]`
/// times `[0x45e1f0]`, else `[[0x510c94] + 0x294]`. A unit whose byte
/// `+0xc1` has bit 0 set has a speed of zero.
pub fn unit_moving(m: &dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let object = object_of(m, unit)?;
    let mut speed = 0.0f32;
    if m.u8(object.wrapping_add(0xc1))? & 1 == 0 {
        let v = velocity(m, unit).map_err(fault)?.map(f32::from_bits);
        let z = v[2] * m.f32(SCALE_Z)?;
        let (x, y, z) = (f64::from(v[0]), f64::from(v[1]), f64::from(z));
        speed = (((x * x) + (y * y)) + (z * z)).sqrt() as f32;
    }
    let threshold = if carries(m, object)? && m.u32(object.wrapping_add(0x13c))? != NONE {
        m.f32(m.u32(m.u32(MOVING_A)?.wrapping_add(0x134))?.wrapping_add(0x3c))? * m.f32(SCALE_THRESHOLD)?
    } else {
        m.f32(m.u32(MOVING_B)?.wrapping_add(0x294))?
    };
    // `comiss; jb`: below, or unordered, is no.
    Ok(speed >= threshold)
}
