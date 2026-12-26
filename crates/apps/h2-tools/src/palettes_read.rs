//! What the disc's maps say of everything they can place, as the palettes
//! are handed it (`level_palettes::Evidence`,
//! docs/apps/studio/level-palettes.md): each placeable tag's own fields, its
//! model's materials and extents, and the tags it names. And the loose rocks
//! and plants in a level's own geometry.
use std::collections::BTreeSet;
use std::io::{Read, Seek};

use anyhow::{Context as _, Result};
use editor_core::MapSource;
use level_palettes::loose::Stands;
use level_palettes::{Evidence, Kind, Loose, Need, Team, loose};
use map::{FourCC, Map, TagId};
use structure_pack::recipe::LevelRow;
use tags::object::{Context, Metadata, ResolvedModel};
use tags::wire::TagReference;

use super::building_read::{self, Placements};

/// `scen +0xbe`: bit 0, the scenery is simulated.
const SCENERY_FLAGS: u32 = 0xbe;
/// `crea +0xbc`: bit 1, an infection form. `+0xc0`: its side.
const CREATURE_FLAGS: u32 = 0xbc;
const INFECTION: u32 = 1 << 1;
const CREATURE_TEAM: u32 = 0xc0;
const TEAM_FLOOD: u16 = 4;
const TEAM_SENTINEL: u16 = 5;
/// `mode +0x14`: the compression block, one of `0x38` bytes, which starts
/// with the least and most of x, y and z over the whole model.
const COMPRESSION: u32 = 0x14;
/// `DECR +0`: the shaders its variants draw with, a tag reference each.
const DECORATOR_SHADER: u32 = 8;

/// A map's placeable tags, and those that did not decode with why.
pub(super) struct Tags {
    pub evidence: Vec<Evidence>,
    pub failed: Vec<String>,
}

pub(super) fn tags(source: &MapSource, name: &str) -> Result<Tags> {
    let mut map = source.open_map(name)?;
    let ctx = Context::read(&mut map).with_context(|| format!("{name}: its tags"))?;
    let mut placeable: Vec<(TagId, Kind, String)> = ctx
        .catalog
        .tags
        .values()
        .filter_map(|t| Some((t.id, Kind::of_group(&code(t.group))?, t.name.clone()?)))
        .collect();
    placeable.sort_by_key(|(id, _, _)| id.0);
    let mut out = Tags {
        evidence: Vec::new(),
        failed: Vec::new(),
    };
    for (id, kind, path) in placeable {
        match one(&mut map, &ctx, name, id, kind, &path) {
            Ok(e) => out.evidence.push(e),
            Err(e) => out.failed.push(format!("{name}: {path}: {e:#}")),
        }
    }
    Ok(out)
}

/// The loose rocks and plants of a level's own geometry, and how many
/// sections of it did not decode.
pub(super) fn level(source: &MapSource, row: &LevelRow) -> Result<(Vec<Loose>, usize)> {
    let read = building_read::level(source, &row.name, Placements::First)?;
    let words = row.words();
    let mut out = Vec::new();
    for (structure, objects) in read.structures.iter().zip(&read.objects) {
        let stands: Vec<Stands> = objects
            .iter()
            .map(|o| Stands {
                times: o.times,
                first: o.first,
                collision: o.collision,
            })
            .collect();
        out.extend(loose(structure, &stands, &words));
    }
    Ok((out, read.failed))
}

fn one<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    name: &str,
    id: TagId,
    kind: Kind,
    path: &str,
) -> Result<Evidence> {
    let tag = ctx.catalog.root_tag(id)?;
    let (address, _) = tag.location.context("no data")?;
    let mut e = Evidence::new(kind, &code(tag.group), path, name);
    let mut needs = BTreeSet::new();

    if kind == Kind::Decorator {
        let shaders = block(&ctx.meta, address, DECORATOR_SHADER)?;
        let ids = shaders.chunks_exact(8).map(|r| TagId(u32_at(r, 4)));
        let ids: Vec<TagId> = ids.collect();
        e.materials = names(ctx, &ids);
        needs.extend(ids.iter().filter_map(|id| need(ctx, *id)));
        e.needs = needs.into_iter().collect();
        return Ok(e);
    }

    let object = ctx.resolve_object(id)?;
    let header = &object.header;
    e.radius = header.bounding_radius;
    for a in &header.attachments {
        if a.kind.id != TagId::NULL {
            e.attachments.push(code(a.kind.group));
        }
    }
    let named = header.attachments.iter().map(|a| a.kind);
    let named = named.chain(header.widgets.iter().copied());
    let named = named.chain([header.creation_effect, header.model]);
    needs.extend(named.filter_map(|r: TagReference| need(ctx, r.id)));

    if let Some(model) = &object.model {
        e.collision = model.collision_model.is_some();
        e.physics = model.physics_model.is_some();
        e.animation = model.animation.is_some();
        let parts = [
            &model.render_model,
            &model.collision_model,
            &model.physics_model,
            &model.animation,
        ];
        needs.extend(parts.into_iter().flatten().filter_map(|l| need(ctx, l.id)));
        for child in carried(model) {
            if let Some(child) = need(ctx, child) {
                e.carries.push(child.path.clone());
                needs.insert(child);
            }
        }
        if let Some(render) = &model.render_model {
            e.model = true;
            let shaders = tags::model::material_shaders(map, render.id, Some(&ctx.meta))?;
            e.materials = names(ctx, &shaders);
            e.extents = extents(ctx, render.id)?;
        }
    }

    match kind {
        Kind::Scenery => {
            let flags = u16_at(ctx.meta.slice(address + SCENERY_FLAGS, 2)?, 0);
            e.simulated = flags & 1 != 0;
        }
        Kind::Creature => {
            let flags = u32_at(ctx.meta.slice(address + CREATURE_FLAGS, 4)?, 0);
            let side = u16_at(ctx.meta.slice(address + CREATURE_TEAM, 2)?, 0);
            e.team = Some(team(flags, side));
        }
        _ => {}
    }
    e.needs = needs.into_iter().collect();
    Ok(e)
}

