//! Multiplayer levels for the tag store. The Halo 1 scenario supplies every
//! placement and BSP. Exported gameplay tags supply names for the references
//! in generated shader and object trees. No cache is opened or built here.

use h1_map::H1Map;
use map::build::{Block, BspField, FixupKind, Slot, TagEntry, TagPayload, TagSet};
use map::{CacheType, FourCC, TagId};
use scenario_edit::{BlockKind, Scenario};
use tags::schema::{Field, Schema};

use super::{PlanInput, halo1, map_name, prepare_with, scenario_path, structure_mopp};
use crate::ambience::{self, Installed, MAX_PALETTE};
use crate::level::LevelSet;
use crate::{Error, Result, placements, structure, textures};

/// Reserve the exported keys in the same order as the object and shader
/// converters, then allocate the level's own IDs. Only references to keys
/// actually used in the level reach the store.
fn new_set(name: &str, path: &str, tags: &[(TagId, FourCC, String, u32)]) -> Result<TagSet> {
    let mut set = TagSet::new(CacheType::Multiplayer, &map_name(name), path);
    set.salt_base = halo1::SALT_BASE;
    for (id, group, name, _) in tags {
        if id.index() != set.slots.len() || *id == TagId::NULL {
            return Err(Error::Fresh(format!(
                "invalid gameplay tag index for {group} {name}: {id}"
            )));
        }
        set.slots.push(Slot {
            name: Some(name.clone()),
            tag: Some(TagEntry {
                id: *id,
                group: *group,
                payload: TagPayload::Empty,
            }),
        });
    }
    set.scenario = set.add_tag(FourCC(*b"scnr"), path, TagPayload::Built(root()))?;
    Ok(set)
}

fn root() -> Block {
    let layout = &Schema::builtin().groups[&FourCC(*b"scnr")];
    let mut root = Block::zeroed(layout.size as usize);
    root.put_u16(0x10, 1); // Multiplayer
    for (&offset, field) in &layout.fields {
        if matches!(field, Field::TagRef) {
            root.put_u32(offset as usize, u32::MAX)
                .put_u32(offset as usize + 4, u32::MAX);
        }
    }
    for (at, group) in [
        (0, *b"sbsp"),
        (0x1f8, *b"unic"),
        (0x208, *b"hmt "),
        (0x320, *b"sfx+"),
    ] {
        root.put_u32(at, FourCC(group).as_u32())
            .put_u32(at + 4, u32::MAX);
    }
    root
}

fn empty_scenario(set: &TagSet) -> Result<Scenario> {
    let Some(TagPayload::Built(root)) = set.tag(set.scenario).map(|t| &t.payload) else {
        return Err(Error::Invalid("missing fresh multiplayer scenario"));
    };
    Ok(Scenario::decode(
        set.scenario,
        0,
        &root.bytes,
        Default::default(),
        &mut |_, _| {
            Err(scenario_edit::Error::Invalid(
                "unexpected block in empty scenario",
            ))
        },
    )?)
}

fn placements(root: &mut Block, scenario: &Scenario) {
    for kind in [
        BlockKind::StartingLocations,
        BlockKind::NetgameFlags,
        BlockKind::NetgameEquipment,
        BlockKind::StartingEquipment,
    ] {
        let rows = scenario.block(kind);
        if rows.is_empty() {
            continue;
        }
        let layout = scenario_edit::layout::block(kind);
        let mut bytes = Vec::with_capacity(rows.len() * layout.stride as usize);
        for i in 0..rows.len() {
            bytes.extend_from_slice(rows.entry(i).expect("in range"));
        }
        root.block(layout.offset, rows.len() as u32, Block::new(bytes));
    }
}

