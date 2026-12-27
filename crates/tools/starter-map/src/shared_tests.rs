//! Sharing a map with no disc: what is taken of its package, what is refused,
//! and placements carried from one build of a map to another. A map built on
//! two machines is `tests/disc.rs`'s.

use scenario_edit::edit::Op;
use scenario_edit::{BlockKind, Command, SetField, Value as Is, fixture};
use structure_pack::{Packed, Recipe, Stand};

use super::*;

struct NoCutter;

impl Cutter for NoCutter {
    fn levels(&self, _: &str) -> std::result::Result<Vec<String>, String> {
        Err("no disc".into())
    }
    fn structures(&self, _: &Path, _: &[Recipe]) -> std::result::Result<(), String> {
        Err("no disc".into())
    }
    fn building(&self, _: &Path, _: &Building, _: &str) -> std::result::Result<Packed, String> {
        Err("no disc".into())
    }
}

fn no_disc(stem: &str) -> std::result::Result<Vec<u8>, String> {
    Err(format!("no {stem} here"))
}

const TOOLS: Tools<'static> = Tools { disc: &no_disc, cut: &NoCutter, say: &|_| {} };

fn put(dir: &Path, file: &str, bytes: &[u8]) {
    store::write_atomic(&dir.join(file), bytes).unwrap();
}

/// `bytes` with the first piece of scenery put at `to`.
fn moved(bytes: &[u8], to: [f32; 3]) -> Vec<u8> {
    let mut s = open(Arc::from(bytes), "invented").unwrap();
    let set = SetField { block: BlockKind::Scenery, index: 0, field: "position", value: Is::Vec3(to) };
    s.apply(Command { label: "Move".into(), ops: vec![Op::Set(set)], merge: None }).unwrap();
    let mut out = scenario_edit::package::edited_bytes(s.source().unwrap(), s.scenario().unwrap()).unwrap();
    content::repair_checksum(&mut out);
    out
}

fn at(bytes: &[u8]) -> [f32; 3] {
    let s = open(Arc::from(bytes), "invented").unwrap();
    s.scenario().unwrap().get(BlockKind::Scenery, 0, "position").unwrap().as_vec3().unwrap()
}

#[test]
fn placements_go_from_one_build_of_a_map_to_another() {
    let bare: Arc<[u8]> = fixture::fixture().into();
    assert_eq!(level_of(&bare, bare.to_vec(), "invented").unwrap(), None);
    assert_eq!(finished(bare.clone(), "invented", None).unwrap(), bare.to_vec());

    let working = moved(&bare, [7.0, 8.0, 9.0]);
    let level = level_of(&bare, working, "invented").unwrap().expect("something was moved");
    assert!(level.contains("scenery") && !level.contains("weapons"), "{level}");
    let once = finished(bare.clone(), "invented", Some(&level)).unwrap();
    assert_eq!(at(&once), [7.0, 8.0, 9.0]);
    assert_eq!(finished(bare, "invented", Some(&level)).unwrap(), once, "the same bytes each time");
}

#[test]
fn placements_of_another_map_are_refused() {
    let bare: Arc<[u8]> = fixture::fixture().into();
    let level = level_of(&bare, moved(&bare, [7.0, 8.0, 9.0]), "invented").unwrap().unwrap();
    let other: Arc<[u8]> = moved(&bare, [1.0, 1.0, 1.0]).into();
    let why = finished(other, "invented", Some(&level)).unwrap_err().to_string();
    assert!(why.contains("scenery"), "{why}");
}

#[test]
fn only_the_player_s_documents_are_taken() {
    let dir = tempfile::tempdir().unwrap();
    let sources = dir.path();
    put(sources, "terrain.json", b"{}");
    put(sources, "terrain-built.json", b"{}");
    put(sources, "sky-worn.json", b"{}");
    put(sources, "fog.toml", b"version = 1\n");
    put(sources, "fog-built.toml", b"version = 1\n");
    put(sources, "notes.txt", b"mine");
    put(sources, "structure.yaml", b"file: structure.glb\norigin: /Users/someone/Desktop/yard.glb\n");
    let why = documents(sources).unwrap_err().to_string();
    assert!(why.contains("structure.glb is not in its package"), "{why}");
    put(sources, "structure.glb", b"glTF");
    let got = documents(sources).unwrap();
    assert_eq!(got.texts.keys().collect::<Vec<_>>(), ["fog.toml", "structure.yaml", "terrain.json"]);
    assert_eq!(got.parts.keys().collect::<Vec<_>>(), ["structure.glb"]);
    let yaml = &got.texts["structure.yaml"];
    assert!(yaml.contains("yard.glb") && !yaml.contains("someone"), "{yaml}");

    put(sources, "structure.yaml", b"file: ../../secret.glb\norigin: yard.glb\n");
    assert!(documents(sources).unwrap_err().to_string().contains("not the map's own mesh"));
}

#[test]
fn a_building_is_taken_with_its_file_and_names_no_other_path() {
    let dir = tempfile::tempdir().unwrap();
    let list = |key: &str, file: &str| {
        let mut placed = Placements::default();
        let building = Building { key: key.into(), name: "temple".into(), file: file.into() };
        placed.add_building(&building, Stand { at: [0.0; 3], turn: 0.0 }, None).unwrap();
        put(dir.path(), "placed.toml", placed.to_toml().as_bytes());
        documents(dir.path())
    };
    let why = list("temple-1", "temple.building.yaml").unwrap_err().to_string();
    assert!(why.contains("temple.building.yaml is not in the map's package"), "{why}");
    put(dir.path(), "temple.building.yaml", b"version: 1\n");
    let got = list("temple-1", "temple.building.yaml").unwrap();
    assert_eq!(got.texts.keys().collect::<Vec<_>>(), ["placed.toml", "temple.building.yaml"]);
    for (key, file) in
        [("../temple", "temple.building.yaml"), ("temple-1", "../temple.building.yaml"), ("temple-1", "sky.json")]
    {
        assert!(list(key, file).unwrap_err().to_string().contains("is not a building"), "{key} {file}");
    }
}

