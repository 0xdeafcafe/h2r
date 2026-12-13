//! Keep the character tag's model-variant indices valid. The variant rows,
//! their sparse region maps and each permutation list stay in source order.
//! An empty permutation with index -1 also occurs in retail Halo 2 actors.

use crate::objects::{HlmtVariant, VARIANT_REGIONS, hlmt_variants};
use crate::structure::{block, floats, int};
use crate::{Result, invalid};
use h1_assets::models::h1 as model;
use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId};
use map::FourCC;
use std::io::{Read, Seek};
use tags::defs::{self, Defs, Record, Val};

/// Convert the original model's variants into the Halo 2 hlmt variants block.
/// The second value names unresolved attachments and render permutations.
pub fn convert<R: Read + Seek>(
    map: &mut H3Map<R>,
    hlmt: TagId,
    render: &model::Model,
) -> Result<(Vec<Record>, Vec<String>)> {
    let tag = map.read_typed(hlmt)?;
    if Some(tag.def.code) != FourCc::new("hlmt") {
        return Err(invalid(format!("actor model {hlmt:?} is not an hlmt")));
    }
    records(&tag.root, render, &|id| {
        map.string_id(id).map(str::to_owned)
    })
}

fn set(record: &mut Record, key: &str, value: Val) -> Result<()> {
    record
        .set(key, value)
        .map_err(|e| invalid(format!("actor variant {key}: {e}")))
}

type Names<'a> = &'a dyn Fn(u32) -> Option<String>;

fn name(row: &Struct, field: &str, names: Names<'_>) -> Result<String> {
    let id = int(row, field)? as u32;
    if id == 0 {
        return Ok(String::new());
    }
    names(id)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(format!("actor {field}: invalid string ID {id:#x}")))
}

fn weight(row: &Struct, field: &str) -> Result<f32> {
    row.float(field)
        .filter(|f| f.is_finite() && *f >= 0.0)
        .ok_or_else(|| invalid(format!("invalid actor {field}")))
}

/// The default model variant and the biped's initial colour choices.
/// Halo 2 matches each choice by variant name (0xbe3c7..0xbe44d).
/// The order of the Brute's colours differs from its model's variant order.
#[derive(Debug, Clone, PartialEq)]
pub struct ActorColours {
    pub(super) default_variant: String,
    pub(super) channels: Vec<Record>,
}

pub(crate) fn colours(root: &Struct, names: Names<'_>) -> Result<ActorColours> {
    let def = Defs::builtin()
        .group(FourCC(*b"bipd"))
        .and_then(|d| d.child("unit.obje.change_colors"))
        .expect("Halo 2 biped change colours");
    let pd = def.child("initial_permutations").expect("initial colours");
    let mut channels = Vec::new();
    for channel in block(root, "change_colors")? {
        let choices = block(channel, "initial_permutations")?;
        // The Halo 2 chooser builds a 32-bit mask of eligible rows. Retail
        // campaign bipeds have static choices and no colour functions.
        let functions = block(channel, "functions")?;
        if choices.len() > 32 || !functions.is_empty() {
            return Err(crate::Error::Unsupported(format!(
                "actor colour channel {} has {} choices and {} functions",
                channels.len(), choices.len(), functions.len()
            )));
        }
        let mut rows = Vec::with_capacity(choices.len());
        for choice in choices {
            let mut row = defs::default_record(pd);
            set(&mut row, "variant_name", Val::text(&name(choice, "variant_name", names)?))?;
            set(&mut row, "weight", Val::Float(weight(choice, "weight")?))?;
            for field in ["color_lower_bound", "color_upper_bound"] {
                let rgb = floats::<3>(choice, field)?;
                if !rgb.iter().all(|v| v.is_finite()) {
                    return Err(invalid(format!("non-finite actor {field}")));
                }
                set(&mut row, field, Val::floats(&rgb))?;
            }
            rows.push(row);
        }
        let mut target = defs::default_record(def);
        set(&mut target, "initial_permutations", Val::Block(rows))?;
        channels.push(target);
    }
    Ok(ActorColours {
        default_variant: name(root, "default_model_variant", names)?,
        channels,
    })
}

// -1 with a name is meaningful too. Dervish's two unused variants name a
// permutation absent from this cache. Preserve the unresolved index.
fn choice(
    row: &Struct,
    region: &model::Region,
    names: Names<'_>,
    variant: &str,
    losses: &mut Vec<String>,
) -> Result<(String, u8)> {
    let permutation = name(row, "permutation_name", names)?;
    let index = int(row, "runtime_model_permutation_index")?;
    if index == -1 {
        if !permutation.is_empty() {
            losses.push(format!("variant {variant}: region {} has unresolved permutation {permutation} (source index -1)",region.name));
        }
    } else if index < 0
        || region
            .permutations
            .get(index as usize)
            .is_none_or(|p| p.name != permutation)
    {
        return Err(invalid(format!(
            "variant {variant}: region {} permutation {permutation:?} disagrees with index {index}",
            region.name
        )));
    }
    Ok((permutation, index as u8))
}

