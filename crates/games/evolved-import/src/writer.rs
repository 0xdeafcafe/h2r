use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;

use content_kit::stage::{Layout, kit, sky};
use h1_campaign::scenario::{
    BSP, BSP_POINT, BSP_POINTS, BSPS, CLUSTER_DATA, CLUSTER_DATUM, STARTING_LOCATION,
    STARTING_LOCATIONS, fresh_root,
};
use h1_convert::structure::CLUSTER;
use h1_store::sources::Source;
use h1_store::{Built, Outcome, Refs, Store};
use level_store::{LevelEntry, LevelInfo, LevelKind, SourceKind};
use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
use map::{CacheType, FourCC, TagId};
use tags::repo::{TagKey, TagRepo};

use crate::geometry::slug;
use crate::scenario;
use crate::source::SourceScenario;
use crate::{GAME, LevelGeometry};

const STEM: &str = "e10";
const CAMPAIGN_BIPED: &str = "objects\\characters\\masterchief\\masterchief";
const CONVERTER: u32 = 1;
const MAX_BSPS: usize = 16;

/// What the store accepted for the E10 entry.
#[derive(Clone, Debug)]
pub struct ImportReport {
    pub bsps: usize,
    pub triangles: usize,
    pub collision_surfaces: usize,
    pub revision: String,
    /// Omitted records, grouped by source class and reason.
    pub losses: BTreeMap<String, usize>,
    /// Stand-in placements grouped by source class, source path and target.
    pub substitutions: BTreeMap<String, usize>,
    /// Matched and omitted placements by source class.
    pub placements: BTreeMap<&'static str, PlacementCount>,
}

#[derive(Clone, Debug, Default)]
pub struct PlacementCount {
    pub placed: usize,
    pub substituted: usize,
    pub omitted: usize,
}

/// Compile E10's plain geometry with the authored structure writer, then
/// publish its scenario and the level's tag variants in the store.
pub fn import_e10(store: &Path, geometry: &LevelGeometry) -> Result<ImportReport, String> {
    import(store, geometry, None)
}

/// Compile geometry and install the decoded E10 scenario in its coordinate frame.
pub fn import_e10_with_scenario(
    store: &Path,
    geometry: &LevelGeometry,
    source: &SourceScenario,
) -> Result<ImportReport, String> {
    import(store, geometry, Some(source))
}

