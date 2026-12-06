//! A player leaving the game: the player removal `0x152df0`, the unit's
//! detach `0x14cad0` and the engine's notice `0x157de0`, over the players
//! store (read from `h2 disasm`; docs/formats/rules/notes/2026-11-23-round-start-and-player-quit.md,
//! "The player leaving"). `G` is the globals block `[0x4e8c20]`.
//!
//! | Entry | Port | What it does |
//! |---|---|---|
//! | `0x152df0(player)` | [`leave`] | the unit marked for deletion, the unit detached, the player's machine, user and controller cleared, `+2` bit 1 set and bit 0 cleared, the tick stored at `+0x10`, `G+0` counted down, the engine told |
//! | `0x14cad0(player)`, no new unit | [`detach`] | the user's block unbound, the unit's controller fields, entity update and release, the player's unit and per-unit words cleared |
//! | `0x157de0(player)` | [`engine_notice`] | the engine's slot `+0x1c`, the quit event 11 and the entity's dirty mark |
//! | `0x152e53..0x152ea3` (the walk `0xbaeb0`, types 0 and 1) | [`clear_targets`] | each object holding the player at `+0x2a8` has it set to -1 (a distributed client's leaving) |
//! | `0x152340` | [`rescan`] | the players' bookkeeping bytes `G+4` and `G+5` after a detach |
//! | `0x1921f0(player)`, `0x192b20` | [`juggernaut_leave`] | Juggernaut's slot `+0x1c`: the role mask's bit cleared, the teams' mask rebuilt |
//! | `0xcbf60(unit, flag)`, with `0x10ccc0` and `0xcc810` | [`release_unit`] | the unit's `+0x134` bits 0 and 1, each weapon at `+0x218` released (`0x10ccc0`: the `+0x12c` bit 3, the engine record `0x15e300` writes), then the seat walk `0xcc810` clearing and re-claiming `+0x248` and `+0x24c` over the children at `+0x10` |
//!
//! The callees that touch the objects, the engine and the network are
//! [`Seams`]; the control bind and the block refresh are
//! [`membership::Seams`]. `0x14cad0`'s second argument (the unit to attach)
//! is the register `ebx`, which `0x152df0` holds at -1: its attach half
//! (`0x14cbb7..0x14cc83`) never runs from here, and is not ported.
//! [`release_unit`]'s seat-claim notice `0x1bbdf0` is the caller's (a named
//! gap in `engine::envelope`); every other read the release makes is over
//! the objects store, the tag definitions and the engine's globals. A body
//! shorter than an offset the release reads, or an index that points
//! outside it (the store's bodies are typed; retail's are not), reads as -1
//! for a word, `0xffff` for a half and 0 for a byte, and a link such a
//! word names is not followed.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::ObjectTable;
use sim_world::Handle;

use crate::membership::{self, NONE, set_controller, unset_user};
use crate::{LEAVING, Player, PlayersState};

/// The unit's object body: `+0x10b` bit 2 is "delete".
const DELETE_BYTE: usize = 0x10b;
/// The unit's controlling player (`+0x140`) and its previous slot (`+0x13c`).
const CONTROL_PREV: usize = 0x13c;
const CONTROL_PLAYER: usize = 0x140;
/// The unit's entity handle in its body.
const ENTITY: usize = 0xd4;
/// The parent link in an object's body.
const PARENT: usize = 0x14;
/// The entity update flag a detach and a leaving mark (`0x400`, `0x200`).
pub const DETACH_UPDATE: u32 = 0x400;
pub const NOTICE_UPDATE: u32 = 0x200;
/// The event kind the engine's notice posts.
pub const EVENT_PLAYER_QUIT: u32 = 11;

