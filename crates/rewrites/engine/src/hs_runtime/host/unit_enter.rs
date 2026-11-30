//! The seat entry, the handler of the unit action request kind `0x1c`:
//! `0x000ea830`, the descriptor `[0x004677c8 + 0x1c * 4]` names (its `+8`
//! callback, run by the queueing `0x000e6960`, is the same post-enter sync
//! `0x000ea6b0` the handler calls itself on an answer at once). `0x000ea1f0`
//! is the entry flow in full; the small leaves it and `0x000ea6b0` use are
//! ported here, and every callee too deep for this module is a named
//! `logging::gap!` stub, never the lifted code (docs/formats/hs/hs_vm.md, "The
//! gaps left").

use guest_layout::memory::{GuestMemory, MemFault};
use super::leaves::{OBJECTS, PLAYERS, object_body};
use super::leaves::object_leaves::{effect_flag, mark_chain, seat_occupant, tag_data, unit_action, unit_request};

/// The request descriptor table (`[0x004677c8]`, a pointer a kind: `+0` the
/// handler, `+8` the queued-request callback, `+0xc` the callback its bit
/// clear runs).
const REQUESTS: u32 = 0x0046_77c8;

/// The type block of a body (`+ movsx [+0x346]`): where a unit's request
/// bit words (`+4`, one bit a kind) and its pending word (`+0x36`) live.
fn type_block(m: &dyn GuestMemory, body: u32) -> Result<u32, MemFault> {
    Ok(body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x346))? as i16) as u32))
}

/// `0x000e69c0(unit: ecx, kind: edi)`: withdraw the pending request `kind`.
/// The descriptor's `+0xc` callback runs first (kind `0x1c` has one,
/// `0x000eab80` — the exit handler, not ported), then the kind's bit is
/// cleared in the type block (`+4 + kind >> 5` dwords, bit `kind & 31`).
fn clear_request(m: &mut dyn GuestMemory, unit: u32, kind: u32) -> Result<(), MemFault> {
    let descriptor = m.u32(REQUESTS.wrapping_add(kind.wrapping_mul(4)))?;
    let callback = m.u32(descriptor.wrapping_add(0xc))?;
    if callback != 0 {
        logging::gap!((), "unit enter: the request callback {callback:#x} of kind {kind:#x} (0x4677c8 table) is not ported: no lifted fallback; it does not run");
    }
    let body = object_body(m, unit)?;
    let block = type_block(m, body)?;
    let word = block.wrapping_add(4).wrapping_add((kind >> 5).wrapping_mul(4));
    let value = m.u32(word)? & !(1u32 << (kind & 31));
    m.set_u32(word, value)
}

/// `0x00101240(weapon)`: bit 3 of the weapon definition's `+0x12c` flags —
/// the weapon is mounted to its seat.
fn weapon_mounted(m: &mut dyn GuestMemory, weapon: u32) -> Result<bool, MemFault> {
    let body = object_body(m, weapon)?;
    let tag = m.u32(body)?;
    let definition = tag_data(m, tag)?;
    Ok((m.u32(definition.wrapping_add(0x12c))? >> 3) & 1 != 0)
}

/// `0x000ba3d0(unit)`: the snap of an unanimated seat entry — the unit's
/// three bytes at `+ movsx [+0x12a] + 0x64 + {0, 1, 3}` are zeroed, then the
/// unit and its parents are woken (`0xb7360`).
fn snap_to_seat(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    let body = object_body(m, unit)?;
    let at = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x12a))? as i16) as u32).wrapping_add(0x64);
    for offset in [0, 1, 3] {
        m.set_u8(at.wrapping_add(offset), 0)?;
    }
    mark_chain(m, unit)
}

