//! Source player and weapons in canonical tags with declared host routes.
//!
//! The installer never changes an extracted donor. Its outputs live in this
//! game's namespace, with source visual dependencies and explicit host/owed
//! damage, physical, effect and HUD dependencies.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    path::Path,
};

#[path = "objects_visual.rs"]
mod visuals;

use crate::assets::Assets;
use campaign_evolved_tags::Tag;
use h1_store::{Built, Outcome, Refs, Store, sources::Source};
use level_store::{LevelKind, SourceKind};
use map::{
    CacheType, FourCC,
    build::{Block, RawRef},
};
use serde::Serialize;
use tags::repo::{Body, TagFormat, TagKey, TagRepo, TagSource, Tree, Value};

// Source graphics, FP attachments and shared hands replace tuning-only output.
const VERSION: u32 = 8;

/// Version of the complete content converter used by automatic freshness.
pub const fn converter_version() -> u32 {
    VERSION
}
const RIFLE: &str = "objects/weapons/rifle/assault_rifle/assault_rifle-weapon.uasset";
const MAGNUM: &str = "objects/weapons/pistol/magnum/magnum-weapon.uasset";
const SHOTGUN: &str = "objects/weapons/rifle/shotgun/shotgun-weapon.uasset";
const SNIPER: &str = "objects/weapons/rifle/sniper_rifle/sniper_rifle-weapon.uasset";
const PLAYER: &str = "objects/characters/spartans/spartans-biped.uasset";

/// A stored source fill and the facets it still borrows.
#[derive(Clone, Debug, Serialize)]
pub struct ObjectReport {
    pub group: String,
    pub path: String,
    pub source: String,
    pub donor: String,
    pub applied: Vec<String>,
    pub gaps: Vec<String>,
    pub behavior_home: &'static str,
    /// Declared conversion routes, not a claim that image bridge records exist.
    pub capabilities: BTreeMap<&'static str, &'static str>,
    pub variant: Option<String>,
}

/// Results include the exact store keys, source fields and unresolved features.
#[derive(Clone, Debug, Serialize)]
pub struct ContentReport {
    pub revision: String,
    pub objects: Vec<ObjectReport>,
    pub hud: &'static str,
    /// Read-only source plans, not an activated HUD model.
    pub hud_layouts: Vec<serde_json::Value>,
    pub visuals: Vec<serde_json::Value>,
}

/// Install four source guns and multiplayer/campaign player from the shared
/// pakchunk0 container. All decoding and conversion finishes before publication.
/// This does not rebuild the E10 world or replace the owner's active sandbox.
pub fn import_player_weapons(
    store: &Path,
    container: &Path,
    definitions: &Path,
) -> Result<ContentReport, String> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(store.join(tag_repo_build::compile::LOCK_FILE))
        .map_err(|e| format!("open store import lock: {e}"))?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut repo = TagRepo::gameplay(store, CacheType::Campaign).map_err(|e| e.to_string())?;
    let Prepared {
        built,
        mut objects,
        hud_layouts,
        visual_reports,
    } = prepare(&mut repo, container, definitions)?;
    let mut destination = Store::open_repo(crate::GAME, repo).map_err(|e| e.to_string())?;
    let provenance = Source {
        stem: "player-weapons".into(),
        kind: SourceKind::Disc,
        level: LevelKind::Multiplayer,
        file: None,
    };
    for (tag, report) in built.iter().zip(&mut objects) {
        report.variant = match destination
            .put_generated_built(&provenance, VERSION, tag)
            .map_err(|e| e.to_string())?
        {
            Outcome::Variant(v) | Outcome::Reused { variant: Some(v) } => Some(v),
            Outcome::New | Outcome::Reused { variant: None } => None,
            Outcome::DiscWins => return Err(format!("store refused {}", tag.tag.key)),
        };
    }
    destination.commit().map_err(|e| e.to_string())?;
    Ok(ContentReport {
        revision: destination.revision().into(),
        objects,
        hud: "host/owed: Halo 2 HUD artwork and inputs; source layout plans are metadata, source Unreal HUD artwork is not converted",
        hud_layouts,
        visuals: visual_reports,
    })
}

