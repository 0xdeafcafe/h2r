//! Campaign AI characters as Halo 2 `char` tags.
//! See docs/games/h3/bipeds.md, "Campaign characters".

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h3_map::tag::{Struct, Value};
use h3_map::{FourCc, H3Map, TagId};
use map::FourCC;
use tags::defs::{self, Defs, Record, StructDef, Target, Val};
use tags::repo::{Body, LooseTag, Region, TagFormat, TagKey};

use crate::structure::{block, int, key};
use crate::vehicles::{H3_VARIANT, H3_VARIANTS, be32, block_bytes};
use crate::{Result, invalid};

#[cfg(test)]
mod tests;

const CHAR: FourCC = FourCC(*b"char");
const BIPD: FourCC = FourCC(*b"bipd");
const CREA: FourCC = FourCC(*b"crea");
const VEHI: FourCC = FourCC(*b"vehi");
const GENERIC: &str = r"ai\generic";
const MARINE: &str = r"objects\characters\marine\ai\marine";
const MARINE_PILOT: &str = r"objects\characters\marine\ai\marine_pilot";
const MARINE_FEMALE: &str = r"objects\characters\marine\ai\marine_female";
const MARINE_SGT: &str = r"objects\characters\marine\ai\marine_sgt";
const JACKAL: &str = r"objects\characters\jackal\ai\jackal";
const JACKAL_SNIPER: &str = r"objects\characters\jackal\ai\jackal_sniper";
const CAMP_CAPTAIN: &str = r"objects\characters\brute\ai\brute_captain_no_grenade";
const JACKAL_MAJOR: &str = r"objects\characters\jackal\ai\jackal_major";
const CARRIER: &str = r"objects\characters\floodcarrier\ai\flood_carrier";
const INFECTION: &str = r"objects\characters\flood_infection\ai\flood_infection";
const ELITE: &str = r"objects\characters\elite\ai\elite";
const MAJOR: &str = r"objects\characters\elite\ai\elite_major";
const DERVISH: &str = r"objects\characters\dervish\ai\dervish";
const FLOOD_BASE: &str = r"objects\characters\floodcombat_base\ai\floodcombat_base";
const FLOOD_HUMAN: &str = r"objects\characters\floodcombat_human\ai\flood_combat_human";
const FLOOD_BRUTE: &str = r"objects\characters\floodcombat_brute\ai\floodcombat_brute";
const H2_FLOOD_ELITE: &str = r"objects\characters\floodcombat_elite\ai\floodcombat_elite";
const FLOOD_SHIELDED: &str = r"objects\characters\floodcombat_elite\ai\floodcombat_elite_shielded";
const PURE_BASE: &str = r"objects\characters\flood_pureforms\ai\flood_pureform";
const STALKER: &str = r"objects\characters\flood_stalker\ai\flood_pureform_stalker";
const JOHNSON: &str = r"objects\characters\marine\ai\marine_johnson";
const JOHNSON_BOSS: &str = r"objects\characters\marine\ai\marine_johnson_boss";
const MONITOR_COMBAT: &str = r"objects\characters\monitor\ai\monitor_combat";
const MONITOR: &str = r"objects\characters\monitor\ai\monitor";
const GRUNT: &str = r"objects\characters\grunt\ai\grunt";
const GRUNT_MAJOR: &str = r"objects\characters\grunt\ai\grunt_major";
const GRUNT_ULTRA: &str = r"objects\characters\grunt\ai\grunt_ultra";
const HEAVY: &str = r"objects\characters\grunt\ai\grunt_heavy";
const BRUTE: &str = r"objects\characters\brute\ai\brute";
const BRUTE_MAJOR: &str = r"objects\characters\brute\ai\brute_major";
const BRUTE_ULTRA: &str = r"objects\characters\brute\ai\brute_ultra";
const CAPTAIN: &str = r"objects\characters\brute\ai\brute_captain";
const CAPTAIN_MAJOR: &str = r"objects\characters\brute\ai\brute_captain_major";
const CAPTAIN_ULTRA: &str = r"objects\characters\brute\ai\brute_captain_ultra";
const NO_GRENADE: &str = r"objects\characters\brute\ai\brute_captain_major_no_grenade";

/// A character, its parent and the one it is promoted to.
type Role<'a> = (&'a str, Option<&'a str>, Option<&'a str>);

