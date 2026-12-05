use super::*;
use h1store::{Error as StoreError, Refs};
use map::build::Block;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

fn built(game: Game, path: &str, marker: u8) -> Built {
    let key = TagKey::new(FourCC(*b"bitm"), format!("{}{path}", game.prefix()));
    let root = Block::new(vec![0, 0, 0, 0, 0, 0, 0, marker]);
    Built::new_in(game, key, &root, &[], None, &Refs::new(), None).unwrap()
}

#[test]
fn the_arguments_are_a_disc_maps_a_data_root_and_two_switches() {
    let a = parse(&s(&["x.iso", "--map", "Guardian", "--map", "riverworld", "--data", "d", "--force", "--dry-run"]))
        .unwrap();
    assert_eq!(a.iso, Some("x.iso".into()));
    assert_eq!(a.maps, s(&["guardian", "riverworld"]));
    assert_eq!(a.data, Some("d".into()));
    assert!(a.force && a.dry_run);
    assert_eq!(a.disc, None);
    let with = parse(&s(&["--disc", "h2.iso"])).unwrap();
    assert_eq!(with.disc, Some("h2.iso".into()));
    assert!(parse(&s(&["--disc"])).is_err());
    let none = parse(&[]).unwrap();
    assert_eq!((none.iso, none.maps.is_empty(), none.force), (None, true, false));
    assert!(parse(&s(&["--map"])).is_err());
    assert!(parse(&s(&["--bogus"])).is_err());
    assert!(parse(&s(&["a.iso", "b.iso"])).is_err());
}

#[test]
fn a_halo3_store_keeps_halo3_keys_in_its_own_folder_and_refuses_halo1_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let src = source_of("Guardian");
    assert_eq!(src.stem, "guardian");
    let a = built(Game::Halo3, "levels\\a", 1);
    // The own key is no Halo 2 template.
    assert!(a.templates.is_empty());
    {
        let mut sink = StoreSink { store: &mut store, source: &src };
        assert!(matches!(sink.put(&a), Ok(Outcome::New)));
        assert!(matches!(sink.put(&a), Ok(Outcome::Reused { .. })));
        let h1 = built(Game::Halo1, "levels\\a", 1);
        let e = sink.put(&h1).unwrap_err();
        assert!(matches!(e, h3_assets::Error::Store(StoreError::NotOwn { game: Game::Halo3, .. })), "{e}");
    }
    store.commit().unwrap();
    assert!(dir.path().join("halo3").join("index").is_file());
    assert!(!dir.path().join("halo1").exists());
    assert!(Store::read_revision_of(Game::Halo3, dir.path()).is_some());
    assert!(Store::read_revision(dir.path()).is_none());
    // Opened again, the keys and the game's files are read back.
    let again = Store::open_game(Game::Halo3, dir.path()).unwrap();
    assert_eq!(again.keys().count(), 1);
    assert!(again.keys().all(|k| Game::Halo3.owns(k)));
}

#[test]
fn a_halo1_store_is_unchanged_and_refuses_halo3_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.game(), Game::Halo1);
    let src = source_of("a10");
    let b = built(Game::Halo3, "x", 1);
    let e = store.put_built(&src, CONVERTER, &b).unwrap_err();
    assert!(matches!(e, StoreError::NotOwn { game: Game::Halo1, .. }), "{e}");
}

/// The disc tier: Guardian into an empty store. Every bitmap and the
/// structure BSP convert or are named errors, a second import reuses
/// every key, and no level is entered.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_imports_into_a_temp_store() {
    let iso = std::env::var_os("H3_ISO")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::repo_root().join("disc").join("halo3.iso"));
    if !iso.is_file() {
        eprintln!("skipped: no Halo 3 disc (set H3_ISO)");
        return;
    }
    let data = tempfile::tempdir().unwrap();
    let maps = s(&["guardian"]);
    let h2 = std::env::var_os("H2_DISC")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::repo_root().join("disc").join("halo2.iso"));
    if !h2.is_file() {
        eprintln!("skipped: no Halo 2 disc (set H2_DISC)");
        return;
    }
    let req = Request {
        iso: &iso,
        data: data.path(),
        h2_disc: &h2,
        maps: &maps,
        force: false,
        dry_run: false,
    };
    let sum = import(&req, &mut |l| eprintln!("{l}")).unwrap();
    let m = &sum.maps[0];
    assert!(!m.skipped);
    assert!(m.bitmaps.new > 0, "no bitmap converted");
    assert!(m.bsps.new >= 2, "no structure BSP converted: {:?}", m.errors);
    // The refusals are named errors, each under a halo3 key.
    assert!(m.errors.iter().all(|(k, why)| Game::Halo3.owns(k) && !why.is_empty()));
    eprintln!(
        "guardian: {} bitmaps, {} structure tags, {} errors",
        m.bitmaps.new,
        m.bsps.new,
        m.errors.len()
    );

    let root = content::store::tags_root(data.path());
    let store = Store::open_game(Game::Halo3, &root).unwrap();
    let keys = store.keys().count();
    // Names that fold to one key are one key: never more keys than puts.
    assert!(keys > 0 && keys <= m.bitmaps.new + m.bsps.new);
    assert!(store.keys().all(|k| Game::Halo3.owns(k)));
    assert_eq!(error_count(&store), m.errors.len());
    assert_eq!(store.level_names().len(), 0, "no level is entered yet");
    assert_eq!(store.converter().as_deref(), Some(converter_version().as_str()));
    drop(store);

    // Again: skipped as imported; forced, every key is reused and the errors are the same.
    let again = import(&req, &mut |_| {}).unwrap();
    assert!(again.maps[0].skipped);
    let forced = import(&Request { force: true, ..req }, &mut |_| {}).unwrap();
    let f = &forced.maps[0];
    assert_eq!((f.bitmaps.new, f.bsps.new), (0, 0));
    assert!(f.bitmaps.reused >= m.bitmaps.new && f.bsps.reused >= m.bsps.new);
    assert_eq!(f.errors.len(), m.errors.len());
    let store = Store::open_game(Game::Halo3, &root).unwrap();
    assert_eq!(store.keys().count(), keys);
}