/// `0x000ea830(unit, request)`: the kind `0x1c` handler, called by
/// `0x000e6900` ([`super::leaves::object_leaves::unit_request`]). The entry
/// flow `0x000ea1f0` runs (`+0xb` of the request is its forced flag, `+0xa`
/// a kind the flow does not withdraw); on refusal the answer is no. On an
/// answer at once (`0xea830` reads the flow's flag byte) the post-enter
/// sync `0x000ea6b0` runs — the same body the queued-request callback at
/// the descriptor's `+8` names, run by `0x000e6960`; else the type block's
/// kind `0x1c` bit is set (the seat entry stays pending, `0x10000000` at
/// `+4`) and `0x000d1360` walks the owner's seat.
pub fn enter(m: &mut dyn GuestMemory, unit: u32, request: &[u32; 8]) -> Result<bool, MemFault> {
    let (entered, at_once) = enter_flow(
        m,
        unit,
        request[1],
        (request[2] & 0xffff) as u16,
        request[0],
        ((request[2] >> 16) & 0xff) as u8,
        ((request[2] >> 24) & 0xff) as u8,
    )?;
    if !entered {
        return Ok(false);
    }
    if at_once {
        seat_sync(m, unit)?;
        return Ok(true);
    }
    let body = object_body(m, unit)?;
    let block = type_block(m, body)?;
    m.set_u32(block.wrapping_add(4), m.u32(block.wrapping_add(4))? | 0x1000_0000)?;
    let seat = m.u16(body.wrapping_add(0x1fc))? as i16;
    let parent = m.u32(body.wrapping_add(0x14))?;
    logging::gap!((), "unit enter: the seat walk 0x000d1360 (parent {parent:#x}, seat {seat}) of 0x000ea830 is not ported: no lifted fallback; the seat state is not walked");
    Ok(true)
}