struct Prepared {
    built: Vec<Built>,
    objects: Vec<ObjectReport>,
    hud_layouts: Vec<serde_json::Value>,
    visual_reports: Vec<serde_json::Value>,
}

/// Resolve and stage the production import in memory. Reads the central
/// repository's host dependencies without writing or creating a store commit.
fn prepare(repo: &mut TagRepo, container: &Path, definitions: &Path) -> Result<Prepared, String> {
    let mut assets = Assets::open(container, definitions, 512 << 20)?;
    for group in ["weap", "bipd", "proj"] {
        if !assets.has_definition(group) {
            return Err(format!("definitions lack {group}"));
        }
    }
    let rifle = assets.tag_asset(&format!("Meteorite/Content/Tags/{RIFLE}"))?;
    let magnum = assets.tag_asset(&format!("Meteorite/Content/Tags/{MAGNUM}"))?;
    let shotgun = assets.tag_asset(&format!("Meteorite/Content/Tags/{SHOTGUN}"))?;
    let sniper = assets.tag_asset(&format!("Meteorite/Content/Tags/{SNIPER}"))?;
    // The source player is decoded once; campaign/multiplayer output forms
    // borrow different host bodies and are distinct generated assets.
    let player = assets.tag_asset(&format!("Meteorite/Content/Tags/{PLAYER}"))?;
    let hud_layouts = hud_layouts(&mut assets, [&rifle, &magnum, &shotgun, &sniper]);
    let mut built = Vec::new();
    let mut objects = Vec::new();
    let mut projectiles = BTreeMap::new();
    let mut source_visuals = visuals::Visuals::open(container, &mut assets)?;
    let mut failures = Vec::new();
    for (group, path, donor_path, source, source_name) in [
        (
            "weap",
            r"objects\weapons\rifle\assault_rifle\assault_rifle",
            r"objects\weapons\rifle\smg\smg",
            &rifle,
            RIFLE,
        ),
        (
            "weap",
            r"objects\weapons\pistol\magnum\magnum",
            r"objects\weapons\pistol\magnum\magnum",
            &magnum,
            MAGNUM,
        ),
        (
            "weap",
            r"objects\weapons\rifle\shotgun\shotgun",
            r"objects\weapons\rifle\shotgun\shotgun",
            &shotgun,
            SHOTGUN,
        ),
        (
            "weap",
            r"objects\weapons\rifle\sniper_rifle\sniper_rifle",
            r"objects\weapons\rifle\sniper_rifle\sniper_rifle",
            &sniper,
            SNIPER,
        ),
        (
            "bipd",
            r"objects\characters\spartans\spartans",
            r"objects\characters\masterchief\masterchief_mp",
            &player,
            PLAYER,
        ),
        (
            "bipd",
            r"objects\characters\spartans\spartans_campaign",
            r"objects\characters\masterchief\masterchief",
            &player,
            PLAYER,
        ),
    ] {
        let result = (|| -> Result<(), String> {
            let group_code = FourCC(group.as_bytes().try_into().expect("four-byte group"));
            let donor_key = TagKey::new(group_code, donor_path);
            let donor = repo
                .read(&donor_key)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("missing donor {donor_key}; extract Halo 2 first"))?;
            let tree = donor
                .tree()
                .ok_or_else(|| format!("{donor_key}: donor is an alias"))?;
            if tree.format != TagFormat::Halo2 {
                return Err(format!("{donor_key}: expected canonical host donor"));
            }
            let mut refs = Refs::new();
            let root = materialize(tree, 0, &mut refs, &mut BTreeSet::new())?;
            let (mut block, mut applied, mut gaps) = if group == "weap" {
                let converted = campaign_evolved_convert::weapon::weapon(source, &root)?;
                (converted.block, converted.copied, converted.gaps)
            } else {
                let converted = campaign_evolved_convert::player::player(source, &root)?;
                (converted.block, converted.applied, converted.gaps)
            };
            if applied.is_empty() {
                return Err(format!("{source_name}: no compatible fields converted"));
            }
            if group == "weap" {
                let dependencies = crate::objects_projectiles::fill(
                    &mut assets,
                    repo,
                    source,
                    &mut block,
                    &mut refs,
                    &mut projectiles,
                )?;
                for (dependency, report) in dependencies {
                    built.push(dependency);
                    objects.push(report);
                }
                gaps.retain(|gap| !gap.starts_with("borrowed donor model, animations, HUD, effects, damage and projectile references;"));
                gaps.push("primary source projectile flight imported; projectile artwork, HUD, damage, effects and unsupported secondary projectile references remain borrowed".into());
                for (index, _) in source
                    .root
                    .block("barrels")
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    let path = format!("barrels[{index}].projectile");
                    gaps.retain(|gap| !gap.starts_with(&format!("{path}:")));
                    applied.push(path);
                }
            }
            let source_path = source_name
                .strip_suffix(if group == "weap" {
                    "-weapon.uasset"
                } else {
                    "-biped.uasset"
                })
                .ok_or_else(|| format!("invalid source object identity {source_name}"))?
                .replace('/', "\\");
            let source_ref = campaign_evolved_tags::TagRef {
                group: group.into(),
                path: source_path,
            };
            let (source_applied, source_gaps) = source_visuals.apply(
                &mut assets,
                repo,
                &source_ref,
                source,
                &mut block,
                &mut refs,
            )?;
            applied.extend(source_applied);
            gaps.retain(|gap| {
                !gap.starts_with("unit.animation")
                    && !gap.starts_with("unit.dual_wield")
                    && !gap.starts_with("unit.physics")
            });
            gaps.extend(source_gaps);
            if group == "bipd" {
                gaps.push("host/owed player motor and inline capsule retained; source collision and ragdoll shapes require conversion".into());
            }
            let key = TagKey::new(group_code, format!("{}{path}", crate::GAME.prefix()));
            let raws = tree
                .raws
                .iter()
                .map(|raw| {
                    repo.raw(raw)
                        .map(|bytes| (bytes, 0x200))
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            built.push(
                Built::new_in(crate::GAME, key.clone(), &block, &raws, None, &refs, None)
                    .map_err(|e| e.to_string())?,
            );
            objects.push(ObjectReport {
            group: group.into(),
            path: key.path,
            source: source_name.into(),
            donor: donor_key.path,
            applied,
            gaps,
            behavior_home: "halo2",
            capabilities: if group == "weap" {
                BTreeMap::from([
                    (
                        "weapon.fire",
                        "host/owed: canonical source tuning, donor timing and effects",
                    ),
                    ("weapon.dual_wield", "host: source flags mapped by meaning"),
                    (
                        "projectile.flight",
                        "host/owed: imported source flight, donor damage and effects",
                    ),
                    ("hud", "borrow: halo2 panel, scope and label refit at build"),
                ])
            } else {
                BTreeMap::from([
                    (
                        "unit.movement",
                        "host/owed: canonical source jump, landing and slope tuning",
                    ),
                    ("unit.animation", "host/owed: actual source graph, rig and arms; canonical host animation adapter"),
                    (
                        "unit.health",
                        "host/owed: donor vitality and selected match health model",
                    ),
                    ("hud", "borrow: halo2 player HUD"),
                ])
            },
            variant: None,
        });
            Ok(())
        })();
        if let Err(error) = result {
            failures.push(format!("- {group}:{path} (source {source_name}): {error}"));
        }
    }
    if !failures.is_empty() {
        return Err(format!(
            "Campaign Evolved content conversion failed for {} output(s):\n{}",
            failures.len(),
            failures.join("\n")
        ));
    }
    let (dependencies, visual_reports) = source_visuals.finish();
    for (dependency, report) in dependencies {
        built.push(dependency);
        objects.push(report);
    }
    // The Weapons axis also owns grenade and pickup roles. Their complete
    // host objects are borrowed, separately named and reported, so choosing
    // source guns never silently drops the map's existing pickups.
    for donor_path in [
        r"objects\weapons\grenade\frag_grenade\frag_grenade",
        r"objects\weapons\grenade\plasma_grenade\plasma_grenade",
        r"objects\powerups\over_shield\over_shield",
        r"objects\powerups\active_camouflage\active_camouflage",
        r"objects\powerups\smg_ammo\smg_ammo",
    ] {
        let donor_key = TagKey::new(FourCC(*b"eqip"), donor_path);
        let mut donor = repo
            .read(&donor_key)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("missing donor {donor_key}"))?;
        if donor.format() != TagFormat::Halo2 {
            return Err(format!("{donor_key}: expected host pickup"));
        }
        donor.key.path = format!("{}borrowed\\{donor_path}", crate::GAME.prefix());
        // A borrowed role is an alias to the one stored host payload, not a
        // second extraction or copy of its tag tree and raw resources.
        donor.body = Body::Alias {
            owner: donor_key,
            offset: 0,
        };
        objects.push(ObjectReport {
            group: "eqip".into(),
            path: donor.key.path.clone(),
            source: String::new(),
            donor: donor_path.into(),
            applied: Vec::new(),
            gaps: vec!["entire pickup aliases the stored Halo 2 tag; no source pickup conversion or duplicate payload".into()],
            behavior_home: "halo2",
            capabilities: BTreeMap::from([("unit.equipment", "borrow: complete halo2 pickup")]),
            variant: None,
        });
        let templates = donor.references();
        built.push(Built {
            tag: donor,
            raws: Vec::new(),
            templates,
        });
    }
    // Validate the entire staged closure before any central-store publication.
    // A relocation in a numeric field must fail here, before a map uses it.
    for output in &built {
        if output.tag.tree().is_some() {
            let def = tags::defs::Defs::builtin()
                .group(output.tag.key.group)
                .ok_or_else(|| format!("{}: no canonical definition", output.tag.key))?;
            tags::defs::value::decode(def, &output.tag).map_err(|why| {
                format!("{}: invalid canonical source output: {why}", output.tag.key)
            })?;
        }
    }
    Ok(Prepared {
        built,
        objects,
        hud_layouts,
        visual_reports,
    })
}

