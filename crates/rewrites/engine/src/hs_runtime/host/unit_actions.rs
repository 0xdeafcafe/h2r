//! The unit action handlers the request `0x000e6900` dispatches over the
//! descriptor table at `0x004677c8` (docs/formats/hs/hs_vm.md): the seat exit
//! `0x000eab80` (kind `0x1d`) and the leave `0x000eaea0` (kind `0x1e`),
//! with the exit core `0x000ea8e0` they share and the callees the exit path
//! needs. A callee not ported is a `logging::gap!` that names it; the
//! request itself never falls back to lifted code.
//!
//! The bodies and blocks are the object pool's (`[0x004e0300]`, its data at
//! `+0x44`, twelve bytes a slot, the body pointer at `+8`) and the fields
//! are the retail offsets the disassembly reads.

use guest_layout::memory::{GuestMemory, MemFault};

use super::leaves::{object_body, object_leaves};

/// The object array pointer (`[0x004e0300]`), the game time block pointer
/// (`[0x00510c54]`, the tick at `+8`), the descriptor table of the unit
/// action requests, the AI globals (`[0x004f55d0]`, the enabled byte at
/// `+1`), the actor array pointer (`[0x004f55f0]`, its data at `+0x44`,
/// `0x888` bytes an actor) and the state block whose byte `+0xc` gates the
/// seat event (`[0x004e6948]`).
const OBJECTS: u32 = 0x004e_0300;
const GAME_TIME: u32 = 0x0051_0c54;
const REQUESTS: u32 = 0x0046_77c8;
const AI_GLOBALS: u32 = 0x004f_55d0;
const ACTORS: u32 = 0x004f_55f0;
const EVENT_STATE: u32 = 0x004e_6948;

/// The unit-data block of a body: the body plus its `+0x346` offset word.
fn unit_block(m: &dyn GuestMemory, body: u32) -> Result<u32, MemFault> {
    Ok(body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x346))? as i16) as u32))
}

/// The animation block of a body: the body plus its `+0x12a` offset word.
fn animation_block(m: &dyn GuestMemory, body: u32) -> Result<u32, MemFault> {
    Ok(body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x12a))? as i16) as u32))
}

/// `0x000b9d20(unit)`: bit 6 of the slot flag byte (`+2`) of the root of
/// the unit's parent chain (body `+0x14`); the unit itself when it has no
/// parent.
fn root_present(m: &mut dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let mut root = u32::MAX;
    let mut handle = unit;
    for _ in 0..=u16::MAX as u32 {
        if handle == u32::MAX {
            break;
        }
        root = handle;
        let body = m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
        handle = m.u32(body.wrapping_add(0x14))?;
    }
    let slot = data.wrapping_add((root & 0xffff).wrapping_mul(12));
    Ok(m.u8(slot.wrapping_add(2))? >> 6 & 1 != 0)
}

/// `0x000e69c0(kind: edi, unit: ecx)`: clear the unit's pending-action bit
/// `kind` — bit `kind & 31` of the word at `block + (kind >> 5) * 4 + 4` —
/// after the descriptor's `+0xc` field runs (none of the kinds this module
/// clears names one; a descriptor that does is a named gap).
fn clear_pending_action(m: &mut dyn GuestMemory, unit: u32, kind: u32) -> Result<(), MemFault> {
    let body = object_body(m, unit)?;
    let block = unit_block(m, body)?;
    let field = m.u32(m.u32(REQUESTS.wrapping_add(kind.wrapping_mul(4)))?.wrapping_add(0xc))?;
    if field != 0 {
        logging::gap!((), "unit action {kind:#x} on unit {unit:#x}: the descriptor's +0xc field {field:#x} is not ported: no lifted fallback; it does not run");
    }
    let at = block.wrapping_add(kind >> 5 << 2).wrapping_add(4);
    let bits = m.u32(at)?;
    m.set_u32(at, bits & !(1u32 << (kind & 31)))
}

/// `0x000d12b0` and `0x000d1360(unit: eax, seat: edx, low, high)`: the seat
/// request builders. A missing unit or seat answers nothing; a seat whose
/// definition (the `0xb0`-byte records at the unit's tag data `+0x1cc`)
/// lacks bit 15 of its first dword answers nothing; else the request
/// `{kind, low | high << 8}` goes to the unit ([`object_leaves::unit_request`]).
fn seat_request(
    m: &mut dyn GuestMemory,
    kind: u32,
    unit: u32,
    seat: i32,
    low: u8,
    high: u8,
) -> Result<(), MemFault> {
    if unit == u32::MAX || seat == -1 {
        return Ok(());
    }
    let body = object_body(m, unit)?;
    let tag = m.u32(body)?;
    let data = object_leaves::tag_data(m, tag)?;
    let seats = m.u32(data.wrapping_add(0x1cc))?;
    let at = seats.wrapping_add((seat as u32).wrapping_mul(0xb0));
    if m.u32(at)? >> 15 & 1 == 0 {
        return Ok(());
    }
    object_leaves::unit_request(m, unit, &[kind, u32::from(low) | u32::from(high) << 8, 0, 0, 0, 0, 0, 0])?;
    Ok(())
}

