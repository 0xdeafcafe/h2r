use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Cursor;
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
const CONVERTER: u32 = 2;
const MAX_BSPS: usize = 16;

/// What the store accepted for the E10 entry.
#[derive(Clone, Debug)]
pub struct ImportReport {
    pub bsps: usize,
    pub triangles: usize,
    pub collision_surfaces: usize,
    pub geometry_losses: BTreeMap<String, Vec<String>>,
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
    let count = geometry.len();
    if !(1..=MAX_BSPS).contains(&count) {
        return Err(format!("E10: {count} BSPs, expected 1 to {MAX_BSPS}"));
    }
    let order = if let Some(source) = source {
        let names = |bsp: &crate::source::SourceBsp| scenario::bsp_name(&bsp.structure).to_owned();
        if source.bsps.len() != count
            || source
                .bsps
                .iter()
                .enumerate()
                .any(|(i, bsp)| !names(bsp).eq_ignore_ascii_case(geometry.name(i)))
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
    if matches!(geometry, LevelGeometry::CollisionDerived(_)) {
        // The converter's temporary map needs an ordinary metadata tag at slot zero.
        set.globals = add(&mut set, &globals, TagPayload::Built(Block::zeroed(0x40)))?;
        set.strings = vec![Some(String::new())];
    }
    for key in [&facts.stem, &facts.sky_stem]
        .into_iter()
        .chain(&facts.blend)
        .chain(facts.fixed.iter().map(|(_, key, _)| key))
    {
        add(&mut set, key, TagPayload::Empty)?;
    }

    let mut sections = Vec::new();
    let mut report = ImportReport {
        bsps: count,
        triangles: 0,
        collision_surfaces: 0,
        geometry_losses: BTreeMap::new(),
        revision: String::new(),
        losses: BTreeMap::new(),
        substitutions: BTreeMap::new(),
        placements: BTreeMap::new(),
    };
    let mut placeholder = None;
    for (i, &source_index) in order.iter().enumerate() {
        let name = geometry.name(source_index);
        let stem = format!("{i}_{}", slug(name));
        let keys = kit::Keys::new(&format!(r"{dir}\{stem}\{stem}"));
        let sbsp = add(&mut set, &keys.sbsp, TagPayload::Empty)?;
        let ltmp = add(&mut set, &keys.ltmp, TagPayload::Empty)?;
        let sky = match geometry {
            LevelGeometry::Authored(bsps) => {
                let scene = bsps[source_index].scene()?;
                let options = structure_import::Options {
                    scale: Some(1.0),
                    ..Default::default()
                };
                let built = structure_import::build(&scene, &options, &|_| None)
                    .map_err(|e| format!("E10 BSP {name}: {e}"))?;
                let scratch = add(&mut set, &keys.scenario, TagPayload::Built(fresh_root()))?;
                let installed =
                    kit::install_with(&mut set, &layout, &facts, &keys, Some(&built.brushed), None)
                        .map_err(|e| format!("E10 BSP {name}: {e}"))?;
                set.tag_mut(scratch).expect("scratch scenario").payload = TagPayload::Empty;
                report.triangles += installed.triangles;
                report.collision_surfaces += installed.surfaces;
                installed.sky
            }
            LevelGeometry::CollisionDerived(bsps) => {
                let (shader, sky) = if let Some(placeholder) = placeholder {
                    placeholder
                } else {
                    let scratch = add(&mut set, &keys.scenario, TagPayload::Built(fresh_root()))?;
                    let kit = kit::install(&mut set, &layout, &facts, &keys).map_err(err)?;
                    set.tag_mut(scratch).expect("scratch scenario").payload = TagPayload::Empty;
                    // Keep the kit's shader and sky. The converter replaces its scratch structure.
                    set.bsps.pop();
                    let assets = (kit.shaders[0], kit.sky);
                    placeholder = Some(assets);
                    assets
                };
                let bsp = &bsps[source_index];
                let materials = bsp
                    .materials
                    .iter()
                    .map(|m| m.material_index)
                    .chain(bsp.collision.iter().flatten().map(|f| f.material_index))
                    .chain(
                        bsp.instance_definitions
                            .iter()
                            .flatten()
                            .map(|f| f.material_index),
                    )
                    .max()
                    .map_or(1, |index| usize::from(index) + 1);
                let written = campaign_evolved_convert::write_structure(
                    bsp,
                    &mut set,
                    sbsp,
                    ltmp,
                    &vec![shader; materials],
                    &vec![facts.material; materials],
                )
                .map_err(|e| format!("E10 BSP {name}: {e}"))?;
                if written.section != i {
                    return Err(format!(
                        "E10 BSP {name}: unexpected structure slot {}",
                        written.section
                    ));
                }
                report
                    .geometry_losses
                    .insert(name.to_owned(), written.losses);
                report.triangles += bsp
                    .materials
                    .iter()
                    .map(|m| m.triangles.len())
                    .sum::<usize>();
                report.collision_surfaces += bsp.collision.iter().flatten().count()
                    + bsp.instance_definitions.iter().map(Vec::len).sum::<usize>();
                sky
            }
        };
        sections.push(Section { sbsp, ltmp, sky });
    }
    let mut root = scenario_root(&set, &sections)?;
    if let Some(source) = source {
        scenario::write(&mut root, &mut set, &repo, source, &order, &mut report)?;
    } else {
        let LevelGeometry::Authored(bsps) = geometry else {
            return Err("E10 decoded geometry requires a source scenario".into());
        };
        let spawn = bsps[0].spawn()?;
        let mut start = Block::zeroed(STARTING_LOCATION);
        for (axis, coordinate) in spawn.into_iter().enumerate() {
            start.put_f32(axis * 4, coordinate);
        }
        root.block(STARTING_LOCATIONS, 1, start);
    }
    set.scenario = add(&mut set, &scenario, TagPayload::Built(root))?;

    // Convert the writer's temporary datums and resource IDs to store keys
    // and hashes before publishing any tags.
    let mut tags = store_tags(&set)?;
    if let LevelGeometry::CollisionDerived(bsps) = geometry {
        let ordered: Vec<_> = order.iter().map(|&i| &bsps[i]).collect();
        tags.retain(|built| built.tag.key.group != kit::SBSP && built.tag.key != globals);
        tags.extend(wide_tags(&set, &ordered, &mut report.geometry_losses)?);
    }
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

// Round-trip the twin's changed tags into relocatable store records, including
// the stripped guest render sections and the unchanged instance collision.
fn wide_tags(
    set: &TagSet,
    bsps: &[&campaign_evolved_convert::Bsp],
    losses: &mut BTreeMap<String, Vec<String>>,
) -> Result<Vec<Built>, String> {
    use tag_repo_build::extract::{MapSource, SharedFiles};
    use tags::schema::Schema;

    let (seed, _) = set.build().map_err(err)?;
    let mut seed = map::Map::from_reader(Cursor::new(seed)).map_err(err)?;
    let twin = campaign_evolved_convert::widen_render_map_with_geometry(&mut seed, bsps)?;
    drop(seed);
    let map = map::Map::from_reader(Cursor::new(twin.bytes)).map_err(err)?;
    let mut shared = SharedFiles::default();
    let mut source = MapSource::new(Schema::builtin(), map, &mut shared).map_err(err)?;
    let ids: Vec<_> = source
        .tags()
        .iter()
        .filter(|tag| matches!(&tag.group.0, b"sbsp" | b"wgeo") && tag.location.is_some())
        .map(|tag| (tag.id, tag.group))
        .collect();
    let mut output = Vec::with_capacity(ids.len());
    for (id, group) in ids {
        if group.0 == level_geo::wgeo::GROUP {
            output.push(wide_render_tag(&mut source, id)?);
            continue;
        }
        let tag = source
            .extract(id)
            .map_err(err)?
            .map_err(|refused| format!("{}: {}", refused.key, refused.why))?;
        let tree = tag
            .tree()
            .ok_or_else(|| format!("{}: expected a tag tree", tag.key))?;
        for loss in &tree.losses {
            // Cutting the guest render arrays can leave bytes in the original allocation.
            // These are outside every reachable field, including the collision blocks.
            if tag.key.group != kit::SBSP || !loss.ends_with("ranges no array covers") {
                return Err(format!("{}: {loss}", tag.key));
            }
            losses
                .entry(tag.key.path.clone())
                .or_default()
                .push(loss.clone());
        }
        let raws = tree
            .raws
            .iter()
            .map(|raw| {
                let (file, offset, length) = source
                    .raw_place(&raw.hash)
                    .ok_or_else(|| format!("{}: raw resource missing from twin", tag.key))?;
                source.read_raw(file, offset, length).map_err(err)
            })
            .collect::<Result<_, String>>()?;
        let templates = tag
            .references()
            .into_iter()
            .filter(|key| !GAME.owns(key))
            .collect();
        output.push(Built {
            tag,
            raws,
            templates,
        });
    }
    Ok(output)
}

fn wide_render_tag(
    source: &mut tag_repo_build::extract::MapSource<'_, Cursor<Vec<u8>>>,
    id: TagId,
) -> Result<Built, String> {
    use level_geo::wgeo;
    use map::build::RawRef;

    let key = source.key_of(id).ok_or("wide render tag has no key")?;
    let map = source.map();
    let mut root = wgeo::Root::decode(&map.read_tag_bytes(id).map_err(err)?).map_err(err)?;
    if root.collision != wgeo::RawRef::NONE || root.path_refs != wgeo::RawRef::NONE {
        return Err(format!("{key}: expected a render-only twin"));
    }
    let pointer = map::RawPointer::decode(root.render.offset)
        .filter(|pointer| pointer.file == map::ResourceFile::Local)
        .ok_or_else(|| format!("{key}: no local render resource"))?;
    if root.render.size > level_geo::store::MAX_RENDER_BLOCK {
        return Err(format!(
            "{key}: wide render resource exceeds the host budget"
        ));
    }
    let mut bytes = Vec::with_capacity(root.render.size as usize);
    let mut offset = u64::from(pointer.offset);
    let mut remaining = u64::from(root.render.size);
    while remaining > 0 {
        // Map range reads are capped at 64 MiB apiece. Keep the wide resource
        // intact in the store even when its render block spans several reads.
        let chunk = remaining.min(64 << 20);
        bytes.extend(map.read_file_range(offset, chunk).map_err(err)?);
        offset += chunk;
        remaining -= chunk;
    }
    root.render.offset = 0;
    let mut block = Block::new(root.encode());
    block.raw(wgeo::RAW[0].2 as u32, RawRef::Local(map::build::RawId(0)));
    Built::new_in(
        GAME,
        key,
        &block,
        &[(bytes, 0x200)],
        Some(id),
        &Refs::new(),
        None,
    )
    .map_err(err)
}

struct Section {
    sbsp: TagId,
    ltmp: TagId,
    sky: TagId,
}

/// A campaign scenario with the ordered structure regions.
fn scenario_root(set: &TagSet, sections: &[Section]) -> Result<Block, String> {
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