fn hud_layouts(assets: &mut Assets, weapons: [&Tag; 4]) -> Vec<serde_json::Value> {
    use campaign_evolved_convert::hud::{self, View};
    use serde_json::json;
    let globals =
        assets.tag_asset("Meteorite/Content/Tags/ui/chud/globals-chud_globals_definition.uasset");
    let mut plans: BTreeMap<String, Result<hud::Plan, String>> = BTreeMap::new();
    weapons.into_iter().map(|weapon| {
        let path = weapon.root.structure("player interface")
            .and_then(|interface| interface.reference("chud interface"))
            .map(|r| r.path.clone()).unwrap_or_default();
        let mut layout = || {
            let globals = globals.as_ref().map_err(Clone::clone)?;
            if path.is_empty() { return Err("source weapon has no CHUD reference".into()); }
            let tag = assets.tag_asset(&format!("Meteorite/Content/Tags/{}-chud_definition.uasset", path.replace('\\', "/").to_ascii_lowercase()))?;
            hud::plan(&tag, globals, 0, View::FullscreenWide)
        };
        let identity = path.replace('/', "\\").to_ascii_lowercase();
        let result = plans.entry(identity).or_insert_with(|| layout()).clone();
        match result {
            Ok(plan) => json!({"source":path,"status":"layout_only","active":false,
                "virtual_size":plan.sensor.virtual_size,"sensor_origin":plan.sensor.source_origin,
                "sensor_radius":plan.sensor.source_radius,"canonical_centre":plan.sensor.centre,
                "texts":plan.texts.iter().map(|t| json!({"role":t.role.name(),"anchor":t.anchor,"offset":t.offset})).collect::<Vec<_>>(),
                "gaps":plan.gaps}),
            Err(error) => json!({"source":path,"status":"unsupported","active":false,"error":error}),
        }
    }).collect()
}