/// The opening's five palette keys, their ancestors and the promotion
/// named by the Elite. The promotion points back to its parent, so this
/// closure cannot be ordered as a tree. Check both directions on disc.
const ROLES: &[Role<'static>] = &[
    (GENERIC, None, None),
    (MARINE, Some(GENERIC), None),
    (MARINE_FEMALE, Some(MARINE), None),
    (MARINE_SGT, Some(MARINE), None),
    (JOHNSON, Some(MARINE), None),
    (ELITE, Some(GENERIC), Some(MAJOR)),
    (MAJOR, Some(ELITE), None),
    (DERVISH, Some(ELITE), None),
];

/// Character palette 3, 4 and 11 and the transitive parent and promotion
/// edges from those three roots. The captain and ordinary Brute promotion
/// chains are distinct even though both use the same unit.
const JUNGLE_ROLES: &[Role<'static>] = &[
    (GENERIC, None, None),
    (GRUNT, Some(GENERIC), Some(GRUNT_MAJOR)),
    (GRUNT_MAJOR, Some(GRUNT), Some(GRUNT_ULTRA)),
    (GRUNT_ULTRA, Some(GRUNT_MAJOR), None),
    (HEAVY, Some(GRUNT_MAJOR), None),
    (BRUTE, Some(GENERIC), Some(BRUTE_MAJOR)),
    (BRUTE_MAJOR, Some(BRUTE), Some(BRUTE_ULTRA)),
    (BRUTE_ULTRA, Some(BRUTE_MAJOR), None),
    (CAPTAIN, Some(BRUTE), Some(CAPTAIN_MAJOR)),
    (CAPTAIN_MAJOR, Some(CAPTAIN), Some(CAPTAIN_ULTRA)),
    (CAPTAIN_ULTRA, Some(CAPTAIN_MAJOR), None),
    (NO_GRENADE, Some(CAPTAIN_MAJOR), None),
];

/// Workertown squads 0, 53 and 54. The two combat forms inherit their
/// actor type and vitality from an abstract parent with no unit of its own.
const WORKERTOWN_ROLES: &[Role<'static>] = &[
    (GENERIC, None, None),
    (MARINE, Some(GENERIC), None),
    (ELITE, Some(GENERIC), Some(MAJOR)),
    (MAJOR, Some(ELITE), None),
    (DERVISH, Some(ELITE), None),
    (FLOOD_BASE, Some(GENERIC), None),
    (FLOOD_HUMAN, Some(FLOOD_BASE), None),
    (FLOOD_BRUTE, Some(FLOOD_BASE), None),
];

const CONTROL_ROOM_ROLES: &[Role<'static>] = &[
    (GENERIC, None, None),
    (MARINE, Some(GENERIC), None),
    (JOHNSON, Some(MARINE), None),
    (JOHNSON_BOSS, Some(JOHNSON), None),
    (MONITOR, Some(GENERIC), None),
    (MONITOR_COMBAT, Some(MONITOR), None),
    (ELITE, Some(GENERIC), Some(MAJOR)),
    (MAJOR, Some(ELITE), None),
    (DERVISH, Some(ELITE), None),
];

const SUMMIT_ROLES: &[Role<'static>] = &[
    (GENERIC, None, None),
    (FLOOD_BASE, Some(GENERIC), None),
    (FLOOD_HUMAN, Some(FLOOD_BASE), None),
    (H2_FLOOD_ELITE, Some(FLOOD_BASE), Some(FLOOD_SHIELDED)),
    (FLOOD_SHIELDED, Some(H2_FLOOD_ELITE), None),
    (FLOOD_BRUTE, Some(FLOOD_BASE), None),
    (PURE_BASE, Some(GENERIC), None),
    (STALKER, Some(PURE_BASE), None),
];

const WORKERTOWN_MARINES: &[Role<'static>] = &[
    (GENERIC, None, None),
    (MARINE, Some(GENERIC), None),
    (MARINE_SGT, Some(MARINE), None),
    (MARINE_FEMALE, Some(MARINE), None),
];

const WORKERTOWN_SWARM: &[Role<'static>] = &[(GENERIC, None, None), (INFECTION, Some(GENERIC), None)];

/// The complete character closure, ready for the store. This does not
/// create actors or select any squad placement.
#[derive(Debug)]
pub struct Characters {
    pub tags: Vec<LooseTag>,
    pub losses: Vec<(TagKey, String)>,
}

/// Resolve the reference's encoded group, the index entry (including
/// salt), and the path. A null reference stays distinct from a bad datum.
fn reference<'a, R: Read + Seek>(
    map: &'a H3Map<R>,
    row: &Struct,
    field: &str,
    group: &str,
) -> Result<Option<(TagId, &'a str)>> {
    let r = row
        .tag_ref(field)
        .ok_or_else(|| invalid(format!("missing {field} reference")))?;
    if r.datum.is_none() {
        return Ok(None);
    }
    if Some(r.group) != FourCc::new(group) || map.tag_group(r.datum).ok() != Some(r.group) {
        return Err(invalid(format!("{field} {:?} is not a valid {group}", r.datum)));
    }
    let path = map
        .tag_name(r.datum)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| invalid(format!("unnamed {field} {:?}", r.datum)))?;
    Ok(Some((r.datum, path)))
}

