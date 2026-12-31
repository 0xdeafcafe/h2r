//! `sim.vehicle.seats` reads the vehicle's seat records and the loaded
//! map's label strings, independent of the local player's location.

use agent_proto::{RpcError, code};
use bots::vehicle::read::{
    SEAT_BOARDING, SEAT_DRIVER, SEAT_FLAGS, SEAT_GUNNER, SEAT_NOT_PLAYER, SEAT_STRIDE, VEHI_SEATS, VEHI_TYPE,
};
use guest_layout::{
    DatumHandle, GuestMemory, MemFault,
    tags::GroupTag,
    view::{Tags, objects},
};
use serde::{Deserialize, Serialize};
use tags::facets::DriveKind;

// The string ID passed by `UNIT_ENTER_VEHICLE`, as read by
// `guest_layout::view::objects::first_seat_label`.
const LABEL: u32 = 4;
const MAX_COUNT: u32 = i16::MAX as u32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Params {
    pub vehicle: String,
}

pub(super) struct Seat {
    role: &'static str,
    label: u32,
    players: bool,
}

pub(super) struct Roster {
    pub mobility: Option<&'static str>,
    pub seats: Vec<Seat>,
}

fn mobility(drive: DriveKind) -> &'static str {
    match drive {
        DriveKind::Tread | DriveKind::Wheeled => "ground",
        DriveKind::Boat => "water",
        DriveKind::Plane | DriveKind::Flying => "flying",
        DriveKind::Hover => "hover",
        DriveKind::Turret => "stationary",
    }
}

fn unavailable(why: &str) -> RpcError {
    RpcError::new(code::UNAVAILABLE, why)
}

fn fault(e: MemFault) -> RpcError {
    RpcError::new(
        code::UNAVAILABLE,
        format!("cannot read the vehicle's seats at {:#x}", e.addr),
    )
}

pub(super) fn read(m: &dyn GuestMemory, vehicle: u32) -> Result<Roster, RpcError> {
    let Some((objects::VEHICLE, body)) = objects::get(m, DatumHandle(vehicle)).map_err(fault)?
    else {
        return Err(RpcError::new(code::GONE, "the vehicle is gone"));
    };
    let def = body
        .definition(m)
        .map_err(fault)?
        .ok_or_else(|| unavailable("the vehicle has no definition tag"))?;
    let tag = Tags
        .get(m, def, GroupTag::from_chars(*b"vehi"))
        .map_err(fault)?
        .filter(|&address| address != 0)
        .ok_or_else(|| unavailable("the vehicle definition is unavailable"))?;
    read_tag(m, tag)
}

fn read_tag(m: &dyn GuestMemory, tag: u32) -> Result<Roster, RpcError> {
    let last = tag
        .checked_add(VEHI_TYPE)
        .ok_or_else(|| unavailable("invalid vehicle tag address"))?;
    let drive = DriveKind::from_word(m.u16(last).map_err(fault)?);
    let mobility = drive.map(mobility);
    let count = m.u32(tag + VEHI_SEATS).map_err(fault)?;
    if count == 0 {
        return Ok(Roster {
            mobility,
            seats: Vec::new(),
        });
    }
    let base = m.u32(tag + VEHI_SEATS + 4).map_err(fault)?;
    if count > MAX_COUNT || base == 0 || base.checked_add(count * SEAT_STRIDE).is_none() {
        return Err(unavailable("invalid vehicle seat block extent"));
    }
    let seats = (0..count)
        .map(|i| {
            let row = base + i * SEAT_STRIDE;
            let flags = m.u32(row + SEAT_FLAGS).map_err(fault)?;
            let label = m.u32(row + LABEL).map_err(fault)?;
            let controls = flags & (SEAT_DRIVER | SEAT_GUNNER) != 0;
            let role = if flags & SEAT_BOARDING != 0 {
                "boarding"
            } else if controls && drive == Some(DriveKind::Turret) {
                "gunner"
            } else if flags & SEAT_DRIVER != 0 {
                "driver"
            } else if flags & SEAT_GUNNER != 0 {
                "gunner"
            } else {
                "passenger"
            };
            Ok(Seat { role, label, players: flags & SEAT_NOT_PLAYER == 0 })
        })
        .collect::<Result<Vec<_>, RpcError>>()?;
    Ok(Roster { mobility, seats })
}

