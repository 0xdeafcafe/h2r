use std::collections::{BTreeMap, BTreeSet};

use asset_flow::{Asset, Drive, Mark, Role, What, Wheel};
use map::build::Block;

use crate::donor::{Donor, drive_type};
use crate::rig::{Marker, ReadMarker};
use crate::{Refusal, Report, words::*};

pub(crate) const FRICTION: u32 = 0x2f0;
pub(crate) const LIFT: u32 = 0x2e8;
const PHANTOM: u32 = 0x2f8;
pub(crate) const POINT_SIZE: usize = 0x4c;
const PHANTOM_SIZE: usize = 0x2a0;
const MAX_CONTACTS: usize = 16;
const CLEARANCE: f32 = 0.02 * asset_flow::doc::UNITS_PER_METRE;

fn ground(drive: Drive) -> bool {
    matches!(drive, Drive::Wheels | Drive::Tracks)
}

fn fail(field: &str, why: impl Into<String>, fix: &str) -> Refusal {
    Refusal::new(field, why, fix)
}

type Samples<'a> = Vec<(&'a Mark, &'a Wheel, Block)>;

fn samples<'a>(asset: &'a Asset, donor: &Donor) -> Result<Samples<'a>, Refusal> {
    let wheels: Vec<_> = asset.physics.wheels().collect();
    if !ground(asset.physics.drive) {
        if let Some((mark, _)) = wheels.first() {
            return Err(fail(
                &mark.name,
                "this drive type does not use wheel contacts",
                "Change the drive type or remove the wheel mark",
            ));
        }
        return Ok(Vec::new());
    }
    if !(3..=MAX_CONTACTS).contains(&wheels.len()) {
        return Err(fail(
            "wheel marks",
            format!(
                "the vehicle needs 3 to {MAX_CONTACTS} contacts and has {}",
                wheels.len()
            ),
            "Mark each supported wheel or tread contact",
        ));
    }
    if !wheels.iter().any(|(_, w)| w.driven) {
        return Err(fail(
            "wheel marks",
            "no wheel is powered",
            "Set Driven on the wheels that move the vehicle",
        ));
    }
    let templates = rows(&donor.vehicle, FRICTION, POINT_SIZE)?;
    if templates.is_empty() {
        return Err(fail(
            "donor drive",
            "the donor has no ground contacts",
            "Choose a wheeled or tracked Halo 2 donor",
        ));
    }
    let mut parts = BTreeSet::new();
    let mut steering_range = None::<f32>;
    for (mark, w) in &wheels {
        if w.radius <= 0.0 || w.width <= 0.0 || w.spring <= 0.0 {
            return Err(fail(
                &mark.name,
                "its radius, width or spring travel is zero",
                "Set positive wheel dimensions and suspension travel",
            ));
        }
        let part = mark.on.as_deref().and_then(|part| asset.part(part));
        if part.is_none_or(|part| part.role != Role::Wheel || !parts.insert(&part.name)) {
            return Err(fail(
                &mark.name,
                "it is not on its own wheel part",
                "Split the wheel from the body and attach one wheel mark to that part",
            ));
        }
        if part.is_some_and(|p| {
            p.pivot
                .into_iter()
                .zip(mark.at)
                .any(|(a, b)| (a - b).abs() > CLEARANCE)
        }) {
            return Err(fail(
                &mark.name,
                "the wheel mark and its pivot differ by more than 2 cm",
                "Put the mark and the part pivot at the wheel axle",
            ));
        }
        if asset.physics.drive == Drive::Wheels && w.steers > 0.0 {
            let range = steering_range.get_or_insert(w.steers);
            if (*range - w.steers).abs() > 0.001 {
                return Err(fail(
                    &mark.name,
                    "Halo 2 gives the steering wheels one shared turn limit",
                    "Give the steering wheels the same angle or set this wheel to zero",
                ));
            }
        }
    }
    let centre_x = wheels.iter().map(|(m, _)| m.at[0]).sum::<f32>() / wheels.len() as f32;
    let centre_y = wheels.iter().map(|(m, _)| m.at[1]).sum::<f32>() / wheels.len() as f32;
    let mut wheels = wheels;
    // Explicit donor marker names take precedence over spatial correspondence.
    wheels.sort_by_key(|(mark, _)| {
        !templates
            .iter()
            .any(|t| sid(t, 0, &donor.strings) == mark.name)
    });
    let mut used = BTreeSet::new();
    let mut out = Vec::new();
    for (mark, wheel) in wheels {
        let fit = |(i, row): &(usize, &Block)| {
            let name = sid(row, 0, &donor.strings);
            let mut score = i32::from(name == mark.name) * 32 + i32::from(!used.contains(i)) * 16;
            if let Some(source) = donor.marker(&name) {
                let centre = point(&donor.vehicle, 8);
                score += i32::from((source.at[0] > centre[0]) == (mark.at[0] > centre_x)) * 4;
                score += i32::from((source.at[1] > centre[1]) == (mark.at[1] > centre_y)) * 8;
            }
            score += i32::from((u32_at(row, 4) & 2 != 0) == wheel.driven);
            score
        };
        let (index, row) = templates
            .iter()
            .enumerate()
            .max_by_key(fit)
            .expect("a donor contact");
        used.insert(index);
        out.push((mark, wheel, row.clone()));
    }
    // Return the authored order, which also defines the phantom sphere order.
    out.sort_by_key(|(mark, _, _)| asset.physics.marks.iter().position(|m| m.name == mark.name));
    Ok(out)
}