fn set(row: &mut Record, field: &str, value: Val) -> Result<()> {
    row.set(field, value).map_err(|e| invalid(format!("char {field}: {e}")))
}

fn link(root: &mut Record, field: &str, target: Option<TagKey>) -> Result<()> {
    let value = match target {
        Some(k) => Val::Ref {
            group: k.group.as_u32(),
            target: Target::Key(k),
        },
        None => Val::Ref {
            group: u32::MAX,
            target: Target::Null,
        },
    };
    set(root, field, value)
}

fn model_names<R: Read + Seek>(map: &mut H3Map<R>, unit: TagId) -> Result<Vec<u32>> {
    let bytes = map.read_tag(unit)?;
    let model = crate::objects::reference(&bytes, 0x34, "hlmt", "character unit")?
        .ok_or_else(|| invalid("character unit has no model"))?;
    if map.tag_group(model).ok() != FourCc::new("hlmt") {
        return Err(invalid(format!("invalid character model {model:?}")));
    }
    let bytes = map.read_tag(model)?;
    Ok(block_bytes(map, &bytes, H3_VARIANTS, H3_VARIANT)?
        .iter()
        .map(|v| be32(v, 0))
        .collect())
}

fn variants<R: Read + Seek>(
    map: &H3Map<R>,
    src: &Struct,
    model: Option<&[u32]>,
    def: &StructDef,
    lost: &mut Vec<String>,
) -> Result<Vec<Record>> {
    let text = |sid| {
        map.string_id(sid)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid(format!("unknown character string ID {sid:#x}")))
    };
    let mut result = Vec::new();
    for v in block(src, "variants")? {
        let sid = int(v, "name")? as u32;
        let name = text(sid)?;
        let index = int(v, "variant_index")?;
        // The unitless Flood parent names a default variant without a
        // model slot. Concrete units must still name their exact hlmt row.
        match model {
            Some(_) if index == -1 => {
                lost.push(format!("variant {name} is not one of the model's: left out"));
                continue;
            }
            None if index == -1 => {}
            Some(names) if names.get(index as usize) == Some(&sid) => {}
            _ => return Err(invalid(format!("variant {name} does not match hlmt index {index}"))),
        }
        let mut row = defs::default_record(def);
        set(&mut row, "variant_name", Val::text(name))?;
        set(&mut row, "variant_index", Val::Int(index))?;
        let voices = block(v, "voices")?;
        if let [voice] = voices {
            let designator = int(voice, "designator")? as u32;
            if designator != 0 {
                set(&mut row, "variant_designator", Val::text(text(designator)?))?;
            }
        } else if voices.len() > 1 {
            lost.push(format!(
                "{name}: {} voices cannot share one H2 designator",
                voices.len()
            ));
        }
        result.push(row);
    }
    Ok(result)
}

// Each row is rebuilt from the source, including empty blocks that inherit
// the parent's properties. Only identically named numeric fields in the
// two schemas correspond. In particular H3 scariness moved from +8 to +14.
fn properties(
    role: &str,
    src: &Struct,
    def: &StructDef,
    field: &str,
    template: Option<&Val>,
    lost: &mut Vec<String>,
) -> Result<Vec<Record>> {
    let mut rows = Vec::new();
    for (index, source) in block(src, field)?.iter().enumerate() {
        // Keep the three Halo 2 perception timings and opaque fields
        // where the exact template has this difficulty row.
        let mut row = match template {
            Some(Val::Block(r)) => r.get(index).cloned(),
            _ => None,
        }
        .unwrap_or_else(|| defs::default_record(def));
        for f in &def.fields {
            if matches!(f.kind, defs::Kind::Unknown { .. } | defs::Kind::Pad { .. }) {
                continue;
            }
            let name = f.name.as_str();
            // H3 has one perception_time, not independently authored times
            // for the three H2 states. The surprise distance still maps by name.
            if field == "perception" && matches!(
                name, "combat_perception_time" | "guard_perception_time" | "non_combat_perception_time"
            ) {
                continue;
            }
            let value = match source.get(name) {
                Some(Value::Int(n)) if name == "flags" => {
                    // H2 names only the first four general bits. In
                    // particular H3's hero and resurrection bits do not
                    // establish an H2 behaviour at the same bit positions.
                    let kept = if field == "general" { *n & 0xf } else { 0 };
                    if *n != kept {
                        lost.push(format!("{field} flags {:#x} have no verified H2 mapping", *n & !kept));
                    }
                    Val::Int(kept)
                }
                // The Stalker, the ranged form and the tank.
                Some(Value::Int(20..=22)) if field == "general" && name == "actor_type" => {
                    lost.push("H2 has no Pure Form actor class. It uses the Pure Form parent’s Flood class without transformations.".into());
                    Val::Int(9)
                }
                Some(Value::Int(n)) if name == "actor_type" && (0..=19).contains(n) => Val::Int(*n),
                Some(Value::Float(x)) if x.is_finite() => Val::Float(*x),
                Some(Value::Floats(xs)) if xs.iter().all(|x| x.is_finite()) => Val::floats(xs),
                _ => return Err(invalid(format!("missing or invalid {field}.{name}"))),
            };
            set(&mut row, name, value)?;
        }
        rows.push(row);
    }
    Ok(rows)
}

