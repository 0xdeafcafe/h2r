//! [`NetTuning`]: retail's replication numbers, typed, read off the
//! configuration block the defaults function writes ([`RETAIL_BLOCK`]).
//! `NetTuning::RETAIL` is to the netcode what `Limits::RETAIL` is to the
//! pools: a host setting changes a value here, never code.

use crate::retail_block::RETAIL_BLOCK;

/// The entity types in retail's registry (`0x82240`;
/// docs/live/actor-net/ai-networking.md, "What retail's replication carries").
pub const ENTITY_TYPES: usize = 17;
/// The unit entity type: the viewer's own unit takes its own priority.
pub const TYPE_UNIT: u16 = 9;
/// The vehicle entity type: a driven vehicle takes a bonus.
pub const TYPE_VEHICLE: u16 = 12;

/// Where entity type 0's row starts (`0xabac0`: `0x4cef78 + type * 0x4c`).
pub const ENTITY_ROWS: u32 = 0x4c_ef78;
/// One entity row's stride.
pub const ENTITY_ROW: u32 = 0x4c;

/// The event types in retail's registry (`0x82240`).
pub const EVENT_TYPES: usize = 26;
/// Where event type 0's row starts (`0x8b2a0`: `0x4ced60 + type * 0x14`).
pub const EVENT_ROWS: u32 = 0x4c_ed60;
/// One event row's stride.
pub const EVENT_ROW: u32 = 0x14;

/// One event type's priority row (`0x8b2a0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventTuning {
    /// `+0x00`: over 0, the type's priority, whatever the viewer.
    pub fixed_priority: f32,
    /// `+0x04`, ms: the priority routine does not read it; kept as the row
    /// has it (**S**: the resend interval).
    pub interval: i32,
    /// `+0x08`: the distance an event's entities fall to relevance 0 at.
    pub range: f32,
    /// `+0x0c`, `+0x10`: the priority at relevance 0 and at relevance 1.
    pub low: f32,
    pub high: f32,
}

/// One entity type's relevance, period and priority (`0xabac0`). Times are
/// in ms of the host's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityTuning {
    /// `+0x00`: over 0, the type's priority, whatever the viewer.
    pub fixed_priority: f32,
    /// `+0x04`: the distance at which relevance falls to 0 (`0xaa4d0`).
    pub range: f32,
    /// `+0x08`, `+0x0c`: relevance at or under `low` takes `period_low`, at
    /// or over `high` takes `period_high`, linear between.
    pub relevance_low: f32,
    pub relevance_high: f32,
    /// `+0x10`, `+0x14`.
    pub period_high: i32,
    pub period_low: i32,
    /// `+0x18`, `+0x1c`: priority from relevance 0 to 1 while the entity
    /// is not due (sent within its period).
    pub early: [f32; 2],
    /// `+0x20`: past this since the last send the entity is long overdue.
    pub overdue_after: i32,
    /// `+0x24`, `+0x28`: priority from relevance 0 to 1 once due.
    pub due: [f32; 2],
    /// `+0x2c`: priority once long overdue.
    pub overdue: f32,
    /// `+0x30`: a unit that is the viewer's own.
    pub own_unit: f32,
    /// `+0x34`: a unit whose view row has bit 0 set.
    pub marked_unit: f32,
    /// `+0x38`: added for a vehicle with a driver.
    pub driven_bonus: f32,
}

/// The aim boost of relevance (`0xaa4d0`), by zoom level 0 and 1: a
/// biped or vehicle whose direction from the viewer has a dot product of at
/// least `cone` with the viewer's facing gets at least `floor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AimTuning {
    /// `0x4cece8`, `0x4cecec`.
    pub cone: [f32; 2],
    /// `0x4cecf0`, `0x4cecf4`.
    pub floor: [f32; 2],
}

/// The send-rate ladder and packet size (`0x78090`, `0x78150`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateTuning {
    /// The tick rate by video standard: 30 Hz (`[0x45dcfc]`), 25 Hz on 50 Hz
    /// video (`[0x45e0d8]`).
    pub tick_hz: f32,
    pub tick_hz_50: f32,
    /// Bits of header a packet is assumed to carry (`0x168`, in the code).
    pub header_bits: i32,
    /// The packet rate's ceiling as a share of the tick rate, when capped
    /// (`[0x45dbbc]`).
    pub capped_share: f32,
}

/// The control client's priority numbers (`0x8b890`): the row `0x4cf478` to
/// `0x4cf490` that `0x66b00` writes (the words past entity type 16's row;
/// `0x4cf474` is `0x4e20`, which `0x971ff` reads). Times are in ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlTuning {
    /// `0x4cf478`: the priority of a slot with no control record waiting.
    pub default_priority: f32,
    /// `0x4cf47c`: a slot not sent for this long takes `stale_priority`.
    pub stale_after: i32,
    /// `0x4cf480`.
    pub stale_priority: f32,
    /// `0x4cf484`, `0x4cf488`: past the manager's own age, offset and slope on its relevance.
    pub aged: [f32; 2],
    /// `0x4cf48c`, `0x4cf490`: before it, offset and slope.
    pub fresh: [f32; 2],
}

