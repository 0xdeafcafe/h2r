use std::collections::{BTreeMap, BTreeSet};

use asset_flow::marks::{Side, Sits};
use asset_flow::{Asset, Mark, Seat};
use map::build::Block;

use crate::donor::Donor;
use crate::rig::{Marker, ReadMarker};
use crate::{Refusal, Report, words::*};

const SEATS: u32 = 0x1c8;
const POWERED: u32 = 0x1b8;
const STRIDE: usize = 0xb0;
const LOCKED: u32 = 1 << 1;
const DRIVER: u32 = 1 << 2;
const GUNNER: u32 = 1 << 3;
const BOARDING: u32 = (1 << 11) | (1 << 13) | (1 << 14);
const INVALID_FOR_PLAYER: u32 = 1 << 16;

pub(crate) struct SeatCheck {
    mark: String,
    label: String,
    enter: [f32; 3],
}

fn refuse(mark: &str, why: impl Into<String>, fix: &str) -> Refusal {
    Refusal::new(mark, why, fix)
}

pub(crate) fn role(row: &Block) -> Sits {
    match u32_at(row, 0) & (DRIVER | GUNNER) {
        DRIVER => Sits::Driver,
        GUNNER => Sits::Gunner,
        _ if u32_at(row, 0) & DRIVER != 0 => Sits::Driver,
        _ => Sits::Passenger,
    }
}

pub(crate) fn playable(row: &Block) -> bool {
    u32_at(row, 0) & (BOARDING | INVALID_FOR_PLAYER) == 0
}

pub(crate) fn templates(vehicle: &Block) -> Result<Vec<Block>, Refusal> {
    rows(vehicle, SEATS, STRIDE)
}

fn fitting_seats(asset: &Asset) -> Result<Vec<(&Mark, &Seat)>, Refusal> {
    let seats: Vec<_> = asset.physics.seats().collect();
    if asset.physics.drive != asset_flow::Drive::Still
        && !seats.iter().any(|(_, s)| s.role == Sits::Driver)
    {
        return Err(refuse(
            "driver",
            "the vehicle has no driver seat",
            "Add a driver seat and mark its way in",
        ));
    }
    for (mark, seat) in &seats {
        if seat.enter.is_none_or(|p| p.iter().any(|v| !v.is_finite())) || seat.reach <= 0.0 {
            return Err(refuse(
                &mark.name,
                "this seat has no reachable entry point",
                "Mark its way in and give the entry a positive reach",
            ));
        }
    }
    Ok(seats)
}

