//! The local user's input history and action counters updated by row 1.

use sim_objects::UnitPart;
use sim_world::Handle;

use super::{Entry, NONE, Stores};

/// The fields of a local user's action record that the input update touches.
#[derive(Clone, Copy, Debug, Default)]
pub struct Action {
    pub kind: u16,
    pub target: u32,
    pub active_ticks: u16,
    pub secondary_ticks: u16,
    pub parameter: u16,
}

impl Action {
    /// The action transition nested in the local-user update.
    pub fn update(&mut self, entry: &Entry) {
        let kind = entry.action_kind();
        let target = entry.action_target();
        // Retail compares the signed new kind with the unsigned saved kind.
        if i32::from(kind as i16) != i32::from(self.kind) || target != self.target {
            *self = Self {
                kind,
                target,
                parameter: u16::from(entry.action_parameter()),
                ..Self::default()
            };
        }
        if matches!(self.kind, 1 | 3 | 4 | 5 | 6) && entry.action_active() {
            self.active_ticks = self.active_ticks.wrapping_add(1);
        }
    }
}

/// The mutable history that the local input and tutorial readers share.
#[derive(Clone, Copy, Debug, Default)]
pub struct History {
    pub previous: Entry,
    pub current: Entry,
    pub action: Action,
    pub switch_timer: u8,
    pub switch_count: u8,
}

impl History {
    /// Push the input entry for a mapped user; count a requested weapon
    /// change when their current unit is outside a vehicle seat.
    pub fn apply(&mut self, st: &Stores<'_>, player: Handle, entry: Entry) {
        self.previous = self.current;
        self.current = entry;
        let player = st.player(player).expect("input history requires a live player");
        if player.unit() != NONE {
            let unit = st.object(player.unit()).expect("input history requires a live unit");
            let requested = entry.weapon_slot();
            if unit.unit_field(UnitPart::SEAT) == -1
                && requested != -1
                && unit.unit_field(UnitPart::HELD_LAST)[0] != requested
            {
                self.switch_count = self.switch_count.wrapping_add(1);
                self.switch_timer = (st.players.env.rate as u8) << 1;
            }
        }
        self.action.update(&entry);
    }
}