/// The Halo 2 vehicle driven most like one it has no row for.
fn driven_like(vehicle: &str) -> &str {
    match vehicle {
        "brute_chopper" => "ghost",
        "mongoose" | "mauler" => "warthog",
        "hornet" => "banshee",
        own => own,
    }
}

/// Puts the numbers of Halo 3's row in Halo 2's, by name.
fn drive_by(row: &mut Record, source: &Struct, def: &StructDef) -> Result<()> {
    for f in &def.fields {
        let field = f.name.as_str();
        if matches!(f.kind, defs::Kind::Unknown { .. } | defs::Kind::Pad { .. }) || matches!(field, "unit" | "style") {
            continue;
        }
        let value = match source.get(field) {
            // The rest of the flags are Halo 3's own.
            Some(Value::Int(n)) if field == "vehicle_flags" => Val::Flags(*n as u32 & 1),
            Some(Value::Int(n)) if (0..=6).contains(n) => Val::Enum(*n as u32),
            Some(Value::Float(x)) if x.is_finite() => Val::Float(*x),
            Some(Value::Floats(xs)) if xs.iter().all(|x| x.is_finite()) => Val::floats(xs),
            _ => return Err(invalid(format!("missing or invalid vehicles.{field}"))),
        };
        set(row, field, value)?;
    }
    Ok(())
}