pub(crate) fn write(
    asset: &Asset,
    donor: &Donor,
    vehicle: &mut Block,
    markers: &mut Vec<Marker>,
    report: &mut Report,
) -> Result<Vec<SeatCheck>, Refusal> {
    let templates = templates(&donor.vehicle)?;
    let authored = fitting_seats(asset)?;
    let mut seats = Vec::new();
    let mut used_names: BTreeSet<_> = markers.iter().map(|m| m.name.clone()).collect();
    let mut by_template = BTreeMap::new();
    let mut checks = Vec::new();
    for (i, (mark, seat)) in authored.into_iter().enumerate() {
        let fits = |row: &Block| playable(row) && role(row) == seat.role;
        let (source_index, template) = templates
            .iter()
            .enumerate()
            .find(|(_, row)| {
                fits(row)
                    && seat
                        .moves_like
                        .as_ref()
                        .is_none_or(|label| sid(row, 4, &donor.strings) == *label)
            })
            .or_else(|| seat.moves_like.as_ref().and_then(|_| {
                templates.iter().enumerate().find(|(_, row)| fits(row))
                    .or_else(|| templates.iter().enumerate().find(|(_, row)| playable(row)))
            }))
            .ok_or_else(|| {
                refuse(
                    &mark.name,
                    format!(
                        "the donor has no matching {:?} seat{}",
                        seat.role,
                        seat.moves_like
                            .as_ref()
                            .map_or_else(String::new, |s| format!(" named {s}"))
                    ),
                    "Set Moves like to a playable rider mode, or choose a donor with this seat role",
                )
            })?;
        let donor_label = sid(template, 4, &donor.strings);
        let label = seat
            .moves_like
            .as_deref()
            .unwrap_or(&donor_label)
            .to_owned();
        let graphs = donor.rider_modes.get(&label).ok_or_else(|| {
            refuse(
                &mark.name,
                format!("no playable rider animation has mode {label:?}"),
                "Pick a donor seat with animations for this level's riders",
            )
        })?;
        for graph in graphs {
            report.borrow(format!("{} rider animations ({label})", mark.name), graph);
        }
        report.borrow(
            format!(
                "{} seat flags, camera, prompts and HUD ({donor_label})",
                mark.name
            ),
            &donor.name,
        );
        let mut row = template.clone();
        let flags = u32_at(&row, 0) & !(LOCKED | DRIVER | GUNNER | BOARDING);
        let drive_and_gun = u32_at(template, 0) & (DRIVER | GUNNER);
        row.put_u32(
            0,
            flags
                | match seat.role {
                    Sits::Driver => DRIVER | drive_and_gun,
                    Sits::Gunner => GUNNER,
                    Sits::Passenger => 0,
                },
        );
        row.put_u16(
            0x3c,
            match seat.role {
                Sits::Driver => 5,
                Sits::Gunner => 2,
                Sits::Passenger => 1,
            },
        );
        row.put_u16(0x3e, u16::MAX).put_u32(0xac, u32::MAX);
        set_sid(&mut row, 4, &label);
        set_sid(&mut row, 0xa8, "");
        set_sid(&mut row, 8, &mark.name);
        let enter = seat.enter.unwrap_or_default();
        let name = new_name(&mut used_names, format!("seat_{i}_entry"));
        let facing = match seat.from {
            Some(Side::Left) => -90.0,
            Some(Side::Right) => 90.0,
            Some(Side::Back) => 0.0,
            Some(Side::Front) => 180.0,
            Some(Side::Top) | None => (mark.at[1] - enter[1])
                .atan2(mark.at[0] - enter[0])
                .to_degrees(),
        };
        markers.push(Marker {
            name: name.clone(),
            at: enter,
            facing,
            on: None,
        });
        set_sid(&mut row, 0xc, &name);
        row.put_f32(0x98, seat.reach);
        let source_seat = donor.marker(&sid(template, 8, &donor.strings));
        for (at, suffix) in [(0x10, "board"), (0x60, "camera"), (0x64, "underwater")] {
            let from = sid(template, at, &donor.strings);
            if from.is_empty() {
                continue;
            }
            let source = donor.marker(&from).ok_or_else(|| {
                refuse(
                    &mark.name,
                    format!("the donor seat requires missing marker {from}"),
                    "Choose a donor with all its seat markers",
                )
            })?;
            let origin = source_seat.map_or(source.at, |m| m.at);
            let name = new_name(&mut used_names, format!("seat_{i}_{suffix}"));
            let yaw = mark.facing - source_seat.map_or(0.0, |m| m.facing);
            let (sine, cosine) = yaw.to_radians().sin_cos();
            let [x, y, z]: [f32; 3] = std::array::from_fn(|i| source.at[i] - origin[i]);
            let position = [
                mark.at[0] + cosine * x - sine * y,
                mark.at[1] + sine * x + cosine * y,
                mark.at[2] + z,
            ];
            markers.push(Marker {
                name: name.clone(),
                at: position,
                facing: source.facing + yaw,
                on: mark.on.clone(),
            });
            set_sid(&mut row, at, &name);
            report.borrow(
                format!("{} {suffix} marker offset", mark.name),
                &donor.mode_name,
            );
        }
        if fits(template) && label == donor_label {
            by_template.entry(source_index).or_insert(i);
        }
        checks.push(SeatCheck {
            mark: mark.name.clone(),
            label,
            enter,
        });
        seats.push(row);
    }

    // Retain donor boarding seats that lead to an authored seat. They are
    // entry animations, rather than extra places to ride.
    for source in &templates {
        if u32_at(source, 0) & (1 << 11) == 0 {
            continue;
        }
        let target = usize::from(u16_at(source, 0x3e));
        let Some(&target) = by_template.get(&target) else {
            continue;
        };
        let label = sid(source, 4, &donor.strings);
        if !donor.rider_modes.contains_key(&label) {
            continue;
        }
        let mut row = source.clone();
        row.put_u16(
            0x3e,
            u16::try_from(target).map_err(|_| {
                refuse(
                    "seats",
                    "a boarding target exceeds the seat-index field",
                    "Use fewer seats",
                )
            })?,
        );
        row.put_u32(0xac, u32::MAX);
        set_sid(&mut row, 0xa8, "");
        for at in [8, 0xc, 0x10, 0x60, 0x64] {
            set_sid(&mut row, at, &sid(&seats[target], at, &donor.strings));
        }
        for graph in &donor.rider_modes[&label] {
            report.borrow(format!("boarding {label} rider animations"), graph);
        }
        seats.push(row);
    }

    let powered = rows(&donor.vehicle, POWERED, 8)?;
    if seats.iter().any(|s| u32_at(s, 0) & DRIVER != 0) && powered.is_empty() {
        return Err(refuse(
            "powered seats",
            "the donor has no driver power transitions",
            "Choose a donor vehicle with a powered driver seat",
        ));
    }
    if !powered.is_empty() {
        report.borrow("powered seats", &donor.name);
    }
    set_rows(vehicle, SEATS, STRIDE, 4, seats);
    set_rows(vehicle, POWERED, 8, 4, powered);
    Ok(checks)
}

fn new_name(used: &mut BTreeSet<String>, base: String) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    (1..)
        .map(|i| format!("{base}_{i}"))
        .find(|name| used.insert(name.clone()))
        .expect("an unused seat marker name")
}

pub(crate) fn check(
    vehicle: &Block,
    markers: &[ReadMarker],
    checks: &[SeatCheck],
    donor: &Donor,
) -> Result<usize, Refusal> {
    let rows = rows(vehicle, SEATS, STRIDE)?;
    for (i, row) in rows.iter().enumerate() {
        let label = sid(row, 4, &donor.strings);
        let marker = |at| {
            let name = sid(row, at, &donor.strings);
            markers.iter().find(|marker| marker.name == name)
        };
        let entry = marker(0xc);
        let authored = checks.get(i);
        if !donor.rider_modes.contains_key(&label)
            || marker(8).is_none()
            || entry.is_none()
            || !(float(row, 0x98) > 0.0)
            || authored.is_some_and(|wanted| {
                label != wanted.label
                    || sid(row, 8, &donor.strings) != wanted.mark
                    || entry.is_none_or(|marker| {
                        marker
                            .at
                            .into_iter()
                            .zip(wanted.enter)
                            .any(|(a, b)| (a - b).abs() > 0.0001)
                    })
            })
            || [0x10, 0x60, 0x64]
                .into_iter()
                .any(|at| !sid(row, at, &donor.strings).is_empty() && marker(at).is_none())
        {
            return Err(refuse(
                authored.map_or(label.as_str(), |s| s.mark.as_str()),
                "the written seat lacks an entry, rider animation or camera marker",
                "Check the seat's way in, attachment and Moves like setting",
            ));
        }
    }
    Ok(rows.len())
}
