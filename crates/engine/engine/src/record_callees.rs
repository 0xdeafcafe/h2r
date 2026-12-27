//! The envelope's leaf callees that are Rust (`h2 disasm` for each address;
//! their differentials are `tests/record_differential.rs`):
//!
//! | Function | Port |
//! |---|---|
//! | `0x68350`, the gather's player-set change, with its roster reset `0x84270` and the peer entry reset `0x84c90` (kind 0) | [`gather_change`] |
//! | `0x68090`, the first pre-save entry | [`pre_save_net`] |
//! | `0x16eff0`, the third pre-save entry, with `0x11bed0` and the BSP walk `0x14a280` | [`pre_save_leaves`] |
//!
//! Each reads and writes guest memory only through the [`GuestMemory`] it is
//! given; a case the retail code reaches through a table it does not hold
//! (the peer reset's kinds 1 to 4) is a named panic.

use guest_layout::memory::{GuestMemory, MemFault};

use crate::envelope::{NETWORK, RUN_ENABLED, SESSION, TIME};

/// `+0x84` of the session block: a player-set change is waiting.
const WAITING: u32 = 0x84;
/// `+0x1c`: the mask of the roster's slots; `+0x24`: its sixteen six-byte
/// addresses; `+0x18`: the slot being changed (`-1` for none).
const ROSTER_MASK: u32 = 0x1c;
const ROSTER: u32 = 0x24;
const CHANGING: u32 = 0x18;
/// The session block's pointer to the network block.
const NETWORK_AT: u32 = 4;
/// `+0x88`: the mask of the peers in use; `+0x8c`: sixteen peer entries of
/// [`PEER_BYTES`], each with an address at `+0x14` and a held flag at `+0xc`.
const PEER_MASK: u32 = 0x88;
const PEERS: u32 = 0x8c;
const PEER_BYTES: u32 = 0xb4;
/// `+0xbcc`: the roster mask's copy, `+0xbd0`: the roster's.
const ROSTER_MASK_COPY: u32 = 0xbcc;
const ROSTER_COPY: u32 = 0xbd0;
/// The network block's mode (`+8`) and its sixteen slots of `0x88` bytes at `+0x7c`.
const MODE: u32 = 8;
const SLOTS: u32 = 0x7c;
const SLOT_BYTES: u32 = 0x88;
/// The network block's save request byte.
const SAVE_ASKED: u32 = 0x2e;

fn bit(i: u32) -> u32 {
    1u32.wrapping_shl(i)
}

/// A pending roster change or a mismatch with the active session needs
/// an idle update. A pending change still leaves the session reads live.
pub fn need_to_generate_updates(m: &dyn GuestMemory, watcher: u32) -> Result<bool, MemFault> {
    const SYNCHRONOUS_CLIENT: u32 = 3;
    const SESSION_AT: u32 = 0xc;
    const SESSION_STATE: u32 = 0x741c;
    const SESSION_MODE: u32 = 0x4980;
    const SESSION_CHANGE: u32 = 0x7618;

    let world = m.u32(watcher.wrapping_add(NETWORK_AT))?;
    if world == 0 || m.u32(world.wrapping_add(MODE))? == SYNCHRONOUS_CLIENT {
        return Ok(false);
    }
    let waiting = m.u8(watcher.wrapping_add(WAITING))? != 0;
    let session = m.u32(watcher.wrapping_add(SESSION_AT))?;
    if session == 0
        || !(3..=8).contains(&m.i32(session.wrapping_add(SESSION_STATE))?)
        || m.u32(session.wrapping_add(SESSION_MODE))? != 4
    {
        return Ok(waiting);
    }
    let changing = m.u32(watcher.wrapping_add(CHANGING))?;
    let current = m.u32(session.wrapping_add(SESSION_CHANGE))?;
    Ok(waiting || changing != current)
}

/// `0x68350` (`eax` = `flag + 4`, one stack argument `flag`): when the
/// session block `[0x4cf780]` has a player-set change waiting (`+0x84`),
/// the change is the roster mask (`+0x1c`) and the roster (`+0x18`
/// dwords from `+0x24`), the flag byte is set, and the roster's peers are
/// reset ([`reset_peers`]); the flag byte is cleared first. The waiting byte
/// then clears.
pub fn gather_change(m: &mut dyn GuestMemory, flag: u32) -> Result<(), MemFault> {
    let session = m.u32(SESSION)?;
    m.set_u8(flag, 0)?;
    if m.u8(session.wrapping_add(WAITING))? == 0 {
        return Ok(());
    }
    let dest = flag.wrapping_add(4);
    let mask = m.u32(session.wrapping_add(ROSTER_MASK))?;
    m.set_u32(dest, mask)?;
    let roster = m.bytes(session.wrapping_add(ROSTER), 0x60)?;
    m.write(dest.wrapping_add(4), &roster)?;
    reset_peers(m, session)?;
    m.set_u8(flag, 1)?;
    m.set_u8(session.wrapping_add(WAITING), 0)
}

