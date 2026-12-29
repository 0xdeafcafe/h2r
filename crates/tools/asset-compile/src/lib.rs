//! Fit a Halo 2 vehicle definition to a Studio asset and its built model.
//! See docs/tools/asset-compile/vehicle.md.
mod damage;
mod attached;
mod copy_marks;
mod donor;
mod drive;
mod rig;
mod seats;
mod words;

#[cfg(any(test, feature = "fixture"))]
pub mod fixture;

pub use donor::Donor;
pub use attached::authored_refusal;
pub use copy_marks::copy as copy_vehicle_marks;
use std::collections::{BTreeMap, BTreeSet};

use asset_flow::{Asset, Hurt, Kind, What};
use content_kit::brought::{self, Added, Brought};
use content_kit::kit::Shading;
use map::build::{Block, FixupKind, TagPayload, TagSet};
use map::{FourCC, TagId};
use serde::Serialize;

use rig::Marker;
use words::*;

#[derive(Clone, Debug, Serialize, thiserror::Error, PartialEq, Eq)]
#[error("{field}: {why}. {fix}")]
pub struct Refusal {
    pub field: String,
    pub why: String,
    pub fix: String,
}

impl Refusal {
    pub fn new(field: impl Into<String>, why: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            why: why.into(),
            fix: fix.into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Borrowed {
    pub slot: String,
    pub from: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Report {
    pub made: Vec<String>,
    pub borrowed: Vec<Borrowed>,
    pub refused: Vec<Refusal>,
    pub checks: Checks,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Checks {
    pub wheel_clearance_metres: BTreeMap<String, f32>,
    pub centre_of_mass: [f32; 3],
    pub seats_with_entry_and_animation: usize,
    pub marker_groups: usize,
}

impl Report {
    fn borrow(&mut self, slot: impl Into<String>, from: impl Into<String>) {
        self.borrowed.push(Borrowed {
            slot: slot.into(),
            from: from.into(),
        });
    }

    fn references(
        &mut self,
        set: &TagSet,
        slot: &str,
        tag: &Block,
        made: &[TagId],
    ) -> Result<(), Refusal> {
        fn visit(
            set: &TagSet,
            report: &mut Report,
            slot: &str,
            block: &Block,
            made: &[TagId],
        ) -> Result<(), Refusal> {
            for fix in &block.fixups {
                let field = format!("{slot}+{:#x}", fix.offset);
                match &fix.kind {
                    FixupKind::TagRef(id) | FixupKind::TagId(id)
                        if id.0 != 0 && *id != TagId::NULL && !made.contains(id) =>
                    {
                        let from = address(set, *id).ok_or_else(|| {
                            Refusal::new(
                                &field,
                                "the donor reference is absent from the level",
                                "Take the donor with its dependencies",
                            )
                        })?;
                        report.borrow(field, from);
                    }
                    FixupKind::Block { child, .. }
                    | FixupKind::Data(child)
                    | FixupKind::Pointer(child) => {
                        visit(set, report, &field, child, made)?;
                    }
                    _ => {}
                }
            }
            Ok(())
        }
        visit(set, self, slot, tag, made)
    }
}

/// Install one vehicle and its own render, collision and physics tags.
/// An error leaves the append-only tag installation undone.
pub fn install(
    set: &mut TagSet,
    shading: &Shading,
    path: &str,
    model: &Brought,
    asset: &Asset,
    donor: &Donor,
) -> Result<(Added, Report), Refusal> {
    install_with_damage(set, shading, path, model, asset, donor, &BTreeMap::new())
}

/// Build the same vehicle with whole alternate meshes at its damage states.
pub fn install_with_damage(
    set: &mut TagSet,
    shading: &Shading,
    path: &str,
    model: &Brought,
    asset: &Asset,
    donor: &Donor,
    alternate: &BTreeMap<Hurt, Brought>,
) -> Result<(Added, Report), Refusal> {
    let checkpoint = (set.groups.len(), set.slots.len(), set.raw.len());
    let result = install_vehicle(set, shading, path, model, asset, donor, alternate);
    if result.is_err() {
        set.groups.truncate(checkpoint.0);
        set.slots.truncate(checkpoint.1);
        set.raw.truncate(checkpoint.2);
    }
    result
}

fn install_vehicle(
    set: &mut TagSet,
    shading: &Shading,
    path: &str,
    model: &Brought,
    asset: &Asset,
    donor: &Donor,
    alternate: &BTreeMap<Hurt, Brought>,
) -> Result<(Added, Report), Refusal> {
    validate(asset)?;
    let group = FourCC(*b"vehi");
    for (group, path) in brought::paths(model, path)
        .into_iter()
        .chain([(group, path.to_owned())])
    {
        if donor::find(set, group, &path).is_some() {
            return Err(Refusal::new(
                "name",
                format!("{group}:{path} already exists in the level"),
                "Choose a free tag path",
            ));
        }
    }

    let mut report = Report::default();
    report.borrow(
        "vehicle controller, suspension tuning and unit defaults",
        &donor.name,
    );
    report.borrow(
        "model shader template and global material",
        "the open level",
    );
    report.borrow("vehicle animation graph", &donor.animation_name);
    report.borrow("rig bone order and motion names", &donor.mode_name);
    let mut markers: Vec<Marker> = asset
        .physics
        .marks
        .iter()
        .map(|m| Marker {
            name: m.name.clone(),
            at: m.at,
            facing: m.facing,
            on: m.on.clone(),
        })
        .collect();
    let mut vehicle = donor.vehicle.clone();
    vehicle.bytes.truncate(0x300);
    vehicle.fixups.retain(|f| f.offset < 0x300);
    vehicle.put_u16(0, 1);
    set_ref(&mut vehicle, 0x34, None);
    set_sid(&mut vehicle, 0x30, "");
    clear(&mut vehicle, 0x1c, 4);
    clear(&mut vehicle, 0xa4, 8);
    clear(&mut vehicle, 0xb4, 8);

    let (lo, hi) = model.bounds();
    check_wheel_mesh(asset, model)?;
    let centre: [f32; 3] = std::array::from_fn(|a| (lo[a] + hi[a]) * 0.5);
    let radius = lo
        .iter()
        .zip(hi)
        .map(|(l, h)| ((h - l) * 0.5).powi(2))
        .sum::<f32>()
        .sqrt();
    if !radius.is_finite() || radius <= 0.0 {
        return Err(Refusal::new(
            "model.file",
            "the model has no finite bounds",
            "Build a model with a solid body",
        ));
    }
    vehicle.put_f32(4, radius).put_f32(0x2e4, radius);
    put_point(&mut vehicle, 8, centre);
    let mut parts_on_donor = BTreeMap::new();
    let seat_checks = seats::write(asset, donor, &mut vehicle, &mut markers, &mut report)?;
    drive::bind_parts(asset, donor, &mut markers, &mut parts_on_donor)?;
    let scale = radius / float(&donor.vehicle, 4).max(0.001);
    let mut uses = donor.required_markers()?;
    uses.extend(
        donor
            .markers
            .iter()
            .filter(|mark| marker_kind(&mark.name).is_some())
            .map(|mark| mark.name.clone()),
    );
    add_aliases(
        asset,
        donor,
        &uses,
        &mut markers,
        &mut parts_on_donor,
        &mut report,
        centre,
        scale,
    )?;

    let (mut model, rig_markers) = rig::prepare(
        asset,
        model,
        &donor.mode,
        &donor.strings,
        &parts_on_donor,
        &markers,
    )?;
    put_point(&mut vehicle, 8, rig::root_local(&model, centre)?);
    model.mass = asset.physics.weight.or(Some(donor.mass));
    if asset.physics.weight.is_none() {
        report.borrow("mass", &donor.physics_name);
    }
    apply_authored_bindings(asset, set, donor, &mut vehicle, &mut report)?;
    report.references(set, "vehi", &vehicle, &[])?;

    let wheel_parts: Vec<_> = asset
        .physics
        .wheels()
        .filter_map(|(mark, _)| mark.on.as_deref())
        .collect();
    let variants = damage::variants(asset, &model, alternate)?;
    let mut shaders = BTreeMap::new();
    for (name, material) in &asset.materials {
        let Some(address) = material.shader.as_deref() else { continue };
        let path = address.strip_prefix("tag:").unwrap_or(address);
        let shader = path.strip_prefix("shad:").and_then(|path| donor::find(set, FourCC(*b"shad"), &path.replace('/', "\\")))
            .ok_or_else(|| Refusal::new(format!("materials.{name}"), format!("{address} is not a shader of the level"), "Choose a shader installed in the level"))?;
        shaders.insert(name.clone(), shader);
        report.borrow(format!("{name} shader"), address);
    }
    let (mut added, notes) = brought::install_rigged_variants(
        set,
        shading,
        path,
        &model,
        Some(brought::Motion { id: donor.animation, graph: Some(&donor.graph) }),
        &rig_markers,
        &wheel_parts,
        &variants,
        &shaders,
    )
    .map_err(|e| {
        Refusal::new(
            "model.file",
            format!("{e:#}"),
            "Check the model geometry, paint and parts in Studio",
        )
    })?;
    report.notes.extend(notes);
    let id = |group: &[u8; 4]| {
        added
            .tags
            .iter()
            .find(|(g, _, _)| &g.0 == group)
            .map(|(_, _, id)| *id)
            .ok_or_else(|| {
                Refusal::new(
                    "model.file",
                    "a generated model tag is absent",
                    "Rebuild the model in Studio",
                )
            })
    };
    let (mode, phmo, coll, hlmt) = (id(b"mode")?, id(b"phmo")?, id(b"coll")?, id(b"hlmt")?);
    // The donor's graph, or one of the vehicle's own that inherits it.
    let animation = id(b"jmad").unwrap_or(donor.animation);
    let balance = apply_balance(built_mut(set, phmo)?, asset)?;
    drive::write(asset, donor, &mut vehicle, balance, &mut report)?;
    let mut render = built(set, mode)?.clone();
    let mut shots = built(set, coll)?.clone();
    damage::write(
        asset,
        donor,
        built_mut(set, hlmt)?,
        &mut render,
        &mut shots,
        &mut report,
    )?;
    *built_mut(set, mode)? = render;
    *built_mut(set, coll)? = shots;
    drive::connect_damage(asset, &mut vehicle, built(set, hlmt)?, donor)?;
    let built_markers = rig::markers(built(set, mode)?, &donor.strings)?;
    check_hull(built(set, phmo)?, !wheel_parts.is_empty())?;
    set_ref(&mut vehicle, 0x34, Some(hlmt));
    set.add_group(group, Some(FourCC(*b"unit")), Some(FourCC(*b"obje")));
    let vehi = set
        .add_tag(group, path, TagPayload::Built(vehicle))
        .map_err(|e| {
            Refusal::new(
                "name",
                e.to_string(),
                "Free tag space in the level or choose a new path",
            )
        })?;
    added.tags.push((group, path.to_owned(), vehi));

    let actual = built(set, vehi)?;
    let actual_model = built(set, hlmt)?;
    report.references(
        set,
        "hlmt",
        actual_model,
        &[mode, coll, phmo, animation],
    )?;
    if actual.tag_at(0x34) != Some(hlmt)
        || actual_model.tag_at(0) != Some(mode)
        || actual_model.tag_at(8) != Some(coll)
        || actual_model.tag_at(0x20) != Some(phmo)
        || actual_model
            .tag_at(0x10)
            .or_else(|| datum(actual_model, 0x14))
            != Some(animation)
    {
        return Err(Refusal::new(
            "model links",
            "the installed links do not resolve",
            "Rebuild the vehicle with its model and donor",
        ));
    }
    let have: BTreeSet<_> = built_markers.iter().map(|m| m.name.as_str()).collect();
    for name in markers
        .iter()
        .map(|m| m.name.as_str())
        .chain(uses.iter().map(String::as_str))
    {
        if !have.contains(name) {
            return Err(Refusal::new(
                name,
                "the marker is absent from the written model",
                "Put the mark on a named part",
            ));
        }
    }
    let centre_of_mass = read_balance(built(set, phmo)?)?;
    report.checks = Checks {
        wheel_clearance_metres: drive::check(asset, actual, &built_markers, centre_of_mass, donor)?,
        centre_of_mass,
        seats_with_entry_and_animation: seats::check(actual, &built_markers, &seat_checks, donor)?,
        marker_groups: have.len(),
    };
    for (slot, from) in &asset.borrowed {
        let address = from.strip_prefix("tag:").unwrap_or(from).replace('/', "\\");
        if !report
            .borrowed
            .iter()
            .any(|loan| loan.from.eq_ignore_ascii_case(&address))
        {
            return Err(Refusal::new(
                slot,
                format!("the built vehicle does not use {from}"),
                "Choose this source in a seat, effect or sound field, or clear the recorded loan",
            ));
        }
        report.borrow(slot, address);
    }
    report.made = added
        .tags
        .iter()
        .map(|(g, path, _)| format!("{g}:{path}"))
        .collect();
    report
        .borrowed
        .sort_unstable_by(|a, b| (&a.slot, &a.from).cmp(&(&b.slot, &b.from)));
    report.borrowed.dedup();
    Ok((added, report))
}

fn built(set: &TagSet, id: TagId) -> Result<&Block, Refusal> {
    match set.tag(id).map(|tag| &tag.payload) {
        Some(TagPayload::Built(b)) => Ok(b),
        _ => Err(Refusal::new(
            "generated tags",
            "a tag has no written data",
            "Rebuild the vehicle",
        )),
    }
}

fn built_mut(set: &mut TagSet, id: TagId) -> Result<&mut Block, Refusal> {
    match set.tag_mut(id).map(|tag| &mut tag.payload) {
        Some(TagPayload::Built(b)) => Ok(b),
        _ => Err(Refusal::new(
            "generated tags",
            "a tag has no written data",
            "Rebuild the vehicle",
        )),
    }
}

fn validate(asset: &Asset) -> Result<(), Refusal> {
    use asset_flow::Error;
    asset.check().map_err(|e| {
        let field = match &e {
            Error::Name(s) | Error::Part(s) | Error::Mark(s) | Error::Number(s) => s.as_str(),
            Error::Newer(_) => "format",
        };
        Refusal::new(
            field,
            e.to_string(),
            "Correct the named field in the vehicle document",
        )
    })?;
    if asset.kind != Kind::Vehicle {
        return Err(Refusal::new(
            "kind",
            "this document is not a vehicle",
            "Open a vehicle document",
        ));
    }
    for mark in &asset.physics.marks {
        if let Some(on) = &mark.on
            && asset.part(on).is_none()
        {
            return Err(Refusal::new(
                &mark.name,
                format!("the part {on} is absent"),
                "Pick an existing part or attach the mark to the body",
            ));
        }
    }
    if asset
        .physics
        .marks
        .iter()
        .filter(|m| m.what == What::Balance)
        .count()
        > 1
    {
        return Err(Refusal::new(
            "balance",
            "there is more than one balance mark",
            "Keep a single centre-of-mass mark",
        ));
    }
    if asset.model.bumps.is_some() {
        return Err(Refusal::new(
            "model.bumps",
            "a separate bump mesh needs its own build step",
            "Clear the bump mesh to derive collision from the built model",
        ));
    }
    Ok(())
}

fn read_balance(physics: &Block) -> Result<[f32; 3], Refusal> {
    let bodies = rows(physics, 0x38, 0x90)?;
    let [body] = bodies.as_slice() else {
        return Err(Refusal::new(
            "balance",
            "the model has no single compound hull body",
            "Build the vehicle body from closed model parts",
        ));
    };
    let centre = point(body, 0x40);
    if !centre.iter().all(|v| v.is_finite()) || !(float(body, 0x3c) > 0.0) {
        return Err(Refusal::new(
            "balance",
            "the hull has invalid mass or centre of mass",
            "Give the vehicle positive mass and rebuild the hull",
        ));
    }
    Ok(centre)
}

fn apply_balance(physics: &mut Block, asset: &Asset) -> Result<[f32; 3], Refusal> {
    let before = read_balance(physics)?;
    let Some(mark) = asset.physics.marks.iter().find(|m| m.what == What::Balance) else {
        return Ok(before);
    };
    let mut bodies = rows(physics, 0x38, 0x90)?;
    let body = &mut bodies[0];
    let mass = float(body, 0x3c);
    let shift: [f32; 3] = std::array::from_fn(|a| before[a] - mark.at[a]);
    let distance = shift.iter().map(|d| d * d).sum::<f32>();
    // Parallel axis theorem for the moments about the authored balance point.
    for i in 0..3 {
        for j in 0..3 {
            let at = 0x50 + 0x10 * i + 4 * j;
            let v = float(body, at)
                + mass * (if i == j { distance } else { 0.0 } - shift[i] * shift[j]);
            body.put_f32(at, v);
        }
    }
    put_point(body, 0x40, mark.at);
    set_rows(physics, 0x38, 0x90, 16, bodies);
    read_balance(physics)
}

fn marker_kind(name: &str) -> Option<What> {
    let name = name.to_ascii_lowercase();
    if [
        "muzzle",
        "barrel",
        "primary trigger",
        "primary_trigger",
        "secondary trigger",
        "secondary_trigger",
    ]
    .iter()
    .any(|&stem| name.contains(stem))
    {
        Some(What::Muzzle)
    } else if name.contains("exhaust") || name.contains("contrail") {
        Some(What::Exhaust)
    } else if ["headlight", "lamp", "head_light", "tail_light"]
        .iter()
        .any(|&stem| name.contains(stem))
    {
        Some(What::Lamp)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn add_aliases(
    asset: &Asset,
    donor: &Donor,
    uses: &BTreeSet<String>,
    markers: &mut Vec<Marker>,
    parts_on_donor: &mut BTreeMap<String, String>,
    report: &mut Report,
    centre: [f32; 3],
    scale: f32,
) -> Result<(), Refusal> {
    let donor_centre = point(&donor.vehicle, 8);
    let mut fitted: BTreeSet<_> = asset
        .physics
        .marks
        .iter()
        .filter(|m| uses.contains(&m.name))
        .map(|m| m.name.clone())
        .collect();
    for name in uses {
        if markers.iter().any(|m| &m.name == name) {
            let part = asset
                .physics
                .marks
                .iter()
                .find(|m| m.name == *name)
                .and_then(|m| m.on.as_ref());
            if let Some((source, part)) = donor.marker(name).zip(part) {
                parts_on_donor
                    .entry(part.clone())
                    .or_insert_with(|| source.node.clone());
            }
            continue;
        }
        let source = donor.marker(name).ok_or_else(|| {
            Refusal::new(
                name,
                "the donor refers to a marker that neither model supplies",
                "Add a mark with this name, or choose another donor",
            )
        })?;
        let at: [f32; 3] =
            std::array::from_fn(|a| centre[a] + (source.at[a] - donor_centre[a]) * scale);
        let mut authored: Vec<_> = marker_kind(name)
            .into_iter()
            .flat_map(|kind| asset.physics.marks.iter().filter(move |m| m.what == kind))
            .filter(|m| !fitted.contains(&m.name))
            .collect();
        let distance = |mark: &asset_flow::Mark| {
            mark.at
                .into_iter()
                .zip(at)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
        };
        authored.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        if let [a, b, ..] = authored.as_slice()
            && (distance(a) - distance(b)).abs() <= 1e-6
        {
            return Err(Refusal::new(
                name,
                "two marks fit this donor location equally well",
                "Give the intended mark the donor marker's name",
            ));
        }
        match authored.as_slice() {
            [mark, ..] => {
                fitted.insert(mark.name.clone());
                if let Some(part) = &mark.on {
                    parts_on_donor
                        .entry(part.clone())
                        .or_insert_with(|| source.node.clone());
                }
                markers.push(Marker {
                    name: name.clone(),
                    at: mark.at,
                    facing: mark.facing,
                    on: mark.on.clone(),
                });
                report
                    .notes
                    .push(format!("{} supplies the donor marker {name}.", mark.name));
            }
            [] => {
                markers.push(Marker {
                    name: name.clone(),
                    at,
                    facing: source.facing,
                    on: Some(source.node.clone()),
                });
                report.borrow(format!("{name} marker placement"), &donor.mode_name);
            }
        }
    }
    Ok(())
}

fn apply_authored_bindings(
    asset: &Asset,
    set: &TagSet,
    donor: &Donor,
    vehi: &mut Block,
    report: &mut Report,
) -> Result<(), Refusal> {
    let mut attachments = rows(vehi, 0x94, 0x18)?;
    for (bindings, is_effect) in [(&asset.effects, true), (&asset.sounds, false)] {
        for binding in bindings {
            let field = format!(
                "{}.{}",
                if is_effect { "effects" } else { "sounds" },
                binding.when
            );
            let refuse = |why| {
                Refusal::new(
                    &field,
                    why,
                    "Choose a tag reference for this vehicle slot and an existing mark",
                )
            };
            let tag = binding.what.strip_prefix("tag:").unwrap_or(&binding.what);
            let Some((group, path)) = tag.split_once(':') else {
                return Err(refuse("the source needs an installed tag address"));
            };
            let Ok(group) = <[u8; 4]>::try_from(group.as_bytes()) else {
                return Err(refuse("the source has no four-letter tag group"));
            };
            let id = donor::find(set, FourCC(group), &path.replace('/', "\\"))
                .ok_or_else(|| refuse("the source tag is absent from the level"))?;
            let marker = binding.at.as_deref().unwrap_or_default();
            if !marker.is_empty() && !asset.physics.marks.iter().any(|mark| mark.name == marker) {
                return Err(refuse("the attachment mark is absent"));
            }
            match attached::slot(is_effect, &binding.when, group, marker).map_err(refuse)? {
                attached::Slot::Reference(offset) => set_ref(vehi, offset, Some(id)),
                attached::Slot::Attachment => {
                    // Reuse the donor's object function connections when replacing a slot.
                    let old = attachments.iter_mut().find(|row| {
                        sid(row, 8, &donor.strings) == marker
                            && row
                                .tag_at(0)
                                .and_then(|id| set.tag(id))
                                .is_some_and(|tag| tag.group == FourCC(group))
                    });
                    if let Some(row) = old {
                        set_ref(row, 0, Some(id));
                    } else {
                        let mut row = Block::zeroed(0x18);
                        row.put_u16(0xc, u16::MAX);
                        set_ref(&mut row, 0, Some(id));
                        set_sid(&mut row, 8, marker);
                        attachments.push(row);
                    }
                }
            }
            report.borrow(field, tag);
        }
    }
    set_rows(vehi, 0x94, 0x18, 4, attachments);
    Ok(())
}

fn check_hull(physics: &Block, has_wheels: bool) -> Result<(), Refusal> {
    if !has_wheels {
        return Ok(());
    }
    let solid = rows(physics, 0x70, 0x100)?;
    if solid.iter().any(|poly| {
        float(poly, 0x48) - float(poly, 0x38) < -0.02 * asset_flow::doc::UNITS_PER_METRE
    }) {
        return Err(Refusal::new(
            "model hull",
            "the solid hull reaches below the wheel contact plane",
            "Raise the hull above the ground marks, or separate the wheel mesh from the hull",
        ));
    }
    Ok(())
}

fn check_wheel_mesh(asset: &Asset, model: &Brought) -> Result<(), Refusal> {
    for (mark, _) in asset.physics.wheels() {
        let Some(mesh) = model
            .parts
            .iter()
            .find(|p| Some(p.name.as_str()) == mark.on.as_deref())
        else {
            // The rig fitter can report which wheel part is missing.
            continue;
        };
        let floor = mesh
            .faces
            .iter()
            .flat_map(|f| f.vertices)
            .filter_map(|i| mesh.vertices.get(i as usize))
            .map(|v| v.position[2])
            .fold(f32::INFINITY, f32::min);
        if floor.abs() > 0.02 * asset_flow::doc::UNITS_PER_METRE {
            return Err(Refusal::new(
                &mark.name,
                "the drawn tyre does not meet the ground within 2 cm",
                "Set the wheel mesh on the floor and put its mark at the axle",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