/// Everything the layer reads that retail fixed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetTuning {
    pub entities: [EntityTuning; ENTITY_TYPES],
    pub events: [EventTuning; EVENT_TYPES],
    pub aim: AimTuning,
    pub rate: RateTuning,
    pub control: ControlTuning,
    /// A viewer's starting nearest distance squared (`[0x44aed4]`, f32::MAX).
    pub far: f32,
    /// Under this a direction is not taken (`[0x45dbdc]`).
    pub epsilon: f32,
    /// The host keeps driving a unit with its newest control for this long
    /// when nothing newer arrives (`0x84990`, `0x8b660`), in ticks at 30 Hz.
    pub control_reuse_ticks: u32,
    /// Prediction margins (`0xaa260`, mode 0; docs/live/notes/2026-11-29-netcode-map.md):
    /// the host's position is dropped for a local unit within these.
    pub local_margin: f32,
    pub local_vehicle_margin: f32,
}

const fn word(at: u32) -> u32 {
    let mut i = 0;
    while i < RETAIL_BLOCK.len() {
        if RETAIL_BLOCK[i].0 == at {
            return RETAIL_BLOCK[i].2;
        }
        i += 1;
    }
    0
}

const fn float(at: u32) -> f32 {
    f32::from_bits(word(at))
}

const fn int(at: u32) -> i32 {
    word(at) as i32
}

const fn entity(t: u32) -> EntityTuning {
    let b = ENTITY_ROWS + t * ENTITY_ROW;
    EntityTuning {
        fixed_priority: float(b),
        range: float(b + 0x04),
        relevance_low: float(b + 0x08),
        relevance_high: float(b + 0x0c),
        period_high: int(b + 0x10),
        period_low: int(b + 0x14),
        early: [float(b + 0x18), float(b + 0x1c)],
        overdue_after: int(b + 0x20),
        due: [float(b + 0x24), float(b + 0x28)],
        overdue: float(b + 0x2c),
        own_unit: float(b + 0x30),
        marked_unit: float(b + 0x34),
        driven_bonus: float(b + 0x38),
    }
}

const fn event(t: u32) -> EventTuning {
    let b = EVENT_ROWS + t * EVENT_ROW;
    EventTuning {
        fixed_priority: float(b),
        interval: int(b + 0x04),
        range: float(b + 0x08),
        low: float(b + 0x0c),
        high: float(b + 0x10),
    }
}

const fn events() -> [EventTuning; EVENT_TYPES] {
    let mut out = [event(0); EVENT_TYPES];
    let mut t = 1;
    while t < EVENT_TYPES {
        out[t] = event(t as u32);
        t += 1;
    }
    out
}

const fn entities() -> [EntityTuning; ENTITY_TYPES] {
    let mut out = [entity(0); ENTITY_TYPES];
    let mut t = 1;
    while t < ENTITY_TYPES {
        out[t] = entity(t as u32);
        t += 1;
    }
    out
}

impl NetTuning {
    /// Retail's numbers: the configuration block's defaults, and the
    /// constants the code holds in place.
    pub const RETAIL: NetTuning = NetTuning {
        entities: entities(),
        events: events(),
        aim: AimTuning {
            cone: [float(0x4c_ece8), float(0x4c_ecec)],
            floor: [float(0x4c_ecf0), float(0x4c_ecf4)],
        },
        control: ControlTuning {
            default_priority: 0.5,
            stale_after: 1000,
            stale_priority: f32::from_bits(0x3f57_0a3d),
            aged: [f32::from_bits(0x3f1e_b852), 0.25],
            fresh: [f32::from_bits(0x3ea3_d70a), f32::from_bits(0x3e99_999a)],
        },
        rate: RateTuning {
            tick_hz: 30.0,
            tick_hz_50: 25.0,
            header_bits: 0x168,
            capped_share: 0.5,
        },
        far: f32::MAX,
        epsilon: 1.0e-4,
        control_reuse_ticks: 60,
        local_margin: 3.0,
        local_vehicle_margin: 8.0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_row_is_retails() {
        let unit = NetTuning::RETAIL.entities[TYPE_UNIT as usize];
        assert_eq!(unit.range, 100.0);
        assert_eq!((unit.relevance_low, unit.relevance_high), (0.6, 1.0));
        assert_eq!((unit.period_high, unit.period_low), (0, 800));
        assert_eq!(unit.overdue_after, 1000);
        assert_eq!((unit.own_unit, unit.marked_unit), (0.9, 0.9));
        assert_eq!(NetTuning::RETAIL.entities[TYPE_VEHICLE as usize].driven_bonus, 0.1);
    }

    #[test]
    fn the_first_event_row_is_retails() {
        let row = NetTuning::RETAIL.events[0];
        assert_eq!((row.fixed_priority, row.interval, row.range), (0.0, 3000, 100.0));
        assert_eq!((row.low, row.high), (0.25, 0.73));
    }

    #[test]
    fn weapons_never_send_faster_than_every_200_ms() {
        assert_eq!(NetTuning::RETAIL.entities[14].period_high, 200);
    }

    #[test]
    fn the_aim_cone_narrows_and_its_floor_rises_when_zoomed() {
        let aim = NetTuning::RETAIL.aim;
        assert_eq!(aim.cone, [0.994, 0.999]);
        assert_eq!(aim.floor, [0.95, 1.0]);
    }

    #[test]
    fn the_block_is_sorted_dwords_in_one_range() {
        assert!(RETAIL_BLOCK.windows(2).all(|w| w[0].0 + 4 <= w[1].0));
        assert!(RETAIL_BLOCK.iter().all(|r| r.1 == 4));
        assert_eq!(RETAIL_BLOCK.first().unwrap().0, 0x4c_ece8);
        assert_eq!(RETAIL_BLOCK.len(), 341);
    }
}