/// Reconstitute only relocatable trees. Limits and cycle checks prevent a
/// malformed donor graph from growing an unbounded recursive block tree.
pub(crate) fn materialize(
    tree: &Tree,
    index: u32,
    refs: &mut Refs,
    stack: &mut BTreeSet<u32>,
) -> Result<Block, String> {
    if stack.len() >= 64 || !stack.insert(index) {
        return Err("donor tree is cyclic or too deep".into());
    }
    let node = tree
        .nodes
        .get(index as usize)
        .ok_or("donor child index out of bounds")?;
    if u64::from(node.count) * u64::from(node.size) != node.bytes.len() as u64 {
        return Err("donor node size differs from element count".into());
    }
    let mut block = Block::new(node.bytes.clone());
    block.align = node.align.max(4);
    for (offset, value) in &node.fields {
        let width = if matches!(value, Value::Block(_) | Value::Data(_)) {
            8
        } else {
            4
        };
        if (*offset as usize)
            .checked_add(width)
            .is_none_or(|end| end > block.bytes.len())
        {
            return Err("donor relocation outside node".into());
        }
        match value {
            Value::Block(child) => {
                let count = tree
                    .nodes
                    .get(*child as usize)
                    .ok_or("donor child missing")?
                    .count;
                block.block(*offset, count, materialize(tree, *child, refs, stack)?);
            }
            Value::Data(child) => {
                block.data(*offset, materialize(tree, *child, refs, stack)?);
            }
            Value::Ref(key) => {
                block.tag_id(*offset, refs.id(key));
            }
            Value::String(value) => {
                block.string_id(*offset, value);
            }
            Value::Raw(index) => {
                if *index as usize >= tree.raws.len() {
                    return Err("donor raw missing".into());
                }
                block.raw(*offset, RawRef::Local(map::build::RawId(*index as usize)));
            }
            Value::Bsp => return Err("object donor cannot contain a BSP relocation".into()),
        }
    }
    stack.remove(&index);
    Ok(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_all_player_weapons_stage_without_publication() {
        let (Some(store), Some(paks), Some(definitions)) = (
            std::env::var_os("CAMPAIGN_EVOLVED_STORE"),
            std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
            std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
        ) else {
            return;
        };
        let mut repo = TagRepo::gameplay(Path::new(&store), CacheType::Campaign).unwrap();
        let prepared = prepare(
            &mut repo,
            &Path::new(&paks).join("pakchunk0-Windows.utoc"),
            Path::new(&definitions),
        );
        if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_STAGING_REPORT") {
            let report = match &prepared {
                Ok(prepared) => {
                    serde_json::json!({"publication":false,"objects":prepared.objects,"visuals":prepared.visual_reports,"hud_layouts":prepared.hud_layouts,
                    "staged":prepared.built.iter().map(|built|serde_json::json!({"group":built.tag.key.group.to_string(),"path":built.tag.key.path,"raws":built.raws.len()})).collect::<Vec<_>>()})
                }
                Err(error) => serde_json::json!({"publication":false,"error":error}),
            };
            let path = Path::new(&path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        }
        let prepared =
            prepared.unwrap_or_else(|error| panic!("production source staging failed: {error}"));
        for report in &prepared.visual_reports {
            if report["kind"] == "hands" {
                assert!(report["node_count"].as_u64().is_some_and(|count| count > 0
                    && count <= tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT as u64));
            }
            if let Some(fp) = report["first_person"].as_array() {
                for entry in fp {
                    assert!(entry["node_count"].as_u64().is_some_and(|count| count > 0
                        && count <= tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT as u64));
                }
            }
        }
        assert_eq!(prepared.built.len(), prepared.objects.len());
        assert_eq!(
            prepared
                .objects
                .iter()
                .filter(|object| object.group == "weap")
                .count(),
            4
        );
        assert_eq!(
            prepared
                .objects
                .iter()
                .filter(|object| object.group == "bipd")
                .count(),
            2
        );
        let mut identities = BTreeSet::new();
        assert!(
            prepared
                .built
                .iter()
                .all(|built| identities.insert(built.tag.key.clone()))
        );
        assert!(
            prepared
                .built
                .iter()
                .any(|built| built.tag.key.group == FourCC(*b"proj"))
        );
        for group in [*b"mode", *b"hlmt", *b"jmad", *b"bitm", *b"shad"] {
            assert!(
                prepared
                    .built
                    .iter()
                    .any(|built| built.tag.key.group == FourCC(group)),
                "missing staged {}",
                FourCC(group)
            );
        }
        assert!(
            prepared
                .visual_reports
                .iter()
                .any(|report| report["kind"] == "hands")
        );
        assert_eq!(
            prepared
                .visual_reports
                .iter()
                .filter(|report| report["kind"] == "object")
                .count(),
            5
        );
    }
    use tags::repo::Node;

    #[test]
    fn installed_source_hands_stage_through_production_visual_profile() {
        let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
            return;
        };
        let Some(definitions) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
            return;
        };
        let container = Path::new(&paks).join("pakchunk0-Windows.utoc");
        let mut assets = Assets::open(&container, Path::new(&definitions), 1 << 30).unwrap();
        let visuals = visuals::Visuals::open(&container, &mut assets).unwrap();
        let (staged, reports) = visuals.finish();
        let alias = staged
            .iter()
            .find(|(built, _)| built.tag.key.path == visuals::ARMS)
            .expect("source hands role alias must be staged");
        let Body::Alias { owner, offset } = &alias.0.tag.body else {
            panic!("hands role must be an alias");
        };
        assert_eq!(*offset, 0);
        assert_eq!(owner.group, FourCC(*b"mode"));
        assert!(owner.path.starts_with("campaign-evolved\\ue\\"));
        assert!(
            staged.iter().any(|(built, _)| &built.tag.key == owner
                && !matches!(&built.tag.body, Body::Alias { .. }))
        );
        assert!(staged.iter().any(|(built, _)| built.tag.key.group == FourCC(*b"bitm") && !built.raws.is_empty()));
        let hands = reports
            .iter()
            .filter(|report| report["kind"] == "hands")
            .collect::<Vec<_>>();
        assert!(!hands.is_empty());
        assert!(hands.iter().all(|report| {
            report["components"]
                .as_array()
                .is_some_and(|components| !components.is_empty())
        }));
        if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_HANDS_STAGING_REPORT") {
            let report = serde_json::json!({"reports":reports,"staged":staged.iter().map(|(built,_)|serde_json::json!({"group":built.tag.key.group.to_string(),"path":built.tag.key.path,"raws":built.raws.len()})).collect::<Vec<_>>()});
            let path = Path::new(&path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        }
    }

    #[test]
    fn donor_materialization_keeps_nested_references_and_rejects_cycles() {
        let key = TagKey::new(FourCC(*b"hlmt"), "donor_model");
        let mut tree = Tree {
            nodes: vec![
                Node {
                    bytes: vec![0; 8],
                    count: 1,
                    size: 8,
                    align: 4,
                    fields: vec![(0, Value::Block(1))],
                },
                Node {
                    bytes: vec![0; 4],
                    count: 1,
                    size: 4,
                    align: 4,
                    fields: vec![(0, Value::Ref(key.clone()))],
                },
            ],
            ..Tree::default()
        };
        let mut refs = Refs::new();
        let root = materialize(&tree, 0, &mut refs, &mut BTreeSet::new()).unwrap();
        let map::build::FixupKind::Block { child, .. } = &root.fixups[0].kind else {
            panic!("block")
        };
        let map::build::FixupKind::TagId(id) = child.fixups[0].kind else {
            panic!("ref")
        };
        assert_eq!(refs.key(id), Some(&key));
        tree.nodes[1] = Node {
            bytes: vec![0; 8],
            count: 1,
            size: 8,
            align: 4,
            fields: vec![(0, Value::Block(0))],
        };
        assert!(
            materialize(&tree, 0, &mut refs, &mut BTreeSet::new())
                .unwrap_err()
                .contains("cyclic")
        );
    }
}