/// `0x001bba20(actor: eax)`: order the actor's unit out of its seat. The
/// AI globals' enabled byte (`[0x004f55d0] + 1`) gates it; the actor is the
/// `0x888`-byte record the handle's slot names (`[[0x004f55f0] + 0x44]`),
/// its unit at `+0x18`. The order itself (`0x0020ba60`, order `0x69` with
/// the actor's `+0x26c` word) is not ported: a named gap.
fn actor_exit_order(m: &mut dyn GuestMemory, actor: u32) -> Result<(), MemFault> {
    if m.u8(m.u32(AI_GLOBALS)?.wrapping_add(1))? == 0 {
        return Ok(());
    }
    let data = m.u32(m.u32(ACTORS)?.wrapping_add(0x44))?;
    let record = data.wrapping_add((actor & 0xffff).wrapping_mul(0x888));
    let unit = m.u32(record.wrapping_add(0x18))?;
    if unit == u32::MAX {
        return Ok(());
    }
    let word = m.u32(record.wrapping_add(0x26c))?;
    logging::gap!((), "seat exit: the actor order 0x20ba60 (order 69h, unit {unit:#x}, word {word:#x}) of 0x1bba20 is not ported: no lifted fallback; the order is not given");
    Ok(())
}

/// `0x0010f630(unit: eax)`: the animation state pair of the unit's
/// animation block — `+0x70` and `+0x7c` — when the block holds a graph
/// (its `+0x68` and `+0` not `-1`, its `+6` word not `-1`); else `(-1, -1)`
/// and no.
fn animation_state(m: &mut dyn GuestMemory, unit: u32) -> Result<(bool, u32, u32), MemFault> {
    let unit_body = object_body(m, unit)?;
    let anim = animation_block(m, unit_body)?;
    if m.u32(anim.wrapping_add(0x68))? == u32::MAX
        || m.u32(anim)? == u32::MAX
        || m.u16(anim.wrapping_add(6))? == 0xffff
    {
        return Ok((false, u32::MAX, u32::MAX));
    }
    Ok((true, m.u32(anim.wrapping_add(0x70))?, m.u32(anim.wrapping_add(0x7c))?))
}

/// `0x0010eef0(unit: eax, crouched: dl, exit_now)`: the animation state the
/// unit exits a seat to. The body's current state (`+0x14c`) maps to a
/// target: `0x50000cb` answers itself at once, an unknown state (and a
/// target the mapping cannot build) answers `0x7000101`. `0x6000086` and
/// `0x6000085` add `crouched` (one and two); `0x6000084`, `0x4000089`,
/// `0x700002c`, `0x7000039` and `0x70000c9` answer themselves. With
/// `exit_now`, or no animation state, or the state already at the target,
/// the target answers. Otherwise the `+0x33e` block's counter byte `+3`
/// counts down: while it stays non-negative the notice `0x1ce180` (a named
/// gap) is sent and the current state answers; once it runs out it resets
/// to 4 and the target answers.
fn exit_animation(
    m: &mut dyn GuestMemory,
    unit: u32,
    crouched: bool,
    exit_now: bool,
) -> Result<u32, MemFault> {
    let body = object_body(m, unit)?;
    let counts = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x33e))? as i16) as u32);
    let none = 0x0700_0101u32;
    let target = match m.u32(body.wrapping_add(0x14c))? {
        0x0500_00cb => return Ok(0x0500_00cb),
        0x0600_0086 => 0x0600_0086 + u32::from(crouched),
        0x0600_0085 => 0x0600_0085 + 2 * u32::from(crouched),
        0x0600_0084 => 0x0600_0084,
        0x0400_0089 => 0x0400_0089,
        0x0700_002c => 0x0700_002c,
        0x0700_0039 => 0x0700_0039,
        0x0700_00c9 => 0x0700_00c9,
        _ => return Ok(none),
    };
    if exit_now {
        return Ok(target);
    }
    let (found, state, _) = animation_state(m, unit)?;
    if !found || state == target {
        return Ok(target);
    }
    let left = m.u8(counts.wrapping_add(3))?.wrapping_sub(1);
    m.set_u8(counts.wrapping_add(3), left)?;
    if left as i8 >= 0 {
        logging::gap!((), "seat exit: the notice 0x1ce180 (7000101h, state {target:#x}) of 0x10eef0 is not ported: no lifted fallback; the transition is not queued");
        return Ok(state);
    }
    m.set_u8(counts.wrapping_add(3), 4)?;
    Ok(target)
}