pub(crate) fn bind_parts(
    asset: &Asset,
    donor: &Donor,
    markers: &mut Vec<Marker>,
    parts_on_donor: &mut BTreeMap<String, String>,
) -> Result<(), Refusal> {
    let mut aliases = BTreeSet::new();
    for (mark, _, row) in samples(asset, donor)? {
        let name = sid(&row, 0, &donor.strings);
        if !name.is_empty() && aliases.insert(name.clone()) {
            let source = donor.marker(&name).ok_or_else(|| {
                fail(
                    &mark.name,
                    format!("the donor contact {name} has no model marker"),
                    "Choose a donor with complete contact markers",
                )
            })?;
            if let Some(part) = &mark.on {
                parts_on_donor.insert(part.clone(), source.node.clone());
            }
            if mark.name != name && !markers.iter().any(|m| m.name == name) {
                markers.push(Marker {
                    name,
                    at: mark.at,
                    facing: mark.facing,
                    on: mark.on.clone(),
                });
            }
        }
    }
    Ok(())
}

pub(crate) fn write(
    asset: &Asset,
    donor: &Donor,
    vehicle: &mut Block,
    centre: [f32; 3],
    report: &mut Report,
) -> Result<(), Refusal> {
    vehicle.put_u16(0x1f0, drive_type(asset.physics.drive));
    if let Some(speed) = asset.physics.speed {
        vehicle.put_f32(0x1f4, speed);
    } else {
        report.borrow("maximum forward speed", &donor.name);
    }
    let samples = samples(asset, donor)?;
    let xy: Vec<_> = samples.iter().map(|(m, _, _)| [m.at[0], m.at[1]]).collect();
    let mut spheres = Vec::new();
    let mut contacts = Vec::new();
    if !samples.is_empty() {
        let loads = support_loads(&xy, [centre[0], centre[1]])?;
        let ground_depth = float(&donor.vehicle, 0x2b4);
        if !ground_depth.is_finite() || ground_depth <= 0.0 {
            return Err(fail(
                "suspension",
                "the donor has no positive spring ground depth",
                "Choose a donor with working ground suspension",
            ));
        }
        let min_x = xy.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let max_x = xy.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        let mid_x = (min_x + max_x) * 0.5;
        let mut radius_sum = 0.0;
        let mut limit = 0.0_f32;
        for ((mark, wheel, mut row), load) in samples.into_iter().zip(loads) {
            let compression = ground_depth * load;
            if compression > wheel.spring || compression >= wheel.radius {
                return Err(fail(
                    &mark.name,
                    format!("its suspension needs {compression:.4} world units of travel at rest"),
                    "Increase the spring travel or wheel radius, or move the balance mark",
                ));
            }
            let flags = (u32_at(&row, 4) & (1 << 4))
                | if wheel.driven { 2 } else { 0 }
                | if wheel.steers <= 0.0 {
                    0
                } else if mark.at[0] >= mid_x {
                    4
                } else {
                    8
                };
            set_sid(&mut row, 0, &mark.name);
            set_sid(&mut row, 0x44, "");
            row.put_u32(4, flags)
                .put_f32(8, load)
                .put_f32(0xc, wheel.radius)
                .put_f32(0x10, wheel.radius)
                .put_u32(0x48, u32::MAX);
            // The phantom reaches through the plane by the equilibrium
            // compression. The render axle marks the loaded wheel position.
            spheres.push((
                [mark.at[0], mark.at[1], wheel.radius - compression],
                wheel.radius,
            ));
            contacts.push(row);
            radius_sum += wheel.radius;
            limit = limit.max(wheel.steers);
            report.borrow(
                format!("{} friction terms and material", mark.name),
                &donor.name,
            );
        }
        vehicle.put_f32(
            0x20c,
            std::f32::consts::TAU * radius_sum / contacts.len() as f32,
        );
        if asset.physics.drive == Drive::Wheels {
            vehicle.put_f32(0x204, limit).put_f32(0x208, -limit);
        }
    }
    set_rows(vehicle, FRICTION, POINT_SIZE, 4, contacts);
    let mut probes = Vec::new();
    let lifts = write_lift(asset, donor, &mut probes, report)?;
    set_rows(vehicle, LIFT, POINT_SIZE, 4, lifts);
    write_phantom(vehicle, &donor.vehicle, &spheres, &probes)?;
    Ok(())
}

