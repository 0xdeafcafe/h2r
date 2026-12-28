use std::collections::{BTreeMap, BTreeSet};

use asset_flow::{Asset, Hurt, Role};
use content_kit::brought::Brought;
use map::build::Block;

use crate::{Donor, Refusal, Report, words::*};

const VARIANTS: u32 = 0x50;
const DAMAGE: u32 = 0x60;
const TARGETS: u32 = 0x68;
const REGIONS: u32 = 0x70;
const HIDDEN: &str = "lost";

fn state_name(state: Hurt) -> &'static str {
    match state {
        Hurt::Minor => "damage_minor",
        Hurt::Medium => "damage_medium",
        Hurt::Major => "damage_major",
        Hurt::Destroyed => "damage_destroyed",
    }
}

/// Alternate files move on the original rig. Omitted parts have no render
/// or shot mesh in that state; the solid physics hull comes from the original.
pub(crate) fn variants(asset: &Asset, base: &Brought, sources: &BTreeMap<Hurt, Brought>) -> Result<Vec<(String, Brought)>, Refusal> {
    asset.damage.shown.iter().map(|(state, path)| {
        let refuse = |why: String| Refusal::new(
            format!("damage.shown.{state:?}"),
            why,
            "Use the same part names and origin as the original model",
        );
        let mut alt = sources.get(state).ok_or_else(|| refuse(format!("the vehicle model does not carry {path}")))?.clone();
        if alt.triangles() > asset_flow::steps::TRIANGLES {
            return Err(refuse(format!("it has {} triangles, and a state takes at most {}", alt.triangles(), asset_flow::steps::TRIANGLES)));
        }
        for part in &mut alt.parts {
            let original = base.parts.iter().find(|p| p.name == part.name)
                .ok_or_else(|| refuse(format!("{} is not a part of the original model", part.name)))?;
            let weights = original.vertices.first().map(|vertex| vertex.bones)
                .ok_or_else(|| refuse(format!("{} of the original model has no vertices", part.name)))?;
            if original.vertices.iter().any(|vertex| vertex.bones != weights) {
                return Err(refuse(format!("{} is skinned and cannot be fitted as a rigid part", part.name)));
            }
            for vertex in &mut part.vertices {
                vertex.bones = weights;
            }
        }
        alt.bones.clone_from(&base.bones);
        Ok((state_name(*state).to_owned(), alt))
    }).collect()
}

pub(crate) fn donor_variant(donor: &Donor) -> Result<Option<Block>, Refusal> {
    let variants = rows(&donor.model, VARIANTS, 0x38)?;
    let wanted = sid(&donor.vehicle, 0x30, &donor.strings);
    if wanted.is_empty() {
        return Ok(variants.into_iter().next());
    }
    variants
        .into_iter()
        .find(|row| sid(row, 0, &donor.strings) == wanted)
        .map(Some)
        .ok_or_else(|| {
            Refusal::new(
                "donor variant",
                format!("the donor has no variant named {wanted}"),
                "Choose a donor with a valid default variant",
            )
        })
}