#[derive(Serialize)]
pub(super) struct NamedSeat {
    index: usize,
    role: &'static str,
    label: Option<String>,
    /// Whether the game lets a player sit here.
    players: bool,
}

pub(super) fn named(
    seats: Vec<Seat>,
    mut name: impl FnMut(u32) -> Option<String>,
) -> Vec<NamedSeat> {
    seats
        .into_iter()
        .enumerate()
        .map(|(index, seat)| NamedSeat {
            index,
            role: seat.role,
            label: name(seat.label),
            players: seat.players,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use serde_json::json;

    const TAG: u32 = 0x2000;
    const BASE: u32 = 0x3000;

    #[test]
    fn names_every_seat_in_tag_order_and_exposes_a_missing_name() {
        let mut g = FakeGuest::new();
        g.put_u32(TAG + VEHI_SEATS, 4)
            .put_u32(TAG + VEHI_SEATS + 4, BASE)
            .put_u16(TAG + VEHI_TYPE, 1)
            .put_u32(BASE + SEAT_FLAGS, SEAT_DRIVER)
            .put_u32(BASE + LABEL, 21)
            .put_u32(BASE + SEAT_STRIDE + SEAT_FLAGS, SEAT_GUNNER)
            .put_u32(BASE + SEAT_STRIDE + LABEL, 22)
            .put_u32(BASE + 2 * SEAT_STRIDE + SEAT_FLAGS, SEAT_NOT_PLAYER)
            .put_u32(BASE + 2 * SEAT_STRIDE + LABEL, 23)
            .put_u32(BASE + 3 * SEAT_STRIDE + SEAT_FLAGS, SEAT_BOARDING)
            .put_u32(BASE + 3 * SEAT_STRIDE + LABEL, 24);
        let labels = |l| match l {
            21 => Some("driver_label".to_owned()),
            22 => Some("gun_label".to_owned()),
            24 => Some("board_label".to_owned()),
            _ => None,
        };
        let roster = read_tag(&g, TAG).unwrap();
        assert_eq!(roster.mobility, Some("ground"));
        let seats = named(roster.seats, labels);
        assert_eq!(
            json!(seats),
            json!([
                {"index": 0, "role": "driver", "label": "driver_label", "players": true},
                {"index": 1, "role": "gunner", "label": "gun_label", "players": true},
                {"index": 2, "role": "passenger", "label": null, "players": false},
                {"index": 3, "role": "boarding", "label": "board_label", "players": true},
            ])
        );

        g.put_u16(TAG + VEHI_TYPE, DriveKind::Turret.word());
        let roster = read_tag(&g, TAG).unwrap();
        assert_eq!(roster.mobility, Some("stationary"));
        assert_eq!(roster.seats[0].role, "gunner");
    }

    #[test]
    fn reads_mobility_from_the_loaded_tag_even_without_seats() {
        let mut g = FakeGuest::new();
        for (drive, expected) in [
            (0, Some("ground")),
            (1, Some("ground")),
            (2, Some("water")),
            (3, Some("flying")),
            (4, Some("hover")),
            (5, Some("flying")),
            (6, Some("stationary")),
            (7, None),
        ] {
            g.put_u16(TAG + VEHI_TYPE, drive);
            assert_eq!(read_tag(&g, TAG).unwrap().mobility, expected);
        }
    }

    #[test]
    fn refuses_an_invalid_block_extent() {
        let mut g = FakeGuest::new();
        g.put_u32(TAG + VEHI_SEATS, 3)
            .put_u32(TAG + VEHI_SEATS + 4, u32::MAX - SEAT_STRIDE);
        assert!(read_tag(&g, TAG).is_err());
    }
}