pub(crate) fn connect_damage(
    asset: &Asset,
    vehicle: &mut Block,
    model: &Block,
    donor: &Donor,
) -> Result<(), Refusal> {
    if asset.damage.loses.is_empty() {
        return Ok(());
    }
    let regions: Vec<_> = rows(model, 0x70, 0x10)?
        .iter()
        .map(|r| sid(r, 0, &donor.strings))
        .collect();
    let losses = crate::damage::losses(asset, &regions)?;
    let mut contacts = rows(vehicle, FRICTION, POINT_SIZE)?;
    for (row, (mark, _)) in contacts.iter_mut().zip(asset.physics.wheels()) {
        let Some(part) = mark.on.as_deref() else {
            continue;
        };
        if let Some(state) = losses.get(part) {
            let region = regions
                .iter()
                .position(|name| name == part)
                .expect("a named loss region");
            set_sid(row, 0x44, part);
            row.put_u32(4, u32_at(row, 4) | (1 << 5))
                .put_f32(0x10, 0.0)
                .put_u16(0x42, crate::damage::state_id(*state))
                .put_u32(0x48, region as u32);
        }
    }
    set_rows(vehicle, FRICTION, POINT_SIZE, 4, contacts);
    Ok(())
}

type Sphere = ([f32; 3], f32);

fn write_lift(
    asset: &Asset,
    donor: &Donor,
    probes: &mut Vec<Sphere>,
    report: &mut Report,
) -> Result<Vec<Block>, Refusal> {
    let marks: Vec<_> = asset
        .physics
        .marks
        .iter()
        .filter_map(|m| match m.what {
            What::Lift { radius } => Some((m, radius)),
            _ => None,
        })
        .collect();
    let templates = rows(&donor.vehicle, LIFT, POINT_SIZE)?;
    if let Some((mark, _)) = marks.iter().find(|(_, radius)| *radius <= 0.0) {
        return Err(fail(
            &mark.name,
            "the lift radius is zero",
            "Give the lift point a positive radius",
        ));
    }
    if asset.physics.drive == Drive::Hover && marks.len() < 3 {
        return Err(fail(
            "lift marks",
            "hover needs at least three lift points",
            "Mark support points around the centre of mass",
        ));
    }
    if !matches!(asset.physics.drive, Drive::Hover | Drive::Fly) {
        if let Some((mark, _)) = marks.first() {
            return Err(fail(
                &mark.name,
                "this drive type does not use lift marks",
                "Change the drive type or remove the lift mark",
            ));
        }
        return Ok(Vec::new());
    }
    if templates.is_empty() {
        if asset.physics.drive == Drive::Fly {
            report.borrow("whole-body flight thrust and lift", &donor.name);
            if !marks.is_empty() {
                report.notes.push("The donor flies with whole-body thrust. The authored flight lift marks name rig locations.".into());
            }
            return Ok(Vec::new());
        }
        return Err(fail(
            "lift marks",
            "the hover donor supplies no lift terms",
            "Choose a Ghost or Spectre with working anti-gravity points",
        ));
    }
    if marks.is_empty() {
        return Err(fail(
            "lift marks",
            "the donor needs lift points",
            "Mark where the model is pushed up",
        ));
    }
    let bank = float(&donor.vehicle, 0x2d8);
    let mut out = Vec::new();
    for (i, (mark, radius)) in marks.iter().enumerate() {
        let mut row = templates[i * templates.len() / marks.len()].clone();
        let height = float(&row, 0x10);
        let strength = float(&row, 8) * templates.len() as f32 / marks.len() as f32;
        if !(height.is_finite()
            && height > 0.0
            && strength.is_finite()
            && strength > 0.0
            && bank.is_finite())
        {
            return Err(fail(
                &mark.name,
                "the donor has invalid lift height or strength",
                "Choose a donor with working lift points",
            ));
        }
        probes.push((mark.at, (1.0 + bank.abs()) * (height + radius)));
        row.put_u32(4, u32_at(&row, 4) & !1)
            .put_f32(8, strength)
            .put_f32(0x20, *radius)
            .put_u16(0x32, u16::MAX);
        set_sid(&mut row, 0, &mark.name);
        set_sid(&mut row, 0x34, "");
        out.push(row);
        report.borrow(format!("{} lift tuning", mark.name), &donor.name);
    }
    Ok(out)
}

