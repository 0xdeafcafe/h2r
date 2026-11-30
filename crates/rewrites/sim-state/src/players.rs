//! Players and local users' first-person state as accessors over the
//! World's [`PlayersState`] (docs/rewrites/sim-world/sim-world.md, "The players store"),
//! and the animation channels as typed views over any [`Mem`]. The HUD's two
//! address-returning lookups, `local_player` and `player_by_datum`, stay
//! views over [`PlayersMem`] until the seats slice moves them.

use guest_layout::object::Object;
use guest_layout::player::Player;
use guest_layout::{DatumArray, Datum, Fault, Mem, Off};

use crate::ObjectId;

pub use sim_players::{PlayersMem, PlayersState};

/// A live player's salted handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlayerId(pub u32);

impl PlayerId {
    /// The slot in the players pool.
    pub const fn index(self) -> u16 {
        self.0 as u16
    }
}

/// One listed player.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerView {
    pub id: PlayerId,
    pub name: String,
    pub team: i8,
    /// The machine id (`Player::MACHINE`).
    pub machine: [u8; 6],
    /// The local user index, `None` for a remote player.
    pub local_user: Option<u16>,
    /// The unit the player controls, `None` between lives.
    pub unit: Option<ObjectId>,
    /// Spawn protection ticks left.
    pub spawn_grace: i16,
    /// Active camouflage ticks left.
    pub camo_timer: i16,
}

/// The listed players in slot order: live and not leaving (`Player::listed`).
/// Empty while no game has initialised the players.
pub fn players(state: &PlayersState) -> Vec<PlayerView> {
    state
        .iter()
        .filter(|(_, p)| p.listed())
        .map(|(h, p)| PlayerView {
            id: PlayerId(h.raw()),
            name: p.name(),
            team: p.team(),
            machine: p.machine(),
            local_user: u16::try_from(p.local_user()).ok(),
            unit: Datum(p.unit()).get().map(ObjectId),
            spawn_grace: p.spawn_grace(),
            camo_timer: p.camo_timer(),
        })
        .collect()
}

/// The player index each of the four local users maps to (`+0xc` of the
/// players' globals), `None` for an unmapped user or before the globals exist.
pub fn local_users(state: &PlayersState) -> [Option<u16>; sim_players::FIRST_PERSON_USERS] {
    let mut out = [None; sim_players::FIRST_PERSON_USERS];
    if state.globals.addr == 0 {
        return out;
    }
    for (slot, index) in out.iter_mut().zip(state.globals.record.local_users()) {
        *slot = (index != u32::MAX).then_some(index as u16);
    }
    out
}

/// The record of local user `user`'s player, as the HUD finds it
/// (`0x0014de70`): the users' `+0xc` index into the players' table, with no
/// salt or live check. `None` for no player or a user past the four.
pub fn local_player<M: Mem + ?Sized>(m: &M, user: u32) -> Result<Option<Player>, Fault> {
    if user as usize >= sim_players::FIRST_PERSON_USERS {
        return Ok(None);
    }
    let Some(globals) = guest_layout::global::PLAYER_GLOBALS.pointer(m)? else {
        return Ok(None);
    };
    let index = Off::<u32>::new(0xc + 4 * user).read(m, globals)?;
    if index == u32::MAX {
        return Ok(None);
    }
    let Some(addr) = guest_layout::global::PLAYERS.pointer(m)? else {
        return Ok(None);
    };
    let data = DatumArray::at(addr).data(m)?;
    Ok(Some(Player::at(data.wrapping_add((index & 0xffff) * Player::SIZE))))
}

/// The record `datum` names (`0x0016bae0`): below the table's high-water
/// mark (signed) and the slot's salt is the datum's. No live-bit check.
pub fn player_by_datum<M: Mem + ?Sized>(m: &M, datum: u32) -> Result<Option<Player>, Fault> {
    if datum == u32::MAX {
        return Ok(None);
    }
    let Some(addr) = guest_layout::global::PLAYERS.pointer(m)? else {
        return Ok(None);
    };
    let array = DatumArray::at(addr);
    let index = datum & 0xffff;
    if index as i32 >= array.high_water(m)? {
        return Ok(None);
    }
    let size = array.element_size(m)? as u32;
    let player = Player::at(array.data(m)?.wrapping_add(size.wrapping_mul(index)));
    let salt = player.salt(m)?;
    Ok((salt != 0 && salt == (datum >> 16) as u16).then_some(player))
}

