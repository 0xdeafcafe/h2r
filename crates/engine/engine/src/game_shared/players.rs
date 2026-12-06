//! The players iterator and the small tests the engine's steps share.

use guest_layout::memory::{GuestMemory, MemFault};

use super::{ENGINES, GAME, INDEX, PLAYER, PLAYERS, R, Mem, USERS};
use crate::game_seam::leaves::entity_queue;

/// Which players the iterator passes over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// `0x19f240`: a player whose `+2` bit 1 is set (leaving).
    Leaving,
    /// `0x19f300`: a player with no unit (`+0x2c` is -1).
    NoUnit,
}

/// A datum-array iterator frame as retail keeps it on the stack: `+0` the
/// current element (0 once exhausted), `+4` the array, `+8` the handle and
/// `+0xc` the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Iter {
    pub cur: u32,
    pub array: u32,
    pub handle: u32,
    pub index: i32,
}

impl Iter {
    /// A fresh iterator over the players array `[0x4e8c24]`.
    pub fn new(m: &dyn GuestMemory) -> Result<Self, MemFault> {
        Ok(Self { cur: 0, array: m.u32(PLAYERS)?, handle: u32::MAX, index: -1 })
    }

    /// `0x16bc00`: the first live index at or after `from`, or `None`.
    fn scan(&self, m: &dyn GuestMemory, from: i32) -> Result<Option<i32>, MemFault> {
        if from < 0 {
            return Ok(None);
        }
        let high = m.i32(self.array.wrapping_add(0x38))?;
        if from >= high {
            return Ok(None);
        }
        let bits = m.u32(self.array.wrapping_add(0x48))?;
        let mut i = from;
        loop {
            if m.u32(bits.wrapping_add(4 * (i >> 5) as u32))? & (1u32 << (i & 31)) != 0 {
                return Ok(Some(i));
            }
            i += 1;
            if i >= high {
                return Ok(None);
            }
        }
    }

    fn set(&mut self, m: &dyn GuestMemory, found: Option<i32>) -> Result<(), MemFault> {
        match found {
            Some(i) => {
                let size = m.u32(self.array.wrapping_add(0x24))?;
                let data = m.u32(self.array.wrapping_add(0x44))?;
                let elem = size.wrapping_mul(i as u32).wrapping_add(data);
                self.index = i;
                self.cur = elem;
                let salt = i32::from(m.u16(elem)? as i16);
                self.handle = ((salt << 16) as u32) | i as u32;
            }
            None => {
                self.index = m.i32(self.array.wrapping_add(0x20))?;
                self.handle = u32::MAX;
                self.cur = 0;
            }
        }
        Ok(())
    }

    /// `0x19f240` or `0x19f300`: the next player the filter keeps. False
    /// once the array is exhausted (`cur` is then 0).
    pub fn next(&mut self, m: &dyn GuestMemory, skip: Skip) -> Result<bool, MemFault> {
        let found = self.scan(m, self.index.wrapping_add(1))?;
        self.set(m, found)?;
        while self.cur != 0 {
            let skipped = match skip {
                Skip::Leaving => m.u8(self.cur.wrapping_add(2))? & 2 != 0,
                Skip::NoUnit => m.u32(self.cur.wrapping_add(0x2c))? == u32::MAX,
            };
            if !skipped {
                break;
            }
            let found = self.scan(m, self.index.wrapping_add(1))?;
            self.set(m, found)?;
        }
        Ok(self.cur != 0)
    }
}

/// The four local users' first mapped index at or after `from`, or -1:
/// `[[0x4e8c20] + 0xc + 4 * i]` not -1.
pub fn next_user(m: &dyn GuestMemory, from: i32) -> Result<i32, MemFault> {
    if from < 0 {
        return Ok(-1);
    }
    let users = m.u32(USERS)?;
    for i in from..4 {
        if m.u32(users.wrapping_add(0xc).wrapping_add(4 * i as u32))? != u32::MAX {
            return Ok(i);
        }
    }
    Ok(-1)
}

/// The first mapped local user, or -1.
pub fn first_user(m: &dyn GuestMemory) -> Result<i32, MemFault> {
    next_user(m, 0)
}

/// The user after `user` (the first when `user` is -1), or -1.
pub fn following_user(m: &dyn GuestMemory, user: i32) -> Result<i32, MemFault> {
    if user == -1 { first_user(m) } else { next_user(m, user + 1) }
}

/// `0x162030`: the results block `G+0x304`, or 0 with no engine.
pub fn results_block(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(INDEX))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(0);
    }
    Ok(g.wrapping_add(0x304))
}

/// `0x15db30 (ecx: player)`: lives are limited, the player has no unit and
/// no lives left.
pub fn out_of_lives(m: &dyn GuestMemory, handle: u32) -> Result<bool, MemFault> {
    let e = m.u32(super::ENGINE)?;
    if (m.u32(e.wrapping_add(0x1b8))? as i32) <= 0 {
        return Ok(false);
    }
    let array = m.u32(PLAYERS)?;
    let p = (handle & 0xffff).wrapping_mul(PLAYER).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    Ok(m.u32(p.wrapping_add(0x2c))? == u32::MAX && m.u16(p.wrapping_add(0x1ac))? == 0)
}

/// `0x158a50 (esi: player)`: the player takes part in the round.
pub fn takes_part(m: &dyn GuestMemory, handle: u32) -> Result<bool, MemFault> {
    let array = m.u32(PLAYERS)?;
    let p = (handle & 0xffff).wrapping_mul(PLAYER).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let flags = m.u16(p.wrapping_add(2))?;
    if flags & 1 == 0 || flags & 2 != 0 || m.u8(p.wrapping_add(0xc0))? == 0xff {
        return Ok(false);
    }
    if m.u32(p.wrapping_add(0x2c))? != u32::MAX {
        return Ok(true);
    }
    if flags & 0x4000 != 0 {
        return Ok(false);
    }
    Ok(!out_of_lives(m, handle)?)
}

