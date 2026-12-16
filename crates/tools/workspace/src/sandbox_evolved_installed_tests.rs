//! Opt-in end-to-end sandbox assembly against the owner's installed store.
//! The source store is read only; the optional map is a derived inspection
//! snapshot under TMPDIR or RUSH_KEEP, never a published runtime image.

use std::{collections::BTreeSet, io::Cursor, path::PathBuf};

use map::{FourCC, Map, TagId, TagQuery};
use tags::repo::TagRepo;

use crate::{
    level_sandbox,
    sandbox::{Sandbox, resolve},
};

const HALO2: &str = include_str!("../../../../content/core/sandboxes/halo2.sandbox.yaml");
const EVOLVED: &str =
    include_str!("../../../../content/campaign-evolved/sandboxes/campaign-evolved.sandbox.yaml");
const MIX: &str = "mix:hud=halo2,weapons=campaign-evolved,vehicles=halo2,bipeds=campaign-evolved,gameplay=halo2,campaign=halo2,characters=halo2";
const PLAYER: &str = r"campaign-evolved\objects\characters\spartans\spartans";
const ARMS: &str = r"campaign-evolved\objects\characters\spartans\fp\fp";

struct SnapshotRaw<'a>(&'a [u8]);
impl tags::geometry::RawSource for SnapshotRaw<'_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        if pointer.file != map::ResourceFile::Local {
            return Err(tags::Error::MissingResource(pointer.file));
        }
        let start = pointer.offset as usize;
        let end = start
            .checked_add(size as usize)
            .ok_or(tags::Error::Invalid("snapshot raw range overflow"))?;
        self.0
            .get(start..end)
            .map(<[u8]>::to_vec)
            .ok_or(tags::Error::Invalid("snapshot raw range outside map"))
    }
}

fn assert_first_person_routes(map: &mut Map<Cursor<&[u8]>>, weapon: TagId) {
    let bytes = map.read_tag_bytes(weapon).unwrap();
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!(
        word(0x2a8),
        2,
        "the two host profiles select the source Spartan first-person route"
    );
    let offset = map.file_offset(word(0x2ac), 2 * 0x10).unwrap();
    let rows = map.read_file_range(offset, 2 * 0x10).unwrap();
    let word = |at: usize| u32::from_le_bytes(rows[at..at + 4].try_into().unwrap());
    for (field, group) in [(0, FourCC(*b"mode")), (8, FourCC(*b"jmad"))] {
        let first = TagId(word(field + 4));
        assert_ne!(
            first,
            TagId::NULL,
            "source first-person reference is required"
        );
        assert_eq!(
            first,
            TagId(word(0x10 + field + 4)),
            "both host profiles share one source payload"
        );
        let tag = map.tag(first).unwrap();
        assert_eq!(tag.group, group);
        assert!(
            tag.name
                .as_deref()
                .is_some_and(|name| name.starts_with("campaign-evolved\\"))
        );
        assert!(
            tag.location.is_some_and(|location| location.size > 0),
            "the canonical source first-person model and graph must own readable bytes"
        );
    }
}

/// A selected Halo 2 multiplayer character uses the imported player and
/// source hands, rather than merely carrying their tags in the closure.
fn assert_player_representations(map: &mut Map<Cursor<&[u8]>>) {
    use h1_convert::globals::{
        PLAYER_REPRESENTATION, PLAYER_REPRESENTATION_SIZE, REPRESENTATION_HANDS,
        REPRESENTATION_UNIT,
    };
    let globals = map.globals().unwrap().clone();
    let base = globals.location.unwrap().address;
    let bytes = map.read_tag_bytes(globals.id).unwrap();
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert!(word(PLAYER_REPRESENTATION) >= 4);
    let first = (word(PLAYER_REPRESENTATION + 4) - base) as usize;
    for character in [2, 3] {
        let at = first + character * PLAYER_REPRESENTATION_SIZE;
        for (field, expected) in [(REPRESENTATION_UNIT, PLAYER), (REPRESENTATION_HANDS, ARMS)] {
            let id = TagId(word(at + field + 4));
            assert_eq!(
                map.tag(id).unwrap().name.as_deref(),
                Some(expected),
                "character {character}, representation field {field:#x}"
            );
        }
    }
}

fn retain_snapshot(bytes: &[u8]) -> Option<PathBuf> {
    let out = PathBuf::from(std::env::var_os("CAMPAIGN_EVOLVED_SANDBOX_PREVIEW")?);
    assert!(
        out.is_absolute(),
        "CAMPAIGN_EVOLVED_SANDBOX_PREVIEW must be absolute"
    );
    assert_eq!(out.extension().and_then(|ext| ext.to_str()), Some("map"));
    assert!(
        !out.components()
            .any(|part| matches!(part, std::path::Component::ParentDir)),
        "snapshot output cannot traverse parents"
    );
    let roots: Vec<_> = [std::env::var_os("TMPDIR"), std::env::var_os("RUSH_KEEP")]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .collect();
    assert!(
        roots.iter().any(|root| out.starts_with(root)),
        "snapshot output must be under TMPDIR or RUSH_KEEP"
    );
    let parent = out.parent().unwrap();
    std::fs::create_dir_all(parent).unwrap();
    let parent = parent.canonicalize().unwrap();
    assert!(
        roots
            .iter()
            .filter_map(|root| root.canonicalize().ok())
            .any(|root| parent.starts_with(root)),
        "snapshot output resolves outside TMPDIR and RUSH_KEEP"
    );
    std::fs::write(&out, bytes).unwrap();
    Some(out)
}