/// How many local players the game splits the screen for (`+8` of the
/// players' globals, a half word), `None` before the globals exist.
pub fn local_player_count(state: &PlayersState) -> Option<u16> {
    (state.globals.addr != 0).then(|| state.globals.record.local_player_count())
}

/// One local user's first-person state: the block the `first_person` phase
/// (`0x00165dc1`) keeps per user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstPersonView {
    pub user: u8,
    /// The unit shown (`+4`), `None` while none is.
    pub unit: Option<ObjectId>,
    /// `+8`: what the phase compares with the player's `+0x88` byte mapped
    /// through `0x0016896f`; a change rebuilds the user's slots.
    pub key: u32,
}

/// The first-person state of local user `user` (0 to 3), `None` while the
/// block does not exist or `user` is out of range.
pub fn first_person(state: &PlayersState, user: u8) -> Option<FirstPersonView> {
    let (at, size) = (usize::from(user), sim_players::FIRST_PERSON_USER_SIZE);
    if at >= sim_players::FIRST_PERSON_USERS || state.first_person.addr == 0 {
        return None;
    }
    let block = &state.first_person.bytes[at * size..(at + 1) * size];
    let word = |o: usize| u32::from_le_bytes([block[o], block[o + 1], block[o + 2], block[o + 3]]);
    Some(FirstPersonView { user, unit: Datum(word(4)).get().map(ObjectId), key: word(8) })
}

/// One animation channel (`0x20` bytes in the manager).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// The channel's graph (`jmad` tag datum), `None` when unset.
    pub graph: Option<u32>,
    /// `-1` the channel's graph, else a position in its inheritance list.
    pub inherited: i16,
    /// The animation's index in that graph; `-1` none.
    pub index: i16,
    /// Frame, 0 to the animation's frame count minus one.
    pub frame: f32,
}

impl Channel {
    /// The channel plays an animation: a graph, a non-negative index and a
    /// sane inheritance slot.
    pub fn active(&self) -> bool {
        self.graph.is_some() && self.index >= 0 && self.inherited >= -1
    }
}

/// An object's animation state: the manager's graph and its three channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimState {
    pub graph: Option<u32>,
    pub channels: [Channel; 3],
}

/// Offsets a manager can be at (`live-telemetry`'s `MANAGER_OFFSETS`).
const MANAGER_OFFSETS: std::ops::Range<i16> = 0x12c..0x2000;
const MANAGER_GRAPH: u32 = 0x68;
const CHANNEL_SIZE: u32 = 0x20;

/// The animation state of `object`'s body, `None` for an object without a
/// manager (`Object::ANIMATION_MANAGER` outside the manager offsets).
pub fn anim<M: Mem + ?Sized>(m: &M, body: Object) -> Result<Option<AnimState>, Fault> {
    let offset = body.animation_manager(m)?;
    if !MANAGER_OFFSETS.contains(&offset) {
        return Ok(None);
    }
    let manager = body.addr.wrapping_add(offset as u32);
    let mut channels = [Channel { graph: None, inherited: -1, index: -1, frame: 0.0 }; 3];
    for (i, c) in channels.iter_mut().enumerate() {
        let at = manager.wrapping_add(i as u32 * CHANNEL_SIZE);
        *c = Channel {
            graph: Datum(Off::<u32>::new(0).read(m, at)?).get(),
            inherited: Off::<i16>::new(4).read(m, at)?,
            index: Off::<i16>::new(6).read(m, at)?,
            frame: Off::<f32>::new(0x1c).read(m, at)?,
        };
    }
    Ok(Some(AnimState {
        graph: Datum(Off::<u32>::new(MANAGER_GRAPH).read(m, manager)?).get(),
        channels,
    }))
}

#[cfg(test)]
mod tests;
