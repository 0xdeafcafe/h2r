//! Per-seat action state and the completed action handed to the tick.

use crate::system::Entry;

/// Zoom level and the latch used to restore it after a long hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zoom {
    pub level: i16,
    pub previous: i16,
    pub held_ticks: i16,
    pub armed: u8,
}

impl Zoom {
    pub fn disable(&mut self) {
        self.level = -1;
        self.armed = 0;
    }

    pub fn press(&mut self) {
        self.previous = self.level;
    }

    pub fn selected(&mut self, level: i16) {
        self.level = level;
        if level != -1 {
            self.armed = 1;
            self.held_ticks = 0;
        }
    }

    pub fn update_hold(&mut self, held: bool) -> bool {
        if held {
            if self.armed != 0 && self.held_ticks < 127 {
                self.held_ticks += 1;
            }
            return false;
        }
        let restored = self.armed != 0 && self.held_ticks > 15;
        if restored {
            self.level = self.previous;
        }
        self.armed = 0;
        restored
    }
}

/// Input the local builder publishes to the per-player tick entry.
#[derive(Clone, Copy, Debug)]
pub struct LocalAction {
    pub buttons: u32,
    pub view_angles: [f32; 2],
    pub movement: [f32; 2],
    pub triggers: [f32; 2],
    pub flags: u16,
    pub weapon_selection: [u8; 4],
    pub grenade_slot: i16,
    pub zoom_level: i16,
    pub interaction: [u32; 3],
    pub aim_assist: [u32; 9],
}

impl From<LocalAction> for Entry {
    fn from(action: LocalAction) -> Self {
        let mut entry = Self::default();
        entry.set_u32(0, action.buttons);
        for (i, value) in action
            .view_angles
            .into_iter()
            .chain(action.movement)
            .chain(action.triggers)
            .enumerate()
        {
            entry.set_u32(4 + 4 * i, value.to_bits());
        }
        entry.set_u16(0x1c, action.flags);
        entry.0[0x1e..0x22].copy_from_slice(&action.weapon_selection);
        entry.set_u16(0x22, action.grenade_slot as u16);
        entry.set_u16(0x24, action.zoom_level as u16);
        for (i, value) in action
            .interaction
            .into_iter()
            .chain(action.aim_assist)
            .enumerate()
        {
            entry.set_u32(0x28 + 4 * i, value);
        }
        entry
    }
}

/// The first of the unit's four weapon slots advertised as selectable by
/// its weapon definition. Keep the queries lazy so empty slots never
/// ask for a tag and the walk stops at the first matching one.
pub fn selectable_weapon<E>(
    mut is_selectable: impl FnMut(u32) -> Result<bool, E>,
) -> Result<Option<u16>, E> {
    for slot in 0..4 {
        if is_selectable(slot)? {
            return Ok(Some(slot as u16));
        }
    }
    Ok(None)
}
