use super::*;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("h2-h3import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn spec() -> ConvertSpec {
    ConvertSpec::parse(b"converter = \"halo3\"\n").unwrap()
}

#[test]
fn auto_import_can_be_switched_off() {
    assert!(auto_enabled_with(false, None));
    assert!(auto_enabled_with(false, Some("1")));
    assert!(!auto_enabled_with(true, None));
    for v in ["0", "false", "No", " off "] {
        assert!(!auto_enabled_with(false, Some(v)), "{v}");
    }
}

#[test]
fn discovers_halo3_iso_beside_the_game_disc_in_any_case() {
    let d = scratch("discover");
    let game = d.join("halo2.iso");
    std::fs::write(&game, b"game").unwrap();
    std::fs::write(d.join("halo1.iso"), b"other").unwrap();
    assert_eq!(discover(&game), None);
    std::fs::write(d.join("Halo3.ISO"), b"h3").unwrap();
    assert_eq!(discover(&game), Some(d.join("Halo3.ISO")));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_converter_without_a_halo3_disc_says_why_and_writes_nothing() {
    let d = scratch("none");
    let game = d.join("halo2.iso");
    std::fs::write(&game, b"game").unwrap();
    let data = d.join("data");
    let conv = Halo3 {
        game_disc: game,
        data: data.clone(),
        force: false,
        iso: None,
        loose: None,
        defer: Defer::Nothing,
        ..Halo3::default()
    };
    let why = conv.input(&spec()).unwrap_err();
    assert!(why.contains("no Halo 3 disc"), "{why}");
    // The game path locates the Halo 3 image. The conversion reads
    // Halo 2 tags from the store and never opens that path as a disc.
    std::fs::write(d.join("halo3.iso"), b"h3").unwrap();
    assert_eq!(conv.input(&spec()).unwrap().path, d.join("halo3.iso"));
    assert!(!data.exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// A Halo 3 disc the caller found in a subfolder is the input: the lookup
/// does not stop at the Halo 2 disc's own folder.
#[test]
fn a_disc_found_by_the_caller_is_used_where_it_lies() {
    let d = scratch("found");
    let game = d.join("halo2.iso");
    std::fs::write(&game, b"game").unwrap();
    let sub = d.join("h3");
    std::fs::create_dir_all(&sub).unwrap();
    let iso = sub.join("whatever.iso");
    std::fs::write(&iso, b"h3").unwrap();
    let mut conv = Halo3 {
        game_disc: game,
        data: d.join("data"),
        force: false,
        iso: None,
        loose: None,
        defer: Defer::Nothing,
        ..Halo3::default()
    };
    // Not beside the game disc: not found by name...
    assert!(conv.input(&spec()).unwrap_err().contains("no Halo 3 disc"));
    // ...but found by the scan, it is the input.
    conv.iso = Some(iso.clone());
    assert_eq!(conv.input(&spec()).unwrap().path, iso);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_run_for_one_level_forgets_only_that_one() {
    let conv = Halo3 { defer: Defer::AllBut(["guardian".to_owned()].into()), ..Halo3::default() };
    assert!(conv.again("guardian") && !conv.again("chill"));
    assert!(conv.defer.defers("chill", None) && !conv.defer.defers("guardian", None));
    assert!(Halo3::default().again("chill"), "a run for all of them forgets them all");
}

#[test]
fn the_converter_has_a_unit_per_playable_map_and_takes_no_settings() {
    let d = scratch("units");
    let conv = Halo3 {
        game_disc: d.join("halo2.iso"),
        data: d.join("data"),
        force: false,
        iso: None,
        loose: None,
        defer: Defer::Nothing,
        ..Halo3::default()
    };
    let input = Input {
        path: d.join("halo3.iso"),
        label: "halo3.iso".into(),
        identity: String::new(),
    };
    // No disc: no units, named.
    assert!(conv.units(&input, &spec()).is_err());
    std::fs::write(&input.path, h3_import::fixtures::fixture_disc(&h3_import::fixtures::retail_listing())).unwrap();
    let units = conv.units(&input, &spec()).unwrap();
    let names: Vec<&str> = units.iter().map(|u| u.name.as_str()).collect();
    use h3_import::fixtures::{RETAIL_MISSIONS, RETAIL_MULTIPLAYER};
    assert_eq!(names, [RETAIL_MULTIPLAYER.as_slice(), RETAIL_MISSIONS.as_slice()].concat());
    let root = content::store::tags_root(&conv.data).join("halo3");
    std::fs::create_dir_all(root.join("levels")).unwrap();
    let sources = root.join("sources.txt");
    std::fs::write(&sources, b"index").unwrap();
    let first = units[0].output.as_deref().unwrap();
    assert_eq!(first, root.join("levels/chill.toml"));
    assert!(!conv.output_exists(first));
    std::fs::write(first, b"registered").unwrap();
    assert!(!conv.output_exists(first), "an entry with no texture pack is imported again");
    let pack = conv.data.join("materials/chill-bsp0/textures.h2tp");
    std::fs::create_dir_all(pack.parent().unwrap()).unwrap();
    std::fs::write(&pack, b"index").unwrap();
    assert!(conv.output_exists(first));
    assert!(!conv.output_exists(units[1].output.as_deref().unwrap()));
    std::fs::remove_file(sources).unwrap();
    assert!(!conv.output_exists(first));
    assert_eq!(conv.name(), "halo3");
    assert_eq!(conv.version(), converter_version());
    assert!(!conv.kept(&spec()), "an empty data root holds no import");
    let with = ConvertSpec::parse(b"converter = \"halo3\"\n[settings]\nmaps = [\"a\"]\n").unwrap();
    assert!(conv.units(&input, &with).unwrap_err().contains("maps"));
    let _ = std::fs::remove_dir_all(&d);
}

/// The loose maps beside the disc (`h3x/`) are units with the disc's maps,
/// and part of the input: one added or changed is a new identity. With no
/// disc, the refusal names them.
#[test]
fn loose_maps_beside_the_disc_are_units_and_part_of_the_input() {
    use h3_import::fixtures::{fixture_disc, h3_header, retail_listing};
    let d = scratch("loose");
    let game = d.join("halo2.iso");
    std::fs::write(&game, b"game").unwrap();
    let h3x = d.join("h3x");
    std::fs::create_dir_all(&h3x).unwrap();
    std::fs::write(h3x.join("armory.map"), h3_header(1)).unwrap();
    let conv = Halo3 { game_disc: game, data: d.join("data"), force: false, iso: None, loose: None, defer: Defer::Nothing, ..Halo3::default() };
    assert_eq!(conv.loose_maps(), [h3x.join("armory.map")]);
    let why = conv.input(&spec()).unwrap_err();
    assert!(why.contains("no Halo 3 disc") && why.contains("armory.map"), "{why}");
    std::fs::write(d.join("halo3.iso"), fixture_disc(&retail_listing())).unwrap();
    let input = conv.input(&spec()).unwrap();
    assert!(input.identity.contains("armory.map:size="), "{}", input.identity);
    // No path is in it: the loose maps moved to another folder are the same input.
    assert!(!input.identity.contains(&*h3x.to_string_lossy()), "{}", input.identity);
    std::fs::rename(&h3x, d.join("dlc")).unwrap();
    assert_eq!(conv.input(&spec()).unwrap().identity, input.identity);
    std::fs::rename(d.join("dlc"), &h3x).unwrap();
    let names: Vec<String> = conv.units(&input, &spec()).unwrap().into_iter().map(|u| u.name).collect();
    assert!(names.contains(&"armory".to_owned()) && names.contains(&"guardian".to_owned()), "{names:?}");
    // A new loose map changes the input.
    std::fs::write(h3x.join("sandbox.map"), h3_header(1)).unwrap();
    assert_ne!(conv.input(&spec()).unwrap().identity, input.identity);
    // A loose map named like a disc map is refused, naming both.
    std::fs::write(h3x.join("guardian.map"), h3_header(1)).unwrap();
    let e = conv.units(&input, &spec()).unwrap_err();
    assert!(e.contains("one name cannot be two maps"), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}

/// Before boot a stale map with its entry in place, multiplayer or
/// campaign, converts later; a map never imported (the menu could not list
/// it) converts now. The later run converts only its own.
#[test]
fn the_start_leaves_stale_levels_for_later() {
    let d = scratch("defer");
    let entry = d.join("010_jungle.toml");
    let mp = d.join("guardian.toml");
    let start = Defer::Stale;
    assert!(!start.defers("010_jungle", Some(&entry)), "never imported: converts now");
    std::fs::write(&entry, b"level").unwrap();
    std::fs::write(&mp, b"level").unwrap();
    assert!(start.defers("010_jungle", Some(&entry)));
    assert!(start.defers("010_JUNGLE", Some(&entry)), "stems in any case");
    assert!(start.defers("guardian", Some(&mp)), "multiplayer converts after boot too");
    assert!(!start.defers("guardian", Some(&d.join("sandtrap.toml"))), "never imported: converts now");
    assert!(!start.defers("010_jungle", None));
    assert!(!Defer::Nothing.defers("010_jungle", Some(&entry)));
    let later = Defer::AllBut(["020_base".to_owned()].into());
    assert!(later.defers("010_jungle", Some(&entry)));
    assert!(later.defers("guardian", Some(&mp)));
    assert!(!later.defers("020_base", None));
    let _ = std::fs::remove_dir_all(&d);
}

/// Each map is stamped as its own import ends, before the next map starts:
/// a run stopped part way keeps the maps it finished. An import that could
/// not start leaves its map and the rest for the next run.
#[test]
fn each_map_is_done_as_its_import_ends() {
    let report = |stem: &str| h3_import::h3_store_import::MapReport { stem: stem.to_owned(), ..Default::default() };
    let batches: Vec<Vec<String>> = ["guardian", "010_jungle", "riverworld", "sandtrap"]
        .iter()
        .map(|m| vec![(*m).to_owned()])
        .collect();
    let events = std::cell::RefCell::new(Vec::new());
    let mut one = |maps: &[String], _: &mut dyn FnMut(String)| -> anyhow::Result<Summary> {
        events.borrow_mut().push(format!("import {}", maps.join(",")));
        if maps[0] == "riverworld" {
            anyhow::bail!("Halo 2 is not extracted");
        }
        Ok(Summary { maps: maps.iter().map(|m| report(m.as_str())).collect(), shared: Vec::new() })
    };
    let mut said = Vec::new();
    convert_batches(&batches, &mut one, &mut |l| said.push(l), &mut |name, r| {
        events.borrow_mut().push(format!("done {name} {}", r.is_ok()));
    }, &|| false);
    assert_eq!(
        events.into_inner(),
        ["import guardian", "done guardian true", "import 010_jungle", "done 010_jungle true", "import riverworld"]
    );
    assert_eq!(said, ["halo3: not imported: Halo 2 is not extracted"]);
}
