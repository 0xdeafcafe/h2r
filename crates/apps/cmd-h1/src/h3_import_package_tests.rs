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
    };
    let why = conv.input(&spec()).unwrap_err();
    assert!(why.contains("no Halo 3 disc"), "{why}");
    // With one but a game "disc" that is no image: the reason, nothing written.
    std::fs::write(d.join("halo3.iso"), b"h3").unwrap();
    let why = conv.input(&spec()).unwrap_err();
    assert!(why.contains("not a disc image"), "{why}");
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
    };
    // Not beside the game disc: not found by name...
    assert!(conv.input(&spec()).unwrap_err().contains("no Halo 3 disc"));
    // ...but found by the scan, it is the input (the game "disc" is no
    // image here, so the next check is the one that stops it).
    conv.iso = Some(iso);
    assert!(conv.input(&spec()).unwrap_err().contains("not a disc image"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_converter_has_a_unit_per_multiplayer_map_of_the_disc_and_takes_no_settings() {
    let d = scratch("units");
    let conv = Halo3 {
        game_disc: d.join("halo2.iso"),
        data: d.join("data"),
        force: false,
        iso: None,
    };
    let input = Input {
        path: d.join("halo3.iso"),
        label: "halo3.iso".into(),
        identity: String::new(),
    };
    // No disc: no units, named.
    assert!(conv.units(&input, &spec()).is_err());
    std::fs::write(&input.path, crate::h3_store_import::tests::fixture_disc(&crate::h3_store_import::tests::retail_listing())).unwrap();
    let units = conv.units(&input, &spec()).unwrap();
    let names: Vec<&str> = units.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, crate::h3_store_import::tests::RETAIL_MULTIPLAYER);
    assert_eq!(
        units[0].output.as_deref(),
        Some(
            content::store::tags_root(&d.join("data"))
                .join("halo3")
                .join("sources.txt")
                .as_path()
        )
    );
    assert_eq!(conv.name(), "halo3");
    assert_eq!(conv.version(), converter_version());
    assert!(!conv.kept(&spec()), "an empty data root holds no import");
    let with = ConvertSpec::parse(b"converter = \"halo3\"\n[settings]\nmaps = [\"a\"]\n").unwrap();
    assert!(conv.units(&input, &with).unwrap_err().contains("maps"));
    let _ = std::fs::remove_dir_all(&d);
}