#[test]
fn another_version_of_the_game_says_which_is_newer() {
    let ours = Builders { starter: 12, stage: 30 };
    assert_eq!(other_version("Field", ours, ours), None);
    let why = |starter, stage| other_version("Field", Builders { starter, stage }, ours).unwrap();
    assert_eq!(why(13, 30), "Field was shared from a newer version of the game. Update to play it.");
    assert!(why(12, 31).contains("newer"));
    assert!(why(11, 30).contains("older version"));
}

#[test]
fn light_baked_for_these_very_bytes_is_left_out() {
    let data = tempfile::tempdir().unwrap();
    let bytes = fixture::fixture();
    let map = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
    let (name, checksum) = (map.header().name.clone(), map.header().checksum);
    let baked = || has_baked_light(data.path(), &bytes).unwrap();
    let bake = |bsp: u16, checksum: u32, state: &[u8]| {
        let state = Sha256::of(state);
        let m = lightmap_bundle::Manifest::new(&name, checksum, 1, bsp, state, "draft", 1, Vec::new());
        let at = lightmap_bundle::path_for(data.path(), &name, bsp, &state);
        hostfs::create_dir_all(at.parent().unwrap()).unwrap();
        Bundle::halo2(m, Vec::new()).write(&at).unwrap();
    };
    assert!(!baked(), "nothing was baked");
    bake(0, checksum ^ 1, b"before it was changed");
    bake(1, checksum, b"another structure");
    assert!(!baked());
    bake(0, checksum, b"now");
    assert!(baked());
}

fn few_maps(stem: &str) -> std::result::Result<Vec<u8>, String> {
    match stem {
        "gone" => Err("no such map".to_owned()),
        _ => Ok(stem.to_ascii_lowercase().into_bytes()),
    }
}

fn discs(want: Option<&BTreeMap<String, Sha256>>) -> Discs<'_> {
    Discs { read: &few_maps, title: "Field", want, seen: RefCell::default(), wrong: RefCell::default() }
}

#[test]
fn a_disc_is_the_maker_s_or_says_what_is_not() {
    let maker = discs(None);
    maker.get("Shared").unwrap();
    // One a build can do without is no fault of the disc.
    assert!(maker.get("gone").is_err());
    maker.told(Ok(())).unwrap();
    let mut had = maker.seen.take();
    assert_eq!(had.keys().collect::<Vec<_>>(), ["shared"]);

    let same = discs(Some(&had));
    same.get("shared").unwrap();
    assert!(same.get("lockout").is_err(), "the maker's build did without it, so this one does");
    same.told(Ok(())).unwrap();

    had.insert("shared".into(), Sha256::of(b"another"));
    had.insert("gone".into(), Sha256::of(b"gone"));
    let other = discs(Some(&had));
    // The build goes on without it, and it is said all the same.
    assert!(other.get("shared").is_err());
    let why = other.told(Ok(())).unwrap_err().to_string();
    assert_eq!(why, "Field needs shared as it is on the maker's disc, and yours is another version.");
    assert!(other.get("gone").is_err());
    let why = other.told(Err::<(), _>(Error::Stopped)).unwrap_err().to_string();
    assert!(why.starts_with("Field needs gone from the Halo 2 disc"), "{why}");
}

#[test]
fn what_cannot_be_shared_says_why_before_anything_is_built() {
    let data = tempfile::tempdir().unwrap();
    assert!(share(data.path(), "field", &TOOLS).unwrap_err().to_string().contains("no valid package field"));
    assert_eq!(copy_of(data.path(), "field"), None);

    let maps = store::maps_dir(data.path());
    let map = fixture::fixture();
    let mut m = Manifest::retail("field", Sha256::of(&map));
    (m.base.sha256, m.base.derived) = (None, true);
    m.package.name = "Field".into();
    m.patches = vec![Layer { file: "field.map".into(), sha256: Sha256::of(&map) }];
    let dir = store::write_package(&maps, "field", &m, &[("field.map", &map)], false).unwrap();
    let why = || share(data.path(), "field", &TOOLS).unwrap_err().to_string();
    assert!(why().contains("not made with New map"), "{}", why());
    put(&dir, "report.json", br#"{"kind": "multiplayer", "template": "ground"}"#);
    // It gets as far as the disc, and leaves nothing behind.
    assert!(why().contains("coagulation"), "{}", why());
    assert_eq!(std::fs::read_dir(data.path().join(WORK)).unwrap().count(), 0);
    let recipe = Template::named(crate::FIRST).unwrap().land.unwrap().recipe().unwrap();
    put(&dir.join("sources/field"), "terrain.json", recipe.text().unwrap().as_bytes());
    assert!(why().contains("ground of Field was changed"), "{}", why());
}

#[test]
fn a_stranger_s_file_is_no_recipe() {
    let data = tempfile::tempdir().unwrap();
    let why = build(b"daeh", data.path(), &TOOLS).unwrap_err().to_string();
    assert!(why.starts_with("this map's recipe can't be used"), "{why}");
}