/// How each vehicle is driven: the source's rows, by name, each over the
/// template's row for the vehicle most like it, whose style it keeps. An
/// actor drives no vehicle that has no row, so a vehicle the map has not
/// brought is left out.
fn driving<R: Read + Seek>(
    map: &H3Map<R>,
    prefix: &str,
    src: &Struct,
    def: &StructDef,
    template: Option<&Val>,
    units: &BTreeSet<TagKey>,
    lost: &mut Vec<String>,
) -> Result<Vec<Record>> {
    let leaf = |path: &str| path.rsplit('\\').next().unwrap_or(path).to_owned();
    let known: Vec<_> = match template {
        Some(Val::Block(rows)) => rows.iter().filter_map(|row| match row.at("unit") {
            Some(Val::Ref { target: Target::Key(k), .. }) => Some((leaf(&k.path), row)),
            _ => None,
        }).collect(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for source in block(src, "vehicles")? {
        // A row for a vehicle that is not on this map names nothing.
        let Ok(Some((_, path))) = reference(map, source, "unit", "vehi") else { continue };
        let unit = key(prefix, VEHI, path);
        if !units.contains(&unit) {
            lost.push(format!("nobody drives {path}: it is not converted"));
            continue;
        }
        let name = leaf(&unit.path);
        let like = known.iter().find(|(own, _)| *own == driven_like(&name));
        let mut row = like.map_or_else(|| defs::default_record(def), |(_, row)| (*row).clone());
        drive_by(&mut row, source, def)?;
        link(&mut row, "unit", Some(unit))?;
        out.push(row);
    }
    Ok(out)
}

fn template(k: &TagKey, tag: &LooseTag, def: &StructDef) -> Result<Record> {
    if &tag.key != k
        || !matches!(&tag.body, Body::Tree(t) if t.format == TagFormat::Halo2 && t.region == Region::Metadata)
    {
        return Err(invalid(format!(
            "expected the exported Halo 2 template {k}, got {}",
            tag.key
        )));
    }
    defs::decode(def, tag).map_err(|e| invalid(format!("{k}: {e}")))
}

fn convert<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    src: &Struct,
    mut root: Record,
    (path, parent, major): Role<'_>,
    lost: &mut Vec<String>,
) -> Result<Record> {
    let def = Defs::builtin().group(CHAR).expect("H2 char");
    for (field, expected) in [("parent", parent), ("major", major)] {
        let target = reference(map, src, field, "char")?.map(|(_, name)| name);
        if target != expected {
            return Err(invalid(format!("{field} {target:?}, expected {expected:?}")));
        }
        link(&mut root, field, target.map(|path| key(prefix, CHAR, path)))?;
    }
    let creature = reference(map, src, "creature", "crea")?;
    let unit = reference(map, src, "unit", "bipd")?;
    let required = |group, name: &str| {
        let k = key(prefix, group, name);
        if !units.contains(&k) {
            return Err(invalid(format!("missing converted unit {k}")));
        }
        Ok(k)
    };
    // Replace both template references. The abstract Flood parent has
    // neither, and infection swarms use a creature.
    let (biped, creature, model) = match (path, unit, creature) {
        (GENERIC | FLOOD_BASE | PURE_BASE, None, None) => (None, None, None),
        (INFECTION, None, Some((_, name))) => (None, Some(required(CREA, name)?), None),
        (GENERIC | FLOOD_BASE | PURE_BASE | INFECTION, _, _) => return Err(invalid(format!("unexpected unit binding for {path}"))),
        (_, Some((id, name)), None) => (Some(required(BIPD, name)?), None, Some(model_names(map, id)?)),
        _ => return Err(invalid(format!("expected a biped for {path}"))),
    };
    link(&mut root, "unit", biped)?;
    link(&mut root, "creature", creature)?;
    let style = match reference(map, src, "style", "styl")? {
        Some((_, path)) => path,
        // The boss overrides Johnson's biped and variant. Its null style
        // inherits through the verified parent, just like its empty vitality.
        None if path == JOHNSON_BOSS && parent == Some(JOHNSON) => {
            let (id, _) = reference(map, src, "parent", "char")?.ok_or_else(|| invalid("no Johnson parent"))?;
            let actor = map.read_typed(id)?;
            reference(map, &actor.root, "style", "styl")?.ok_or_else(|| invalid("no Johnson style"))?.1
        }
        // It has its parent's, as every property it leaves out.
        None if parent.is_some() => "",
        None => return Err(invalid("no source style")),
    };
    let Some(Val::Ref {
        target: Target::Key(h2_style),
        ..
    }) = root.at("style")
    else {
        return Err(invalid("no H2 template style"));
    };
    if h2_style.group != FourCC(*b"styl") {
        return Err(invalid(format!("invalid template style {h2_style}")));
    }
    if !style.is_empty() && h2_style.path != style {
        lost.push(format!("H3 style {style} uses the H2 template's {h2_style}"));
    }
    set(&mut root, "flags", Val::Int(int(src, "flags")?))?;
    let variants = variants(map, src, model.as_deref(), def.child("variants").expect("H2 variants"), lost)?;
    set(&mut root, "variants", Val::Block(variants))?;
    for field in ["general", "vitality", "placement", "perception", "look", "ready"] {
        let rows = properties(path, src, def.child(field).expect("H2 property"), field, root.at(field), lost)?;
        set(&mut root, field, Val::Block(rows))?;
    }
    let vehicles = driving(map, prefix, src, def.child("vehicles").expect("H2 vehicles"), root.at("vehicles"), units, lost)?;
    set(&mut root, "vehicles", Val::Block(vehicles))?;
    for vitality in block(src, "vitality")? {
        if let Some((_, path)) = reference(map, vitality, "resurrect_weapon", "weap")? {
            lost.push(format!("H3 auto-resurrection weapon {path} has no H2 vitality field"));
        }
    }
    lost.push("H2 template supplies AI style, locomotion and combat tables. H3 voice playback, leader settings, default grenade type, perception timing, equipment, activities and metagame data are omitted".into());
    Ok(root)
}

/// Convert the complete Sierra opening set. `units` contains actual
/// converted biped keys. `templates` reads unprefixed H2 tags by exact key.
/// No partial result is returned if any required character is unavailable.
pub fn sierra<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "010_jungle", ROLES)
}

/// Convert Jungle Walk's first Covenant squads independently of the crater.
/// The shared generic character is included so the graph is closed by itself.
pub fn jungle_walk<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "010_jungle", JUNGLE_ROLES)
}

