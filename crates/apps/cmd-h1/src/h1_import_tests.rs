use super::*;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("h2-h1import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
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
fn discovers_halo1_iso_beside_the_game_disc() {
    let d = scratch("discover");
    let game = d.join("halo2.iso");
    std::fs::write(&game, b"game").unwrap();
    assert_eq!(discover(&game), None);
    // Not a Halo 1 disc and not named so: not it.
    std::fs::write(d.join("other.iso"), b"junk").unwrap();
    std::fs::write(d.join("mappack.iso"), b"junk").unwrap();
    assert_eq!(discover(&game), None);
    std::fs::write(d.join("HALO1.ISO"), b"named").unwrap();
    assert_eq!(discover(&game), Some(d.join("HALO1.ISO")));
    // The game disc itself never is.
    assert_eq!(discover(&d.join("HALO1.ISO")), None);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn discovers_a_halo1_disc_by_its_xbe_under_another_name() {
    let d = scratch("discover-xbe");
    let game = d.join("halo2.iso");
    std::fs::write(&game, b"game").unwrap();
    std::fs::write(
        d.join("combat evolved.iso"),
        h1_map::testing::campaign_disc(),
    )
    .unwrap();
    assert_eq!(discover(&game), Some(d.join("combat evolved.iso")));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_converter_without_a_halo1_disc_says_why_and_writes_nothing() {
    use workspace::Converter as _;
    let d = scratch("auto-none");
    let game = d.join("halo2.iso");
    std::fs::write(&game, b"game").unwrap();
    let data = d.join("data");
    let conv = package::Halo1 {
        game_disc: game.clone(),
        data: data.clone(),
        force: false,
    };
    let spec = workspace::ConvertSpec::parse(b"converter = \"halo1\"\n").unwrap();
    let why = conv.input(&spec).unwrap_err();
    assert!(why.contains("no Halo 1 disc"), "{why}");
    // Multiplayer can use an existing extraction with the game disc removed.
    let h1 = d.join("halo1.iso");
    std::fs::write(&h1, h1_map::testing::campaign_disc()).unwrap();
    assert_eq!(conv.input(&spec).unwrap().path, h1);
    std::fs::remove_file(&game).unwrap();
    assert_eq!(conv.input(&spec).unwrap().path, h1);
    assert!(!data.exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_converter_is_one_unit_and_takes_no_settings() {
    use workspace::Converter as _;
    let d = scratch("auto-unit");
    let conv = package::Halo1 {
        game_disc: d.join("halo2.iso"),
        data: d.join("data"),
        force: false,
    };
    let input = workspace::Input {
        path: d.join("halo1.iso"),
        label: "halo1.iso".into(),
        identity: String::new(),
    };
    let spec = workspace::ConvertSpec::parse(b"converter = \"halo1\"\n").unwrap();
    let units = conv.units(&input, &spec).unwrap();
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].name, package::UNIT);
    assert_eq!(
        units[0].output.as_deref(),
        Some(content::store::tags_root(&d.join("data")).join("halo1").join("sources.txt").as_path())
    );
    assert!(!conv.kept(&spec), "an empty data root holds no import");
    let spec = workspace::ConvertSpec::parse(
        b"converter = \"halo1\"\n[settings]\nhalo2_assets = false\n",
    )
    .unwrap();
    let why = conv.units(&input, &spec).unwrap_err();
    assert!(why.contains("halo2_assets"), "{why}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_default_ce_folders_are_h1pc_then_h1pcce_beside_the_halo_2_disc() {
    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("halo2.iso");
    assert!(crate::h1_cmd::default_ce_dirs(&iso).is_empty());
    std::fs::create_dir(d.path().join("halo1-ce")).unwrap();
    assert!(crate::h1_cmd::default_ce_dirs(&iso).is_empty(), "halo1-ce is no longer read");
    std::fs::create_dir(d.path().join("h1pcce")).unwrap();
    assert_eq!(crate::h1_cmd::default_ce_dirs(&iso), [d.path().join("h1pcce")]);
    std::fs::create_dir(d.path().join("h1pc")).unwrap();
    assert_eq!(
        crate::h1_cmd::default_ce_dirs(&iso),
        [d.path().join("h1pc"), d.path().join("h1pcce")]
    );
}

// ---- the tag store import (docs/games/h1/asset-store.md, slice 5) ----

mod store_import {
    use crate::h1_store_import::{LevelResult, Request, errors_text, import};
    use std::path::{Path, PathBuf};

    /// The data root of the real-data tests: `$H1_IMPORT_DATA` (a data root
    /// with Halo 2 extracted into its store, imported into), else a
    /// temporary one with no Halo 2, where every level's Halo 2 templates
    /// are missing keys and so named errors.
    fn data_root(name: &str) -> (PathBuf, bool) {
        match std::env::var_os("H1_IMPORT_DATA") {
            Some(d) => (PathBuf::from(d), true),
            None => (super::scratch(name), false),
        }
    }

    fn h2_disc() -> PathBuf {
        PathBuf::from(std::env::var("H2_DISC").expect("H2_DISC names the Halo 2 disc"))
    }

    /// Every level is listed or named: an entry in the store, or its error
    /// in `errors.txt` and in the report.
    fn every_level_is_entered_or_named(data: &Path, sum: &crate::h1_store_import::Summary) {
        let store = h1_store::Store::open(boot::store_status::root(data)).unwrap();
        for s in &sum.sources {
            match &s.result {
                LevelResult::Entered => assert!(store.level(&s.stem).is_some(), "{}", s.stem),
                LevelResult::Refused(why) => {
                    assert!(!why.is_empty(), "{}: refused with no error named", s.stem);
                    assert!(store.level(&s.stem).is_none(), "{}", s.stem);
                    assert!(
                        store.refused_levels().contains_key(&s.stem)
                            || errors_text(&store).contains(&s.stem),
                        "{} is not in errors.txt",
                        s.stem
                    );
                }
                LevelResult::Skipped(_) => {}
            }
        }
    }

    /// Custom Edition maps (`$H1_CE_DIR`, with `bitmaps.map`, `sounds.map`
    /// and `loc.map` beside them): each level is entered or named, the
    /// PC-only maps' `mod2` models and bitmaps read, and a second import
    /// converts nothing.
    ///
    /// `H1_CE_DIR=.../h1pc H1_IMPORT_DATA=... cargo xtask test
    /// -p cmd-h1 --disc -E 'test(store_import::ce)'`
    #[test]
    #[ignore = "reads Custom Edition maps ($H1_CE_DIR) and optionally an extracted store ($H1_IMPORT_DATA)"]
    fn ce_levels_are_entered_or_named_and_a_second_import_converts_nothing() {
        let dir = PathBuf::from(std::env::var("H1_CE_DIR").expect("H1_CE_DIR"));
        let (data, halo2) = data_root("store-ce");
        let h2 = data.join("no-halo2.iso");
        let ce = [dir];
        let req = Request {
            iso: None,
            ce: &ce,
            data: &data,
            h2_disc: &h2,
            force: false,
            only: &[],
            need_halo2: halo2,
            dry_run: false,
            verify_memo: false,
        };
        let sum = import(&req, &mut |s| println!("{s}")).unwrap();
        assert!(!sum.sources.is_empty());
        every_level_is_entered_or_named(&data, &sum);
        // The PC-only maps' `mod2` models and uncompressed bitmaps are read:
        // neither is a named error.
        let store = h1_store::Store::open(boot::store_status::root(&data)).unwrap();
        let text = errors_text(&store);
        println!("{text}");
        assert!(!text.contains("no converter handles mod2"), "mod2 is read: {text}");
        assert!(!text.contains("neither swizzled nor linear"), "CE bitmaps are read: {text}");
        drop(store);
        let again = import(&req, &mut |_| {}).unwrap();
        for s in &again.sources {
            assert_eq!(s.counts, crate::h1_store_import::Counts::default(), "{}", s.stem);
            assert!(matches!(s.result, LevelResult::Skipped(_)), "{}: {:?}", s.stem, s.result);
        }
    }

    /// The disc, then the Custom Edition maps: the disc imports with an
    /// entry or named errors per level, the CE maps add the PC-only levels
    /// and skip the rest, a second import converts nothing.
    ///
    /// `H1_ISO=disc/halo1.iso H1_CE_DIR=... H2_DISC=disc/halo2.iso cargo
    /// xtask test -p cli --disc -E 'test(store_import::disc)'`
    #[test]
    #[ignore = "reads the Halo 1 disc ($H1_ISO), Custom Edition maps ($H1_CE_DIR) and the Halo 2 disc ($H2_DISC)"]
    fn disc_then_ce_levels_are_entered_or_named_and_a_second_import_converts_nothing() {
        let iso = PathBuf::from(std::env::var("H1_ISO").expect("H1_ISO"));
        let ce = [PathBuf::from(std::env::var("H1_CE_DIR").expect("H1_CE_DIR"))];
        let (data, halo2) = data_root("store-disc");
        let h2 = h2_disc();
        let req = Request {
            iso: Some(&iso),
            ce: &ce,
            data: &data,
            h2_disc: &h2,
            force: false,
            only: &[],
            need_halo2: halo2,
            dry_run: false,
            // Every tag the memo would put is converted too and compared
            // ("Conversion memo"): a map sharing a shader or an object
            // with an earlier one puts the same keys, inputs and bytes.
            verify_memo: true,
        };
        let sum = import(&req, &mut |s| println!("{s}")).unwrap();
        assert_eq!(sum.memo_mismatches, Vec::<String>::new());
        every_level_is_entered_or_named(&data, &sum);
        let disc = sum
            .sources
            .iter()
            .filter(|s| s.kind == h1_store::SourceKind::Disc)
            .count();
        assert!(disc >= 10, "the disc's ten campaign levels and its multiplayer maps");
        assert!(
            sum.sources
                .iter()
                .all(|s| !s.kind.is_pc_file()
                    || !sum.skipped.iter().any(|k| k.stem == s.stem)),
            "a CE map the disc has is skipped, not imported"
        );
        let again = import(&req, &mut |_| {}).unwrap();
        for s in &again.sources {
            assert!(matches!(s.result, LevelResult::Skipped(_)), "{}: {:?}", s.stem, s.result);
        }
    }
}