/// `0x0010f430(mode: eax, unit, current, state, target, group, a6, a7)`:
/// move the unit's animation to the target state; answers whether it took.
/// The mode gains `0x20` when the block's `+0x7c` group is the target or
/// the target is none, `0x40` when the group is the target's partner in
/// the two-state table at `0x468684`, and `0x200` when the body has a
/// `+0x13c` record and the byte at `0x005107f8` is clear. A current and
/// target of none takes the transition at once; any other pair goes
/// through the state machine `0x1cd070`, which is not ported and answers
/// no. The state touches (`0x113740`, `0x1cc0a0`, `0x1137b0`,
/// `0xba350`, `0x113410`) are named gaps.
fn animation_transition(
    m: &mut dyn GuestMemory,
    mode: u32,
    unit: u32,
    current: u32,
    _state: u32,
    target: u32,
    group: u32,
    _a6: u32,
    a7: u8,
) -> Result<bool, MemFault> {
    let none = 0x0700_0101u32;
    let mut mode = mode;
    let body = object_body(m, unit)?;
    let anim = animation_block(m, body)?;
    let block_group = m.u32(anim.wrapping_add(0x7c))?;
    let word = m.u32(anim.wrapping_add(0x70))?;
    if block_group != u32::MAX {
        if block_group == target || target == none {
            mode |= 0x20;
        } else {
            const PAIRS: [(u32, u32); 4] = [
                (0x0a00_0014, 0x0900_0015),
                (0x0900_0015, 0x0a00_0014),
                (0x0900_0016, 0x0a00_0017),
                (0x0a00_0017, 0x0900_0016),
            ];
            if PAIRS.iter().any(|&(state, partner)| state == target && partner == block_group) {
                mode |= 0x40;
            }
        }
    }
    if m.u32(body.wrapping_add(0x13c))? != u32::MAX && m.u8(0x0051_07f8)? == 0 {
        mode |= 0x200;
    }
    let took = if current == none && target == current {
        true
    } else {
        logging::gap!(false, "seat exit: the animation state machine 0x1cd070 (unit {unit:#x}, target {target:#x}, mode {mode:#x}) of 0x10f430 is not ported: no lifted fallback; the transition is refused")
    };
    if !took {
        return Ok(false);
    }
    let changed = if word == current || current == none { a7 != 0 } else { true };
    let follow = if block_group == group || group == none { a7 != 0 } else { true };
    if changed {
        logging::gap!((), "seat exit: the animation touch 0x113740 of the unit {unit:#x} is not ported: no lifted fallback");
        let or = logging::gap!(false, "seat exit: the animation touch 0x1cc0a0 of the unit {unit:#x} is not ported: no lifted fallback");
        let counts = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x33e))? as i16) as u32);
        let byte = m.u8(counts)?;
        m.set_u8(counts, if or { byte | 2 } else { byte & !2 })?;
    } else if !follow {
        return Ok(true);
    }
    let weight = logging::gap!(0.0f32, "seat exit: the animation weight 0x1137b0 (unit {unit:#x}) is not ported: no lifted fallback; it reads zero");
    let scale = f32::from_bits(m.u32(0x0045_dbd8)?);
    if weight > scale && m.u8(anim.wrapping_add(0x6c))? >> 4 & 1 == 0 {
        logging::gap!((), "seat exit: the animation weight set 0xba350 (unit {unit:#x}) is not ported: no lifted fallback");
    }
    logging::gap!((), "seat exit: the animation touch 0x113410 of the unit {unit:#x} is not ported: no lifted fallback");
    Ok(true)
}

/// `0x000b9ce0(object: ecx)`: whether the object or any ancestor on its
/// parent chain (`+0x14`) is marked for deletion (slot flag byte `+2`,
/// bit 4) or hidden (body `+4`, bit 0).
fn marked(m: &mut dyn GuestMemory, object: u32) -> Result<bool, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let mut handle = object;
    for _ in 0..=u16::MAX as u32 {
        let slot = data.wrapping_add((handle & 0xffff).wrapping_mul(12));
        let body = m.u32(slot.wrapping_add(8))?;
        if m.u8(slot.wrapping_add(2))? & 0x10 != 0 || m.u8(body.wrapping_add(4))? & 1 != 0 {
            return Ok(true);
        }
        handle = m.u32(body.wrapping_add(0x14))?;
        if handle == u32::MAX {
            return Ok(false);
        }
    }
    Ok(false)
}