#[test]
fn campaign_evolved_installed_zanzibar_builds_with_source_weapons_player_and_hands() {
    let Some(store) = std::env::var_os("CAMPAIGN_EVOLVED_STORE").map(PathBuf::from) else {
        return;
    };
    assert!(
        store.is_dir(),
        "CAMPAIGN_EVOLVED_STORE must name the central tags repository"
    );
    crate::register_games();
    campaign_evolved_game::register();
    game::sandbox::register_stores();

    let keys: BTreeSet<_> = TagRepo::open(&store)
        .unwrap()
        .scan()
        .unwrap()
        .into_iter()
        .collect();
    let set = resolve(
        vec![
            Sandbox::parse("halo2.sandbox.yaml", HALO2).unwrap(),
            Sandbox::parse("campaign-evolved.sandbox.yaml", EVOLVED).unwrap(),
        ],
        &keys,
    )
    .unwrap();
    assert!(
        set.get("campaign-evolved").is_some(),
        "the complete imported source set must be offered; unavailable: {:?}",
        set.unoffered
    );
    let level = level_sandbox::level_ref(&store, "zanzibar").unwrap();
    assert_eq!(level.cache_type, map::CacheType::Multiplayer);
    let target = level_sandbox::target_of(MIX, &level, &set).unwrap();
    let built = level_sandbox::build_file(&store, &set, &level, &target)
        .unwrap_or_else(|why| panic!("real Zanzibar source-content build: {why}"));
    assert_eq!(
        built.applied.players, 2,
        "both Halo 2 multiplayer representations use the source player"
    );
    assert!(
        built.applied.swapped > 0,
        "source weapon roles must replace Zanzibar placements"
    );
    assert_eq!(
        built.applied.zoom_huds.len(),
        4,
        "all four source weapons get the selected Halo 2 HUD route"
    );

    let mut map = Map::from_reader(Cursor::new(built.bytes.as_slice())).unwrap();
    map.validate_checksum().unwrap();
    for path in [
        r"campaign-evolved\objects\weapons\rifle\assault_rifle\assault_rifle",
        r"campaign-evolved\objects\weapons\pistol\magnum\magnum",
        r"campaign-evolved\objects\weapons\rifle\shotgun\shotgun",
        r"campaign-evolved\objects\weapons\rifle\sniper_rifle\sniper_rifle",
    ] {
        let weapon = map
            .tag(TagQuery::NameInGroup(path, FourCC(*b"weap")))
            .unwrap()
            .id;
        assert_first_person_routes(&mut map, weapon);
    }
    map.tag(TagQuery::NameInGroup(PLAYER, FourCC(*b"bipd")))
        .unwrap();
    let arms = map
        .tag(TagQuery::NameInGroup(ARMS, FourCC(*b"mode")))
        .unwrap()
        .clone();
    assert_eq!(
        arms.index_size, 0,
        "the hands role aliases one shared source payload"
    );
    let geometry =
        tags::model::RenderModelGeometry::read(&mut map, arms.id, &mut SnapshotRaw(&built.bytes))
            .unwrap();
    assert!(!geometry.nodes.is_empty());
    assert!(
        geometry
            .sections
            .iter()
            .any(|section| !section.vertices.positions.is_empty()),
        "the source hands alias must decode actual geometry"
    );
    assert_player_representations(&mut map);
    let output = retain_snapshot(&built.bytes);
    eprintln!(
        "Evolved Zanzibar snapshot: target={target}; tags={}; bytes={}; players={}; swapped={}; zoom_huds={}; output={output:?}",
        built.tags,
        built.bytes.len(),
        built.applied.players,
        built.applied.swapped,
        built.applied.zoom_huds.len()
    );
}

#[test]
fn campaign_evolved_installed_snapshot_pickup_aliases_resolve_shared_objects() {
    let Some(input) = std::env::var_os("CAMPAIGN_EVOLVED_SANDBOX_INPUT") else {
        return;
    };
    let bytes = std::fs::read(&input).unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes.as_slice())).unwrap();
    let aliases: Vec<_> = map
        .tags()
        .iter()
        .filter(|tag| {
            tag.group == FourCC(*b"eqip")
                && tag
                    .name
                    .as_deref()
                    .is_some_and(|name| name.starts_with("campaign-evolved\\borrowed\\"))
        })
        .cloned()
        .collect();
    assert!(
        !aliases.is_empty(),
        "the snapshot must exercise borrowed pickup aliases"
    );
    let context = tags::object::Context::read(&mut map).unwrap();
    for alias in aliases {
        assert_eq!(
            alias.index_size, 0,
            "borrowed pickups share their canonical payload"
        );
        let owner = context.catalog.root_tag(alias.id).unwrap();
        assert_ne!(owner.id, alias.id);
        assert_eq!(owner.group, alias.group);
        assert_eq!(owner.location.unwrap().0, alias.index_address);
        assert!(owner.location.unwrap().1 > 0);
        let canonical = context.resolve_object(owner.id).unwrap();
        let resolved = context.resolve_object(alias.id).unwrap_or_else(|why| {
            panic!(
                "{} ({:?}) failed native object resolution: {why}",
                alias.id.0, alias.name
            )
        });
        assert_eq!(resolved.tag.id, alias.id);
        assert_eq!(resolved.tag.name, alias.name);
        assert_eq!(resolved.header.model, canonical.header.model);
        assert_eq!(resolved.tag.size, canonical.tag.size);
        eprintln!(
            "pickup alias {} ({:?}) resolves shared owner {} ({:?}), {} metadata bytes",
            alias.id.0, alias.name, owner.id.0, owner.name, resolved.tag.size
        );
    }
}