/// `0x84270(session)`: every peer in use (`+0x88`) that is not held
/// (`+0xc` of its entry) and whose address is not one of the roster's is
/// reset (`0x84c90`, kind 0: held, stamped with the tick, address and
/// handles cleared); in a network of a mode other than 3 and 5 the slot of
/// the same index, when it is in use (its first dword is not `-1`), has its
/// `+0xa1` byte cleared and `+0xa0` set. The roster then copies to
/// `+0xbd0` with its mask at `+0xbcc`, and the slot being changed (`+0x18`)
/// is `-1`.
fn reset_peers(m: &mut dyn GuestMemory, session: u32) -> Result<(), MemFault> {
    for i in 0..16u32 {
        let entry = session.wrapping_add(PEERS).wrapping_add(PEER_BYTES * i);
        if m.u32(session.wrapping_add(PEER_MASK))? & bit(i) == 0 || m.u8(entry.wrapping_add(0xc))? != 0 {
            continue;
        }
        let known = m.u32(session.wrapping_add(ROSTER_MASK))?;
        let address = m.bytes(entry.wrapping_add(0x14), 6)?;
        let mut matched = false;
        for k in 0..16u32 {
            if known & bit(k) != 0 && m.bytes(session.wrapping_add(ROSTER + 6 * k), 6)? == address {
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        reset_entry(m, entry)?;
        let network = m.u32(session.wrapping_add(NETWORK_AT))?;
        let mode = m.u32(network.wrapping_add(MODE))?;
        if mode == 3 || mode == 5 {
            continue;
        }
        let slot = network.wrapping_add(SLOTS).wrapping_add(SLOT_BYTES * i);
        if m.u32(slot)? == u32::MAX {
            continue;
        }
        if m.u8(slot.wrapping_add(0x25))? != 0 {
            m.set_u8(slot.wrapping_add(0x25), 0)?;
        }
        m.set_u8(slot.wrapping_add(0x24), 1)?;
    }
    let mask = m.u32(session.wrapping_add(ROSTER_MASK))?;
    let roster = m.bytes(session.wrapping_add(ROSTER), 0x60)?;
    m.write(session.wrapping_add(ROSTER_COPY), &roster)?;
    m.set_u32(session.wrapping_add(ROSTER_MASK_COPY), mask)?;
    m.set_u32(session.wrapping_add(CHANGING), u32::MAX)
}

/// `0x84c90` with its kind 0 (the only kind `0x84270` passes): the peer's
/// entry is held (`+0xc` set) at the current tick (`+0x10`, from
/// `[0x510c54] + 8`), with its address (`+0x14`, six bytes) and two handles
/// (`+0x1c`, `+0x20`) cleared to zero and `-1`.
fn reset_entry(m: &mut dyn GuestMemory, entry: u32) -> Result<(), MemFault> {
    let tick = m.u32(m.u32(TIME)?.wrapping_add(8))?;
    m.set_u8(entry.wrapping_add(0xc), 1)?;
    m.set_u32(entry.wrapping_add(0x10), tick)?;
    m.set_u32(entry.wrapping_add(0x14), 0)?;
    m.write(entry.wrapping_add(0x18), &[0, 0])?;
    m.set_u32(entry.wrapping_add(0x1c), u32::MAX)?;
    m.set_u32(entry.wrapping_add(0x20), u32::MAX)
}

/// `0x68090(flags)`, the first pre-save entry: with the network running
/// (`[0x4cf770]`), the flags' bit 0 clear and a network of a mode other
/// than 3 and 5, the save request (`+0x2e`) is set.
pub fn pre_save_net(m: &mut dyn GuestMemory, flags: u32) -> Result<(), MemFault> {
    if m.u8(RUN_ENABLED)? == 0 || flags & 1 != 0 {
        return Ok(());
    }
    let network = m.u32(NETWORK)?;
    let mode = m.u32(network.wrapping_add(MODE))?;
    if mode == 3 || mode == 5 {
        return Ok(());
    }
    m.set_u8(network.wrapping_add(SAVE_ASKED), 1)
}

/// `[0x4686c4]`: the word `0x16eff0` and `0x11bed0` read.
const LEAF_WORD: u32 = 0x0046_86c4;
/// `[0x4e8c20]`: the players' globals; `+0xc` the four users' player handles.
const PLAYER_GLOBALS: u32 = 0x004e_8c20;
/// `[0x510c70]`: the output array, a word then one per record.
const OUTPUT: u32 = 0x0051_0c70;
/// The four records `0x4e9c8c + 0x358 * i`, whose first three floats are a point.
const RECORDS: u32 = 0x004e_9c8c;
const RECORD_BYTES: u32 = 0x358;
const RECORD_COUNT: u32 = 4;
/// `[0x4e033c]`: the BSP's walk table (`+4` nodes, `+0xc` planes);
/// `[0x4e0348]`: the table `0x11bed0` looks the leaf up in (`+0x30`).
const BSP: u32 = 0x004e_033c;
const LEAVES: u32 = 0x004e_0348;

/// `0x16eff0(flags)`, the third pre-save entry: unless the flags' bit 4 is
/// set, `[0x510c70]` gets the word `[0x4686c4]` sign-extended, then for each
/// of the four records `-1`, replaced when the user's player handle (the
/// dword at `[0x4e8c20] + 0xc + 4i`) is not `-1` by `0x11bed0`'s answer for
/// that record's point (its word at `+4`, sign-extended).
pub fn pre_save_leaves(m: &mut dyn GuestMemory, flags: u32) -> Result<(), MemFault> {
    if (!(flags >> 4)) & 1 == 0 {
        return Ok(());
    }
    let word = i32::from(m.u16(LEAF_WORD)? as i16) as u32;
    let output = m.u32(OUTPUT)?;
    m.set_u32(output, word)?;
    let users = m.u32(PLAYER_GLOBALS)?.wrapping_add(0xc);
    for i in 0..RECORD_COUNT {
        let at = output.wrapping_add(4 + 4 * i);
        m.set_u32(at, u32::MAX)?;
        if m.u32(users.wrapping_add(4 * i))? != u32::MAX {
            let cluster = leaf_of(m, RECORDS + RECORD_BYTES * i)?;
            m.set_u32(at, i32::from(cluster.0) as u32)?;
        }
    }
    Ok(())
}

/// `0x11bed0(point)`: the BSP leaf of a point, as the three fields retail
/// writes to the out record: the leaf's table word at `+4` (`-1` without a
/// leaf), `[0x4686c4]` at `+6` and the leaf index at `+0` (`-1` without one).
/// The caller reads the first; the others are the differential's.
pub fn leaf_of(m: &dyn GuestMemory, point: u32) -> Result<(i16, i16, u32), MemFault> {
    let di = m.u16(LEAF_WORD)?;
    if di == 0xffff {
        return Ok((di as i16, di as i16, u32::MAX));
    }
    let leaf = walk(m, point)?;
    if leaf == u32::MAX {
        return Ok((-1, di as i16, leaf));
    }
    let table = m.u32(m.u32(LEAVES)?.wrapping_add(0x30))?;
    let cluster = m.u16(table.wrapping_add(leaf.wrapping_mul(8)))? as i16;
    Ok((cluster, di as i16, leaf))
}

/// `0x14a280(eax = 0, ecx = [0x4e033c], edx = point)`: walks the BSP's
/// nodes from the root with single-precision arithmetic in the order
/// retail's SSE does: `plane.z * p.z + plane.y * p.y + plane.x * p.x -
/// plane.d`, a node's front child when it is not below zero (a NaN is
/// below), then the child's dword at `+1 + 3 * side` shifted down eight
/// bits. A child with bit 23 set ends the walk: `-1` or the index.
fn walk(m: &dyn GuestMemory, point: u32) -> Result<u32, MemFault> {
    let table = m.u32(BSP)?;
    let nodes = m.u32(table.wrapping_add(4))?;
    let planes = m.u32(table.wrapping_add(0xc))?;
    let p = [m.f32(point)?, m.f32(point.wrapping_add(4))?, m.f32(point.wrapping_add(8))?];
    let mut index = 0u32;
    for _ in 0..(1 << 24) {
        let node = nodes.wrapping_add((index & 0x7f_ffff).wrapping_mul(8));
        let plane = planes.wrapping_add(((m.u16(node)? as i16 as i32) << 4) as u32);
        let z = m.f32(plane.wrapping_add(8))? * p[2];
        let y = m.f32(plane.wrapping_add(4))? * p[1];
        let sum = z + y;
        let x = m.f32(plane)? * p[0];
        let value = (sum + x) - m.f32(plane.wrapping_add(0xc))?;
        // `comiss value, 0`; `jb`: below or unordered.
        let side = !(value < 0.0 || value.is_nan());
        let child = (m.u32(node.wrapping_add(1 + 3 * u32::from(side)))? as i32) >> 8;
        if child & 0x80_0000 != 0 {
            return Ok(if child == -1 { u32::MAX } else { child as u32 & 0x7f_ffff });
        }
        index = child as u32;
    }
    panic!("the BSP walk at {point:#x} did not end in {} steps: the tree has a cycle", 1u32 << 24)
}