/// `0x000bef30(object, lights, light lists, recurse, ignore removal)`: the
/// attachment refresh. Unless it ignores removal, an object that
/// [`marked`] answers for ends it; with it, an object whose slot is marked
/// for deletion or whose body is hidden does. With body `+4` bit 4, each of
/// the attachment records (`+0x11e`, count `+0x11c >> 3`, 8 bytes: a type
/// byte, a light datum) of type 0 with a light unlinks it from the light
/// lists (`0xc3220`, with `lights`) and links it back (`0xc2d00`, with
/// `lists`); bit 6 is the object lights `0xc1720`; those three callees are
/// named gaps, reached only by a body that has the bit. Then the first child
/// (`+0x10`) recursively with `(lights, lists, 1, ignore)` and, with
/// `recurse`, the next sibling (`+0xc`) in the same call.
pub(super) fn refresh_attachments(
    m: &mut dyn GuestMemory,
    object: u32,
    lights: bool,
    lists: bool,
    recurse: bool,
    ignore: bool,
) -> Result<(), MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let mut object = object;
    for _ in 0..=u16::MAX as u32 {
        let slot = data.wrapping_add((object & 0xffff).wrapping_mul(12));
        let body = m.u32(slot.wrapping_add(8))?;
        if ignore {
            if m.u8(slot.wrapping_add(2))? & 0x10 != 0 || m.u8(body.wrapping_add(4))? & 1 != 0 {
                return Ok(());
            }
        } else if marked(m, object)? {
            return Ok(());
        }
        let flags = m.u32(body.wrapping_add(4))?;
        if flags >> 4 & 1 != 0 {
            let count = (i32::from(m.u16(body.wrapping_add(0x11c))? as i16) as u32) >> 3;
            let mut record = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x11e))? as i16) as u32);
            for _ in 0..(count as i32).max(0) {
                let light = m.u32(record.wrapping_add(4))?;
                if m.u8(record)? == 0 && light != u32::MAX {
                    if lights {
                        logging::gap!((), "attachment refresh: the light unlink 0xc3220 (light {light:#x}) of 0xbef30 is not ported: no lifted fallback");
                    }
                    if lists {
                        logging::gap!((), "attachment refresh: the light link 0xc2d00 (light {light:#x}) of 0xbef30 is not ported: no lifted fallback");
                    }
                }
                record = record.wrapping_add(8);
            }
        }
        if flags >> 6 & 1 != 0 {
            logging::gap!((), "attachment refresh: the object lights 0xc1720 (object {object:#x}) of 0xbef30 is not ported: no lifted fallback");
        }
        let child = m.u32(body.wrapping_add(0x10))?;
        if child != u32::MAX {
            refresh_attachments(m, child, lights, lists, true, true)?;
        }
        if !recurse {
            return Ok(());
        }
        let next = m.u32(body.wrapping_add(0xc))?;
        if next == u32::MAX {
            return Ok(());
        }
        object = next;
    }
    Ok(())
}

/// `0x000b8b70(unit: esi)`: the prediction record. It does nothing unless
/// the root-flag bit `6` of the slot's flag byte (`+2`) and body `+4` bit 9
/// are both set; the record itself (`0xb88e0` into `0xb8b70`'s buffer, then
/// `0x1cadf0` over the table `0x4de2e0`) is a named gap.
fn record_prediction(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let slot = data.wrapping_add((unit & 0xffff).wrapping_mul(12));
    let body = m.u32(slot.wrapping_add(8))?;
    if m.u8(slot.wrapping_add(2))? >> 6 & 1 != 0 && m.u32(body.wrapping_add(4))? >> 9 & 1 != 0 {
        logging::gap!((), "seat exit: the prediction record 0xb8b70 (unit {unit:#x}) is not ported: no lifted fallback");
    }
    Ok(())
}

/// `0x000b9c60(unit: eax, on)`: set or clear bit 0 of the body's `+0x4`
/// flags — the attached-to-parent bit. Setting it on a unit that has it,
/// or clearing it on one without, answers nothing; the touches the change
/// makes are [`refresh_attachments`] (`0xbef30`), gated on the root of the
/// unit's chain being present ([`root_present`]), and [`record_prediction`]
/// (`0xb8b70`).
pub(super) fn set_attached(m: &mut dyn GuestMemory, unit: u32, on: bool) -> Result<(), MemFault> {
    let body = object_body(m, unit)?;
    let flags = m.u32(body.wrapping_add(4))?;
    if on {
        if flags & 1 != 0 {
            return Ok(());
        }
        if root_present(m, unit)? {
            refresh_attachments(m, unit, true, false, false, false)?;
        }
        m.set_u32(body.wrapping_add(4), flags | 1)?;
    } else {
        if flags & 1 == 0 {
            return Ok(());
        }
        m.set_u32(body.wrapping_add(4), flags & !1)?;
        if root_present(m, unit)? {
            refresh_attachments(m, unit, false, true, false, false)?;
        }
    }
    record_prediction(m, unit)
}

/// `0x000a8b10(unit: edx)`: record the seat the unit left, when the state
/// byte `[[0x004e6948] + 0xc]` is 5, the unit has a parent (`+0x14`) and a
/// seat (`+0x1fc`). The record itself (`0xb5a70`, event `0xb` with the
/// unit and its seat) is a named gap.
fn record_seat_event(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    if m.u8(m.u32(EVENT_STATE)?.wrapping_add(0xc))? == 5 {
        let body = object_body(m, unit)?;
        let parent = m.u32(body.wrapping_add(0x14))?;
        let seat = m.u16(body.wrapping_add(0x1fc))?;
        if parent != u32::MAX && seat != 0xffff {
            logging::gap!((), "seat exit: the event record 0xb5a70 (event 0bh, unit {unit:#x}, seat {seat:#x}) of 0xa8b10 is not ported: no lifted fallback; the event is not recorded");
        }
    }
    Ok(())
}

