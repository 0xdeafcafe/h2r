//! The player set's membership: the player-set change `0x14c630` and what
//! it calls over the players' store (read from `h2 disasm`). `G` is the
//! globals block `[0x4e8c20]`, `A` the players array `[0x4e8c24]`.
//!
//! | Entry | Port | What it does |
//! |---|---|---|
//! | `0x14f190(player, user)` | [`set_user`] | the player's local user: the old one unbound, `G+0xc+4*user` and `G+8` kept, the block `bind` and `refresh` run |
//! | `0x14f270(player, controller)` | [`set_controller`] | the player's controller: `G+0x1c+4*controller` and `G+0xa` kept |
//! | `0x14c880(mac)` | [`set_host`] | the host machine `G+0x90..0x98`; a changed host unbinds every player's user and controller, then rebinds the players of the host's machine slot |
//! | `0x14c630(mask, machines)` | [`set_change`] | the session's machines `G+0x2c`, `G+0x30` replace the old; a player whose machine slot is gone is removed, the others' slots are renumbered |
//!
//! The callees below the store are [`Seams`]: the user control bind
//! `0x1872d0`, the first-person block refresh `0x1682bf` and the player
//! removal `0x152df0`. They take the store, so a host that runs them on the
//! guest can move it out and back around the call.

use std::future::Future;

use sim_world::Handle;

use crate::{Player, PlayersState};

/// No user, controller or machine slot.
pub const NONE: i32 = -1;
/// Machine slots in a session.
pub const MACHINES: usize = 16;
/// Local users, and controllers.
pub const USERS: usize = 4;

/// The callees below the player set.
pub trait Seams {
    type Error;

