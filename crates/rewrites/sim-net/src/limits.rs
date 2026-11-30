//! The layer's sizes. `NetLimits::RETAIL` holds retail's; a bigger lobby
//! or entity table is a different value, not new code
//! (docs/rewrites/sim-rewrite.md section 1, Headroom).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetLimits {
    /// Machines in one session, the host's included.
    pub machines: usize,
    /// Players in one game.
    pub players: usize,
    /// Control slots the host forwards (`0x69a00`: players, then as many units).
    pub control_slots: usize,
    /// Entity slots per world, and so rows per view (`0x8a030`).
    pub entities: usize,
}

impl NetLimits {
    pub const RETAIL: NetLimits = NetLimits { machines: 16, players: 16, control_slots: 32, entities: 1024 };
}