fn import(
    store: &Path,
    geometry: &LevelGeometry,
    source: Option<&SourceScenario>,
) -> Result<ImportReport, String> {
    let count = geometry.bsps.len();
    if !(1..=MAX_BSPS).contains(&count) {
        return Err(format!("E10: {count} BSPs, expected 1 to {MAX_BSPS}"));
    }
    let order = if let Some(source) = source {
        let names = |bsp: &crate::source::SourceBsp| scenario::bsp_name(&bsp.structure).to_owned();
        if source.bsps.len() != count
            || source
                .bsps
                .iter()
                .zip(&geometry.bsps)
                .any(|(s, g)| !names(s).eq_ignore_ascii_case(&g.name))
        {
            return Err("E10 geometry must match the source BSP names in source order".into());
        }
        let opening = scenario::starts(source)
            .into_iter()
            .next()
            .and_then(|start| scenario::bsp_at(source, start.position))
            .ok_or("E10 has no opening start inside a source BSP")?;
        // Halo 2 opens BSP zero. Keep the remaining BSPs in source order.
        std::iter::once(opening)
            .chain((0..count).filter(|&i| i != opening))
            .collect::<Vec<_>>()
    } else {
        (0..count).collect()
    };
    // The tag extractor and concurrent imports share the repository's raw
    // and tag paths. Keep the write and the index publication under its lock.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(store.join(tag_repo_build::compile::LOCK_FILE))
        .map_err(|e| {
            format!(
                "{}: {e}; extract Halo 2 with h2 tags extract first",
                store.display()
            )
        })?;
    lock.lock()
        .map_err(|e| format!("locking {}: {e}", store.display()))?;
    let mut repo = TagRepo::gameplay(store, CacheType::Campaign).map_err(err)?;
    let globals = repo
        .gameplay_manifest(CacheType::Campaign)
        .map_err(err)?
        .globals
        .unwrap_or_else(|| TagKey::new(FourCC(*b"matg"), "globals\\globals"));
    let facts = kit::Facts::read_for(&mut repo, &globals, CAMPAIGN_BIPED).map_err(err)?;
    let layout = Layout::builtin(facts.player).map_err(err)?;

    let dir = format!("{}levels\\{STEM}", GAME.prefix());
    let scenario = TagKey::new(kit::SCNR, format!("{dir}\\{STEM}"));
    let mut set = TagSet::new(CacheType::Campaign, STEM, &scenario.path);
    for key in [&facts.stem, &facts.illum]
        .into_iter()
        .chain(facts.fixed.iter().map(|(_, key, _)| key))
    {
        add(&mut set, key, TagPayload::Empty)?;
    }

    let mut sections = Vec::new();
    let mut report = ImportReport {
        bsps: count,
        triangles: 0,
        collision_surfaces: 0,
        revision: String::new(),
        losses: BTreeMap::new(),
        substitutions: BTreeMap::new(),
        placements: BTreeMap::new(),
    };
    let options = structure_import::Options {
        scale: Some(1.0),
        ..Default::default()
    };
    for (i, &source_index) in order.iter().enumerate() {
        let bsp = &geometry.bsps[source_index];
        let scene = bsp.scene()?;
        let built = structure_import::build(&scene, &options, &|_| None)
            .map_err(|e| format!("E10 BSP {}: {e}", bsp.name))?;
        let name = format!("{i}_{}", slug(&bsp.name));
        let keys = kit::Keys::new(&format!("{dir}\\{name}\\{name}"));
        // The kit writes a sky reference into its scratch scenario. E10's
        // real scenario below names the first kit's sky for every BSP.
        let scratch = add(&mut set, &keys.scenario, TagPayload::Built(fresh_root()))?;
        add(&mut set, &keys.sbsp, TagPayload::Empty)?;
        add(&mut set, &keys.ltmp, TagPayload::Empty)?;
        let installed =
            kit::install_with(&mut set, &layout, &facts, &keys, Some(&built.brushed), None)
                .map_err(|e| format!("E10 BSP {}: {e}", bsp.name))?;
        set.tag_mut(scratch).expect("scratch scenario").payload = TagPayload::Empty;
        report.triangles += installed.triangles;
        report.collision_surfaces += installed.surfaces;
        sections.push(installed);
    }
    let mut root = scenario_root(&set, &sections)?;
    if let Some(source) = source {
        scenario::write(&mut root, &mut set, &repo, source, &order, &mut report)?;
    } else {
        let spawn = geometry.bsps[0].spawn()?;
        let mut start = Block::zeroed(STARTING_LOCATION);
        for (axis, coordinate) in spawn.into_iter().enumerate() {
            start.put_f32(axis * 4, coordinate);
        }
        root.block(STARTING_LOCATIONS, 1, start);
    }
    add(&mut set, &scenario, TagPayload::Built(root))?;

    // Convert the writer's temporary datums and resource IDs to store keys
    // and hashes before publishing any tags.
    let tags = store_tags(&set)?;
    let mut destination = Store::open_repo(GAME, repo).map_err(err)?;
    let source = Source {
        stem: STEM.into(),
        kind: SourceKind::Disc,
        level: LevelKind::Campaign,
        file: None,
    };
    let mut variants = BTreeMap::new();
    for tag in &tags {
        match destination
            .put_built(&source, CONVERTER, tag)
            .map_err(err)?
        {
            Outcome::Reused {
                variant: Some(variant),
            }
            | Outcome::Variant(variant) => {
                variants.insert(tag.tag.key.clone(), variant);
            }
            Outcome::New | Outcome::Reused { variant: None } => {}
            Outcome::DiscWins => {
                return Err(format!(
                    "{}: the store refused its authored tag",
                    tag.tag.key
                ));
            }
        }
    }
    let entry = LevelEntry {
        stem: STEM.into(),
        kind: source.level,
        source: source.kind,
        sandbox: "halo2".into(),
        scenario,
        variants,
        info: LevelInfo {
            names: BTreeMap::from([("en".into(), "E10".into())]),
            ..Default::default()
        },
    };
    destination.add_level(entry).map_err(err)?;
    report.revision = destination.revision().into();
    Ok(report)
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub(crate) fn add(set: &mut TagSet, key: &TagKey, payload: TagPayload) -> Result<TagId, String> {
    set.add_group(key.group, None, None);
    set.add_tag(key.group, &key.path, payload).map_err(err)
}

fn store_tags(set: &TagSet) -> Result<Vec<Built>, String> {
    let refs = Refs::from_tag_set(set);
    let raws: Vec<_> = set.raw.iter().map(|r| (r.bytes.clone(), r.align)).collect();
    set.slots
        .iter()
        .filter_map(|s| {
            let tag = s.tag.as_ref()?;
            let TagPayload::Built(root) = &tag.payload else {
                return None;
            };
            let key = refs.key(tag.id)?.clone();
            Some(
                Built::new_in(GAME, key, root, &raws, Some(tag.id), &refs, None)
                    .map(|built| match tag.group {
                        kit::SBSP | kit::LTMP => built.in_bsp_region(),
                        _ => built,
                    })
                    .map_err(err),
            )
        })
        .collect()
}

/// A campaign scenario with the ordered structure regions.
fn scenario_root(set: &TagSet, sections: &[kit::Installed]) -> Result<Block, String> {
    let mut root = fresh_root();
    root.put_u16(0x10, 0); // campaign
    sky::name_sky(&mut root, sections[0].sky);

    let count = sections.len() as u32;
    let mut descriptors = Block::zeroed(sections.len() * BSP);
    let mut data = Block::zeroed(sections.len() * CLUSTER_DATUM);
    let mut points = Block::zeroed(sections.len() * BSP_POINT);
    for (i, installed) in sections.iter().enumerate() {
        let at = (i * BSP) as u32;
        for (off, field) in [
            (0, BspField::FileOffset),
            (4, BspField::Size),
            (8, BspField::Address),
        ] {
            descriptors.fixup(at + off, FixupKind::Bsp { section: i, field });
        }
        descriptors
            .tag_ref(at + 0x10, installed.sbsp)
            .tag_ref(at + 0x18, installed.ltmp);
        cluster_data(set, installed.sbsp, &mut data, (i * CLUSTER_DATUM) as u32)?;
        points
            .put_u32(i * BSP_POINT, kit::SBSP.as_u32())
            .put_u32(i * BSP_POINT + 4, u32::MAX);
    }
    root.block(BSPS, count, descriptors)
        .block(CLUSTER_DATA, count, data)
        .block(BSP_POINTS, count, points);
    Ok(root)
}

/// Read the written BSP's actual cluster bounds and checksum for the
/// scenario's per-cluster centroids and empty ambient sound slots.
fn cluster_data(set: &TagSet, sbsp: TagId, output: &mut Block, at: u32) -> Result<(), String> {
    let Some(TagPayload::Built(root)) = set.tag(sbsp).map(|t| &t.payload) else {
        return Err("the structure writer left no BSP".into());
    };
    let Some(FixupKind::Block { count, child }) = root
        .fixups
        .iter()
        .find(|f| f.offset == 0x9c)
        .map(|f| &f.kind)
    else {
        return Err("the structure writer left no cluster block".into());
    };
    let count = *count;
    let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let centroids = child
        .bytes
        .chunks_exact(CLUSTER)
        .flat_map(|cluster| {
            [0x54, 0x5c, 0x64]
                .map(|off| {
                    let min = f32::from_bits(word(cluster, off));
                    let max = f32::from_bits(word(cluster, off + 4));
                    (0.5 * min + 0.5 * max).to_le_bytes()
                })
                .into_iter()
                .flatten()
        })
        .collect();

    output
        .put_u32(at as usize, kit::SBSP.as_u32())
        .put_u32(at as usize + 4, u32::MAX)
        .put_u32(at as usize + 0x18, word(&root.bytes, 8))
        .block(at + 0x1c, count, Block::new(centroids));
    for offset in [0x08, 0x10, 0x24, 0x2c] {
        output.block(
            at + offset,
            count,
            Block::new(vec![0xff; count as usize * 4]),
        );
    }
    Ok(())
}