fn team(flags: u32, side: u16) -> Team {
    match side {
        _ if flags & INFECTION != 0 => Team::Flood,
        TEAM_FLOOD => Team::Flood,
        TEAM_SENTINEL => Team::Sentinel,
        _ => Team::Other,
    }
}

/// The objects any of a model's variants carry.
fn carried(model: &ResolvedModel) -> BTreeSet<TagId> {
    let variants = model.tag.layers.iter().flat_map(|l| l.elements("variants"));
    variants
        .flat_map(|v| v.elements("objects"))
        .filter_map(|o| o.tag_ref("object"))
        .map(|r| r.id)
        .filter(|id| *id != TagId::NULL)
        .collect()
}

/// A render model's extents. `None` when it has no compression record or
/// nothing in it.
fn extents(ctx: &Context, id: TagId) -> Result<Option<[f32; 3]>> {
    let Some((address, _)) = ctx.catalog.root_tag(id)?.location else {
        return Ok(None);
    };
    Ok(spans(block(&ctx.meta, address + COMPRESSION, 0x38)?))
}

fn spans(compression: &[u8]) -> Option<[f32; 3]> {
    let at = |i: usize| {
        let b = compression.get(i * 4..i * 4 + 4)?;
        Some(f32::from_le_bytes(b.try_into().ok()?))
    };
    let mut out = [0.0; 3];
    for (axis, out) in out.iter_mut().enumerate() {
        *out = at(axis * 2 + 1)? - at(axis * 2)?;
    }
    let sound = out.iter().all(|s| s.is_finite() && *s >= 0.0);
    (sound && out.iter().any(|s| *s > 0.0)).then_some(out)
}

/// The elements of the block whose count and address are at `at`.
fn block(meta: &Metadata, at: u32, size: u32) -> tags::Result<&[u8]> {
    let head = meta.slice(at, 8)?;
    let (count, address) = (u32_at(head, 0), u32_at(head, 4));
    if count == 0 {
        return Ok(&[]);
    }
    meta.slice(address, u64::from(count) * u64::from(size))
}

/// The shaders' tag paths, each once, in order.
fn names(ctx: &Context, shaders: &[TagId]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in shaders {
        if let Some(name) = ctx.catalog.get(*id).and_then(|t| t.name.clone())
            && !out.contains(&name)
        {
            out.push(name);
        }
    }
    out
}

fn need(ctx: &Context, id: TagId) -> Option<Need> {
    let tag = ctx.catalog.get(id)?;
    Some(Need {
        group: code(tag.group),
        path: tag.name.clone()?,
    })
}

/// A tag group's four letters.
fn code(group: FourCC) -> String {
    String::from_utf8_lossy(&group.0).trim_end().to_string()
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floats(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn a_models_extents_are_its_compression_bounds() {
        let bytes = floats(&[-1.0, 2.0, 0.0, 0.5, -0.25, 0.75, 9.0, 9.0]);
        assert_eq!(spans(&bytes), Some([3.0, 0.5, 1.0]));
        // No record, no size, and bounds the wrong way round.
        assert_eq!(spans(&[]), None);
        assert_eq!(spans(&floats(&[1.0; 6])), None);
        assert_eq!(spans(&floats(&[2.0, 1.0, 0.0, 1.0, 0.0, 1.0])), None);
    }

    #[test]
    fn a_block_is_read_from_its_count_and_address() {
        let mut bytes = Vec::new();
        for word in [2u32, 0x1010, 0, 0, 7, 8] {
            bytes.extend(word.to_le_bytes());
        }
        let meta = Metadata::new(0x1000, bytes);
        let found = block(&meta, 0x1000, 4).expect("in bounds");
        assert_eq!((u32_at(found, 0), u32_at(found, 4)), (7, 8));
        assert!(block(&meta, 0x1008, 4).expect("empty").is_empty());
        assert!(block(&meta, 0x1000, 8).is_err());
    }

    #[test]
    fn an_infection_form_is_the_floods_whatever_its_side() {
        assert_eq!(team(INFECTION, 0), Team::Flood);
        assert_eq!(team(0, TEAM_FLOOD), Team::Flood);
        assert_eq!(team(0, TEAM_SENTINEL), Team::Sentinel);
        assert_eq!(team(0, 3), Team::Other);
    }
}