/// The scenario and BSP use the same palette indices and the same tag keys.
/// The asset stage has already stored the sound definitions and samples.
fn audio_keys(set: &mut TagSet, audio: &ambience::Ambience) -> Result<Installed> {
    let mut installed = Installed::default();
    for (name, sound) in &audio.backgrounds {
        let id = set.add_tag(FourCC(*b"lsnd"), &sound.name, TagPayload::Empty)?;
        installed.backgrounds.push((name.clone(), id));
    }
    for env in &audio.environments {
        let id = set.add_tag(FourCC(*b"snde"), &env.name, TagPayload::Empty)?;
        installed.environments.push((env.entry.clone(), id));
    }
    Ok(installed)
}

fn bsp(root: &mut Block, section: usize, sbsp: TagId, ltmp: TagId) {
    let mut descriptor = Block::zeroed(0x44);
    for (at, field) in [
        (0, BspField::FileOffset),
        (4, BspField::Size),
        (8, BspField::Address),
    ] {
        descriptor.fixup(at, FixupKind::Bsp { section, field });
    }
    descriptor.tag_ref(0x10, sbsp).tag_ref(0x18, ltmp);
    root.block(0x210, 1, descriptor);
    let mut points = Block::zeroed(0x10);
    points
        .put_u32(0, FourCC(*b"sbsp").as_u32())
        .put_u32(4, u32::MAX);
    root.block(0x388, 1, points);
}

fn cluster_data(sections: &[structure::Section], sounds: &[[i16; 2]], checksum: u32) -> Block {
    let n = sections.len().max(1);
    let mut rows = Block::zeroed(0x34);
    rows.put_u32(0, FourCC(*b"sbsp").as_u32())
        .put_u32(4, u32::MAX);
    rows.put_u32(0x18, checksum);
    let mut centers = Block::zeroed(n * 12);
    for (i, section) in sections.iter().enumerate() {
        let bounds = section.bounds();
        for k in 0..3 {
            centers.put_f32(12 * i + 4 * k, (bounds[2 * k] + bounds[2 * k + 1]) * 0.5);
        }
    }
    rows.block(0x1c, n as u32, centers);
    for (k, at) in [0x08, 0x10, 0x24, 0x2c].into_iter().enumerate() {
        let mut indices = Block::new(vec![0xff; 4 * n]);
        if k < 2 {
            for (i, pair) in sounds.iter().take(n).enumerate() {
                indices.put_u16(4 * i, pair[k] as u16);
            }
        }
        rows.block(at, n as u32, indices);
    }
    rows
}