fn write_phantom(
    vehicle: &mut Block,
    donor: &Block,
    spheres: &[Sphere],
    probes: &[Sphere],
) -> Result<(), Refusal> {
    if spheres.is_empty() && probes.is_empty() {
        set_rows(vehicle, PHANTOM, PHANTOM_SIZE, 16, Vec::new());
        return Ok(());
    }
    let flags = rows(donor, PHANTOM, PHANTOM_SIZE)?
        .first()
        .map_or(0, |row| u32_at(row, 0x3c) & 2);
    let mut phantom = Block::zeroed(PHANTOM_SIZE).aligned(16);
    phantom
        .put_u32(0x38, spheres.len().div_ceil(8) as u32)
        .put_u32(0x3c, 1 | flags);
    for (i, set) in spheres.chunks(8).enumerate() {
        let base = 0x60 + i * 0x90;
        phantom.put_u32(base + 0xc, set.len() as u32);
        for (n, &(centre, radius)) in set.iter().enumerate() {
            put_point(&mut phantom, base + 0x10 + n * 0x10, centre);
            phantom.put_f32(base + 0x1c + n * 0x10, radius);
        }
    }
    for axis in 0..3 {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for (point, r) in spheres.iter().chain(probes) {
            lo = lo.min(point[axis] - r);
            hi = hi.max(point[axis] + r);
        }
        phantom
            .put_f32(0x48 + axis * 8, lo)
            .put_f32(0x4c + axis * 8, hi);
    }
    set_rows(vehicle, PHANTOM, PHANTOM_SIZE, 16, vec![phantom]);
    Ok(())
}

/// Fit positive loads with zero net pitch/roll moment about the balance
/// point. A small common load at every wheel keeps every spring engaged.
fn support_loads(points: &[[f32; 2]], at: [f32; 2]) -> Result<Vec<f32>, Refusal> {
    let count = points.len();
    let cross = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let floor = 0.02 / count as f32;
    let mean: [f32; 2] =
        std::array::from_fn(|a| points.iter().map(|p| p[a]).sum::<f32>() / count as f32);
    let (xx, xy, yy) = points.iter().fold((0.0, 0.0, 0.0), |(xx, xy, yy), p| {
        let x = p[0] - mean[0];
        let y = p[1] - mean[1];
        (xx + x * x, xy + x * y, yy + y * y)
    });
    let determinant = xx * yy - xy * xy;
    if determinant > 1e-8 {
        let [dx, dy] = [at[0] - mean[0], at[1] - mean[1]];
        let bx = (yy * dx - xy * dy) / determinant;
        let by = (xx * dy - xy * dx) / determinant;
        let loads: Vec<_> = points
            .iter()
            .map(|p| 1.0 / count as f32 + bx * (p[0] - mean[0]) + by * (p[1] - mean[1]))
            .collect();
        if loads.iter().all(|weight| *weight >= floor) {
            return Ok(loads);
        }
    }
    let target = std::array::from_fn(|a| (at[a] - 0.02 * mean[a]) / 0.98);
    for i in 0..count {
        for j in i + 1..count {
            for k in j + 1..count {
                let (a, b, c) = (points[i], points[j], points[k]);
                let determinant = cross(a, b, c);
                if determinant.abs() < 1e-8 {
                    continue;
                }
                let weights = [
                    cross(target, b, c),
                    cross(target, c, a),
                    cross(target, a, b),
                ]
                .map(|w| w / determinant);
                if weights.iter().all(|w| *w >= 0.0) {
                    let mut loads = vec![floor; count];
                    for (n, w) in [i, j, k].into_iter().zip(weights) {
                        loads[n] += w * 0.98;
                    }
                    return Ok(loads);
                }
            }
        }
    }
    Err(fail(
        "balance",
        "the centre of mass is outside the supported wheel footprint",
        "Move the balance mark inside the wheel contact polygon",
    ))
}