fn permutations(
    row: &Struct,
    region: &model::Region,
    names: Names<'_>,
    variant: &str,
    losses: &mut Vec<String>,
) -> Result<Vec<Record>> {
    let def = Defs::builtin()
        .group(FourCC(*b"hlmt"))
        .expect("Halo 2 model definition");
    let pd = def
        .child("variants.regions.permutations")
        .expect("variant permutations");
    let sd = pd.child("states").expect("permutation states");
    let mut out = Vec::new();
    for p in block(row, "permutations")? {
        let (text, index) = choice(p, region, names, variant, losses)?;
        let flags = int(p, "flags")? as u8;
        // The Sierra and Halo 2 actor tables both use 0 or 2 here.
        if flags & !2 != 0 {
            return Err(invalid(format!(
                "variant {variant}: unsupported permutation flags {flags:#x}"
            )));
        }
        let mut r = defs::default_record(pd);
        set(&mut r, "permutation", Val::text(&text))?;
        set(&mut r, "@0x4", Val::Bytes(vec![index, flags, 0, 0]))?;
        set(&mut r, "probability", Val::Float(weight(p, "probability")?))?;
        let mut states = Vec::new();
        for s in block(p, "states")? {
            let (text, index) = choice(s, region, names, variant, losses)?;
            let state = int(s, "state")? as u16;
            let flags = int(s, "property_flags")? as u8;
            if flags & !crate::vehicles::STATE_FLAGS_KEPT != 0 || state > 4 {
                return Err(crate::Error::Unsupported(format!(
                    "variant {variant}: unsupported state {state}, flags {flags:#x}"
                )));
            }
            let effect = s
                .tag_ref("looping_effect")
                .ok_or_else(|| invalid("missing actor state effect field"))?;
            if !effect.datum.is_none() {
                losses.push(format!(
                    "variant {variant}: state {state} looping effect {:?} omitted",
                    effect.datum
                ));
            }
            let mut t = defs::default_record(sd);
            let [lo, hi] = state.to_le_bytes();
            set(&mut t, "permutation_name", Val::text(&text))?;
            set(&mut t, "@0x4", Val::Bytes(vec![index, flags, lo, hi]))?;
            set(
                &mut t,
                "looping_effect_marker_name",
                Val::text(&name(s, "looping_effect_marker_name", names)?),
            )?;
            set(
                &mut t,
                "@0x14",
                Val::Bytes(weight(s, "initial_probability")?.to_le_bytes().to_vec()),
            )?;
            states.push(t);
        }
        set(&mut r, "states", Val::Block(states))?;
        out.push(r);
    }
    Ok(out)
}

fn records(
    root: &Struct,
    render: &model::Model,
    names: Names<'_>,
) -> Result<(Vec<Record>, Vec<String>)> {
    let rows = block(root, "variants")?;
    let groups = block(root, "instance_groups")?;
    let mut variants = Vec::with_capacity(rows.len());
    let mut losses = Vec::new();
    for row in rows {
        let variant = name(row, "name", names)?;
        if variant.is_empty() {
            return Err(invalid(format!("unnamed actor variant at {}", variants.len())));
        }
        // mode omits instanced meshes. The ordinary geometry, variant
        // order and region maps still apply to the Brute underneath.
        let group = int(row, "instance_group_index")?;
        if group != -1 {
            let instance = groups.get(group as usize).ok_or_else(|| {
                invalid(format!("variant {variant}: invalid instance group {group}"))
            })?;
            let label = name(instance, "name", names)?;
            losses.push(format!(
                "variant {variant}: instance group {group} ({label}) omitted with instanced meshes"
            ));
        }
        let mut regions = Vec::new();
        let mut inverse = [-1i64; VARIANT_REGIONS];
        for (slot, r) in block(row, "regions")?.iter().enumerate() {
            let index = int(r, "runtime_model_region_index")? as usize;
            let region = name(r, "region_name", names)?;
            if index >= VARIANT_REGIONS
                || inverse[index] != -1
                || render.regions.get(index).is_none_or(|g| g.name != region)
                || int(r, "parent_variant_index")? != -1
                || int(r, "sort_order")? != 0
            {
                return Err(invalid(format!(
                    "variant {variant}: invalid or unsupported region {region} at {index}"
                )));
            }
            inverse[index] = slot as i64;
            regions.push((index, Vec::new()));
        }
        for (i, slot) in inverse.into_iter().enumerate() {
            if int(row, &format!("runtime_model_region_{i}_index"))? != slot {
                return Err(invalid(format!(
                    "variant {variant}: inconsistent region map at {i}"
                )));
            }
        }
        for o in block(row, "objects")? {
            let object = o
                .tag_ref("child_object")
                .ok_or_else(|| invalid("missing actor child_object field"))?;
            losses.push(format!(
                "variant {variant}: child {:?} at marker {} omitted",
                object.datum,
                name(o, "parent_marker", names)?
            ));
        }
        variants.push(HlmtVariant {
            name: variant,
            regions,
            objects: Vec::new(),
            states: Vec::new(),
        });
    }
    // Share the H2 writer for model names, region links and the reverse map.
    // Fill signed permutation slots explicitly, including null choices and states.
    let mut out = hlmt_variants(render, &variants)?;
    for ((v, source), record) in variants.iter().zip(rows).zip(&mut out) {
        let Some(Val::Block(regions)) = record.get_mut("regions") else {
            return Err(invalid("missing actor variant regions"));
        };
        for ((r, (index, _)), dest) in block(source, "regions")?
            .iter()
            .zip(&v.regions)
            .zip(regions)
        {
            let flags = int(r, "runtime_flags")? as u8;
            if flags & !1 != 0 {
                return Err(invalid(format!(
                    "variant {}: unsupported region flags {flags:#x}",
                    v.name
                )));
            }
            set(dest, "@0x5", Val::Bytes(vec![flags]))?;
            let choices = permutations(r, &render.regions[*index], names, &v.name, &mut losses)?;
            set(dest, "permutations", Val::Block(choices))?;
        }
    }
    Ok((out, losses))
}

#[cfg(test)]
#[path = "actor_variants_tests.rs"]
mod tests;
