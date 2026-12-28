//! Read the marks a Halo 2 vehicle actually names and fit its wheel marks
//! to the authored axle pivots. A copied seat without a way in stays open.

use std::collections::BTreeSet;

use asset_flow::{Asset, Drive, Mark, Physics, Role, Seat, Shaped, Way, What, Wheel};
use map::build::{Block, TagSet};
use map::{FourCC, TagId};

use crate::{Refusal, donor, drive, rig, seats, words::*};

/// Read from the same tag trees as the compiler, without modifying them.
pub fn copy(
    set: &TagSet,
    mut read: impl FnMut(TagId) -> Result<Block, String>,
    path: &str,
    asset: &Asset,
    shapes: &[Shaped],
) -> Result<Physics, Refusal> {
    let bad = |why: String| {
        Refusal::new(
            "Import marks",
            why,
            "Choose a vehicle with its complete tags",
        )
    };
    let id = donor::find(set, FourCC(*b"vehi"), path)
        .ok_or_else(|| bad(format!("The level does not have {path}")))?;
    let vehicle = read(id).map_err(&bad)?;
    if vehicle.bytes.len() < 0x300 {
        return Err(bad("The vehicle's data ends before its contacts".into()));
    }
    let drive = match u16_at(&vehicle, 0x1f0) {
        0 => Drive::Tracks,
        1 => Drive::Wheels,
        4 => Drive::Hover,
        5 => Drive::Fly,
        6 => Drive::Still,
        _ => return Err(bad("This vehicle's drive type cannot be copied".into())),
    };
    let linked = |block: &Block, at, group: [u8; 4]| {
        block
            .tag_at(at)
            .filter(|id| set.tag(*id).is_some_and(|t| t.group.0 == group))
            .ok_or_else(|| {
                bad(format!(
                    "The vehicle lacks a readable {} tag",
                    String::from_utf8_lossy(&group)
                ))
            })
    };
    let model = read(linked(&vehicle, 0x34, *b"hlmt")?).map_err(&bad)?;
    let mode = read(linked(&model, 0, *b"mode")?).map_err(&bad)?;
    let physics = read(linked(&model, 0x20, *b"phmo")?).map_err(&bad)?;
    let strings: Vec<_> = set
        .strings
        .iter()
        .map(|s| s.clone().unwrap_or_default())
        .collect();
    let markers = rig::markers(&mode, &strings)?;
    let find = |name: &str| markers.iter().find(|mark| mark.name == name);
    let need = |name: &str| {
        find(name).ok_or_else(|| bad(format!("The model does not have its {name:?} marker")))
    };

    let contact_tags = rows(&vehicle, drive::FRICTION, drive::POINT_SIZE)?;
    let contacts = contact_tags
        .iter()
        .map(|row| need(&sid(row, 0, &strings)))
        .collect::<Result<Vec<_>, _>>()?;
    let foot = contacts
        .iter()
        .zip(&contact_tags)
        .map(|(mark, row)| mark.at[2] - float(row, 0xc))
        .reduce(f32::min)
        .unwrap_or(0.0);
    let stood = |at: [f32; 3]| [at[0], at[1], at[2] - foot];
    let mut names = BTreeSet::new();
    let mut marks = Vec::new();
    let mut part_used = BTreeSet::new();
    let whole = asset_flow::shape::whole(shapes);
    let exact: BTreeSet<_> = contacts.iter().map(|mark| mark.name.as_str()).collect();
    for (n, (mark, row)) in contacts.iter().copied().zip(&contact_tags).enumerate() {
        let flags = u32_at(row, 4);
        let steers = if flags & 0xc != 0 {
            float(&vehicle, 0x204).abs()
        } else {
            0.0
        };
        let from = stood(mark.at);
        let distance =
            |p: &asset_flow::Part| (p.pivot[0] - from[0]).powi(2) + (p.pivot[1] - from[1]).powi(2);
        let part = asset
            .model
            .parts
            .iter()
            .filter(|p| {
                p.role == Role::Wheel
                    && !part_used.contains(&p.name)
                    && (p.name == mark.name || !exact.contains(p.name.as_str()))
            })
            .min_by(|a, b| {
                (a.name != mark.name)
                    .cmp(&(b.name != mark.name))
                    .then_with(|| distance(a).total_cmp(&distance(b)))
            });
        let donor_radius = float(row, 0xc);
        let (at, on, radius, width) = if let Some(part) = part {
            part_used.insert(part.name.clone());
            let size = shapes.iter().find(|s| s.name == part.name);
            let radius = size.map_or(donor_radius, |s| part.pivot[2] - s.low[2]);
            let width = size.map_or(0.0, |s| s.size()[1]);
            (part.pivot, Some(part.name.clone()), radius, width)
        } else {
            (from, None, donor_radius, 0.0)
        };
        marks.push(Mark {
            name: use_name(&mut names, &mark.name, &format!("wheel_{n}")),
            at,
            facing: mark.facing,
            on,
            what: What::Wheel(Wheel {
                radius,
                width,
                driven: flags & 2 != 0,
                steers,
                spring: float(&vehicle, 0x2b4),
            }),
        });
    }
    for (n, row) in rows(&vehicle, drive::LIFT, drive::POINT_SIZE)?
        .iter()
        .enumerate()
    {
        let mark = need(&sid(row, 0, &strings))?;
        marks.push(Mark {
            name: use_name(&mut names, &mark.name, &format!("lift_{n}")),
            at: stood(mark.at),
            facing: mark.facing,
            on: None,
            what: What::Lift {
                radius: float(row, 0x20),
            },
        });
    }
    for (n, row) in seats::templates(&vehicle)?
        .iter()
        .filter(|row| seats::playable(row))
        .enumerate()
    {
        let mark = need(&sid(row, 8, &strings))?;
        let entry = sid(row, 0xc, &strings);
        let enter = if entry.is_empty() {
            None
        } else {
            Some(stood(need(&entry)?.at))
        };
        let label = sid(row, 4, &strings);
        marks.push(Mark {
            name: use_name(&mut names, &mark.name, &format!("seat_{n}")),
            at: stood(mark.at),
            facing: mark.facing,
            on: asset.part(&mark.node).map(|p| p.name.clone()),
            what: What::Seat(Seat {
                role: seats::role(row),
                enter,
                from: enter
                    .zip(whole.as_ref())
                    .map(|(at, bounds)| asset_flow::guess::side_of(at, bounds)),
                reach: float(row, 0x98),
                moves_like: (!label.is_empty()).then_some(label),
            }),
        });
    }
    let masses = rows(&physics, 0x38, 0x90)?;
    let samples: Vec<_> = masses
        .iter()
        .map(|row| (u16_at(row, 0), float(row, 0x3c), point(row, 0x40)))
        .filter(|(_, mass, _)| mass.is_finite() && *mass > 0.0)
        .collect();
    let (weight, centre) = rig::balance(&mode, &strings, &samples)?;
    if let Some(at) = centre {
        marks.push(Mark {
            name: use_name(&mut names, "balance", "centre_of_mass"),
            at: stood(at),
            facing: 0.0,
            on: None,
            what: What::Balance,
        });
    }
    for marker in &markers {
        let name = marker.name.to_ascii_lowercase();
        let what = if name.starts_with("headlight") || name.starts_with("headlamp") {
            What::Lamp
        } else if name.starts_with("exhaust") {
            What::Exhaust
        } else if name.starts_with("muzzle") {
            What::Muzzle
        } else {
            continue;
        };
        if asset_flow::doc::is_name(&marker.name) && names.insert(marker.name.clone()) {
            marks.push(Mark {
                name: marker.name.clone(),
                at: stood(marker.at),
                facing: marker.facing,
                on: asset.part(&marker.node).map(|p| p.name.clone()),
                what,
            });
        }
    }
    if marks.is_empty() {
        return Err(bad("The vehicle has no marks to copy".into()));
    }
    let speed = float(&vehicle, 0x1f4);
    Ok(Physics {
        way: Way::Import,
        copied_from: Some(format!("vehi:{path}")),
        drive,
        weight,
        speed: (speed.is_finite() && speed > 0.0).then_some(speed),
        marks,
    })
}

fn use_name(used: &mut BTreeSet<String>, name: &str, fallback: &str) -> String {
    if asset_flow::doc::is_name(name) && used.insert(name.to_owned()) {
        return name.to_owned();
    }
    std::iter::once(fallback.to_owned())
        .chain((2..).map(|n| format!("{fallback}_{n}")))
        .find(|name| used.insert(name.clone()))
        .expect("an unused marker name")
}