/// The Grunt Camp captain promotes to Jungle Walk's major. Reuse that
/// graph and include Jackal infantry and their separate sniper variant.
pub fn grunt_camp<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    let mut roles = JUNGLE_ROLES.to_vec();
    roles.extend([
        (CAMP_CAPTAIN, Some(CAPTAIN), Some(NO_GRENADE)),
        (JACKAL, Some(GENERIC), Some(JACKAL_MAJOR)),
        (JACKAL_MAJOR, Some(JACKAL), None),
        (JACKAL_SNIPER, Some(JACKAL), None),
    ]);
    export(map, prefix, units, templates, "010_jungle", &roles)
}

/// Resolve the complete first Workertown encounter from Floodgate. The
/// caller supplies its converted units and the exported Halo 2 templates.
pub fn workertown<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "050_floodvoi", WORKERTOWN_ROLES)
}

/// Resolve the sergeant and female Marines, including their shared
/// Marine parent. Both source biped keys must already be exported.
pub fn workertown_reinforcements<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "050_floodvoi", WORKERTOWN_MARINES)
}

/// Resolve the swarm character using the actual exported creature key.
/// A same-named biped cannot satisfy the dependency.
pub fn workertown_infection<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "050_floodvoi", WORKERTOWN_SWARM)
}

/// Room B uses its own carrier, independent of the later lakebed units.
pub fn warehouse_carrier<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "050_floodvoi",
        &[(GENERIC, None, None), (CARRIER, Some(GENERIC), None)])
}

/// The lakebed and summit share a character graph. Resolve every edge in Floodgate.
pub fn lakebed<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "050_floodvoi", SUMMIT_ROLES)
}

/// Export the control room, escape cast and their local role dependencies.
pub fn control_room<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "120_halo", CONTROL_ROOM_ROLES)
}

/// The opening convoy, Factory A infantry and the first lake vehicle crews.
pub fn storm<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    let mut roles: Vec<_> = JUNGLE_ROLES.iter().copied().filter(|r| r.0 != NO_GRENADE).collect();
    roles.extend([
        (JACKAL, Some(GENERIC), Some(JACKAL_MAJOR)),
        (JACKAL_MAJOR, Some(JACKAL), None),
        (MARINE, Some(GENERIC), None),
        (MARINE_FEMALE, Some(MARINE), None),
        (MARINE_SGT, Some(MARINE), None),
    ]);
    export(map, prefix, units, templates, "040_voi", &roles)
}

/// Hangar A pilots use the regular Brute character. The two cargo
/// captains have their own promotion chain on the same biped.
pub fn hangar<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    let mut roles: Vec<_> = JUNGLE_ROLES.iter().copied()
        .filter(|r| !matches!(r.0, NO_GRENADE | HEAVY)).collect();
    roles.extend([(JACKAL, Some(GENERIC), Some(JACKAL_MAJOR)), (JACKAL_MAJOR, Some(JACKAL), None)]);
    export(map, prefix, units, templates, "020_base", &roles)
}

const PHANTOM_PILOT: &str = r"objects\characters\brute\ai\brute_phantom";

/// The Ark's infantry, transport pilot and their parents and promotions.
pub fn ark_bowl<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    let mut roles: Vec<_> = JUNGLE_ROLES.iter().copied().filter(|r| r.0 != NO_GRENADE).collect();
    roles.extend([
        (JACKAL, Some(GENERIC), Some(JACKAL_MAJOR)),
        (JACKAL_MAJOR, Some(JACKAL), None),
        (JACKAL_SNIPER, Some(JACKAL), None),
        (PHANTOM_PILOT, Some(BRUTE), None),
    ]);
    // A missing Hunter model must not remove the previously linked infantry.
    if units.contains(&key(prefix, BIPD, super::HUNTER_ACTOR.biped())) {
        roles.push((HUNTER, Some(GENERIC), None));
    }
    export(map, prefix, units, templates, "070_waste", &roles)
}

const GUARD: &str = r"objects\characters\brute\ai\brute_bodyguard";
const CHIEFTAIN: &str = r"objects\characters\brute\ai\brute_chieftain_armor";

const BRUTE_STALKER: &str = r"objects\characters\brute\ai\brute_stalker";
const CHIEF_WEAPON: &str = r"objects\characters\brute\ai\brute_chieftain_weapon";
const HUNTER: &str = r"objects\characters\hunter\ai\hunter";
const DRONE: &str = r"objects\characters\bugger\ai\bugger";
const DRONE_MAJOR: &str = r"objects\characters\bugger\ai\bugger_major";