pub(crate) fn write(
    asset: &Asset,
    donor: &Donor,
    model: &mut Block,
    mode: &mut Block,
    coll: &mut Block,
    report: &mut Report,
) -> Result<(), Refusal> {
    let mut regions = rows(model, REGIONS, 0x10)?;
    let names: Vec<_> = regions.iter().map(|r| sid(r, 0, &donor.strings)).collect();
    let losses = losses(asset, &names)?;
    let hit_permutations = add_hidden_collision(coll, &regions, &names, &losses)?;
    let collision = rows(coll, 0x1c, 0xc)?;
    let alternate: Vec<_> = asset.damage.shown.keys().copied().collect();
    if !alternate.is_empty() {
        report.notes.push("Damage state meshes change what is drawn and what shots hit. The vehicle still bumps by its original hull.".into());
    }
    let responses: BTreeSet<_> = names.iter().flat_map(|name| {
        alternate.iter().copied().chain(losses.get(name).copied()).map(move |state| (name, state))
    }).collect();
    let mut variant = donor_variant(donor)?.unwrap_or_else(|| {
        let mut row = Block::zeroed(0x38);
        set_ref(&mut row, 0x30, None);
        row
    });
    let skin = rows(&variant, 0x14, 0x14)?;
    let variant_regions = fit_variants(
        &mut regions,
        &names,
        &losses,
        &hit_permutations,
        &collision,
        &alternate,
        &skin,
        donor,
    )?;
    variant.bytes[4..0x14].fill(0xff);
    for (i, _) in variant_regions.iter().enumerate() {
        variant.bytes[4 + i] = i as u8;
    }
    set_sid(&mut variant, 0, "default");
    set_rows(&mut variant, 0x14, 0x14, 4, variant_regions);
    set_rows(model, VARIANTS, 0x38, 4, vec![variant]);
    set_rows(model, REGIONS, 0x10, 4, regions);
    add_hidden_permutations(mode, &losses, donor)?;

    let mut targets = rows(&donor.model, TARGETS, 0x1c)?;
    for target in &mut targets {
        target.put_u16(0xe, u16::MAX);
    }
    set_rows(model, TARGETS, 0x1c, 4, targets);
    let mut damage = rows(&donor.model, DAMAGE, 0xf8)?;
    if damage.is_empty() && (asset.damage.health.is_some() || !responses.is_empty()) {
        return Err(Refusal::new(
            "damage",
            "the donor has no damage definition to fit",
            "Choose a vehicle with damage and vitality terms",
        ));
    }
    let body = asset
        .model
        .parts
        .iter()
        .find(|p| p.role == Role::Body)
        .and_then(|p| names.iter().position(|n| n == &p.name))
        .unwrap_or(0);
    for info in &mut damage {
        if let Some(health) = asset.damage.health {
            if !health.is_finite() || health <= 0.0 {
                return Err(Refusal::new(
                    "damage.health",
                    "health must be positive",
                    "Enter a positive maximum health",
                ));
            }
            info.put_f32(0x28, health);
        } else {
            report.borrow("maximum health", &donor.model_name);
        }
        let mut sections = rows(info, 0xbc, 0x38)?;
        let mut have_responses = false;
        for (i, section) in sections.iter_mut().enumerate() {
            let mut section_responses = rows(section, 0xc, 0x50)?;
            for response in &mut section_responses {
                let name = sid(response, 0x1c, &donor.strings);
                if !name.is_empty() {
                    let region = names.iter().position(|r| r == &name).unwrap_or(body);
                    if let Some(replacement) = names.get(region) {
                        set_sid(response, 0x1c, replacement);
                        response.put_u16(0x22, region as u16);
                        if replacement != &name {
                            report.notes.push(format!(
                                "Donor damage response for {name} uses the {replacement} region."
                            ));
                        }
                    }
                }
                // Donor constraint and seat indices are specific to its body.
                let flags = u32_at(response, 4) & !(1 << 17);
                response
                    .put_u16(2, 0)
                    .put_u32(4, flags);
                set_sid(response, 0x3c, "");
                set_sid(response, 0x40, "");
            }
            if i == 0 {
                for (name, state) in &responses {
                    let mut row = Block::zeroed(0x50);
                    row.put_u32(4, 1 << 21)
                        .put_f32(8, 1.0 - state.begins())
                        .put_f32(0x4c, 1.0 - state.begins())
                        .put_u16(0x20, state_id(*state))
                        .put_u16(
                            0x22,
                            names
                                .iter()
                                .position(|r| r == *name)
                                .expect("known built region") as u16,
                        );
                    set_sid(&mut row, 0x1c, name);
                    for at in [0xc, 0x14, 0x30] {
                        set_ref(&mut row, at, None);
                    }
                    section_responses.push(row);
                    have_responses = true;
                }
            }
            let restored = sid(section, 0x30, &donor.strings);
            let restored_index = names.iter().position(|r| r == &restored);
            if restored_index.is_none() {
                set_sid(section, 0x30, "");
            }
            section.put_u16(0x34, restored_index.map_or(u16::MAX, |v| v as u16));
            set_rows(section, 0xc, 0x50, 4, section_responses);
        }
        if !responses.is_empty() && !have_responses {
            return Err(Refusal::new(
                "damage.loses",
                "the donor has no section for damage states",
                "Choose a vehicle with a body damage section",
            ));
        }
        set_rows(info, 0xbc, 0x38, 4, sections);
        if !rows(info, 0xe0, 0x14)?.is_empty() {
            report.notes.push("The donor's damage constraints belong to its own physics model. The new compound hull has no matching constraints.".into());
        }
        set_rows(info, 0xe0, 0x14, 4, Vec::new());
        // Damage-node bindings use the new rig; donor damage-part values
        // were precomputed using its old render and collision regions.
        set_rows(info, 0xc4, 0x10, 4, Vec::new());
    }
    if !damage.is_empty() {
        report.borrow(
            "damage thresholds, effects, and response rules",
            &donor.model_name,
        );
    }
    report.borrow(
        "default variant attachments and targeting",
        &donor.model_name,
    );
    set_rows(model, DAMAGE, 0xf8, 4, damage);
    Ok(())
}