/// The callees below the player's leaving.
pub trait Seams: membership::Seams {
    /// `[[0x510c54] + 8]`: the game's tick.
    fn tick(&mut self) -> Result<u32, Self::Error>;
    /// `[[0x4e6948] + 0xc]`: the engine's type byte (4 is a distributed
    /// client's).
    fn engine_type(&mut self) -> Result<u8, Self::Error>;
    /// `0x152e36` and `0x152e43`: the unit's `+0x10b` bit 2 set, then `b7360`
    /// (`eax` the unit) marks it and its parents.
    fn delete_unit(&mut self, unit: u32) -> Result<(), Self::Error>;
    /// The walk `0xbaeb0` (type mask 3) a distributed client's leaving makes,
    /// clearing `+0x2a8` of each object that holds `player`
    /// ([`clear_targets`] over the objects).
    fn clear_targets(&mut self, player: u32) -> Result<(), Self::Error>;
    /// `0x14cb3d..0x14cb61`: the unit's `+0x13c` set to -1 and `+0x140` to
    /// `player`; its entity handle (`+0xd4`) is returned, -1 for none.
    fn detach_fields(&mut self, unit: u32, player: u32) -> Result<u32, Self::Error>;
    /// `0xb58c0(entity, flags)`: the entity's update flags.
    fn entity_event(&mut self, entity: u32, flags: u32) -> Result<(), Self::Error>;
    /// `0xcbf60(unit, flag)`: [`release_unit`] over the objects store, the
    /// tag definitions and the engine's globals.
    fn release_unit(&mut self, unit: u32, flag: u32) -> Result<(), Self::Error>;
    /// `0x13ac42` (`edx` the user): the local user's view released.
    fn user_released(&mut self, user: i32) -> Result<(), Self::Error>;
    /// `[0x4cf770]` set and `[0x4cf77b]` clear: the cookie `[0x4cf77c]` for
    /// `0x69580`, else `None`.
    fn peer_cookie(&mut self) -> Result<Option<u32>, Self::Error>;
    /// `0x69580(eax player, ecx cookie)`.
    fn forget_peer(&mut self, player: u32, cookie: u32) -> Result<(), Self::Error>;
    /// The engine's notice `0x157de0`; [`engine_notice`] unless a host
    /// answers it whole.
    fn notice(&mut self, players: &PlayersState, player: u32) -> Result<(), Self::Error>
    where
        Self: Sized,
    {
        engine_notice(players, self, player)
    }
    /// `[[0x4e9ae8] + 0xc14]` names a loaded engine (`[idx*4 + 0x55e4d0]`).
    fn engine_loaded(&mut self) -> Result<bool, Self::Error>;
    /// `[0x4e6948] + 0x184` bit 0, the byte `0x157de0` tests.
    fn engine_net_flag(&mut self) -> Result<bool, Self::Error>;
    /// `0x158140`, with `0x196780`: the teams of `players` against the
    /// engine's team words.
    fn notice_hook(&mut self, players: &PlayersState) -> Result<(), Self::Error>;
    /// The engine's slot `+0x1c` (`push player`, stdcall), over the players
    /// as the notice finds them (`player` already marked leaving).
    fn engine_slot_leave(&mut self, players: &PlayersState, player: u32) -> Result<(), Self::Error>;
    /// `0x19eb30` over the event record `{+4 kind, +0xc player, +0x10 team}`,
    /// naming no player: every listed player of `players` is announced to.
    fn post_event(&mut self, players: &PlayersState, kind: u32, player: u32, team: i32) -> Result<(), Self::Error>;
    /// `0x196470`.
    fn flush_events(&mut self) -> Result<(), Self::Error>;
    /// `[[0x4e9ae8] + 4*index + 0x2c]`: the game-engine entity of a player
    /// slot, -1 for none (`index` the handle's low word, sign-extended).
    fn entity_of(&mut self, index: i32) -> Result<u32, Self::Error>;
}

fn handle_of(players: &PlayersState, raw: u32) -> Handle {
    players
        .players
        .handle_at((raw & 0xffff) as u16)
        .unwrap_or_else(|| panic!("leaving: player {raw:#x} names a free slot"))
}

fn player(players: &mut PlayersState, raw: u32) -> &mut Player {
    let h = handle_of(players, raw);
    players.players.get_mut(h).expect("a live slot")
}