/// `0x15b2f0`: an engine, a mapped game state of 1, and a client or a
/// round state of 1.
pub fn user_ready(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(INDEX))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(false);
    }
    if m.u16(g.wrapping_add(super::ROUND_STATE))? != 1 {
        return Ok(false);
    }
    let e = m.u32(super::ENGINE)?;
    Ok(m.u8(e.wrapping_add(0xc))? == 4 || m.u32(g.wrapping_add(super::STATE))? == 1)
}

/// `0x15eb20 (ecx: player)`: whether the player is active in this engine:
/// true with no engine or no player; on engine kind 7 a player whose bit
/// is set in the word `[[0x510c9c]]` while `E+0x22c` bit 1 is set; else
/// `E+0x1c4` is not 1.
pub fn active(m: &dyn GuestMemory, handle: u32) -> Result<bool, MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(INDEX))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 || handle == u32::MAX {
        return Ok(true);
    }
    let e = m.u32(super::ENGINE)?;
    if m.u32(e.wrapping_add(0x180))? == 7 {
        let bit = 1u32 << (handle & 31);
        let word = u32::from(m.u16(m.u32(0x0051_0c9c)?)?);
        if word & bit != 0 && m.u8(e.wrapping_add(0x22c))? & 2 != 0 {
            return Ok(true);
        }
    }
    Ok(m.u32(e.wrapping_add(0x1c4))? != 1)
}

/// `0x161e10 (ecx: team)`: the team teams are on and the team is one of the
/// eight in play (`G+0xc` bit `team`).
pub fn team_present(m: &dyn GuestMemory, team: i32) -> Result<bool, MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(INDEX))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(false);
    }
    let e = m.u32(super::ENGINE)?;
    if m.u8(e.wrapping_add(0x184))? & 1 == 0 || !(0..8).contains(&team) {
        return Ok(false);
    }
    Ok(u32::from(m.u16(g.wrapping_add(0xc))?) & (1u32 << team) != 0)
}

/// `0x16bae0 (eax: handle, esi: array)`: the live element `handle` names in
/// the datum array `array`, or 0.
pub fn datum_get(m: &dyn GuestMemory, array: u32, handle: u32) -> Result<u32, MemFault> {
    if handle == u32::MAX {
        return Ok(0);
    }
    let index = handle & 0xffff;
    if index as i32 >= m.i32(array.wrapping_add(0x38))? {
        return Ok(0);
    }
    let elem = m.u32(array.wrapping_add(0x24))?.wrapping_mul(index).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let salt = m.u16(elem)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(0);
    }
    Ok(elem)
}

/// `0x152240 (eax: player, stack: slot)`: for slot 0 (the first of a
/// player's stat slots to be set), the player's unit is flagged for the
/// update (`O+0x134` bit 3, `O+0x2b8` set to `[0x45dc20]`), and its entity
/// (`O+0xd4`) is queued with `0x800000`.
pub fn slot_first_set(m: &mut dyn GuestMemory, handle: u32, slot: u16) -> Result<(), MemFault> {
    if slot != 0 {
        return Ok(());
    }
    let array = m.u32(PLAYERS)?;
    let p = (handle & 0xffff).wrapping_mul(PLAYER).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let unit = m.u32(p.wrapping_add(0x2c))?;
    let pool = m.u32(super::OBJECTS)?;
    let rows = m.u32(pool.wrapping_add(0x44))?;
    let at = (unit & 0xffff).wrapping_mul(12);
    let o = m.u32(rows.wrapping_add(at).wrapping_add(8))?;
    let k = m.u32(0x0045_dc20)?;
    let flags = m.u32(o.wrapping_add(0x134))?;
    m.set_u32(o.wrapping_add(0x134), flags | 8)?;
    m.set_u32(o.wrapping_add(0x2b8), k)?;
    let rows = m.u32(pool.wrapping_add(0x44))?;
    let o = m.u32(rows.wrapping_add(at).wrapping_add(8))?;
    let entity = m.u32(o.wrapping_add(0xd4))?;
    if entity != u32::MAX {
        entity_queue(m, entity, 0x0080_0000)?;
    }
    Ok(())
}

/// `0x1520a0 (eax: player, dx: slot, di: value)`: a stat slot (`P+0x198+2*slot`,
/// a signed halfword) holds the larger of its value and `value`; a slot that
/// is zero first runs [`slot_first_set`].
pub fn slot_raise(m: &mut dyn GuestMemory, handle: u32, slot: u16, value: u16) -> Result<(), MemFault> {
    let array = m.u32(PLAYERS)?;
    let p = (handle & 0xffff).wrapping_mul(PLAYER).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let at = p.wrapping_add(((slot as i16 as i32) as u32).wrapping_mul(2)).wrapping_add(0x198);
    if m.u16(at)? == 0 {
        slot_first_set(m, handle, slot)?;
    }
    let cur = m.u16(at)? as i16;
    m.set_u16(at, if cur > value as i16 { cur as u16 } else { value })
}

/// The mapped-user form of [`Mem`]: the user's player handle.
pub fn user_player(m: &Mem<'_>, user: i32) -> R<u32> {
    let users = m.u32(USERS)?;
    m.u32(users.wrapping_add(0xc).wrapping_add(4 * user as u32))
}