/// Build the scenario and its local tags against the exported gameplay
/// catalog. The map builder resolves these keys under the chosen sandbox.
pub fn level_set(
    h1: &H1Map,
    sha: content_hash::Sha256,
    scenario: &str,
    tags: &[(TagId, FourCC, String, u32)],
    globals: &[String],
    programs: &textures::ModelTemplate,
    objects: &mut dyn halo1::Halo1Objects,
) -> Result<LevelSet> {
    let name = &h1.header().name;
    let mut set = new_set(name, scenario, tags)?;
    let sbsp = set.add_tag(FourCC(*b"sbsp"), scenario, TagPayload::Empty)?;
    let ltmp = set.add_tag(FourCC(*b"ltmp"), scenario, TagPayload::Empty)?;
    let lightmap = format!("{}_lightmap", scenario_path(name));
    let bitmap = set.add_tag(FourCC(*b"bitm"), &lightmap, TagPayload::Empty)?;
    let input = PlanInput {
        scenario: empty_scenario(&set)?,
        sbsp,
        ltmp,
        lightmap: Some((bitmap, lightmap)),
        trigger_volumes: 0,
        ambience: ambience::read_campaign(h1)?,
        sky: crate::sky_shaders::SkyTemplates {
            library: programs.library.clone(),
        },
    };
    let plan = placements::spawn_points_and_flags(&h1.multiplayer()?);
    let p = prepare_with(h1, sha, input, plan, |materials, collision| {
        textures::stored_bsp(h1, globals, &programs.library, materials, collision)
    })?;
    let first = set.slots.len();
    let p = halo1::prepare_objects(h1, p, first, objects)?;
    let mopp = structure_mopp(&p.collision)?;
    let added = p
        .objects
        .as_ref()
        .ok_or(Error::Invalid("missing multiplayer objects"))?;
    halo1::install(added, first, &mut set)?;
    if let Some(text) = &p.pickup_text {
        text.install(&mut set, first..first + added.count)
            .map_err(|e| Error::Objects(format!("{name} pickup text: {e}")))?;
    }
    let audio = audio_keys(&mut set, &p.ambience)?;
    let (section, checksum) = p.write_structure(&mut set, &mopp, &audio, [MAX_PALETTE; 2])?;
    if p.skies.skies.len() > crate::sky::MAX_SKIES {
        return Err(Error::Sky(format!("too many skies in {name}")));
    }
    let mut skies = Block::zeroed(8 * p.skies.skies.len());
    for (i, sky) in p.skies.skies.iter().enumerate() {
        let id = set.add_tag(FourCC(*b"sky "), &sky.name, TagPayload::Empty)?;
        skies.tag_ref(8 * i as u32, id);
    }
    let Some(TagPayload::Built(root)) = set.tag_mut(set.scenario).map(|t| &mut t.payload) else {
        return Err(Error::Invalid("missing fresh multiplayer scenario"));
    };
    placements(root, &p.scenario);
    bsp(root, section, sbsp, ltmp);
    root.block(
        0x290,
        1,
        cluster_data(&p.sections, &p.sound_clusters, checksum),
    );
    if !p.skies.skies.is_empty() {
        root.block(8, p.skies.skies.len() as u32, skies);
    }
    let [bg, env] = audio.palettes([MAX_PALETTE; 2]);
    for (at, rows) in [
        (ambience::BACKGROUND_SOUNDS, bg),
        (ambience::SOUND_ENVIRONMENTS, env),
    ] {
        if !rows.is_empty() {
            root.block(at as u32, rows.len() as u32, Block::new(rows.concat()));
        }
    }
    if let Some(scenery) = &p.scenery {
        crate::fresh::put_scenery(&mut set, scenery)?;
    }
    if !p.fixtures.placements.is_empty() {
        crate::fresh::put_fixtures(&mut set, &p.fixtures)?;
    }
    let from_level = set.slots[tags.len()..]
        .iter()
        .filter_map(|slot| crate::scratch::key_of(&set, slot.tag.as_ref()?.id))
        .collect();
    Ok(LevelSet {
        set,
        from_level,
        scenario: scenario.to_owned(),
        payloads: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placements::{Flag, H2Flag, Plan, Spawn};
    use tags::repo::{Body, Value};

    fn child(b: &Block, at: u32) -> &Block {
        let f = b.fixups.iter().find(|f| f.offset == at).unwrap();
        let FixupKind::Block { child, .. } = &f.kind else {
            panic!("expected block")
        };
        child
    }

    #[test]
    fn source_rows_and_structure_survive_as_loose_tags_without_a_cache() {
        let path = r"levels\test\arena";
        let mut set = new_set("arena", path, &[]).unwrap();
        assert!(set.pinned.is_none());
        let mut scenario = empty_scenario(&set).unwrap();
        let plan = Plan {
            spawns: vec![Spawn {
                position: [1.0, 2.0, 3.0],
                facing: 0.5,
                team: 1,
            }],
            flags: vec![Flag {
                position: [8.0, 7.0, 6.0],
                facing: 0.0,
                kind: H2Flag::TeleporterSource,
                team: 4,
            }],
            ..Default::default()
        };
        crate::apply::apply(&mut scenario, &plan).unwrap();
        let collection = set
            .add_tag(FourCC(*b"itmc"), "test", TagPayload::Empty)
            .unwrap();
        let kind = BlockKind::NetgameEquipment;
        let mut item = scenario.new_entry(kind, None, None).unwrap();
        let at = crate::apply::NETGAME_ITEM;
        item[at..at + 4].copy_from_slice(&FourCC(*b"itmc").as_u32().to_le_bytes());
        item[at + 4..at + 8].copy_from_slice(&collection.0.to_le_bytes());
        scenario.add(kind, item).unwrap();
        let mut structure = |group| {
            set.add_tag(FourCC(group), path, TagPayload::Built(Block::zeroed(16)))
                .unwrap()
        };
        let sbsp = structure(*b"sbsp");
        let ltmp = structure(*b"ltmp");
        let section = set.add_bsp(sbsp, Some(ltmp));
        let TagPayload::Built(root) = &mut set.tag_mut(set.scenario).unwrap().payload else {
            panic!()
        };
        assert!(root.fixups.is_empty());
        assert_eq!(tags::bytes::u16_at(&root.bytes, 0x10), 1);
        placements(root, &scenario);
        bsp(root, section, sbsp, ltmp);
        let starts = child(
            root,
            scenario_edit::layout::block(BlockKind::StartingLocations).offset,
        );
        assert_eq!(tags::bytes::u32_at(&starts.bytes, 0), 1.0f32.to_bits());
        assert_eq!(tags::bytes::u16_at(&child(root, 0x118).bytes, 0x14), 4);
        let from_level = [crate::scratch::key_of(&set, collection).unwrap()].into();
        let level = LevelSet {
            set,
            scenario: path.into(),
            from_level,
            payloads: Default::default(),
        };
        let out = crate::level::to_loose(&level, &|_| false).unwrap();
        assert!(out.templates.is_empty());
        assert_eq!(out.tags.len(), 3);
        assert!(
            out.reaches
                .contains(&h1_store::key::key(FourCC(*b"itmc"), "test").unwrap())
        );
        for group in [*b"sbsp", *b"ltmp"] {
            assert!(
                out.reaches
                    .contains(&h1_store::key::key(FourCC(group), path).unwrap())
            );
        }
        let Body::Tree(tree) = &out.tags[0].tag.body else {
            panic!()
        };
        assert!(
            tree.nodes
                .iter()
                .flat_map(|n| &n.fields)
                .any(|(_, v)| *v == Value::Bsp)
        );
    }

    #[test]
    fn cluster_rows_use_the_level_checksum_and_ambient_indices() {
        let data = cluster_data(
            &[Default::default(), Default::default()],
            &[[2, -1], [1, 3]],
            42,
        );
        assert_eq!(tags::bytes::u32_at(&data.bytes, 0x18), 42);
        assert_eq!(tags::bytes::u16_at(&child(&data, 8).bytes, 0), 2);
        assert_eq!(tags::bytes::u16_at(&child(&data, 0x10).bytes, 0), u16::MAX);
        assert_eq!(tags::bytes::u16_at(&child(&data, 0x10).bytes, 4), 3);
        assert_eq!(child(&data, 0x1c).bytes.len(), 24);
    }

    #[test]
    fn only_named_exports_reach_the_level() {
        let path = r"levels\test\arena";
        let id = TagId(0xe8000000);
        let tags = [
            (id, FourCC(*b"sfx+"), "effects".into(), 0),
            (TagId(0xe8000001), FourCC(*b"bitm"), "unused".into(), 0),
        ];
        let mut set = new_set("arena", path, &tags).unwrap();
        let TagPayload::Built(root) = &mut set.tag_mut(set.scenario).unwrap().payload else {
            panic!()
        };
        root.tag_ref(0x320, id);
        let level = LevelSet {
            set,
            scenario: path.into(),
            from_level: Default::default(),
            payloads: Default::default(),
        };
        let out = crate::level::to_loose(&level, &|_| true).unwrap();
        assert_eq!(out.tags.len(), 1);
        assert_eq!(out.templates.len(), 1);
        assert_eq!(out.templates.first().unwrap().path, "effects");
        assert!(new_set("arena", path, &tags[1..]).is_err());
    }
}
