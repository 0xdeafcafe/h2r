//! The mixer feed's scene: the active listeners, read from the sound
//! globals once a frame (docs/rewrites/sim-sound/sound-instances.md, "Mixer feed").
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