/// `0x152df0(player)`.
pub async fn leave<S: Seams>(players: &mut PlayersState, s: &mut S, raw: u32) -> Result<(), S::Error> {
    let unit = player(players, raw).unit();
    if unit != u32::MAX {
        s.delete_unit(unit)?;
    }
    if s.engine_type()? == 4 {
        s.clear_targets(raw)?;
    }
    detach(players, s, raw).await?;
    player(players, raw).set_u32(0x30, u32::MAX);
    if let Some(cookie) = s.peer_cookie()? {
        s.forget_peer(raw, cookie)?;
    }
    {
        let p = player(players, raw);
        p.set_u16(0x1a, 0xffff);
        p.set_u32(0x14, 0);
        p.set_u16(0x18, 0);
        p.set_u16(0x1c, 0xffff);
        p.set_u32(0x20, u32::MAX);
    }
    unset_user(players, s, raw).await?;
    set_controller(players, raw, NONE);
    let tick = s.tick()?;
    {
        let p = player(players, raw);
        let flags = p.u16_at(2) | LEAVING;
        p.set_u16(2, flags);
        p.set_u32(0x10, tick);
        p.set_u16(2, flags & 0xfffe);
    }
    let g = &mut players.globals.record.bytes;
    let count = u32::from_le_bytes([g[0], g[1], g[2], g[3]]).wrapping_sub(1);
    g[0..4].copy_from_slice(&count.to_le_bytes());
    s.notice(players, raw)
}

/// `0x14cad0(player)` with no unit to attach (`ebx` -1).
pub async fn detach<S: Seams>(players: &mut PlayersState, s: &mut S, raw: u32) -> Result<(), S::Error> {
    let unit = player(players, raw).unit();
    if unit == u32::MAX {
        return Ok(());
    }
    let user = i32::from(player(players, raw).local_user());
    if user != NONE {
        s.bind(players, user, u32::MAX).await?;
        s.refresh(players, u32::MAX, user, u32::MAX).await?;
    }
    let entity = s.detach_fields(unit, raw)?;
    if entity != u32::MAX {
        s.entity_event(entity, DETACH_UPDATE)?;
    }
    s.release_unit(unit, 0)?;
    player(players, raw).set_unit(u32::MAX);
    let user = i32::from(player(players, raw).local_user());
    if user != NONE {
        s.user_released(user)?;
    }
    let p = player(players, raw);
    p.set_u32(0x38, 0);
    p.set_u16(0x3c, 0);
    p.set_u16(0x17c, 0);
    p.set_u16(0x17e, 0);
    rescan(players);
    Ok(())
}

/// `0x157de0(player)`.
pub fn engine_notice<S: Seams>(players: &PlayersState, s: &mut S, raw: u32) -> Result<(), S::Error> {
    if !s.engine_loaded()? {
        return Ok(());
    }
    if s.engine_type()? != 4 && s.engine_net_flag()? {
        s.notice_hook(players)?;
    }
    s.engine_slot_leave(players, raw)?;
    let team = players
        .players
        .get(handle_of(players, raw))
        .map_or(0, |p| i32::from(p.team()));
    s.post_event(players, EVENT_PLAYER_QUIT, raw, team)?;
    s.flush_events()?;
    if s.engine_loaded()? {
        let entity = s.entity_of(i32::from(raw as u16 as i16))?;
        if entity != u32::MAX {
            s.entity_event(entity, NOTICE_UPDATE)?;
        }
    }
    Ok(())
}