pub(crate) fn losses(asset: &Asset, names: &[String]) -> Result<BTreeMap<String, Hurt>, Refusal> {
    let mut losses = BTreeMap::new();
    for (&state, parts) in &asset.damage.loses {
        for name in parts {
            if asset.part(name).is_none() {
                return Err(Refusal::new(
                    format!("damage.loses.{name}"),
                    "the part is missing",
                    "Pick a named part of the built model",
                ));
            }
            let mut found = false;
            for region in names.iter().filter(|n| {
                *n == name
                    || n.strip_prefix(&format!("{name}_"))
                        .is_some_and(|n| n.parse::<u32>().is_ok())
            }) {
                found = true;
                losses.entry(region.to_owned()).or_insert(state);
            }
            if !found {
                return Err(Refusal::new(
                    format!("damage.loses.{name}"),
                    "the part has no render region",
                    "Split the part in the built model",
                ));
            }
        }
    }
    Ok(losses)
}

pub(crate) fn state_id(state: Hurt) -> u16 {
    match state {
        Hurt::Minor => 1,
        Hurt::Medium => 2,
        Hurt::Major => 3,
        Hurt::Destroyed => 4,
    }
}

fn fit_variants(
    regions: &mut [Block],
    names: &[String],
    losses: &BTreeMap<String, Hurt>,
    hit_permutations: &BTreeMap<String, u8>,
    collision: &[Block],
    alternate: &[Hurt],
    source: &[Block],
    donor: &Donor,
) -> Result<Vec<Block>, Refusal> {
    let mut out = Vec::new();
    let donor_region = |name| {
        source
            .iter()
            .find(|row| sid(row, 0, &donor.strings) == name)
    };
    for (i, (region, name)) in regions.iter_mut().zip(names).enumerate() {
        let mut variant = Block::zeroed(0x14);
        set_sid(&mut variant, 0, name);
        variant.bytes[4] = i as u8;
        variant.put_u16(6, u16::MAX);
        let mut permutation = Block::zeroed(0x20);
        set_sid(&mut permutation, 0, "base");
        permutation.put_f32(8, 1.0);
        let donor_permutation = donor_region(name.as_str())
            .map(|r| rows(r, 8, 0x20))
            .transpose()?
            .and_then(|r| r.into_iter().next());
        let mut states = donor_permutation
            .as_ref()
            .map(|p| rows(p, 0xc, 0x18))
            .transpose()?
            .unwrap_or_default();
        let hidden = losses.get(name).copied();
        let hits = collision.get(region.bytes[4] as usize).map(|row| rows(row, 4, 0x14))
            .transpose()?.unwrap_or_default();
        let mut region_perms = rows(region, 8, 8)?;
        for state in alternate {
            let name = state_name(*state);
            let mut permutation = Block::zeroed(8);
            set_sid(&mut permutation, 0, name);
            let coll = hits.iter().position(|row| sid(row, 0, &donor.strings) == name).map_or(0xff, |i| i as u8);
            permutation.bytes[4..7].copy_from_slice(&[1, coll, 0xff]);
            region_perms.push(permutation);
        }
        if hidden.is_some() {
            let mut hidden_perm = Block::zeroed(8);
            set_sid(&mut hidden_perm, 0, HIDDEN);
            let coll = hit_permutations.get(name).copied().unwrap_or(0xff);
            hidden_perm.bytes[4..7].copy_from_slice(&[1, coll, 0xff]);
            region_perms.push(hidden_perm);
        }
        let chosen = |wire| {
            if hidden.is_some_and(|h| wire >= state_id(h)) {
                HIDDEN
            } else {
                alternate.iter().rev().find(|h| state_id(**h) <= wire).copied().map_or("base", state_name)
            }
        };
        for state in Hurt::ALL {
            let wire = state_id(state);
            if chosen(wire) != "base" && !states.iter().any(|r| u16_at(r, 6) == wire) {
                let mut row = Block::zeroed(0x18);
                row.put_u16(6, wire).put_f32(0x14, 1.0);
                set_ref(&mut row, 8, None);
                states.push(row);
            }
        }
        for state in &mut states {
            let name = chosen(u16_at(state, 6));
            let index = region_perms.iter().position(|r| sid(r, 0, &donor.strings) == name).ok_or_else(|| {
                Refusal::new("damage", format!("the region has no {name} permutation"), "Rebuild the model and its damage meshes")
            })?;
            set_sid(state, 0, name);
            state.bytes[4] = index as u8;
        }
        set_rows(region, 8, 8, 4, region_perms);
        set_rows(&mut permutation, 0xc, 0x18, 4, states);
        set_rows(&mut variant, 8, 0x20, 4, vec![permutation]);
        out.push(variant);
    }
    Ok(out)
}

