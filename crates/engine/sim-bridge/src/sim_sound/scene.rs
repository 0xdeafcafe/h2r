//! The mixer feed's scene: the active listeners, read from the sound
//! globals once a frame (docs/engine/sim-sound/sound-instances.md, "Mixer feed").
//! Where each sound plays comes from the table
//! ([`sim_sound::instances::Sounds::sources`]), not guest memory.

use guest_layout::points;
use guest_layout::{GuestMemory, MemFault};
use sim_sound::feed::Ear;

/// Sound globals `+0x88`: a user's listener, `0x48` bytes each.
pub const LISTENERS: u32 = 0x88;
pub const LISTENER: u32 = 0x48;
/// The listener's active byte and its frame: forward, left, up, position.
pub const ACTIVE: u32 = 6;
pub const FORWARD: u32 = 0xc;
pub const LEFT: u32 = 0x18;
pub const UP: u32 = 0x24;
pub const POSITION: u32 = 0x30;

fn vector(m: &dyn GuestMemory, at: u32) -> Result<[f32; 3], MemFault> {
    Ok([m.f32(at)?, m.f32(at.wrapping_add(4))?, m.f32(at.wrapping_add(8))?])
}

/// Active listener frames in local-user order.
pub fn ears(m: &dyn GuestMemory) -> Result<[Option<Ear>; 4], MemFault> {
    let globals = m.u32(points::SOUND_GLOBALS.base)?;
    let mut ears = [None; 4];
    if globals != 0 {
        for (user, ear) in ears.iter_mut().enumerate() {
            let l = globals.wrapping_add(LISTENERS).wrapping_add(LISTENER * user as u32);
            if m.u8(l.wrapping_add(ACTIVE))? != 0 {
                *ear = Some(Ear {
                    position: vector(m, l.wrapping_add(POSITION))?,
                    forward: vector(m, l.wrapping_add(FORWARD))?,
                    left: vector(m, l.wrapping_add(LEFT))?,
                    up: vector(m, l.wrapping_add(UP))?,
                });
            }
        }
    }
    Ok(ears)
}

/// `[0x4e8c20] + 0xc`: the four local users' player handles.
const USERS: u32 = 0x004e_8c20;
/// `[0x4e8c24] + 0x44`: the player rows, `0x21c` bytes, the unit at `+0x2c`.
const PLAYERS: u32 = 0x004e_8c24;
const PLAYER_ROW: u32 = 0x21c;
/// Parents are followed at most this far.
const CHAIN: usize = 64;

/// The local players of this frame: every object that is a local player's
/// unit or holds one in its parent chain (the held weapons), as datums, and
/// how many local players there are. As `0x18d4f0` reads it, a user counts
/// for the objects only while its camera follows its unit (first or third
/// person); a user with a player counts for the player total regardless.
pub fn locals(m: &dyn GuestMemory) -> Result<(Vec<u32>, u8), MemFault> {
    let users = m.u32(USERS)?;
    let rows = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
    let mut units = Vec::new();
    let mut players = 0u8;
    for user in 0..4u32 {
        let handle = m.u32(users.wrapping_add(0xc + 4 * user))?;
        if handle == u32::MAX {
            continue;
        }
        players += 1;
        if (1u32 << super::listeners::camera_mode(m, user)?) & 3 == 0 {
            continue;
        }
        let unit = m.u32(rows.wrapping_add((handle & 0xffff).wrapping_mul(PLAYER_ROW)).wrapping_add(0x2c))?;
        if unit != u32::MAX {
            units.push(unit);
        }
    }
    let mut objects = Vec::new();
    if units.is_empty() {
        return Ok((objects, players));
    }
    let array = m.u32(points::OBJECTS.base)?;
    let (count, stride, headers) = (m.u32(array.wrapping_add(0x38))?, m.u32(array.wrapping_add(0x24))?, m.u32(array.wrapping_add(0x44))?);
    let datum = |index: u32| -> Result<Option<u32>, MemFault> {
        let header = headers.wrapping_add(stride.wrapping_mul(index));
        let salt = m.u16(header)?;
        Ok((salt != 0).then(|| (u32::from(salt) << 16) | index))
    };
    for index in 0..count.min(0x10000) {
        let Some(mut at) = datum(index)? else { continue };
        let object = at;
        for _ in 0..CHAIN {
            if units.contains(&at) {
                objects.push(object);
                break;
            }
            let data = m.u32(headers.wrapping_add(stride.wrapping_mul(at & 0xffff)).wrapping_add(8))?;
            let parent = m.u32(data.wrapping_add(0x14))?;
            if parent == u32::MAX {
                break;
            }
            at = parent;
        }
    }
    Ok((objects, players))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn the_scene_keeps_every_active_listener_in_its_user_slot() {
        const G: u32 = 0x0060_0000;
        let mut g = FakeGuest::new();
        g.map(points::SOUND_GLOBALS.base & !0xfff, 0x1000).map(G, 0x1000);
        g.put_u32(points::SOUND_GLOBALS.base, G);
        assert_eq!(ears(&g).unwrap(), [None; 4]);
        let second = G + LISTENERS + LISTENER;
        g.put_u8(second + ACTIVE, 1);
        for (at, v) in [(FORWARD, [1.0, 0.0, 0.0]), (LEFT, [0.0, 1.0, 0.0]), (UP, [0.0, 0.0, 1.0]), (POSITION, [3.0, 4.0, 5.0])] {
            for (i, x) in v.into_iter().enumerate() {
                g.put_f32(second + at + 4 * i as u32, x);
            }
        }
        g.put_u8(second + 2 * LISTENER + ACTIVE, 1);
        let [None, Some(e), None, Some(_)] = ears(&g).unwrap() else { panic!("expected users 1 and 3") };
        assert_eq!((e.position, e.forward, e.left, e.up), ([3.0, 4.0, 5.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
    }
}