/// `0x000ea8e0(unit: eax, immediate)`: take the unit out of the seat it
/// occupies. A unit without a parent (`+0x14`) or a seat (`+0x1fc`) answers
/// nothing. A vehicle (type byte `+0xaa` of 1) leaves at once; anything
/// else first takes its exit animation ([`exit_animation`], with the flags
/// `0x0400000c` when immediate and `0x0800001e` when not). The parent is
/// told ([`seat_request`], `0xd12b0`), the body notes the parent (`+0x250`)
/// and the tick (`+0x254`) and drops the seat (`+0x1fc` to `-1`), and the
/// rest of the teardown — the detach bookkeeping `0xb9a90`/`0xb9b90`, the
/// animation bits `0xcdeb0`/`0xe8720`/`0xee460` and the calls `0xcc810`,
/// `0xe0070`, `0xbd020`, `0x1bba70`, `0x1bbcc0`, `0xdb670`, `0xd1000` —
/// runs as named gaps.
fn exit_seat(m: &mut dyn GuestMemory, unit: u32, immediate: bool) -> Result<(), MemFault> {
    let body = object_body(m, unit)?;
    let vehicle = m.u8(body.wrapping_add(0xaa))? == 1;
    let parent = m.u32(body.wrapping_add(0x14))?;
    let seat = i32::from(m.u16(body.wrapping_add(0x1fc))? as i16);
    if parent == u32::MAX || seat == -1 {
        return Ok(());
    }
    let mut animation = u32::MAX;
    let mut flags = u32::MAX;
    if !vehicle {
        animation = exit_animation(m, unit, false, true)?;
        flags = if immediate { 0x0400_000c } else { 0x0800_001e };
    }
    seat_request(m, 0x17, parent, seat, 0, 0)?;
    let tick = m.u32(m.u32(GAME_TIME)?.wrapping_add(8))?;
    m.set_u32(body.wrapping_add(0x250), parent)?;
    m.set_u32(body.wrapping_add(0x254), tick)?;
    m.set_u16(body.wrapping_add(0x1fc), 0xffff)?;
    logging::gap!((), "seat exit: the detach bookkeeping 0xb9a90 (unit {unit:#x}, tick {tick:#x}) is not ported: no lifted fallback");
    logging::gap!((), "seat exit: the detach bookkeeping 0xb9b90 (unit {unit:#x}) is not ported: no lifted fallback");
    let body = object_body(m, unit)?;
    let attached = m.u32(body.wrapping_add(4))?;
    if attached & 1 != 0 {
        m.set_u32(body.wrapping_add(4), attached & !1)?;
        if root_present(m, unit)? {
            refresh_attachments(m, unit, false, true, false, false)?;
        }
        record_prediction(m, unit)?;
    }
    let effect = m.u32(body.wrapping_add(0xd4))?;
    if effect != u32::MAX {
        object_leaves::effect_flag(m, effect, 0x800)?;
    }
    if !vehicle {
        let marker = logging::gap!(u32::MAX, "seat exit: the exit lookup 0xcbd50 (unit {unit:#x}, byte {:#x} of the body) is not ported: no lifted fallback; it answers none", i32::from(m.u8(body.wrapping_add(0x212))? as i8));
        if marker == u32::MAX {
            let slot = logging::gap!(0u8, "seat exit: the animation byte 0xcdeb0 (unit {unit:#x}, state {animation:#x}) is not ported: no lifted fallback; it answers zero");
            m.set_u8(body.wrapping_add(0x216), slot)?;
            logging::gap!((), "seat exit: the animation state touch 0xe8720 (unit {unit:#x}, state {animation:#x}) is not ported: no lifted fallback");
        }
        logging::gap!((), "seat exit: the animation flags 0xee460 (unit {unit:#x}, state {animation:#x}, flags {flags:#x}) are not ported: no lifted fallback");
    }
    logging::gap!((), "seat exit: the parent call 0xcc810 (parent {parent:#x}) is not ported: no lifted fallback");
    if !vehicle && m.u8(body.wrapping_add(0xaa))? == 0 {
        logging::gap!((), "seat exit: the biped call 0xe0070 (unit {unit:#x}, parent {parent:#x}) is not ported: no lifted fallback");
    }
    logging::gap!((), "seat exit: the object call 0xbd020 (unit {unit:#x}) is not ported: no lifted fallback");
    let actor = m.u32(body.wrapping_add(0x12c))?;
    if actor != u32::MAX {
        logging::gap!((), "seat exit: the seat call 0x1bba70 (parent {parent:#x}, seat {seat:#x}) is not ported: no lifted fallback");
    }
    let seat_record = m.u32(body.wrapping_add(0x13c))?;
    if seat_record != u32::MAX {
        logging::gap!((), "seat exit: the seat call 0x1bbcc0 (parent {parent:#x}, record {seat_record:#x}, seat {seat:#x}) is not ported: no lifted fallback");
    }
    logging::gap!((), "seat exit: the unit call 0xdb670 (unit {unit:#x}, parent {parent:#x}) is not ported: no lifted fallback");
    logging::gap!((), "seat exit: the unit call 0xd1000 (unit {unit:#x}) is not ported: no lifted fallback");
    Ok(())
}