fn add_hidden_collision(
    coll: &mut Block,
    regions: &[Block],
    names: &[String],
    losses: &BTreeMap<String, Hurt>,
) -> Result<BTreeMap<String, u8>, Refusal> {
    let mut hit_regions = rows(coll, 0x1c, 0xc)?;
    let mut hit_permutations = BTreeMap::new();
    for (region, name) in regions.iter().zip(names) {
        if !losses.contains_key(name) {
            continue;
        }
        let Some(region) = hit_regions.get_mut(region.bytes[4] as usize) else {
            continue;
        };
        let mut permutations = rows(region, 4, 0x14)?;
        let mut hidden = Block::zeroed(0x14);
        set_sid(&mut hidden, 0, HIDDEN);
        hit_permutations.insert(name.clone(), permutations.len() as u8);
        permutations.push(hidden);
        set_rows(region, 4, 0x14, 4, permutations);
    }
    set_rows(coll, 0x1c, 0xc, 4, hit_regions);
    Ok(hit_permutations)
}

fn add_hidden_permutations(
    mode: &mut Block,
    losses: &BTreeMap<String, Hurt>,
    donor: &Donor,
) -> Result<(), Refusal> {
    let mut regions = rows(mode, 0x1c, 0x10)?;
    let mut found = BTreeSet::new();
    for region in &mut regions {
        let name = sid(region, 0, &donor.strings);
        if losses.contains_key(&name) {
            found.insert(name);
            let mut permutations = rows(region, 8, 0x10)?;
            let mut hidden = Block::zeroed(0x10);
            hidden.bytes[4..].fill(0xff);
            set_sid(&mut hidden, 0, HIDDEN);
            permutations.push(hidden);
            set_rows(region, 8, 0x10, 4, permutations);
        }
    }
    if found.len() != losses.len() {
        return Err(Refusal::new(
            "damage.loses",
            "an authored loss region is absent in the render tag",
            "Match each loss to a built model part",
        ));
    }
    set_rows(mode, 0x1c, 0x10, 4, regions);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_flow::Drive;
    use map::FourCC;

    #[test]
    fn a_damage_mesh_replaces_render_and_shots_in_its_original_regions() {
        let (mut tags, shading, mut asset, model) = crate::fixture::vehicle(Drive::Wheels);
        let donor = Donor::read(&asset, &tags, |id| crate::built(&tags, id).cloned().map_err(|why| why.to_string())).unwrap();
        let mut damaged = model.clone();
        damaged.parts.retain(|p| p.name != "wheel_1");
        damaged.parts[0].vertices.iter_mut().for_each(|v| v.position[2] *= 0.75);
        asset.damage.shown.insert(Hurt::Minor, "assets/fixture/damage/1.glb".into());
        let path = asset.tag_path();
        let (added, report) = crate::install_with_damage(&mut tags, &shading, &path, &model, &asset, &donor, &BTreeMap::from([(Hurt::Minor, damaged)])).unwrap();
        assert!(report.notes.iter().any(|note| note.contains("original hull")));
        let root = crate::built(&tags, added.model).unwrap();
        let variants = rows(root, VARIANTS, 0x38).unwrap();
        let regions = rows(&variants[0], 0x14, 0x14).unwrap();
        let body = regions.iter().find(|r| sid(r, 0, &[]) == "body").unwrap();
        let version = rows(body, 8, 0x20).unwrap();
        let states = rows(&version[0], 0xc, 0x18).unwrap();
        assert!(states.iter().any(|state| u16_at(state, 6) == state_id(Hurt::Major) && sid(state, 0, &[]) == "damage_minor"));
        let tag = |group| crate::built(&tags, tags.find(FourCC(group), &path).unwrap()).unwrap();
        let render = rows(tag(*b"mode"), 0x1c, 0x10).unwrap();
        for (name, draws) in [("body", true), ("wheel_1", false)] {
            let part = render.iter().find(|r| sid(r, 0, &[]) == name).unwrap();
            let version = rows(part, 8, 0x10).unwrap();
            let minor = version.iter().find(|v| sid(v, 0, &[]) == "damage_minor").unwrap();
            assert_eq!(u16_at(minor, 0xe) != u16::MAX, draws, "draw mesh for {name}");
            let collision = rows(tag(*b"coll"), 0x1c, 0xc).unwrap();
            let part = collision.iter().find(|r| sid(r, 0, &[]) == name).unwrap();
            let version = rows(part, 4, 0x14).unwrap();
            let minor = version.iter().find(|v| sid(v, 0, &[]) == "damage_minor").unwrap();
            assert_eq!(!rows(minor, 4, 0x44).unwrap().is_empty(), draws, "shot mesh for {name}");
        }
    }
}