    /// `0x1872d0` (`eax` user, `ecx` unit): the user's control block bound to
    /// `unit`.
    fn bind(
        &mut self,
        players: &mut PlayersState,
        user: i32,
        unit: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `0x1682bf` (`eax` unit; user, mode on the stack): the first-person
    /// block refreshed.
    fn refresh(
        &mut self,
        players: &mut PlayersState,
        unit: u32,
        user: i32,
        mode: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `[[0x4e6948] + 8]`: the game engine's mode.
    fn engine_mode(&mut self) -> Result<u32, Self::Error>;
    /// `0x152df0(player)`: the player removed.
    fn remove_player(
        &mut self,
        players: &mut PlayersState,
        player: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

fn slot_handle(players: &PlayersState, handle: u32) -> Handle {
    players
        .players
        .handle_at((handle & 0xffff) as u16)
        .unwrap_or_else(|| panic!("membership: player {handle:#x} names a free slot"))
}

fn player(players: &mut PlayersState, handle: u32) -> &mut Player {
    let h = slot_handle(players, handle);
    players.players.get_mut(h).expect("a live slot")
}

fn set_g_u32(players: &mut PlayersState, at: usize, v: u32) {
    players.globals.record.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// `G+base` indexed by a user or controller, which the guest does not check
/// and whose table is four dwords.
fn table(base: usize, i: i32, what: &str) -> usize {
    assert!((0..USERS as i32).contains(&i), "membership: {what} {i} is outside the four the globals table holds");
    base + 4 * i as usize
}

/// `word += delta` at `G+at`, wrapping, as `inc` and `dec` word do.
fn bump(players: &mut PlayersState, at: usize, delta: i16) {
    let b = &mut players.globals.record.bytes;
    let v = u16::from_le_bytes([b[at], b[at + 1]]).wrapping_add(delta as u16);
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// The next live slot after `after`, found one at a time since a callee may
/// remove players as the walk goes (the guest rescans the bitmap).
fn next_live(players: &PlayersState, after: i32) -> Option<u16> {
    let high = players.players.high_water() as i32;
    ((after + 1)..high).find(|&i| players.players.handle_at(i as u16).is_some()).map(|i| i as u16)
}

fn user_of(p: &Player) -> i32 {
    i32::from(p.local_user())
}

/// `0x14f190(player, -1)`: nothing when the player has no user.
pub(crate) async fn unset_user<S: Seams>(players: &mut PlayersState, s: &mut S, handle: u32) -> Result<(), S::Error> {
    let user = user_of(player(players, handle));
    if user == NONE {
        return Ok(());
    }
    s.bind(players, user, u32::MAX).await?;
    let user = user_of(player(players, handle));
    s.refresh(players, u32::MAX, user, u32::MAX).await?;
    let at = table(0xc, user, "local user");
    set_g_u32(players, at, u32::MAX);
    bump(players, 0x08, -1);
    player(players, handle).set_local_user(-1);
    Ok(())
}

/// `0x14f190(player, user)`.
pub async fn set_user<S: Seams>(
    players: &mut PlayersState,
    s: &mut S,
    handle: u32,
    user: i32,
) -> Result<(), S::Error> {
    if user_of(player(players, handle)) == user {
        return Ok(());
    }
    if user == NONE {
        return unset_user(players, s, handle).await;
    }
    unset_user(players, s, handle).await?;
    player(players, handle).set_local_user(user as i16);
    let at = table(0xc, user, "local user");
    set_g_u32(players, at, handle);
    bump(players, 0x08, 1);
    let (user, unit, state) = {
        let p = player(players, handle);
        (user_of(p), p.unit(), i32::from(p.state() as i8))
    };
    s.bind(players, user, unit).await?;
    // Mode 2 maps the HUD state 0 to 2 and 1 to 3.
    let mode = match (s.engine_mode()? == 2, state) {
        (true, 0) => 2,
        (true, 1) => 3,
        _ => state,
    };
    s.refresh(players, unit, user, mode as u32).await
}

/// `0x14f270(player, controller)`.
pub fn set_controller(players: &mut PlayersState, handle: u32, controller: i32) {
    let current = player(players, handle).controller();
    if current == controller {
        return;
    }
    if current != NONE {
        let at = table(0x1c, current, "controller");
        set_g_u32(players, at, u32::MAX);
        bump(players, 0x0a, -1);
        player(players, handle).set_controller(-1);
    }
    if controller == NONE {
        return;
    }
    player(players, handle).set_controller(controller);
    let at = table(0x1c, controller, "controller");
    set_g_u32(players, at, handle);
    bump(players, 0x0a, 1);
}

/// `0x14c880(mac)`: the host machine, `None` for no host.
pub async fn set_host<S: Seams>(
    players: &mut PlayersState,
    s: &mut S,
    mac: Option<[u8; 6]>,
) -> Result<(), S::Error> {
    let g = &players.globals.record;
    let mut index = NONE;
    if let Some(mac) = mac {
        let (mask, machines) = (g.machine_mask(), g.machines());
        for i in 0..MACHINES {
            if mask & (1 << i) != 0 && machines[6 * i..6 * i + 6] == mac {
                index = i as i32;
            }
        }
    }
    let flag = u8::from(mac.is_some());
    if flag == g.host_set() && (flag == 0 || mac == Some(g.host_machine())) && index == g.host_slot() {
        return Ok(());
    }
    // Every player's user and controller go.
    let mut at = NONE;
    while let Some(i) = next_live(players, at) {
        at = i32::from(i);
        let handle = players.players.handle_at(i).expect("live").raw();
        unset_user(players, s, handle).await?;
        set_controller(players, handle, NONE);
    }
    let g = &mut players.globals.record;
    g.set_host_set(flag);
    g.set_host_slot(index);
    g.set_host_machine(mac.unwrap_or([0; 6]));
    if index == NONE {
        return Ok(());
    }
    // The players of the host's machine take their own user and controller.
    let mut at = NONE;
    while let Some(i) = next_live(players, at) {
        at = i32::from(i);
        let h = players.players.handle_at(i).expect("live");
        let (slot, user, controller) = {
            let p = players.players.get(h).expect("live");
            (i32::from(p.u16_at(0x1a) as i16), i32::from(p.u16_at(0x1c) as i16), p.u32_at(0x20) as i32)
        };
        if slot == index {
            set_user(players, s, h.raw(), user).await?;
            set_controller(players, h.raw(), controller);
        }
    }
    Ok(())
}

/// `0x14c630(mask, machines)`: the session's machines change to `mask` and
/// `machines`.
pub async fn set_change<S: Seams>(
    players: &mut PlayersState,
    s: &mut S,
    mask: u32,
    machines: &[u8; 0x60],
) -> Result<(), S::Error> {
    let (old_mask, old) = (players.globals.record.machine_mask(), players.globals.record.machines());
    // Where each old machine is now: the first new slot with its id.
    let mut remap = [NONE; MACHINES];
    for i in 0..MACHINES {
        if old_mask & (1 << i) == 0 {
            continue;
        }
        remap[i] = (0..MACHINES)
            .find(|&j| mask & (1 << j) != 0 && machines[6 * j..6 * j + 6] == old[6 * i..6 * i + 6])
            .map_or(NONE, |j| j as i32);
    }
    let lookup = |slot: u16| -> i32 {
        let s = i32::from(slot as i16);
        assert!((0..MACHINES as i32).contains(&s), "membership: a player holds machine slot {s}");
        remap[s as usize]
    };
    // A player whose machine is gone is removed.
    let mut at = NONE;
    while let Some(i) = next_live(players, at) {
        at = i32::from(i);
        let h = players.players.handle_at(i).expect("live");
        let slot = players.players.get(h).expect("live").u16_at(0x1a);
        if slot != 0xffff && lookup(slot) == NONE {
            s.remove_player(players, h.raw()).await?;
        }
    }
    let g = &mut players.globals.record;
    g.set_machine_mask(mask);
    g.set_machines(*machines);
    // The others follow their machines to the new slot.
    let mut at = NONE;
    while let Some(i) = next_live(players, at) {
        at = i32::from(i);
        let h = players.players.handle_at(i).expect("live");
        let p = players.players.get_mut(h).expect("live");
        let slot = p.u16_at(0x1a);
        if slot != 0xffff {
            let to = lookup(slot);
            if to != NONE {
                p.set_u16(0x1a, to as u16);
            }
        }
    }
    // The host machine's slot.
    let g = &players.globals.record;
    if g.host_set() == 0 {
        return Ok(());
    }
    let host = g.host_machine();
    let Some(j) = (0..MACHINES).find(|&j| mask & (1 << j) != 0 && machines[6 * j..6 * j + 6] == host) else {
        return Ok(());
    };
    if g.host_slot() == NONE {
        set_host(players, s, Some(host)).await
    } else {
        players.globals.record.set_host_slot(j as i32);
        Ok(())
    }
}