/// `0x000ce040(unit: esi)`: cancel the unit's pending actions — the bits
/// `8`, `0x12`, `0`, `0xa` and `0x1b` ([`clear_pending_action`]) — refuse
/// the request kind `0x13` on it, and finish with `0x114240`, a named gap.
fn cancel_pending_actions(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    for kind in [8, 0x12, 0, 0xa, 0x1b] {
        clear_pending_action(m, unit, kind)?;
    }
    object_leaves::unit_request(m, unit, &[0x13, 0, 0, 0, 0, 0, 0, 0])?;
    logging::gap!((), "seat exit: the action cancel 0x114240 (unit {unit:#x}) of 0xce040 is not ported: no lifted fallback");
    Ok(())
}

/// `0x000eaad0(unit: eax)`: try to take the unit out of the seat it
/// occupies; answers whether it left. No parent (`+0x14`) or seat (`+0x1fc`)
/// says no. The pending actions are cancelled first
/// ([`cancel_pending_actions`]). A vehicle (type `+0xaa` of 1) exits at
/// once ([`exit_seat`]); anything else plays the exit animation
/// ([`animation_transition`] with the none state, which takes it), drops
/// the attached bit ([`set_attached`]) and records the event
/// ([`record_seat_event`]). Either way the parent is told ([`seat_request`]).
fn try_exit_seat(m: &mut dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let body = object_body(m, unit)?;
    let parent = m.u32(body.wrapping_add(0x14))?;
    if parent == u32::MAX {
        return Ok(false);
    }
    let seat = m.u16(body.wrapping_add(0x1fc))?;
    if seat == 0xffff {
        return Ok(false);
    }
    let seat = i32::from(seat as i16);
    cancel_pending_actions(m, unit)?;
    if m.u8(body.wrapping_add(0xaa))? == 1 {
        exit_seat(m, unit, false)?;
    } else {
        let none = 0x0700_0101u32;
        if !animation_transition(m, 2, unit, none, none, none, 0x0400_004a, 0, 0)? {
            return Ok(false);
        }
        set_attached(m, unit, false)?;
        record_seat_event(m, unit)?;
    }
    seat_request(m, 0x17, parent, seat, 0, 0)?;
    Ok(true)
}

/// `0x000eab80` (kind `0x1d`, the descriptor `[0x004677c8 + 0x1d * 4]`):
/// the seat exit request. A unit whose block already holds a pending exit
/// (bit 29 of `+4`), a pending `0x1f` (bit 31) or a pending `0x20` (bit 0
/// of `+8`) refuses it. The pending bits of kinds `0x1d`, `0x1c`, `0x1f`
/// and `0x20` are cleared, the body's `+0x258` byte is zeroed, and the
/// exit itself runs ([`try_exit_seat`]); on success the block takes the
/// exit bit (29 of `+4`), its `+0` word follows the request's second
/// dword's low byte, and the body's actor (`+0x12c`) is ordered out
/// ([`actor_exit_order`]). Answers whether the unit left.
pub fn seat_exit(m: &mut dyn GuestMemory, unit: u32, request: &[u32; 8]) -> Result<bool, MemFault> {
    let body = object_body(m, unit)?;
    let block = unit_block(m, body)?;
    let pending = m.u32(block.wrapping_add(4))?;
    if pending >> 29 & 1 != 0 || pending >> 31 & 1 != 0 || m.u32(block.wrapping_add(8))? & 1 != 0 {
        return Ok(false);
    }
    for kind in [0x1d, 0x1c, 0x1f, 0x20] {
        clear_pending_action(m, unit, kind)?;
    }
    m.set_u8(body.wrapping_add(0x258), 0)?;
    if !try_exit_seat(m, unit)? {
        return Ok(false);
    }
    let block = unit_block(m, body)?;
    let pending = m.u32(block.wrapping_add(4))?;
    m.set_u32(block.wrapping_add(4), pending | 0x2000_0000)?;
    let word = m.u32(block)?;
    m.set_u32(block, if request[1] as u8 != 0 { word | 1 } else { word & !1 })?;
    let actor = m.u32(body.wrapping_add(0x12c))?;
    if actor != u32::MAX {
        actor_exit_order(m, actor)?;
    }
    Ok(true)
}