/// The Covenant's tower defenders, Hornet pilots and shoreline teams.
pub fn tower<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "100_citadel", &[
        (GENERIC, None, None),
        (MARINE, Some(GENERIC), None),
        (MARINE_PILOT, Some(MARINE), None),
        (BRUTE, Some(GENERIC), Some(BRUTE_MAJOR)),
        (BRUTE_MAJOR, Some(BRUTE), Some(BRUTE_ULTRA)),
        (BRUTE_ULTRA, Some(BRUTE_MAJOR), None),
        (GUARD, Some(BRUTE_MAJOR), None),
        (CHIEFTAIN, Some(BRUTE), None),
        (CHIEF_WEAPON, Some(BRUTE), None),
        (BRUTE_STALKER, Some(BRUTE), None),
        (CARRIER, Some(GENERIC), None),
        (INFECTION, Some(GENERIC), None),
        (FLOOD_BASE, Some(GENERIC), None),
        (FLOOD_HUMAN, Some(FLOOD_BASE), None),
        (FLOOD_BRUTE, Some(FLOOD_BASE), None),
        (H2_FLOOD_ELITE, Some(FLOOD_BASE), Some(FLOOD_SHIELDED)),
        (FLOOD_SHIELDED, Some(H2_FLOOD_ELITE), None),
        (HUNTER, Some(GENERIC), None),
        (DRONE, Some(GENERIC), Some(DRONE_MAJOR)),
        (DRONE_MAJOR, Some(DRONE), None),
        (ELITE, Some(GENERIC), Some(MAJOR)),
        (MAJOR, Some(ELITE), None),
    ])
}

/// Export the complete promotion and parent graph for the Ziggurat waves.
pub fn summit<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    export(map, prefix, units, templates, "120_halo", SUMMIT_ROLES)
}

fn export<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
    stem: &str,
    roles: &[Role<'_>],
) -> Result<Characters> {
    if map.header().name != stem || prefix.is_empty() {
        return Err(invalid(format!("campaign characters require {stem} and a destination prefix")));
    }
    let mut output = Characters {
        tags: Vec::new(),
        losses: Vec::new(),
    };
    for &role in roles {
        let (tag, lost) = character(map, prefix, units, templates, role, base(role.0))?;
        output.losses.extend(lost.into_iter().map(|why| (tag.key.clone(), why)));
        output.tags.push(tag);
    }
    Ok(output)
}

/// The Halo 2 character whose behaviour a Halo 3 one takes.
fn base(path: &str) -> &str {
    // H2 has a single captain rank and stops ordinary Brutes at major.
    // Only the H2 behaviour template is shared. Keep the source graph,
    // variant index and inherited properties under each original key.
    match path {
        FLOOD_BASE | FLOOD_BRUTE | FLOOD_SHIELDED | PURE_BASE | STALKER => H2_FLOOD_ELITE,
        JOHNSON_BOSS => JOHNSON,
        MONITOR_COMBAT => MONITOR,
        MARINE_PILOT => MARINE,
        BRUTE_ULTRA | GUARD => BRUTE_MAJOR,
        CHIEFTAIN | CHIEF_WEAPON => CAPTAIN,
        BRUTE_STALKER | PHANTOM_PILOT => BRUTE,
        DRONE_MAJOR => DRONE,
        CAPTAIN_MAJOR | CAPTAIN_ULTRA | NO_GRENADE | CAMP_CAPTAIN => CAPTAIN,
        _ => path,
    }
}

/// One character over the behaviour of Halo 2's `base`, with what it lost.
fn character<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
    role: Role<'_>,
    base: &str,
) -> Result<(LooseTag, Vec<String>)> {
    let path = role.0;
    let k = TagKey::new(CHAR, base);
    let target = key(prefix, CHAR, path);
    let id = map
        .find_tag(path, FourCc::new("char").unwrap())
        .ok_or_else(|| invalid(format!("{} has no {path}.char", map.header().name)))?;
    let source = map.read_typed(id).map_err(|e| invalid(format!("{target}: {e}")))?;
    let def = Defs::builtin().group(CHAR).expect("H2 char");
    let tag = templates(&k).map_err(|e| invalid(format!("{k}: {e}")))?;
    let mut lost = Vec::new();
    if base != path {
        lost.push(format!("H3 character {path} uses the H2 behaviour template {k}"));
    }
    if matches!(path, NO_GRENADE | CAMP_CAPTAIN) {
        lost.push("The H3 captain's grenade restriction is absent from the H2 combat template".into());
    }
    let root = convert(map, prefix, units, &source.root, template(&k, &tag, def)?, role, &mut lost)
        .map_err(|e| invalid(format!("{target}: {e}")))?;
    let tag = defs::encode_as(def, target.clone(), &root, Region::Metadata, TagFormat::Halo3)
        .map_err(|e| invalid(format!("{target}: {e}")))?;
    Ok((tag, lost))
}