/// `0x152e36` and `b7360`: the unit's body `+0x10b` bit 2 set, then the
/// unit and every parent above it marked (header flags bit 1; the walk
/// stops at a unit already marked, as `b7360` does at its first test).
pub fn mark_unit_deleted(objects: &mut ObjectTable, unit: u32) {
    if let Some(h) = objects.handle_at(unit as u16)
        && let Some(o) = objects.get_mut(h)
        && let Some(b) = o.body.get_mut(DELETE_BYTE)
    {
        *b |= 4;
    }
    if unit == u32::MAX || objects.at_slot_of(unit).is_none_or(|(_, o)| o.flags & 2 != 0) {
        return;
    }
    let (mut at, mut steps, cap) = (unit, 0u32, 0x800u32);
    while let Some(h) = objects.handle_at(at as u16) {
        let Some(o) = objects.get_mut(h) else { break };
        o.flags |= 2;
        let up = o.body.get(PARENT..PARENT + 4).map_or(u32::MAX, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        steps += 1;
        if up == u32::MAX || steps > cap {
            break;
        }
        at = up;
    }
}

/// The object body's held target (`+0x2a8`): the player an object aims at.
const TARGET: usize = 0x2a8;
/// The type mask `0x152e60` gives the walk `0xbaeb0`: types 0 and 1.
const TARGET_TYPES: u32 = 3;

/// `0x152e53..0x152ea3`: the walk `0xbaeb0` over every live object whose type
/// bit is in the mask 3 (the header's flags filter is 0: every object), and
/// each one holding `player` at `+0x2a8` set to -1.
pub fn clear_targets(objects: &mut ObjectTable, player: u32) {
    let hits: Vec<Handle> = objects
        .iter()
        .filter(|(_, o)| {
            TARGET_TYPES & (1u32 << (u32::from(o.kind) & 31)) != 0
                && o.body.get(TARGET..TARGET + 4).is_some_and(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == player)
        })
        .map(|(h, _)| h)
        .collect();
    for h in hits {
        if let Some(o) = objects.get_mut(h) {
            o.body[TARGET..TARGET + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        }
    }
}

/// `0x14cb3d..0x14cb61`: the unit's `+0x13c` is -1 and `+0x140` the player;
/// its entity handle (`+0xd4`), -1 when the unit is absent.
pub fn unit_detach_fields(objects: &mut ObjectTable, unit: u32, player: u32) -> u32 {
    let Some(h) = objects.handle_at(unit as u16) else { return u32::MAX };
    let Some(o) = objects.get_mut(h) else { return u32::MAX };
    if o.body.len() < CONTROL_PLAYER + 4 {
        return u32::MAX;
    }
    o.body[CONTROL_PREV..CONTROL_PREV + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    o.body[CONTROL_PLAYER..CONTROL_PLAYER + 4].copy_from_slice(&player.to_le_bytes());
    let e = &o.body[ENTITY..ENTITY + 4];
    u32::from_le_bytes([e[0], e[1], e[2], e[3]])
}

/// `0x152340`: `G+4` set and `G+5` cleared, then each live player in slot
/// order: one with a unit, or marked (`+2` bit 3), clears `G+4`; one with
/// neither sets `G+5`.
pub fn rescan(players: &mut PlayersState) {
    let (mut a, mut b) = (1u8, 0u8);
    for (_, p) in players.players.iter() {
        if p.unit() != u32::MAX || p.u8_at(2) & 8 != 0 {
            a = 0;
        } else {
            b = 1;
        }
    }
    let g = &mut players.globals.record.bytes;
    g[4] = a;
    g[5] = b;
}

/// Juggernaut's slot `+0x1c` (`0x1921f0`, with `0x192b20` below it) on a
/// client or host (not engine type 4): the player's bit cleared from the
/// role word (`G+0` of `[0x510c9c]`, 16 bits; `cl` the handle's low byte,
/// shifts mod 32), then the teams word (`+2`) rebuilt: each player not
/// leaving whose index bit is in the roles contributes bit
/// `team & 31`. Returns the new (roles, teams); the entity update
/// `b58c0(entity, 0x20)` is the caller's.
pub fn juggernaut_leave(players: &PlayersState, roles: u16, raw: u32) -> (u16, u16) {
    let roles = roles & !(1u32 << (raw & 31)) as u16;
    let mut teams = 0u16;
    for (h, p) in players.players.iter() {
        if p.u8_at(2) & 2 != 0 {
            continue;
        }
        if u32::from(roles) & (1u32 << (u32::from(h.index() as u8) & 31)) != 0 {
            teams |= (1u32 << (u32::from(p.team() as u8) & 31)) as u16;
        }
    }
    (roles, teams)
}

/// `[0x4e3b44]`: the tag datum array (16-byte entries, `+8` the tag's
/// definition body). An object's body starts with its definition's tag.
const TAGS: u32 = 0x004e_3b44;
/// `[0x4e9ae8]`: the engine's globals (`+0xc14` the engine index, `+0xc18`
/// the record count, `+0xc1c` the `0x10`-byte records `0x15e300` walks).
const ENGINE_GLOBALS: u32 = 0x004e_9ae8;
/// The engines table the index names.
const ENGINES: u32 = 0x0055_e4d0;
/// The unit's in-seat words the release's walk claims a child into:
/// `+0x248` the seat that controls it, `+0x24c` the mount (a parent or a
/// gunner's seat).
const SEAT: usize = 0x248;
const MOUNT: usize = 0x24c;
/// The unit's first child (`+0x10`) and each child's next sibling (`+0xc`).
const FIRST_CHILD: usize = 0x10;
const NEXT_SIBLING: usize = 0xc;
/// The child's seat index in its parent's definition (`+0x1fc`), and the
/// index into its own body's arrays (`+0x346`: a byte at `+8`, a word at
/// `+4`).
const CHILD_SEAT: usize = 0x1fc;
const CHILD_INDEX: usize = 0x346;
/// The four weapons a unit holds (`+0x218`), each released by `0x10ccc0`.
const WEAPONS: usize = 0x218;
/// Retail's walks and recursions are unbounded; the port caps the sibling
/// walk and the depth above what the retail object count can reach.
const WALK_CAP: u32 = 0x1000;
const DEPTH_CAP: u32 = 0x800;

fn word(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(u32::MAX, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn half(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0xffff, |s| u16::from_le_bytes([s[0], s[1]]))
}

fn put_word(b: &mut [u8], at: usize, v: u32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

/// The seat-claim notice the walk makes when a unit's `+0x248` changes:
/// `0x1bbdf0(unit, old)`, `eax` the unit and `edx` the word it held. The
/// caller's (a named gap in `engine::envelope`).
pub type SeatNotice<'n> = dyn FnMut(u32, u32) -> Result<(), MemFault> + 'n;

/// `0xcbf60(unit, flag)`: the unit released from its seat and its owner.
/// The `+0x12c`, `+0x130` and `+0x13c` all -1 (no seat, no owner, no
/// controller) leaves the release on `flag`; any of them set forces it on;
/// the body's `+0x10a` bit 2 forces it off. On is the `+0x134` bits 0
/// and 1. Each of the four weapons at `+0x218` then goes through `0x10ccc0`
/// ([`release_weapon`]), and the seat walk `0xcc810`
/// ([`seat_walk`]) re-claims the unit's `+0x248` and `+0x24c` over its
/// children, noticing through `notice` when `+0x248` changed.
pub fn release_unit(
    objects: &mut ObjectTable,
    m: &mut dyn GuestMemory,
    unit: u32,
    flag: u32,
    notice: &mut SeatNotice<'_>,
) -> Result<(), MemFault> {
    let Some(h) = objects.handle_at(unit as u16) else { return Ok(()) };
    let weapons: [u32; 4] = {
        let b = &mut objects.get_mut(h).expect("a live slot").body;
        // `+0x12c`, `+0x130` and `+0x13c`: no seat, no owner, no controller.
        let unseated = word(b, 0x12c) == u32::MAX
            && word(b, 0x130) == u32::MAX
            && word(b, CONTROL_PREV) == u32::MAX;
        let mut on = if unseated { flag as u8 } else { 1 };
        if b.get(0x10a).is_some_and(|v| v >> 2 & 1 != 0) {
            on = 0;
        }
        let flags = if on != 0 { word(b, 0x134) | 3 } else { word(b, 0x134) & !3 };
        put_word(b, 0x134, flags);
        std::array::from_fn(|i| word(b, WEAPONS + 4 * i))
    };
    for w in weapons {
        if w != u32::MAX {
            release_weapon(objects, m, w)?;
        }
    }
    seat_walk(objects, m, unit, 0, notice)
}

/// `0x10ccc0(handle)`: one weapon of a released unit. The `+0x12c` bit 0
/// set names the object at `+0x154` whose controller (`+0x13c`) decides the
/// weapon's `+0x12c` bit 3 (held). A weapon whose header type is 2 with the
/// body's `+0x16c` bit 6 then has `0x15e300` ([`engine_record`]) copy its
/// controller into the engine's record.
fn release_weapon(
    objects: &mut ObjectTable,
    m: &mut dyn GuestMemory,
    handle: u32,
) -> Result<(), MemFault> {
    let Some(h) = objects.handle_at(handle as u16) else { return Ok(()) };
    let held = {
        let o = objects.get(h).expect("a live slot");
        o.body.get(0x12c).is_some_and(|v| v & 1 != 0)
            && o.body.get(0x154..0x158).is_some()
            && objects
                .handle_at(word(&o.body, 0x154) as u16)
                .and_then(|w| objects.get(w))
                .is_some_and(|owner| word(&owner.body, CONTROL_PREV) != u32::MAX)
    };
    {
        let b = &mut objects.get_mut(h).expect("a live slot").body;
        if let Some(v) = b.get_mut(0x12c) {
            *v = if held { *v | 8 } else { *v & 0xf7 };
        }
    }
    let o = objects.get(h).expect("a live slot");
    if (1u32 << (o.kind & 31)) & 4 != 0 && o.body.get(0x16c).is_some_and(|v| v >> 6 & 1 != 0) {
        engine_record(objects, m, handle)?;
    }
    Ok(())
}

/// `0x15e300(handle)`: the engine globals' record array (`+0xc1c`, the
/// count at `+0xc18`) walked for the last record holding `handle`; the
/// object its `+8` names gives its `+0x13c` to the record's `+0xc`. No
/// engine loaded, a `+8` of -1 or an object the store does not hold leaves
/// the records alone.
fn engine_record(
    objects: &mut ObjectTable,
    m: &mut dyn GuestMemory,
    handle: u32,
) -> Result<(), MemFault> {
    let globals = m.u32(ENGINE_GLOBALS)?;
    let index = m.u32(globals.wrapping_add(0xc14))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(());
    }
    let count = m.u32(globals.wrapping_add(0xc18))? as i32;
    let mut found = 0u32;
    if count > 0 {
        let mut at = globals.wrapping_add(0xc1c);
        for _ in 0..count {
            if m.u32(at)? == handle {
                found = at;
            }
            at = at.wrapping_add(0x10);
        }
    }
    let object = m.u32(found.wrapping_add(8))?;
    if object == u32::MAX {
        return Ok(());
    }
    if let Some(controller) = objects
        .handle_at(object as u16)
        .and_then(|o| objects.get(o))
        .map(|o| word(&o.body, CONTROL_PREV))
    {
        m.set_u32(found.wrapping_add(0xc), controller)?;
    }
    Ok(())
}

/// The definition body of the tag an object's body names.
fn definition(m: &dyn GuestMemory, body: &[u8]) -> Result<u32, MemFault> {
    let tags = m.u32(TAGS)?;
    // The low word of the salted datum names the entry (`and eax,0ffffh`).
    let at = tags.wrapping_add((word(body, 0) & 0xffff).wrapping_mul(16).wrapping_add(8));
    m.u32(at)
}

/// `0xcc810(unit)`: the seat walk of a released unit. `+0x248` and `+0x24c`
/// are cleared; the unit's definition (`+0xbc` bit 26) with a parent at
/// `+0x14`, an empty `+0x12c` and a mounting parent type (header 0 or 1)
/// mounts the parent in `+0x24c`. Two passes then walk the children at
/// `+0x10` (siblings at `+0xc`), each child of a body type 0 or 1 (`+0xaa`)
/// with a seat (`+0x1fc`) in the unit's definition (`+0x1cc`, records of
/// `0xb0`): the seat's bit 11 without bit 13 only recurses; bit 18 with a
/// controller (`+0x13c`) forces the gunner (bit 3); pass 0 takes a child
/// the seat's bit 2 (driver) with bit 11 clear and its `+0x346` array's
/// byte at `+8` clear, pass 1 one with bit 11 set and the word at `+4`
/// negative, each folding the seat the record's `+0x3e` names in first;
/// the driver claims `+0x248` (unless `+0x134` bit 1 is set or the seat is
/// taken) and the gunner `+0x24c` (when empty, or the seat it holds). A
/// child with no seat takes `+0x24c` on its own definition's `+0xbc` bit
/// 25. Every walked child recurses, and a changed `+0x248` notices
/// (`0x1bbdf0`) at the walk's end.
fn seat_walk(
    objects: &mut ObjectTable,
    m: &mut dyn GuestMemory,
    unit: u32,
    depth: u32,
    notice: &mut SeatNotice<'_>,
) -> Result<(), MemFault> {
    if depth > DEPTH_CAP {
        return Ok(());
    }
    let Some(h) = objects.handle_at(unit as u16) else { return Ok(()) };
    let def = definition(m, &objects.get(h).expect("a live slot").body)?;
    let before = {
        let b = &mut objects.get_mut(h).expect("a live slot").body;
        let before = word(b, SEAT);
        put_word(b, SEAT, u32::MAX);
        put_word(b, MOUNT, u32::MAX);
        before
    };
    if m.u32(def.wrapping_add(0xbc))? >> 26 & 1 != 0 {
        let o = objects.get(h).expect("a live slot");
        let parent = word(&o.body, PARENT);
        if parent != u32::MAX && word(&o.body, 0x12c) == u32::MAX {
            let mounts = objects
                .handle_at(parent as u16)
                .and_then(|p| objects.get(p))
                .is_some_and(|p| (1u32 << (p.kind & 31)) & 3 != 0);
            if mounts {
                put_word(&mut objects.get_mut(h).expect("a live slot").body, MOUNT, parent);
            }
        }
    }
    for pass in 0..2 {
        let mut cur = word(&objects.get(h).expect("a live slot").body, FIRST_CHILD);
        let mut steps = 0u32;
        while cur != u32::MAX && steps < WALK_CAP {
            steps += 1;
            let Some(child) = objects.handle_at(cur as u16) else { break };
            let body = &objects.get(child).expect("a live slot").body;
            if (1u32 << (body.get(0xaa).copied().unwrap_or(0) & 31)) & 3 != 0 {
                let seat = half(body, CHILD_SEAT);
                if seat == 0xffff {
                    let cdef = definition(m, body)?;
                    if m.u32(cdef.wrapping_add(0xbc))? >> 25 & 1 != 0 {
                        claim_mount(objects, h, cur);
                    }
                } else {
                    let seats = m.u32(def.wrapping_add(0x1cc))?;
                    let at = seats.wrapping_add((seat as i16 as i32).wrapping_mul(0xb0) as u32);
                    let flags = m.u32(at)?;
                    let boarding = flags >> 11 & 1 != 0;
                    if !(boarding && flags >> 13 & 1 == 0) {
                        let mut driver = flags >> 2 & 1 != 0;
                        let mut gunner = flags >> 3 & 1 != 0;
                        if flags >> 18 & 1 != 0 && word(body, CONTROL_PREV) != u32::MAX {
                            gunner = true;
                        }
                        let index = half(body, CHILD_INDEX) as i16 as i32;
                        let take = if pass == 0 {
                            !boarding && body.get((index + 8) as usize).is_some_and(|v| v & 1 == 0)
                        } else {
                            boarding && word(body, (index + 4) as usize) >> 31 & 1 != 0
                        };
                        if take {
                            if boarding {
                                let next = m.u16(at.wrapping_add(0x3e))?;
                                if next != 0xffff {
                                    let nflags =
                                        m.u32(seats.wrapping_add((next as i16 as i32).wrapping_mul(0xb0) as u32))?;
                                    if nflags >> 2 & 1 != 0 {
                                        driver = true;
                                    }
                                    if nflags >> 3 & 1 != 0 {
                                        gunner = true;
                                    }
                                }
                            }
                            claim_seat(objects, h, cur, driver, gunner);
                        }
                    }
                }
                seat_walk(objects, m, cur, depth + 1, notice)?;
            }
            cur = word(&objects.get(child).expect("a live slot").body, NEXT_SIBLING);
        }
    }
    if word(&objects.get(h).expect("a live slot").body, SEAT) != before {
        notice(unit, before)?;
    }
    Ok(())
}

/// The `0xcc9b1` claim: the driver takes `+0x248` (unless `+0x134` bit 1 is
/// set or a seat is held, the gunner then taking `+0x24c` only while it is
/// empty); without the driver, the gunner takes `+0x24c` while it is empty
/// or holds the seat.
fn claim_seat(objects: &mut ObjectTable, h: Handle, cur: u32, driver: bool, gunner: bool) {
    let b = &mut objects.get_mut(h).expect("a live slot").body;
    let (held, mount) = (word(b, SEAT), word(b, MOUNT));
    if driver && word(b, 0x134) >> 1 & 1 == 0 && held == u32::MAX {
        put_word(b, SEAT, cur);
        if gunner && mount == u32::MAX {
            put_word(b, MOUNT, cur);
        }
    } else if gunner && (mount == u32::MAX || mount == held) {
        put_word(b, MOUNT, cur);
    }
}

/// The `0xcca35` claim: the gunner's `+0x24c` while it is empty or holds
/// the seat.
fn claim_mount(objects: &mut ObjectTable, h: Handle, cur: u32) {
    let b = &mut objects.get_mut(h).expect("a live slot").body;
    let (held, mount) = (word(b, SEAT), word(b, MOUNT));
    if mount == u32::MAX || mount == held {
        put_word(b, MOUNT, cur);
    }
}