/// `0x000eaea0` (kind `0x1e`): the leave request — the exit
/// ([`exit_seat`], not immediate) whatever comes of it; answers yes.
pub fn seat_leave(m: &mut dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    exit_seat(m, unit, false)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// The object pool, one body, the tag index and the request table
    /// pointing every kind at one zeroed descriptor.
    const ARRAY: u32 = 0x0062_0000;
    const SLOTS: u32 = 0x0062_1000;
    const BODY: u32 = 0x0063_0000;
    const TAGS: u32 = 0x0053_0000;
    const DESCRIPTOR: u32 = 0x0052_6000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0x004e_0000, 0x1_0000).map(0x0046_7000, 0x1000).map(0x004f_5000, 0x1000);
        g.put_u32(OBJECTS, ARRAY).put_u32(ARRAY + 0x44, SLOTS);
        g.put_u32(0x004e_3b44, TAGS);
        for kind in 0..0x24u32 {
            g.put_u32(REQUESTS + kind * 4, DESCRIPTOR);
        }
        g.map(DESCRIPTOR, 0x1000).map(SLOTS, 0x1000).map(BODY, 0x1000);
        g.put_u32(SLOTS + 8, BODY);
        g
    }

    #[test]
    fn the_exit_animation_maps_the_current_state_when_the_exit_is_now() {
        let mut g = guest();
        for (current, crouched, answer) in [
            (0x0600_0085u32, false, 0x0600_0085u32),
            (0x0600_0085, true, 0x0600_0087),
            (0x0600_0086, true, 0x0600_0087),
            (0x0600_0086, false, 0x0600_0086),
            (0x0600_0084, false, 0x0600_0084),
            (0x0400_0089, false, 0x0400_0089),
            (0x0700_002c, false, 0x0700_002c),
            (0x0700_0039, false, 0x0700_0039),
            (0x0700_00c9, false, 0x0700_00c9),
            (0x0500_00cb, false, 0x0500_00cb),
            (0x1234_5678, false, 0x0700_0101),
        ] {
            g.put_u32(BODY + 0x14c, current);
            assert_eq!(exit_animation(&mut g, 0, crouched, true).unwrap(), answer);
        }
    }

    #[test]
    fn clearing_a_pending_action_drops_only_its_bit() {
        let mut g = guest();
        g.put_u32(BODY + 0x346, 0x100);
        g.put_u32(BODY + 0x100 + 4, 0xffff_ffff);
        clear_pending_action(&mut g, 0, 0x1d).unwrap();
        assert_eq!(g.u32(BODY + 0x100 + 4).unwrap(), 0xdfff_ffff);
        clear_pending_action(&mut g, 0, 0x1c).unwrap();
        assert_eq!(g.u32(BODY + 0x100 + 4).unwrap(), 0xcfff_ffff);
        g.put_u32(BODY + 0x100 + 8, 1);
        clear_pending_action(&mut g, 0, 0x20).unwrap();
        assert_eq!(g.u32(BODY + 0x100 + 8).unwrap(), 0);
    }

    #[test]
    fn a_seat_request_gates_on_the_unit_the_seat_and_the_seat_definition() {
        let mut g = guest();
        let seats = 0x0053_2000;
        g.put_u32(BODY, 0x8000_0001);
        g.put_u32(TAGS + (1 << 4) + 8, 0x0053_1000);
        g.put_u32(0x0053_1000 + 0x1cc, seats);
        // Seat 3's definition lacks bit 15: no request leaves, so no gap.
        g.put_u32(seats + 3 * 0xb0, 0xffff_7fff);
        seat_request(&mut g, 0x17, 0, 3, 0, 0).unwrap();
        seat_request(&mut g, 0x18, 0, 3, 0, 0).unwrap();
        seat_request(&mut g, 0x17, u32::MAX, 3, 0, 0).unwrap();
        seat_request(&mut g, 0x17, 0, -1, 0, 0).unwrap();
    }

    #[test]
    fn an_actor_order_never_leaves_a_disabled_ai() {
        let mut g = guest();
        g.put_u32(AI_GLOBALS, 0x0053_3000);
        g.put_u8(0x0053_3000 + 1, 0);
        actor_exit_order(&mut g, 0x8000_0007).unwrap();
    }

    #[test]
    fn the_root_of_the_parent_chain_answers_the_presence_bit() {
        let mut g = guest();
        g.put_u32(SLOTS + 12 + 8, BODY + 0x400);
        g.put_u32(BODY + 0x14, 1);
        g.put_u32(BODY + 0x400 + 0x14, u32::MAX);
        g.put_u8(SLOTS + 12 + 2, 0x40);
        assert!(root_present(&mut g, 0).unwrap());
        g.put_u8(SLOTS + 12 + 2, 0x00);
        assert!(!root_present(&mut g, 0).unwrap());
    }

    #[test]
    fn a_unit_already_leaving_refuses_a_second_exit_request() {
        let mut g = guest();
        g.put_u32(BODY + 0x346, 0x100);
        g.put_u32(BODY + 0x100 + 4, 0x2000_0000);
        assert!(!seat_exit(&mut g, 0, &[0x1d, 0, 0, 0, 0, 0, 0, 0]).unwrap());
    }

    #[test]
    fn a_unit_without_a_parent_or_a_seat_cannot_leave_it() {
        let mut g = guest();
        g.put_u32(BODY + 0x14, u32::MAX);
        assert!(!try_exit_seat(&mut g, 0).unwrap());
        g.put_u32(BODY + 0x14, 0x8000_0009);
        g.put_u16(BODY + 0x1fc, 0xffff);
        assert!(!try_exit_seat(&mut g, 0).unwrap());
    }

    /// The unit (slot 0, `BODY`) with one child (slot 1, `BODY + 0x400`)
    /// whose attachment records lie in unmapped memory, so a refresh that
    /// reaches them faults: the way to see how far the refresh went.
    fn parent_with_a_child_that_faults(g: &mut FakeGuest) {
        g.put_u32(SLOTS + 12 + 8, BODY + 0x400);
        g.put_u32(BODY + 0x14, u32::MAX).put_u32(BODY + 0x10, 1).put_u32(BODY + 0xc, u32::MAX);
        g.put_u32(BODY + 0x400 + 0x14, u32::MAX).put_u32(BODY + 0x400 + 0x10, u32::MAX);
        g.put_u32(BODY + 0x400 + 0xc, u32::MAX).put_u32(BODY + 0x400 + 4, 0x10);
        g.put_u16(BODY + 0x400 + 0x11c, 8).put_u16(BODY + 0x400 + 0x11e, 0x7fff);
    }

    #[test]
    fn the_attachment_refresh_reaches_the_children_unless_the_object_is_hidden_or_deleted() {
        let mut g = guest();
        parent_with_a_child_that_faults(&mut g);
        assert!(refresh_attachments(&mut g, 0, true, false, false, false).is_err(), "the child's records are read");
        g.put_u8(BODY + 4, 1);
        assert!(refresh_attachments(&mut g, 0, true, false, false, false).is_ok(), "a hidden object ends it");
        assert!(refresh_attachments(&mut g, 0, true, false, false, true).is_ok(), "also when removal is ignored");
        g.put_u8(BODY + 4, 0).put_u8(SLOTS + 2, 0x10);
        assert!(refresh_attachments(&mut g, 0, true, false, false, true).is_ok(), "a deleted slot ends it");
        assert!(refresh_attachments(&mut g, 0, true, false, false, false).is_ok());
    }

    #[test]
    fn the_attachment_refresh_asks_the_whole_parent_chain_unless_removal_is_ignored() {
        let mut g = guest();
        g.put_u32(SLOTS + 12 + 8, BODY + 0x400);
        g.put_u32(BODY + 0x400 + 0x14, 0).put_u32(BODY + 0x14, u32::MAX);
        g.put_u32(BODY + 0x400 + 0x10, u32::MAX).put_u32(BODY + 0x400 + 0xc, u32::MAX);
        g.put_u32(BODY + 0x400 + 4, 0x10).put_u16(BODY + 0x400 + 0x11c, 8).put_u16(BODY + 0x400 + 0x11e, 0x7fff);
        assert!(refresh_attachments(&mut g, 1, true, false, false, true).is_err(), "ignoring removal reads the records");
        assert!(refresh_attachments(&mut g, 1, true, false, false, false).is_err());
        g.put_u8(BODY + 4, 1);
        assert!(refresh_attachments(&mut g, 1, true, false, false, false).is_ok(), "a hidden parent ends it");
        assert!(refresh_attachments(&mut g, 1, true, false, false, true).is_err(), "unless removal is ignored");
    }

    #[test]
    fn the_attachment_refresh_walks_the_siblings_only_when_asked() {
        let mut g = guest();
        parent_with_a_child_that_faults(&mut g);
        // Slot 1 is the unit's sibling instead of its child.
        g.put_u32(BODY + 0x10, u32::MAX).put_u32(BODY + 0xc, 1);
        assert!(refresh_attachments(&mut g, 0, true, false, false, false).is_ok());
        assert!(refresh_attachments(&mut g, 0, true, false, true, false).is_err());
    }

    #[test]
    fn hiding_a_unit_touches_the_attachments_when_the_root_is_present_and_sets_the_bit() {
        let mut g = guest();
        parent_with_a_child_that_faults(&mut g);
        assert!(set_attached(&mut g, 0, true).is_ok(), "no root, no touch");
        assert_eq!(g.u8(BODY + 4).unwrap() & 1, 1);
        g.put_u8(BODY + 4, 0).put_u8(SLOTS + 2, 0x40);
        assert!(set_attached(&mut g, 0, true).is_err(), "the touch reaches the child");
        g.put_u8(BODY + 4, 1).put_u8(SLOTS + 2, 0x40);
        assert!(set_attached(&mut g, 0, false).is_err(), "the unhide touches the child too");
        assert_eq!(g.u8(BODY + 4).unwrap() & 1, 0, "the bit is cleared before the touch");
    }

    #[test]
    fn the_prediction_record_waits_for_the_root_bit_and_the_net_bit() {
        let mut g = guest();
        record_prediction(&mut g, 0).unwrap();
        g.put_u8(SLOTS + 2, 0x40).put_u32(BODY + 4, 0x200);
        let gap = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| record_prediction(&mut g, 0)));
        assert!(gap.is_err(), "both bits set reach the named gap");
    }
}