/// A character's parent and promotion, by path.
type Links = (Option<String>, Option<String>);

fn links<R: Read + Seek>(map: &mut H3Map<R>, path: &str) -> Result<Links> {
    let id = map
        .find_tag(path, FourCc::new("char").unwrap())
        .ok_or_else(|| invalid(format!("no {path}.char")))?;
    let source = map.read_typed(id)?;
    let named = |field: &str| -> Result<Option<String>> {
        Ok(reference(map, &source.root, field, "char")?.map(|(_, path)| path.to_owned()))
    };
    Ok((named("parent")?, named("major")?))
}

/// The characters a mission's palette names.
fn in_palette<R: Read + Seek>(map: &mut H3Map<R>) -> Result<Vec<String>> {
    let id = map.singleton(FourCc::new("scnr").unwrap())?;
    let scenario = map.read_typed(id)?;
    let mut paths = Vec::new();
    for row in block(&scenario.root, "character_palette")? {
        if let Some((_, path)) = reference(map, row, "character", "char")? {
            paths.push(path.to_owned());
        }
    }
    Ok(paths)
}

/// The units of the palette's characters, their parents and promotions: what
/// has to be converted before [`palette`] can write them.
pub fn palette_units<R: Read + Seek>(map: &mut H3Map<R>) -> Result<BTreeSet<String>> {
    let mut units = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut next = in_palette(map)?;
    while let Some(path) = next.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let (parent, major) = links(map, &path)?;
        next.extend(parent.into_iter().chain(major));
        let id = map.find_tag(&path, FourCc::new("char").unwrap()).ok_or_else(|| invalid(format!("no {path}.char")))?;
        let source = map.read_typed(id)?;
        // A Scarab's is a giant: [`palette`] leaves it out and says so, and
        // the rest of the mission's characters have theirs.
        if let Ok(Some((_, unit))) = reference(map, &source.root, "unit", "bipd") {
            units.insert(unit.to_owned());
        }
    }
    Ok(units)
}

/// Every character of a mission's palette that can be written, with its
/// parents and its promotions: one whose graph has a character without its
/// unit is left out whole, and named. A character Halo 2 has no behaviour
/// for takes its nearest parent's.
pub fn palette<R: Read + Seek>(
    map: &mut H3Map<R>,
    prefix: &str,
    units: &BTreeSet<TagKey>,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> Result<Characters> {
    let mut graph = BTreeMap::<String, Links>::new();
    let mut made = BTreeMap::<String, std::result::Result<(LooseTag, Vec<String>), String>>::new();
    let mut taken = BTreeSet::new();
    let mut output = Characters { tags: Vec::new(), losses: Vec::new() };
    for root in in_palette(map)? {
        let mut own = BTreeSet::new();
        let mut next = vec![root.clone()];
        while let Some(path) = next.pop() {
            if !own.insert(path.clone()) {
                continue;
            }
            if !graph.contains_key(&path) {
                let found = links(map, &path)?;
                graph.insert(path.clone(), found);
            }
            let (parent, major) = &graph[&path];
            next.extend(parent.iter().chain(major).cloned());
        }
        for path in &own {
            if made.contains_key(path) {
                continue;
            }
            let (parent, major) = &graph[path];
            let role = (path.as_str(), parent.as_deref(), major.as_deref());
            let over = behaviour(&graph, path, templates);
            let one = over.and_then(|over| {
                character(map, prefix, units, templates, role, &over).map_err(|e| e.to_string())
            });
            made.insert(path.clone(), one);
        }
        if let Some(why) = own.iter().find_map(|path| made[path].as_ref().err()) {
            output.losses.push((key(prefix, CHAR, &root), format!("not converted: {why}")));
            continue;
        }
        for path in own {
            let Ok((tag, lost)) = &made[&path] else { continue };
            if taken.insert(path) {
                output.losses.extend(lost.iter().map(|why| (tag.key.clone(), why.clone())));
                output.tags.push(tag.clone());
            }
        }
    }
    Ok(output)
}

/// The nearest of a character and its parents that Halo 2 has.
fn behaviour(
    graph: &BTreeMap<String, Links>,
    path: &str,
    templates: &mut dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String>,
) -> std::result::Result<String, String> {
    let mut at = Some(path);
    for _ in 0..=graph.len() {
        let Some(path) = at else { break };
        let over = base(path);
        if templates(&TagKey::new(CHAR, over)).is_ok() {
            return Ok(over.to_owned());
        }
        at = graph.get(path).and_then(|(parent, _)| parent.as_deref());
    }
    Err(format!("Halo 2 has no character like {path}"))
}