pub(crate) fn check(
    asset: &Asset,
    vehicle: &Block,
    markers: &[ReadMarker],
    balance: [f32; 3],
    donor: &Donor,
) -> Result<BTreeMap<String, f32>, Refusal> {
    let contacts = rows(vehicle, FRICTION, POINT_SIZE)?;
    let lifts = rows(vehicle, LIFT, POINT_SIZE)?;
    let phantoms = rows(vehicle, PHANTOM, PHANTOM_SIZE)?;
    let phantom = phantoms.first();
    if !lifts.is_empty() && phantom.is_none_or(|b| u32_at(b, 0x3c) & 1 == 0) {
        return Err(fail(
            "lift marks",
            "the written physics has no lift box",
            "Rebuild the vehicle with its lift points",
        ));
    }
    for row in lifts {
        let name = sid(&row, 0, &donor.strings);
        if !markers.iter().any(|m| m.name == name) {
            return Err(fail(
                &name,
                "the written lift point has no marker",
                "Put the lift mark on the model",
            ));
        }
    }
    let wheels: Vec<_> = asset.physics.wheels().collect();
    if contacts.len() != wheels.len() {
        return Err(fail(
            "wheel marks",
            "the installed friction count differs from the wheel count",
            "Rebuild the vehicle with one contact per wheel",
        ));
    }
    let mut clearance = BTreeMap::new();
    let mut load = 0.0;
    let mut moment = [0.0; 2];
    let mut points = Vec::new();
    for (i, (row, (mark, wheel))) in contacts.iter().zip(wheels).enumerate() {
        let name = sid(row, 0, &donor.strings);
        let refusal = |why| {
            fail(
                &mark.name,
                why,
                "Put the axle one radius above the floor and check its spring travel",
            )
        };
        let p = phantom.ok_or_else(|| refusal("its written contact has no phantom sphere"))?;
        let base = 0x60 + (i / 8) * 0x90;
        let sphere_at = base + 0x10 + (i % 8) * 0x10;
        if u32_at(p, 0x38) as usize <= i / 8 || u32_at(p, base + 0xc) as usize <= i % 8 {
            return Err(refusal("its written contact has no phantom sphere"));
        }
        let marker = markers
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| refusal("its written wheel marker is missing"))?;
        let sphere = point(p, sphere_at);
        let radius = float(row, 0xc);
        let share = float(row, 8);
        let compression = radius - sphere[2];
        let clearance_at_rest = marker.at[2] - radius;
        if name != mark.name
            || !clearance_at_rest.is_finite()
            || clearance_at_rest.abs() > CLEARANCE
            || radius != wheel.radius
            || float(p, sphere_at + 12) != radius
            || !(share > 0.0 && compression > 0.0 && compression <= wheel.spring + 1e-6)
            || (compression - float(vehicle, 0x2b4) * share).abs() > 1e-6
            || (sphere[0] - marker.at[0]).abs() > 1e-5
            || (sphere[1] - marker.at[1]).abs() > 1e-5
        {
            return Err(refusal(
                "its written wheel and suspension cannot meet the floor within 2 cm at rest",
            ));
        }
        points.push([sphere[0], sphere[1]]);
        for axis in 0..2 {
            moment[axis] += (sphere[axis] - balance[axis]) * share;
        }
        load += share;
        clearance.insert(name, clearance_at_rest / asset_flow::doc::UNITS_PER_METRE);
    }
    if !points.is_empty() {
        support_loads(&points, [balance[0], balance[1]])?;
        if (load - 1.0).abs() > 1e-4 || moment.iter().any(|m| m.abs() > 1e-4) {
            return Err(fail(
                "balance",
                "the written suspension does not support the centre of mass",
                "Move the balance mark inside the wheel contact polygon",
            ));
        }
    }
    Ok(clearance)
}
