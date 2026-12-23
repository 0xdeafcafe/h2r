//! Who the commands act for: the first local user with a player, and that player's unit.

use guest_layout::game::PlayerGlobals;
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::PLAYER_GLOBALS;
use guest_layout::view::players;

/// The local users the game maps to players.
const USERS: u32 = 4;

/// The first local user that has a player (`players_first_active_user`, `0x14dde0`) and the
/// player's datum. None before the player globals exist or when no user is mapped.
pub(super) fn first_active(m: &dyn GuestMemory) -> Result<Option<(u32, DatumHandle)>, MemFault> {
    let globals = m.u32(PLAYER_GLOBALS.base)?;
    if globals == 0 {
        return Ok(None);
    }
    for user in 0..USERS {
        let at = globals.wrapping_add(PlayerGlobals::LOCAL_PLAYERS.offset).wrapping_add(4 * user);
        if let Some(player) = DatumHandle::from_raw(m.u32(at)?) {
            return Ok(Some((user, player)));
        }
    }
    Ok(None)
}

/// The unit `player` controls, if it has one (a dead player has none).
pub(super) fn unit_of(m: &dyn GuestMemory, player: DatumHandle) -> Result<Option<DatumHandle>, MemFault> {
    let Some(array) = players::array(m)? else {
        return Ok(None);
    };
    match array.get(m, player)? {
        Some(p) => p.unit(m),
        None => Ok(None),
    }
}

/// Why a command did nothing: no local user has a player.
pub(super) const NO_PLAYER: &str = "no player is playing on this machine";
/// Why a command did nothing: the first local user's player has no unit.
pub(super) const NO_UNIT: &str = "the player has no unit";

/// The first active user, and the unit of its player; else why there is none ([`NO_PLAYER`],
/// [`NO_UNIT`]).
pub(super) fn first_unit(m: &dyn GuestMemory) -> Result<Result<(u32, DatumHandle), &'static str>, MemFault> {
    let Some((user, player)) = first_active(m)? else {
        return Ok(Err(NO_PLAYER));
    };
    Ok(unit_of(m, player)?.map(|unit| (user, unit)).ok_or(NO_UNIT))
}