/// `0x000ea1f0(unit: eax, owner, seat, kind, byte a, flag out, byte b)`:
/// the seat entry flow, answering (entered, at once). An unforced request
/// (`byte b == 0`) must pass the permission walk `0x000c92c0` first; a unit
/// with a parent (`+0x14`) refuses. A pending action (`type block +0x36`)
/// is aborted (`0x000e6f90`), the pending request bits are withdrawn, and a
/// unit of object type 0 in engine modes 4 or 5 (`body +0x3dc`) leaves its
/// control first (`0x000e5930`). The unit's player is unlinked
/// (`0x000bbe60`), its request state reset (`0x000ce040`) and the seat
/// taken (`+0x1fc`, `0x000ea405`). The seat's placement is built from its
/// marker (`0x000b8d30`, `0x00141590`, `0x00142a60`, `0x000b8ee0`) into the
/// body's orientation block (`+ movsx [+0x10e]`); a unit that is not a
/// biped stows its weapon (`0x000cd6a0`) and starts the enter animation
/// (`0x000e8de0`/`0x000e8460`, `0x000e8620`, the notice `0x0010f430`);
/// without an entry animation (kind 0 asks `0x000c7160` for one) the unit
/// snaps (`0x000ba3d0`, six floats at `+0x288`..`+0x29c` zeroed) and the
/// answer is at once. The seated notifications (`0x000bd020`,
/// `0x0015e7f0`, `0x000c86e0`, `0x000d1000`, `0x000bb570`, `0x000bbc00`)
/// run, `+0x258` is cleared, and a seat with flag bit 2 hands the vehicle's
/// control to the player (`0x001874b0`, on the control block
/// `+ movsx [+0x116]` at `+0x150`). A forced request (`byte b`) also
/// ejects the seat's occupant (request `0x20`, [`unit_request`]).
fn enter_flow(
    m: &mut dyn GuestMemory,
    unit: u32,
    owner: u32,
    seat: u16,
    kind: u32,
    byte_a: u8,
    byte_b: u8,
) -> Result<(bool, bool), MemFault> {
    if byte_b == 0 && !logging::gap!(false, "unit enter: the permission walk 0x000c92c0 (unit {unit:#x}, owner {owner:#x}, seat {seat}) is not ported: no lifted fallback; the entry is refused") {
        return Ok((false, false));
    }
    let body = object_body(m, unit)?;
    if m.u32(body.wrapping_add(0x14))? != u32::MAX {
        return Ok((false, false));
    }
    let block = type_block(m, body)?;
    if m.u16(block.wrapping_add(0x36))? != 0 {
        logging::gap!((), "unit enter: the pending action abort 0x000e6f90 of unit {unit:#x} is not ported: no lifted fallback; the pending request is not withdrawn");
    }
    let slot = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?.wrapping_add((unit & 0xffff).wrapping_mul(12));
    let object_type = m.u8(slot.wrapping_add(3))? & 31;
    if object_type == 0 {
        let mode = m.u8(body.wrapping_add(0x3dc))?;
        if mode == 4 || mode == 5 {
            logging::gap!((), "unit enter: the control leave 0x000e5930 of unit {unit:#x} (engine mode {mode}) is not ported: no lifted fallback; the control is not left");
        }
    }
    clear_request(m, unit, 0x1d)?;
    clear_request(m, unit, 0x1c)?;
    clear_request(m, unit, 0x20)?;
    if u32::from(byte_a) != 0x1f {
        clear_request(m, unit, 0x1f)?;
    }
    let entry_animation = if kind == 0 {
        logging::gap!(u32::MAX, "unit enter: the entry animation lookup 0x000c7160 (unit {unit:#x}, owner {owner:#x}, seat {seat}) is not ported: no lifted fallback; the unit takes no entry animation")
    } else {
        u32::MAX
    };
    // The seat's marker: the owner's definition (`+0x1cc`) holds the
    // `0xb0`-byte markers, its `+4` the seat's name.
    let owner_body = object_body(m, owner)?;
    let owner_tag = m.u32(owner_body)?;
    let definition = tag_data(m, owner_tag)?;
    let marker = m.u32(definition.wrapping_add(0x1cc))?.wrapping_add((seat as i16 as i32 as u32).wrapping_mul(0xb0));
    if m.u32(body.wrapping_add(0x13c))? != u32::MAX {
        logging::gap!((), "unit enter: the player unlink 0x000bbe60 of unit {unit:#x} is not ported: no lifted fallback; the player stays linked");
    }
    reset_requests(m, unit)?;
    let mut placement = [0u32; 4];
    logging::gap!((), "unit enter: the seat placement of unit {unit:#x} (marker load 0x000b8d30, build 0x00141590, turn 0x00142a60, attach 0x000b8ee0) is not ported: no lifted fallback; the placement stays zero");
    let mut staged = [0u32; 3];
    logging::gap!((), "unit enter: the placement staging 0x00141f60 of unit {unit:#x} is not ported: no lifted fallback; the staged words stay zero");
    m.set_u16(body.wrapping_add(0x1fc), seat)?;
    let effect = m.u32(body.wrapping_add(0xd4))?;
    if effect != u32::MAX {
        effect_flag(m, effect, 0x800)?;
    }
    logging::gap!((), "unit enter: the owner state reset 0x000cc810 (owner {owner:#x}) is not ported: no lifted fallback; the owner keeps its state");
    if object_type != 1 {
        // A non-biped unit: put away its weapon and start the enter
        // animation. `0x000cd6a0` answering yes ends the block at once.
        unit_action(m, 0x13, unit)?;
        let index = m.u8(body.wrapping_add(0x212))? as i8;
        if index != -1 {
            let weapon = m.u32(body.wrapping_add(0x218).wrapping_add((index as i32 as u32).wrapping_mul(4)))?;
            if weapon != u32::MAX {
                let stowed = logging::gap!(true, "unit enter: the weapon stow 0x000cd6a0 (unit {unit:#x}, weapon {weapon:#x}) is not ported: no lifted fallback; the weapon is treated as stowed");
                if !stowed {
                    let animation = if !weapon_mounted(m, weapon)? {
                        true
                    } else if m.u32(m.u32(0x004e_6948)?.wrapping_add(8))? == 2
                        && logging::gap!(false, "unit enter: the single player ask 0x00159d80 is not ported: no lifted fallback; it answers no")
                    {
                        true
                    } else {
                        false
                    };
                    if animation {
                        logging::gap!((), "unit enter: the enter animation 0x000e8460 of unit {unit:#x} is not ported: no lifted fallback; it does not start");
                    } else {
                        placement[0] = 9;
                        placement[1] = placement[1] & 0xffff_ff00 | 1;
                        logging::gap!((), "unit enter: the enter animation 0x000e8de0 of unit {unit:#x} is not ported: no lifted fallback; it does not start");
                    }
                    logging::gap!((), "unit enter: the seat transition 0x000e8620 of unit {unit:#x} is not ported: no lifted fallback; the transition does not run");
                }
            }
        }
        let name = if entry_animation != u32::MAX { entry_animation } else { 0x0400_000c };
        logging::gap!((), "unit enter: the notice 0x0010f430 (unit {unit:#x}, seat {}, ids 7000101h, {name:#x}) is not ported: no lifted fallback; the notice is not sent", m.u32(marker.wrapping_add(4))?);
    }
    // The orientation block takes the placement and the staged words.
    let orientation = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x10e))? as i16) as u32);
    for (offset, word) in placement.iter().enumerate() {
        m.set_u32(orientation.wrapping_add((offset as u32).wrapping_mul(4)), *word)?;
    }
    for (offset, word) in staged.iter().enumerate() {
        m.set_u32(orientation.wrapping_add(0x10).wrapping_add((offset as u32).wrapping_mul(4)), *word)?;
    }
    let mut at_once = false;
    if entry_animation == u32::MAX {
        snap_to_seat(m, unit)?;
        for offset in [0x288, 0x28c, 0x290, 0x294, 0x298, 0x29c] {
            m.set_u32(body.wrapping_add(offset), 0)?;
        }
        at_once = true;
    }
    logging::gap!((), "unit enter: the detach 0x000bd020 of unit {unit:#x} is not ported: no lifted fallback; its children stay");
    logging::gap!((), "unit enter: the seated notice 0x0015e7f0 (unit {unit:#x}, owner {owner:#x}) is not ported: no lifted fallback; it is not sent");
    logging::gap!((), "unit enter: the control reset 0x000c86e0 of unit {unit:#x} is not ported: no lifted fallback; the control is not reset");
    logging::gap!((), "unit enter: the seated update 0x000d1000 of unit {unit:#x} is not ported: no lifted fallback; it does not run");
    m.set_u8(body.wrapping_add(0x258), 0)?;
    let parent = m.u32(body.wrapping_add(0x14))?;
    if m.u32(body.wrapping_add(0x12c))? != u32::MAX {
        logging::gap!((), "unit enter: the actor notice 0x000bb570 (unit {unit:#x}, parent {parent:#x}) is not ported: no lifted fallback; it is not sent");
    }
    let player = m.u32(body.wrapping_add(0x13c))?;
    if player != u32::MAX {
        logging::gap!((), "unit enter: the player notice 0x000bbc00 (unit {unit:#x}, parent {parent:#x}) is not ported: no lifted fallback; it is not sent");
        if m.u32(marker)? >> 2 & 1 != 0 {
            let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
            let entry = data.wrapping_add((player & 0xffff).wrapping_mul(0x21c));
            if m.u16(entry.wrapping_add(0x28))? as i16 != -1 {
                logging::gap!((), "unit enter: the vehicle control handover 0x001874b0 (unit {unit:#x}, the control block's +0x150) is not ported: no lifted fallback; the player does not take the controls");
            }
        }
    }
    let mut entered = true;
    if byte_b != 0 {
        let occupant = seat_occupant(m, owner, seat)?;
        if occupant != unit && occupant != u32::MAX {
            entered = unit_request(m, occupant, &[0x20, 0x100, 0, 0, 0, 0, 0, 0])?;
        }
    }
    Ok((entered, at_once))
}

/// `0x000ce040(unit: esi)`: the unit's request state reset of an entry —
/// the kinds `8`, `0x12`, `0`, `0xa` and `0x1b` are withdrawn
/// ([`clear_request`]), request `0x13` is sent ([`unit_request`]) and the
/// script state reset `0x00114240` runs.
fn reset_requests(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    for kind in [8, 0x12, 0, 0xa, 0x1b] {
        clear_request(m, unit, kind)?;
    }
    unit_request(m, unit, &[0x13, 0, 0, 0, 0, 0, 0, 0])?;
    logging::gap!((), "unit enter: the script state reset 0x00114240 of unit {unit:#x} is not ported: no lifted fallback; it does not run");
    Ok(())
}

/// `0x000ea6b0(unit, kind)`: the post-enter sync. A unit without a parent
/// or a seat answers at once. The seat's marker is found in the parent's
/// definition; the unit's control flags are set from the seat's
/// (`0x000b9c60`), a seat with flag bit 19 and a `+0xac` playback may reset
/// them again (`0x000ba690`), and the owner's seat state is walked
/// (`0x000d1360`).
fn seat_sync(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    let body = object_body(m, unit)?;
    let parent = m.u32(body.wrapping_add(0x14))?;
    if parent == u32::MAX {
        return Ok(());
    }
    let seat = m.u16(body.wrapping_add(0x1fc))?;
    if seat == 0xffff {
        return Ok(());
    }
    let parent_body = object_body(m, parent)?;
    let parent_tag = m.u32(parent_body)?;
    let definition = tag_data(m, parent_tag)?;
    let marker = m.u32(definition.wrapping_add(0x1cc))?.wrapping_add((seat as i16 as i32 as u32).wrapping_mul(0xb0));
    let flags = m.u32(marker)?;
    logging::gap!((), "unit enter: the control flags 0x000b9c60 (unit {unit:#x}, seat flags {flags:#x}) are not ported: no lifted fallback; they are not set");
    if flags >> 19 & 1 != 0 && m.u32(marker.wrapping_add(0xac))? != u32::MAX {
        let playback = logging::gap!(false, "unit enter: the marker playback 0x000ba690 (parent {parent:#x}) is not ported: no lifted fallback; no playback is found");
        if playback {
            logging::gap!((), "unit enter: the control flags 0x000b9c60 of the playback are not ported: no lifted fallback; they are not set");
        }
    }
    logging::gap!((), "unit enter: the seat walk 0x000d1360 (parent {parent:#x}, seat {seat}) is not ported: no lifted fallback; the seat state is not walked");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// A unit at index 0 of the object array (salt 1), its body `BODY` with
    /// the type block `TYPE` and a descriptor table whose callbacks are all
    /// null. `unit` is its handle.
    const ARRAY: u32 = 0x0050_0000;
    const DATA: u32 = 0x0050_1000;
    const BODY: u32 = 0x0051_0000;
    const TYPE: u32 = 0x0051_2000;
    const DESCRIPTOR: u32 = 0x0052_0000;
    const UNIT: u32 = 0x0001_0000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(ARRAY, 0x100).put_u32(ARRAY + 0x44, DATA).put_u32(OBJECTS, ARRAY);
        g.map(DATA, 0x100).put_u32(DATA + 8, BODY);
        g.map(BODY, 0x400);
        g.put_u16(BODY + 0x346, (TYPE - BODY) as u16);
        g.map(TYPE, 0x100);
        // The kind table names a descriptor whose `+0xc` callback is null.
        g.map(REQUESTS, 0x100).map(DESCRIPTOR, 0x100);
        for kind in [0x1c, 0x1d, 0x1f, 0x20] {
            g.put_u32(REQUESTS + kind * 4, DESCRIPTOR);
        }
        g
    }

    /// `0x000e69c0` clears the kind's bit of the type block, the word `+4`
    /// for the kinds under 32 and the word `+8` for the ones above.
    #[test]
    fn clear_request_clears_the_kind_bit_of_its_word() {
        let mut g = guest();
        g.put_u32(TYPE + 4, 0xffff_ffff).put_u32(TYPE + 8, 0xffff_ffff);
        clear_request(&mut g, UNIT, 0x1d).unwrap();
        assert_eq!(g.u32(TYPE + 4).unwrap(), 0xdfff_ffff);
        clear_request(&mut g, UNIT, 0x1c).unwrap();
        assert_eq!(g.u32(TYPE + 4).unwrap(), 0xcfff_ffff);
        clear_request(&mut g, UNIT, 0x20).unwrap();
        assert_eq!(g.u32(TYPE + 8).unwrap(), 0xffff_ffff & !1);
    }

    /// `0x00101240` answers bit 3 of the weapon definition's `+0x12c`.
    #[test]
    fn weapon_mounted_reads_the_definition_flags() {
        let mut g = guest();
        const TAGS: u32 = 0x0053_0000;
        const ENTRY: u32 = 0x0053_1000;
        const WEAPON: u32 = 0x0002_0000;
        g.put_u32(DATA + 24 + 8, BODY);
        g.put_u32(BODY, 0x0001_0005);
        g.map(0x004e_3b44, 8).put_u32(0x004e_3b44, TAGS);
        g.map(TAGS + 0x50, 0x10).put_u32(TAGS + 0x58, ENTRY);
        g.map(ENTRY, 0x200).put_u32(ENTRY + 0x12c, 1 << 3);
        assert!(weapon_mounted(&mut g, WEAPON).unwrap());
        g.put_u32(ENTRY + 0x12c, 1 << 4);
        assert!(!weapon_mounted(&mut g, WEAPON).unwrap());
    }

    /// A forced request for a unit that has a parent is refused (`0xea252`)
    /// before anything is written: the unit keeps its seat `-1`.
    #[test]
    fn a_parented_unit_refuses_the_seat() {
        let mut g = guest();
        g.put_u32(BODY + 0x14, 0x0002_0000).put_u16(BODY + 0x1fc, 0xffff);
        let request = [0x1c, 0x0002_0000, 0x0100_0002, 0, 0, 0, 0, 0];
        assert!(!enter(&mut g, UNIT, &request).unwrap());
        assert_eq!(g.u16(BODY + 0x1fc).unwrap(), 0xffff);
    }
}
