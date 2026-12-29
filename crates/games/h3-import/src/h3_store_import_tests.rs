use super::*;
use std::fs::File;
use std::io::BufReader;
use h1_store::{Error as StoreError, Refs};
use map::build::Block;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

#[test]
fn a_loss_is_saved_quietly_but_a_failed_report_write_is_visible() {
    let dir = tempfile::tempdir().unwrap();
    let mut map = MapReport { stem: "guardian".into(), ..MapReport::default() };
    map.losses.push(Loss {
        level: map.stem.clone(),
        tag: "test.rmsh".into(),
        why: "drawn diffuse only".into(),
    });
    let mut lines = Vec::new();
    say_losses(dir.path(), std::iter::once(&map), false, &mut |s| lines.push(s));
    assert!(lines.is_empty(), "{lines:?}");
    let path = dir.path().join("halo3/losses.txt");
    assert!(std::fs::read_to_string(&path).unwrap().contains("test.rmsh: drawn diffuse only"));
    say_losses(dir.path(), std::iter::once(&map), true, &mut |s| lines.push(s));
    assert!(lines.iter().any(|s| s.contains("test.rmsh: drawn diffuse only")));
    lines.clear();
    // A file cannot serve as the report directory.
    say_losses(&path, std::iter::once(&map), false, &mut |s| lines.push(s));
    assert!(lines.iter().any(|s| s.contains("not written")));
}

fn built(game: Game, path: &str, marker: u8) -> Built {
    let key = TagKey::new(FourCC(*b"bitm"), format!("{}{path}", game.prefix()));
    let root = Block::new(vec![0, 0, 0, 0, 0, 0, 0, marker]);
    Built::new_in(game, key, &root, &[], None, &Refs::new(), None).unwrap()
}

#[test]
fn rejected_tags_survive_cache_writes_from_other_sources() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    begin_import(&mut store, "h3.test", false).unwrap();
    let asset = built(Game::Halo3, "levels\\shared", 1);
    let key = &asset.tag.key;
    let other = source_of("chill", LevelKind::Multiplayer);
    store.record_error("guardian", key, "missing source variant").unwrap();
    store.record_error("shared-cast", key, "missing character texture").unwrap();
    for _ in 0..2 {
        store.put_built(&other, 1, &asset).unwrap();
        assert!(store.is_errored_in("guardian", key));
        assert!(store.is_errored_in("shared-cast", key));
        assert!(!store.is_errored_in("chill", key));
    }
    store.clear_level_errors("guardian");
    store.put_built(&source_of("guardian", LevelKind::Multiplayer), 1, &asset).unwrap();
    assert!(!store.is_errored_in("guardian", key));
    assert!(store.is_errored_in("shared-cast", key));
    store.start_import("other", false);
    store.put_built(&other, 1, &asset).unwrap();
    assert!(!store.is_errored(key));
}

#[test]
fn rejected_tags_survive_cache_hits_and_clear_on_successful_reconversion() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let k = built(Game::Halo3, "levels\\missing", 1).tag.key;
    store.record_error("guardian", &k, "missing texture").unwrap();
    store.record_error("other", &k, "unrelated").unwrap();
    let mut actor = MapReport { stem: "shared-cast".into(), ..MapReport::default() };
    actor.level.unmapped.push((k.clone(), "missing rig".into()));
    let mut fresh = Summary { maps: vec![], shared: vec![actor] };
    assert!(fresh.check_complete().is_err());
    assert!(!fresh.shared[0].line().contains("level refused"));
    cast_diagnostics(&mut store, &mut fresh.shared, true).unwrap();
    store.commit().unwrap();
    drop(store);
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let hit = MapReport::cached(&store, "guardian");
    assert!(hit.skipped && hit.line().contains("1 unresolved"));
    assert_eq!(hit.errors, [(k.clone(), "missing texture".into())]);
    let mut cached = Summary { maps: vec![hit], shared: Vec::new() };
    cast_diagnostics(&mut store, &mut cached.shared, false).unwrap();
    assert_eq!(cached.rejection_count(), 2);
    unit_result(&cached, "guardian").unwrap();
    let why = cached.check_complete().unwrap_err().to_string();
    assert!(why.contains("guardian") && why.contains("shared-cast") && !why.contains("other"), "{why}");
    store.clear_level_errors("guardian");
    cast_diagnostics(&mut store, &mut Vec::new(), true).unwrap();
    let mut clean = Summary { maps: vec![MapReport::cached(&store, "guardian")], shared: vec![] };
    cast_diagnostics(&mut store, &mut clean.shared, false).unwrap();
    clean.check_complete().unwrap();
    assert!(store.is_errored_in("other", &k));
}

#[test]
fn incomplete_import_keeps_both_map_failures_and_entered_tag_rejections() {
    let mut entered = MapReport { stem: "chill".into(), ..MapReport::default() };
    entered.level.entered = true;
    let k = built(Game::Halo3, "levels\\bad", 1).tag.key;
    entered.errors.push((k.clone(), "bitmap".into()));
    entered.level.unmapped.push((k, "placement".into()));
    let failed = MapReport { stem: "missing".into(), failed: Some("bad map".into()), ..MapReport::default() };
    let clean = MapReport { stem: "clean".into(), skipped: true, ..MapReport::default() };
    let shared = MapReport { stem: "shared-cast".into(), errors: entered.errors.clone(), ..MapReport::default() };
    let sum = Summary { maps: vec![entered, failed, clean], shared: vec![shared] };
    unit_result(&sum, "chill").unwrap();
    let mut unregistered = Summary::default();
    let mut lost = MapReport { stem: "lost".into(), ..MapReport::default() };
    lost.errors.push((built(Game::Halo3, "levels\\lost", 1).tag.key, "bitmap".into()));
    unregistered.maps.push(lost);
    assert!(unit_result(&unregistered, "lost").unwrap_err().contains("1 unresolved"));
    assert_eq!(unit_result(&sum, "missing").unwrap_err(), "bad map");
    assert!(unit_result(&sum, "unreported").is_err());
    unit_result(&sum, "clean").unwrap();
    let why = sum.check_complete().unwrap_err().to_string();
    assert!(why.contains("chill: 2 unresolved") && why.contains("missing: not imported: bad map"), "{why}");
    let kept = MapReport { stem: "010_jungle".into(), failed: Some("bad map".into()), kept: true, ..MapReport::default() };
    let why = Summary { maps: vec![kept], shared: Vec::new() }.check_complete().unwrap_err().to_string();
    assert!(why.contains("010_jungle: stays as it was imported before, the new import failed: bad map"), "{why}");
    Summary::default().check_complete().unwrap();
}

#[test]
fn a_halo3_store_keeps_halo3_keys_in_its_own_folder_and_refuses_halo1_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let src = source_of("Guardian", LevelKind::Multiplayer);
    assert_eq!(src.stem, "guardian");
    let a = built(Game::Halo3, "levels\\a", 1);
    // The own key is no Halo 2 template.
    assert!(a.templates.is_empty());
    {
        let mut copies = BTreeMap::new();
        let mut sink = StoreSink { store: &mut store, source: &src, variants: &mut copies };
        assert!(matches!(sink.put(&a), Ok(Outcome::New)));
        assert!(matches!(sink.put(&a), Ok(Outcome::Reused { .. })));
        assert!(sink.variants.is_empty());
        let b = built(Game::Halo3, "levels\\a", 2);
        let Outcome::Variant(hash) = sink.put(&b).unwrap() else { panic!("expected a variant") };
        assert_eq!(sink.variants[&b.tag.key], hash);
        sink.variants.clear();
        sink.put(&b).unwrap();
        assert_eq!(sink.variants[&b.tag.key], hash);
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
fn converter_changes_expire_obsolete_errors_even_for_maps_outside_the_export() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Store::open_game(Game::Halo3, dir.path()).unwrap();
    let key = TagKey::new(FourCC(*b"bitm"), r"halo3\levels\solo\010_jungle\bitmaps\water\cubemap_junglewalk_river_night");
    let mut store = open();
    // An earlier, unversioned failure and a level that depended on its key.
    store.record_error("010_jungle", &key, "no optional data").unwrap();
    store.refuse_level("010_jungle", std::slice::from_ref(&key)).unwrap();
    store.set_converter("h3.1").unwrap();
    drop(store);

    let mut store = open();
    assert!(begin_import(&mut store, "h3.2", false).unwrap());
    assert!(store.error_lines().is_empty());
    assert!(open().error_lines().is_empty());
    store.record_error("010_jungle", &key, "invalid span").unwrap();
    store.refuse_level("010_jungle", std::slice::from_ref(&key)).unwrap();
    store.set_converter("h3.2").unwrap();
    drop(store);

    let mut store = open();
    assert_eq!(store.error_converter("010_jungle", &key), Some("h3.2"));
    assert!(!begin_import(&mut store, "h3.2", false).unwrap());
    assert!(!begin_import(&mut store, "h3.2", true).unwrap());
    assert!(store.is_errored_in("010_jungle", &key));
    assert!(store.refused_levels().contains_key("010_jungle"));
    assert!(begin_import(&mut store, "h3.3", false).unwrap());
    assert!(open().error_lines().is_empty());
}

/// A run under a new converter records the version as it starts: a map it
/// finishes stays done when the run is stopped before its end.
#[test]
fn a_stopped_run_under_a_new_converter_keeps_the_maps_it_finished() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Store::open_game(Game::Halo3, dir.path()).unwrap();
    let mut store = open();
    store.set_converter("h3.1").unwrap();
    drop(store);
    let mut store = open();
    assert!(begin_import(&mut store, "h3.2", false).unwrap());
    let guardian = source_of("guardian", LevelKind::Multiplayer);
    store.add_source(&guardian, "guardian.map", &[9; 32], &["guardian".into()]).unwrap();
    // Stopped here, before the run's last commit.
    drop(store);
    let mut store = open();
    assert!(!begin_import(&mut store, "h3.2", false).unwrap(), "the version is current");
    assert!(store.source_done(SourceKind::Disc, &[9; 32], "h3.2"), "the finished map stays done");
}

#[test]
fn reused_sounds_select_the_right_variant_for_each_source() {
    use h1_assets::sounds::convert::{ConvertedSound, snd};
    use h3_assets::sounds::SoundOut;

    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let key = TagKey::new(FourCC(*b"snd!"), r"halo3\sound\example");
    let prepare = |marker: u8| {
        let mut sound = ConvertedSound {
            header: [0; snd::LEN],
            playback: [0; 0x38],
            scale: [0; 0x14],
            ranges: Vec::new(),
            promotion: None,
        };
        // Same header and path, different payload.
        sound.playback[0] = marker;
        let prepared = SoundOut { sound, report: Default::default() }.prepare(key.clone()).unwrap();
        let receipt = Receipt::converted(key.clone(), &prepared.encoded(), 0, 0, Vec::new());
        assert_eq!(receipt.output, prepared.stored_inputs(CONVERTER));
        (prepared, receipt)
    };
    let (first, main) = prepare(1);
    let (second, alternate) = prepare(2);
    let (_, absent) = prepare(3);
    let mut variants = BTreeMap::new();
    let guardian = source_of("guardian", LevelKind::Multiplayer);
    let mut sink = StoreSink { store: &mut store, source: &guardian, variants: &mut variants };
    assert_eq!(first.store(&mut sink).unwrap().outcome, Outcome::New);
    let construct = source_of("construct", LevelKind::Multiplayer);
    let mut sink = StoreSink { store: &mut store, source: &construct, variants: &mut variants };
    let Outcome::Variant(hash) = second.store(&mut sink).unwrap().outcome else {
        panic!("different sample payload should produce a variant")
    };

    variants.clear();
    let riverworld = source_of("riverworld", LevelKind::Multiplayer);
    let mut sink = StoreSink { store: &mut store, source: &riverworld, variants: &mut variants };
    assert_eq!(absent.reuse(&mut sink, &key).unwrap(), None);
    assert_eq!(main.reuse(&mut sink, &key).unwrap(), Some((Outcome::Reused { variant: None }, None)));
    assert!(sink.variants.is_empty());
    assert_eq!(alternate.reuse(&mut sink, &key).unwrap(), Some((Outcome::Reused { variant: Some(hash.clone()) }, None)));
    assert_eq!(sink.variants[&key], hash);
}

/// A sound receipt taken under an older converter is put again from the
/// stored file, main or variant, with the outcome a conversion under this
/// converter would get, and the memo file keeps it from run to run.
#[test]
fn a_sound_receipt_outlives_a_converter_change_and_the_run() {
    use h1_assets::sounds::convert::{ConvertedSound, snd};
    use h3_assets::sounds::SoundOut;

    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let key = TagKey::new(FourCC(*b"snd!"), r"halo3\sound\example");
    let prepare = |marker: u8| {
        let mut sound = ConvertedSound {
            header: [0; snd::LEN],
            playback: [0; 0x38],
            scale: [0; 0x14],
            ranges: Vec::new(),
            promotion: None,
        };
        sound.playback[0] = marker;
        SoundOut { sound, report: Default::default() }.prepare(key.clone()).unwrap()
    };
    // Receipts from an older converter carry its hashes: each is served
    // from the file whose bytes it names, not from its inputs hash.
    let older = |prepared: &h3_assets::sounds::PreparedSound| Receipt {
        converter: CONVERTER - 1,
        output: prepared.stored_inputs(CONVERTER - 1),
        fresh: false,
        ..Receipt::converted(key.clone(), &prepared.encoded(), 7, 9, vec!["mixed down".into()])
    };
    let (first, second) = (prepare(1), prepare(2));
    let (main, alternate) = (older(&first), older(&second));
    let mut variants = BTreeMap::new();
    let guardian = source_of("guardian", LevelKind::Multiplayer);
    let mut sink = StoreSink { store: &mut store, source: &guardian, variants: &mut variants };
    assert_eq!(first.store(&mut sink).unwrap().outcome, Outcome::New);
    let construct = source_of("construct", LevelKind::Multiplayer);
    let mut sink = StoreSink { store: &mut store, source: &construct, variants: &mut variants };
    let Outcome::Variant(hash) = second.store(&mut sink).unwrap().outcome else {
        panic!("different sample payload should produce a variant")
    };

    // A store whose index holds no line of these inputs (nothing was
    // committed), as after a converter raise; the files and raws stay.
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    variants.clear();
    let riverworld = source_of("riverworld", LevelKind::Multiplayer);
    let mut sink = StoreSink { store: &mut store, source: &riverworld, variants: &mut variants };
    let (outcome, again) = main.reuse(&mut sink, &key).unwrap().expect("the main file serves it");
    assert_eq!(outcome, Outcome::Reused { variant: None });
    let again = again.expect("put again under this converter");
    assert_eq!((again.converter, again.output, again.content), (CONVERTER, prepare(1).stored_inputs(CONVERTER), main.content));
    let (outcome, _) = alternate.reuse(&mut sink, &key).unwrap().expect("the variant serves it");
    assert_eq!(outcome, Outcome::Variant(hash.clone()));
    assert_eq!(sink.variants[&key], hash);
    // Under this converter the store now decides it without the file.
    assert_eq!(again.reuse(&mut sink, &key).unwrap(), Some((Outcome::Reused { variant: None }, None)));
    // Another key's receipt, or one whose bytes no file holds, converts.
    let other = TagKey::new(FourCC(*b"snd!"), r"halo3\sound\other");
    assert_eq!(main.reuse(&mut sink, &other).unwrap(), None);
    let gone = Receipt { content: [0; 32], ..main.clone() };
    assert_eq!(gone.reuse(&mut sink, &key).unwrap(), None);

    // The file keeps every receipt; `--force` serves only this run's.
    let memo_dir = dir.path().join("memo");
    let fp = |n: u8| h1_store::InputsHash([n; 32]);
    let mut memo = Memo::load(&memo_dir, false);
    memo.extend(vec![(fp(1), again.clone()), (fp(2), main.clone())]);
    memo.save(&memo_dir).unwrap();
    let loaded = Memo::load(&memo_dir, false);
    assert_eq!(loaded.serves(&fp(1)), Some(&Receipt { fresh: false, ..again.clone() }));
    assert_eq!(loaded.serves(&fp(2)), Some(&main));
    assert_eq!(loaded.serves(&fp(3)), None);
    let mut forced = Memo::load(&memo_dir, true);
    assert_eq!(forced.serves(&fp(1)), None);
    forced.extend(vec![(fp(1), again.clone())]);
    assert_eq!(forced.serves(&fp(1)), Some(&again));

    // The bitmap memo keeps its own file and only `bitm` keys.
    let bitmap = Receipt {
        key: TagKey::new(FourCC(*b"bitm"), r"halo3\bitmaps\example"),
        bytes: 0,
        longest_ms: 0,
        notes: Vec::new(),
        ..again.clone()
    };
    let mut bitmaps = Memo::load_bitmaps(&memo_dir, false);
    assert_eq!(bitmaps.serves(&fp(1)), None);
    bitmaps.extend(vec![(fp(4), bitmap.clone()), (fp(5), again.clone())]);
    bitmaps.save(&memo_dir).unwrap();
    let bitmaps = Memo::load_bitmaps(&memo_dir, false);
    assert_eq!(bitmaps.serves(&fp(4)), Some(&Receipt { fresh: false, ..bitmap }));
    assert_eq!(bitmaps.serves(&fp(5)), None);
    assert_eq!(Memo::load(&memo_dir, false).serves(&fp(2)), Some(&main));
}

/// A bitmap's fingerprint names its disc, map and path: another map's tag
/// of the same path, or another disc, is another bitmap.
#[test]
fn a_bitmap_fingerprint_names_its_disc_map_and_path() {
    let (a, b) = ([1u8; 32], [2u8; 32]);
    let fp = bitmap_fingerprint(&a, "guardian", r"levels\shared\bitmaps\x");
    assert_eq!(fp, bitmap_fingerprint(&a, "guardian", r"levels\shared\bitmaps\x"));
    assert_ne!(fp, bitmap_fingerprint(&b, "guardian", r"levels\shared\bitmaps\x"));
    assert_ne!(fp, bitmap_fingerprint(&a, "riverworld", r"levels\shared\bitmaps\x"));
    assert_ne!(fp, bitmap_fingerprint(&a, "guardian", r"levels\shared\bitmaps\y"));
}

#[test]
fn a_halo1_store_is_unchanged_and_refuses_halo3_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.game(), Game::Halo1);
    let src = source_of("a10", LevelKind::Multiplayer);
    let b = built(Game::Halo3, "x", 1);
    let e = store.put_built(&src, CONVERTER, &b).unwrap_err();
    assert!(matches!(e, StoreError::NotOwn { game: Game::Halo1, .. }), "{e}");
}

/// The global materials sheet is stored in a Halo 3 store: its root reaches
/// the engine extension the store requires, so no level is left without it
/// ("the sheet is not stored", `h3_convert::materials::sheet_root_len`).
#[test]
fn the_global_materials_sheet_is_stored_in_a_halo3_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let src = source_of("guardian", LevelKind::Multiplayer);
    let built = h3_convert::materials::sheet_out(&[]).to_store().unwrap();
    let put = store.put_built(&src, CONVERTER, &built);
    assert!(matches!(put, Ok(Outcome::New)), "{put:?}");
    assert!(tags::repo::TagSource::read(store.repo(), &h3_convert::materials::sheet_key()).unwrap().is_some());
}

fn iso() -> Option<PathBuf> {
    let iso = std::env::var_os("H3_ISO")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::repo_root().join("disc").join("halo3.iso"));
    iso.is_file().then_some(iso)
}

#[test]
fn no_halo2_exports_is_an_error_before_writing_halo3_tags() {
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        iso: &DiscRef::Path("unused.iso".into()),
        data: dir.path(),
        maps: &s(&["guardian"]),
        content: dir.path(),
        force: false,
        dry_run: false,
        verbose: false,
        loose: &[],
    };
    let err = import(&req, &mut |_| {}).err().unwrap();
    assert!(err.to_string().contains("h2 tags extract"), "{err:#}");
    assert!(!content::store::tags_root(dir.path()).exists());
}

#[test]
fn material_indices_and_particle_bindings_come_from_loose_tags() {
    use h1_convert::materials::{GLOBAL_MATERIAL_SIZE, GLOBAL_MATERIALS};
    use tags::repo::{Body, LooseTag, Node, Tree, Value};
    use tags::shader::{IndexRange, STEM_POSTPROCESS, STEM_ROOT};

    fn node(count: u32, size: usize) -> Node {
        Node { count, size: size as u32, bytes: vec![0; count as usize * size], align: 4, fields: vec![] }
    }
    fn block(parent: &mut Node, at: usize, child: u32) {
        parent.bytes[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
        parent.fields.push((at as u32, Value::Block(child)));
    }

    let dir = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(dir.path()).unwrap();
    let key = TagKey::new(FourCC(*b"matg"), workspace::level_sandbox::DEFAULT_GLOBALS);
    let mut root = node(1, GLOBAL_MATERIALS + 8);
    block(&mut root, GLOBAL_MATERIALS, 1);
    root.bytes[GLOBAL_MATERIALS..GLOBAL_MATERIALS + 4].copy_from_slice(&2u32.to_le_bytes());
    let mut names = node(2, GLOBAL_MATERIAL_SIZE);
    names.fields.push((0, Value::String("stone".into())));
    names.fields.push((GLOBAL_MATERIAL_SIZE as u32, Value::String("metal".into())));
    let tree = Tree { nodes: vec![root, names], ..Tree::default() };
    repo.put(&LooseTag { key, body: Body::Tree(tree) }).unwrap();
    assert_eq!(halo2_globals(&mut repo).unwrap(), ["stone", "metal"]);

    assert!(halo2_particle_shaders(&repo).is_err());
    for blend in [0, 3] {
        let key = TagKey::new(FourCC(*b"stem"), h1_objects::particles::particle_stem(blend).0);
        let mut root = node(1, STEM_ROOT);
        block(&mut root, 0x58, 1);
        let mut post = node(1, STEM_POSTPROCESS);
        block(&mut post, 0x18, 2);
        block(&mut post, 0x20, 3);
        let mut implementation = node(1, 6);
        let range = IndexRange { start: 0, count: 1 };
        implementation.bytes[4..6].copy_from_slice(&range.encode().to_le_bytes());
        let mut binding = node(1, 4);
        binding.bytes[3] = 1;
        let tree = Tree { nodes: vec![root, post, implementation, binding], ..Tree::default() };
        repo.put(&LooseTag { key, body: Body::Tree(tree) }).unwrap();
    }
    let shaders = halo2_particle_shaders(&repo).unwrap();
    assert_eq!(shaders.len(), 2);
    for shader in shaders {
        assert_eq!(shader.vectors, [[1., 1., 0., 0.], [0., 0., 0., 1.]]);
    }
}

/// Guardian's assets enter a store with an older Spartan HUD beside the Halo 2 exports.
/// A second import skips the map, and a forced one reuses its assets.
#[test]
#[cfg(unix)]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and a store with Halo 2 extracted ($H2_TAGS)"]
fn disc_guardian_imports_into_a_temp_store() {
    let Some(iso) = iso() else {
        eprintln!("skipped: no Halo 3 disc (set H3_ISO)");
        return;
    };
    let data = tempfile::tempdir().unwrap();
    let maps = s(&["guardian"]);
    let extracted = std::env::var_os("H2_TAGS")
        .map(PathBuf::from)
        .unwrap_or_else(|| content::store::tags_root(&content::store::default_data_root()));
    if !h1_import::import::halo2_extracted(&extracted) {
        eprintln!("skipped: no Halo 2 extracted at {} (set H2_TAGS)", extracted.display());
        return;
    }
    let root = content::store::tags_root(data.path());
    linked_store(&extracted, &root);
    // A previous conversion can own the main file. The current HUD with
    // just the 25 m label must then be selected through the level entry,
    // even on a forced rerun that reuses the same variant.
    let hud = TagKey::new(FourCC(*b"nhdt"), r"halo3\ui\chud\spartan_h3_hud");
    {
        let mut store = Store::open_game(Game::Halo3, &root).unwrap();
        let old = Built::new_in(
            Game::Halo3,
            hud.clone(),
            &h1_objects::h1hud::nhdt(&[], &[]),
            &[],
            None,
            &Refs::new(),
            None,
        ).unwrap();
        store.put_built(&source_of("guardian", LevelKind::Multiplayer), 1, &old).unwrap();
        store.commit().unwrap();
    }
    let content = crate::repo_root().join("content");
    let req = Request {
        iso: &DiscRef::Path(iso.clone()),
        data: data.path(),
        maps: &maps,
        content: &content,
        force: false,
        dry_run: false,
        verbose: false,
        loose: &[],
    };
    let sum = import(&req, &mut |l| eprintln!("{l}")).unwrap();
    let m = &sum.maps[0];
    assert!(!m.skipped);
    assert!(m.bitmaps.new > 0, "no bitmap converted");
    assert!(m.bsps.new >= 2, "no structure BSP converted: {:?}", m.errors);
    // The refusals are named errors, each under a halo3 key.
    assert!(m.errors.iter().all(|(k, why)| Game::Halo3.owns(k) && !why.is_empty()));
    eprintln!(
        "guardian: {} bitmaps, {} structure tags, {} errors; {}",
        m.bitmaps.new,
        m.bsps.new,
        m.errors.len(),
        m.sounds.line()
    );
    // The acoustics palette's two background sounds and two environments,
    // and the sounds they name.
    let sounds = &m.sounds;
    assert!(sounds.looping.new > 2 && sounds.environments.new >= 2, "{:?}", m.errors);
    let map = disc::open_set(|| File::open(&iso).map(BufReader::new), "guardian").unwrap();
    for group in ["snde", "lsnd", "snd!"] {
        let code = h3_map::FourCc::new(group).unwrap();
        for id in map.main.tags_of_group(code) {
            let key = h3_assets::sounds::key_or_prefixed(group.parse().unwrap(), map.main.tag_name(id).unwrap());
            assert!(sounds.stored.contains(&key)
                || sounds.notes.iter().any(|n| n.starts_with(&format!("{key}: empty resource ")))
                || m.errors.iter().any(|(k, _)| *k == key), "unaccounted {key}");
        }
    }
    assert!(sounds.sounds.new >= 4, "the two tracks of each background sound");
    for want in ["gaurdian\\gaurdian\\gaurdian", "gaurdian_half_inside\\gaurdian_half_inside", "jay_hallway"] {
        assert!(sounds.stored.iter().any(|k| k.path.ends_with(want)), "{want}");
    }
    assert!(m.level.entered, "{:?}", m.level.refused);
    let scenario = m.level.scenario.clone().expect("the scenario was read");
    assert_eq!(scenario.path, "halo3\\levels\\multi\\guardian\\guardian");
    // The waypoint and ring panels use diffuse glow. The editor gizmo
    // adds a single overlay map. All must reach the native family.
    for (_, why) in m.errors.iter().chain(&m.level.unmapped).chain(&m.level.losses) {
        for rejected in ["no native family (self_illumination=self_illum_times_diffuse)", "no native family (overlay=additive)"] {
            assert!(!why.contains(rejected), "Guardian still uses a placeholder for {rejected}");
        }
    }

    let store = Store::open_game(Game::Halo3, &root).unwrap();
    let keys = store.keys().count();
    assert!(keys > 0);
    for k in &m.sounds.stored {
        assert!(store.keys().any(|s| s == k), "{k} in the store");
    }
    assert!(store.keys().all(|k| Game::Halo3.owns(k)));
    assert_eq!(store.level_names().len(), 1);
    assert!(!store.refused_levels().contains_key("guardian"));
    assert_eq!(store.converter().as_deref(), Some(converter_version().as_str()));
    let variant = store.level("guardian").unwrap().variants[&hud].clone();
    assert!(store.entries(&hud).iter().any(|entry| {
        entry.variant.as_ref() == Some(&variant) && entry.converter == crate::h3_store_parts::HUD
    }), "refreshed HUD copy must outrank copies from older HUD steps");
    let rifle_hud = TagKey::new(FourCC(*b"nhdt"), r"halo3\ui\chud\assault_rifle_h3_hud");
    let mut repo = TagRepo::open(&root).unwrap();
    let mut view = h1_store::View::new(&mut repo, &store.level("guardian").unwrap().variants);
    let tag = tags::repo::TagSource::read(&mut view, &rifle_hud).unwrap().unwrap();
    let def = tags::defs::Defs::builtin().group(rifle_hud.group).unwrap();
    let record = tags::defs::decode(def, &tag).unwrap();
    let Some(tags::defs::Val::Block(widgets)) = record.get("bitmap_widgets") else {
        panic!("{rifle_hud} has no bitmap widgets");
    };
    assert!(widgets.iter().any(|widget| {
        widget.get("name") == Some(&tags::defs::Val::text(h3_convert::hud::WEAPON_PICTURE_WIDGET))
    }), "{rifle_hud} has no fitted picture slot");
    let expected: BTreeSet<_> = store.error_lines().into_iter()
        .filter(|(stem, _, _)| *stem == "guardian" || stem.starts_with("shared-"))
        .filter_map(|(stem, key, why)| Some((stem.to_owned(), key.clone(), why?.to_owned())))
        .collect();
    assert!(expected.is_empty(), "{expected:?}");
    sum.check_complete().unwrap();
    unit_result(&sum, "guardian").unwrap();
    drop(store);

    // `materials/` removed: the packs alone are rebuilt from the recorded
    // job inputs, no tag converted, to the same bytes.
    let materials = data.path().join(level_packs::texture_pack::DIRECTORY);
    let files = |dir: &Path| -> BTreeMap<PathBuf, Vec<u8>> {
        walk(dir).into_iter().map(|p| (p.strip_prefix(dir).unwrap().to_owned(), std::fs::read(&p).unwrap())).collect()
    };
    let whole = files(&materials);
    assert!(whole.keys().any(|p| p.ends_with(level_packs::texture_pack::FILE)), "{:?}", whole.keys());
    assert!(crate::h3_store_parts::JobInputs::load(&root.join(Game::Halo3.dir())).of("guardian").is_some());
    std::fs::remove_dir_all(&materials).unwrap();
    let rebuilt = import(&req, &mut |l| eprintln!("{l}")).unwrap();
    let g = &rebuilt.maps[0];
    assert!(g.skipped && g.failed.is_none(), "{}", g.line());
    assert_eq!(g.refreshed, vec![crate::h3_store_parts::PACKS]);
    assert_eq!((g.bitmaps.new + g.bitmaps.reused, g.bsps.new + g.bsps.reused), (0, 0), "no tag converted");
    assert!(packs_present(data.path(), "guardian"));
    let again_files = files(&materials);
    assert_eq!(again_files.keys().collect::<Vec<_>>(), whole.keys().collect::<Vec<_>>());
    for (path, bytes) in &whole {
        assert!(again_files[path] == *bytes, "{} differs from the whole conversion's", path.display());
    }
    unit_result(&rebuilt, "guardian").unwrap();

    // Again: skipped as imported; forced, every key is reused and the errors are the same.
    let again = import(&req, &mut |_| {}).unwrap();
    assert!(again.maps[0].skipped);
    let retained: BTreeSet<_> = again.maps.iter().chain(&again.shared)
        .flat_map(|m| m.errors.iter().map(move |(key, why)| (m.stem.clone(), key.clone(), why.clone())))
        .collect();
    assert_eq!(retained, expected);
    again.check_complete().unwrap();
    unit_result(&again, "guardian").unwrap();
    let forced = import(&Request { force: true, ..req }, &mut |_| {}).unwrap();
    let f = &forced.maps[0];
    assert_eq!((f.bitmaps.new, f.bsps.new, f.sounds.looping.new, f.sounds.sounds.new), (0, 0, 0, 0));
    assert!(f.bitmaps.reused >= m.bitmaps.new && f.bsps.reused >= m.bsps.new);
    assert_eq!(f.errors.len(), m.errors.len());
    let store = Store::open_game(Game::Halo3, &root).unwrap();
    assert_eq!(store.keys().count(), keys);
    let level = workspace::level_sandbox::level_ref(&root, "guardian").unwrap();
    assert_eq!(level.variants[&hud], variant);
}

/// Every file under `dir`, sorted.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { todo.push(p) } else { out.push(p) }
        }
    }
    out.sort();
    out
}

/// A temporary store over an extracted one: its top files copied, every
/// other file a symbolic link in a folder tree of its own, and no Halo 3
/// folder. The import writes only new files (`tags/halo3/`, `halo3/`, new
/// raw hashes) and replaces files by rename, so the extracted store is
/// never written.
#[cfg(unix)]
fn linked_store(from: &Path, to: &Path) {
    fn mirror(from: &Path, to: &Path, top: bool) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let name = e.file_name();
            if (top || from.ends_with("tags")) && name == "halo3" {
                continue;
            }
            let (src, dst) = (e.path(), to.join(&name));
            if e.file_type().unwrap().is_dir() {
                mirror(&src, &dst, false);
            } else if top {
                std::fs::copy(&src, &dst).unwrap();
            } else {
                std::os::unix::fs::symlink(&src, &dst).unwrap();
            }
        }
    }
    mirror(from, to, true);
}

/// The disc tier with Halo 2: Guardian imported into a temporary store over
/// an extracted one (`$H2_TAGS`, default `<data>/tags`, with Halo 1 imported
/// for the halo1 sandbox) is entered with its starts, flags and items and
/// its unmapped entries named, and builds on load under the halo2, halo1
/// and halo3 sandboxes with each sandbox's items (halo1 and halo3 when the
/// store offers them).
#[test]
#[cfg(unix)]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and a store with Halo 2 extracted and Halo 1 imported ($H2_TAGS)"]
fn disc_guardian_enters_and_builds_under_both_sandboxes() {
    use workspace::level_sandbox::{build_file, level_ref};
    use workspace::sandbox::{checkout_dirs, read_dirs, resolve_in};
    let Some(iso) = iso() else {
        eprintln!("skipped: no Halo 3 disc (set H3_ISO)");
        return;
    };
    let extracted = std::env::var_os("H2_TAGS")
        .map(PathBuf::from)
        .unwrap_or_else(|| content::store::tags_root(&content::store::default_data_root()));
    if !h1_import::import::halo2_extracted(&extracted) {
        eprintln!("skipped: no Halo 2 extracted at {} (set H2_TAGS)", extracted.display());
        return;
    }
    let data = tempfile::tempdir().unwrap();
    let root = content::store::tags_root(data.path());
    linked_store(&extracted, &root);
    let maps = s(&["guardian"]);
    let content = crate::repo_root().join("content");
    let req = Request {
        iso: &DiscRef::Path(iso.clone()),
        data: data.path(),
        maps: &maps,
        content: &content,
        force: false,
        dry_run: false,
        verbose: false,
        loose: &[],
    };
    let sum = import(&req, &mut |l| eprintln!("{l}")).unwrap();
    let l = &sum.maps[0].level;
    assert!(l.entered, "{:?}", l.refused);
    let r = l.report.as_ref().unwrap();
    // 1 starting location + 47 + 6 respawn points + 16 initial spawn points.
    assert_eq!(r.starts, 70);
    // CTF 2 + 2, assault 3 + 2, oddball 5, territories 5, and the hills'
    // corners (four hills, a box's 4 or a circle's 8 each).
    let objectives = r.flags.iter().filter(|(t, _)| **t < 11).map(|(_, n)| n).sum::<usize>();
    assert_eq!(objectives, 19, "{:?}", r.flags);
    assert!(r.flag_count() >= 19 + 4 * 4, "{:?}", r.flags);
    assert!(r.items > 0 && r.items <= 32, "{}", r.items);
    // The sky and the placed scenery, devices and crates.
    eprintln!(
        "scenery {} ({} objects), machines {} ({} objects), crates {} ({} objects), skies {}; {} objects or skies converted, {} not; {} object tags",
        r.scenery,
        r.scenery_palette,
        r.machines,
        r.machine_palette,
        r.crates,
        r.crate_palette,
        r.skies,
        l.objects_converted,
        l.objects_failed,
        l.objects.new + l.objects.reused + l.objects.variant
    );
    assert_eq!(r.skies, 1, "{:?}", l.unmapped);
    assert!(r.scenery > 0 && l.objects_converted > 0, "{:?}", l.unmapped);
    // The Spartan's models and graphs (docs/games/h3/animation.md, "The
    // Spartan", "The Elite") are put with the level.
    for who in ["the Spartan", "the Elite"] {
        assert!(
            !l.unmapped.iter().any(|(_, w)| w.contains(&format!("{who}'s biped, models and graphs not converted"))),
            "{who}: {:?}",
            l.unmapped
        );
    }
    // Guardian's crates: the battery and the power core have a collision
    // model and are placed as static crates on a physics model built from
    // it; the man cannons, the lift, the holy light and the holograms have
    // their shape only in their Halo 3 physics model, whose solid shapes
    // become their collision (h3_convert::physics_shapes): each is a crate
    // on that collision, or, when no solid shape converts, scenery seen and
    // not touched, named.
    assert!(r.crate_palette >= 2, "the battery and the power core: {:?}", l.unmapped);
    assert!(r.crates >= 2, "{}", r.crates);
    let crate_lines = l.losses.iter().filter(|(_, w)| w.contains("not placed: a crate") || w.contains("a crate with no collision model")).count();
    assert_eq!(crate_lines, 0, "no crate is left out: {:?}", l.unmapped);
    for name in [
        "man_cannon_guardian_ii",
        "man_cannon_guardian_iii",
        "minilift",
        "holy_light_guardian",
        "jittery_holo_01",
        "jittery_holo_02",
        "jittery_holo_04",
        "jittery_holo_05",
    ] {
        let named = l.losses.iter().any(|(k, w)| {
            [
                h3_convert::objects::CRATE_NO_COLLISION,
                h3_convert::objects::CRATE_COLLISION_LEFT_OUT,
                h3_convert::physics_shapes::FROM_PHYSICS,
            ]
            .iter()
            .any(|loss| (k.path.ends_with(name) && w.contains(loss)) || (w.contains(name) && w.contains(loss)))
        });
        // A collision built whole from the physics model's shapes loses
        // nothing, nor does a push-only physics model (`<name>_push`,
        // h3_convert::objects::PUSH_ONLY_SUFFIX) on scenery.
        let stored = Store::open_game(Game::Halo3, &root)
            .unwrap()
            .keys()
            .any(|k| (k.group == map::FourCC(*b"coll") || k.group == map::FourCC(*b"phmo")) && k.path.contains(name));
        let keys: Vec<String> = Store::open_game(Game::Halo3, &root).unwrap().keys().filter(|k| k.path.contains(name)).map(|k| k.to_string()).collect();
        assert!(named || stored, "{name}: {keys:?}: its collision from the physics model, or its loss, is named: {:?}", l.unmapped);
    }
    // The optional effect library contains effects with no playable part.
    // Keep their own keys in the loss report without rejecting the level.
    assert!(l.losses.iter().any(|(k, why)| k.group == FourCC(*b"effe") && why.contains("no part Halo 2 plays")));
    unit_result(&sum, "guardian").unwrap();
    sum.check_complete().unwrap();
    // A crate's static bodies and a weapon's physics model are no loss.
    assert!(
        !l.losses.iter().any(|(_, w)| w.contains("static: its Halo 3 rigid bodies") || w.contains("Halo 2 items have none")),
        "{:?}",
        l.losses
    );
    // The by-design differences are losses (in losses.txt), not errors.
    let by_design = |part: &str| l.losses.iter().any(|(k, w)| (k.path.contains(part) || w.contains(part)) && crate::h3_store_losses::is_by_design(w));
    for part in ["respawn zone", "Juggernaut"] {
        assert!(by_design(part), "{part} is not a named by-design loss: {:?}", l.losses);
        assert!(!l.unmapped.iter().any(|(_, w)| w.contains(part)), "{part} is an error: {:?}", l.unmapped);
    }
    let store = Store::open_game(Game::Halo3, &root).unwrap();
    let sky = store.keys().filter(|k| k.group == map::FourCC(*b"sky ")).count();
    assert_eq!(sky, 1, "Guardian's sky");
    let group = |g: &[u8; 4]| store.keys().filter(|k| k.group == map::FourCC(*g)).count();
    eprintln!("{} bloc, {} phmo", group(b"bloc"), group(b"phmo"));
    assert_eq!(group(b"bloc"), r.crate_palette, "one bloc per crate placed");
    // Guardian places its man cannons as crates (fixed bodies, phantoms that
    // push): a crate with a shape stays a crate and carries its phantoms.
    for name in ["man_cannon_guardian_ii", "man_cannon_guardian_iii", "minilift", "holy_light_guardian"] {
        assert!(store.keys().any(|k| k.group == map::FourCC(*b"bloc") && k.path.ends_with(name)), "{name} is stored as a crate");
    }
    assert!(store.keys().any(|k| k.group == map::FourCC(*b"scen") && k.path.ends_with("jittery_holo_01")));
    // A solid crate carries a physics model at the collision path.
    let has = |g: &[u8; 4], path: &str| store.keys().any(|k| k.group == map::FourCC(*g) && k.path == path);
    let crates: Vec<_> = store.keys().filter(|k| k.group == map::FourCC(*b"bloc")).collect();
    assert!(crates.iter().any(|k| has(b"phmo", &k.path)), "a crate has a physics model");
    for k in crates.iter().filter(|k| has(b"coll", &k.path)) {
        assert!(has(b"phmo", &k.path), "{k}: a physics model per crate's collision");
    }
    // The native materials are stored, and their maps are in the BSP's
    // texture pack beside the map, which names them by key.
    assert!(group(b"rmsh") > 0, "native Halo 3 shaders are stored");
    let pack = level_packs::texture_pack::Pack::read(&level_packs::texture_pack::path_for(data.path(), "guardian", 0)).expect("the texture pack");
    assert!(!pack.textures.is_empty());
    eprintln!("{} rmsh, texture pack {} maps {:.1} MiB", group(b"rmsh"), pack.textures.len(), pack.bytes() as f64 / f64::from(1 << 20));
    let entry = store.level("guardian").expect("the entry");
    assert_eq!(entry.sandbox, "halo2");
    assert_eq!(Some(&entry.scenario), l.scenario.as_ref());
    assert!(entry.variants.keys().all(|key| Game::Halo3.owns(key)), "only this import's variants");
    drop(store);

    // Discovery: the level and its store folder.
    let found = h1_store::LevelEntry::find(&root, "guardian").unwrap().unwrap();
    assert_eq!(found.0, Game::Halo3);
    let dirs = checkout_dirs(&crate::repo_root()).unwrap();
    let set = resolve_in(read_dirs(&dirs).unwrap(), &root).unwrap();
    let level = level_ref(&root, "guardian").unwrap();
    assert_eq!(level.game, Some(Game::Halo3));
    for (sandbox, rifle) in [
        ("halo2", "objects\\weapons\\rifle\\smg\\smg"),
        ("halo1", "halo1\\weapons\\assault rifle\\assault rifle"),
        ("halo3", "halo3\\objects\\weapons\\rifle\\assault_rifle\\assault_rifle"),
    ] {
        if set.get(sandbox).is_none() {
            assert_ne!(sandbox, "halo2", "the store has no halo2 sandbox");
            eprintln!("skipped {sandbox}: not offered (no Halo 1 imported, or no Halo 3 player biped): {:?}", set.unavailable);
            continue;
        }
        let built = build_file(&root, &set, &level, sandbox).unwrap_or_else(|e| panic!("{sandbox}: {e}"));
        // The Halo 3 maps stay out of the map (the texture pack): the
        // multiplayer cache's 80 MiB holds the level.
        eprintln!("{sandbox}: built map {:.1} MiB of the multiplayer cache's {:.1}", built.bytes.len() as f64 / f64::from(1 << 20), map::writer::cache_size_limit(map::CacheType::Multiplayer).unwrap() as f64 / f64::from(1 << 20));
        let m = map::Map::from_reader(std::io::Cursor::new(built.bytes)).unwrap();
        let names: Vec<String> = m.tags().iter().filter_map(|t| t.name.clone()).collect();
        assert!(names.iter().any(|n| n == rifle), "{sandbox}: no {rifle}");
        assert!(names.iter().any(|n| n == "halo3\\levels\\multi\\guardian\\guardian"), "{sandbox}: no scenario");
        // The multiplayer globals and HUD of a multiplayer map: the menu's
        // copies reach no scoreboard. The halo3 sandbox names Halo 3's own
        // (`scoreboard:` in halo3.sandbox.yaml).
        let scoreboard = if sandbox == "halo3" { "halo3\\ui\\chud\\scoreboard_h3_hud" } else { "ui\\hud\\scoreboard" };
        assert!(names.iter().any(|n| n == scoreboard), "{sandbox}: no scoreboard HUD {scoreboard}");
        eprintln!("{sandbox}: {} tags, {} swapped, {} dropped", built.tags, built.applied.swapped, built.applied.dropped);
    }
}

/// The disc tier over every multiplayer map: each imports, is entered,
/// and builds under every sandbox the store offers (halo2 always). The
/// failures are gathered and printed as one table before the test fails,
/// so one run names every map's state.
#[test]
#[cfg(unix)]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and a store with Halo 2 extracted ($H2_TAGS); imports all eleven maps"]
fn disc_every_map_enters_and_builds_under_each_sandbox() {
    use workspace::level_sandbox::{build_file, level_ref};
    use workspace::sandbox::{checkout_dirs, read_dirs, resolve_in};
    let Some(iso) = iso() else {
        eprintln!("skipped: no Halo 3 disc (set H3_ISO)");
        return;
    };
    let extracted = std::env::var_os("H2_TAGS")
        .map(PathBuf::from)
        .unwrap_or_else(|| content::store::tags_root(&content::store::default_data_root()));
    if !h1_import::import::halo2_extracted(&extracted) {
        eprintln!("skipped: no Halo 2 extracted at {} (set H2_TAGS)", extracted.display());
        return;
    }
    let data = tempfile::tempdir().unwrap();
    let root = content::store::tags_root(data.path());
    linked_store(&extracted, &root);
    let maps = s(&RETAIL_MULTIPLAYER);
    let content = crate::repo_root().join("content");
    let req = Request { iso: &DiscRef::Path(iso.clone()), data: data.path(), maps: &maps, content: &content, force: false, dry_run: false, verbose: false, loose: &[] };
    let sum = import(&req, &mut |l| eprintln!("{l}")).unwrap();
    // A level can build while the install unit and the explicit command
    // still report failure. Check both, including shared cast diagnostics.
    for m in sum.maps.iter().chain(&sum.shared) {
        for (k, why) in m.errors.iter().chain(&m.level.unmapped) {
            eprintln!("{}: {k}: {why}", m.stem);
        }
    }
    sum.check_complete().unwrap();
    for stem in &maps {
        unit_result(&sum, stem).unwrap();
    }
    let cached = import(&req, &mut |_| {}).unwrap();
    cached.check_complete().unwrap();
    assert!(cached.maps.iter().all(|m| m.skipped));
    for stem in &maps {
        unit_result(&cached, stem).unwrap();
    }
    let dirs = checkout_dirs(&crate::repo_root()).unwrap();
    let set = resolve_in(read_dirs(&dirs).unwrap(), &root).unwrap();
    let mut rows = Vec::new();
    let mut bad = 0;
    for m in &sum.maps {
        if let Some(why) = &m.failed {
            rows.push(format!("{:<10} import FAILED: {why}", m.stem));
            bad += 1;
            continue;
        }
        if !m.level.entered {
            rows.push(format!("{:<10} REFUSED: {:?}", m.stem, m.level.refused));
            bad += 1;
            continue;
        }
        let level = level_ref(&root, &m.stem).unwrap();
        let mut cells = vec![format!("{:<10} entered, {} losses", m.stem, m.losses.len())];
        for sandbox in ["halo2", "halo1", "halo3"] {
            if set.get(sandbox).is_none() {
                cells.push(format!("{sandbox} not offered"));
                continue;
            }
            match build_file(&root, &set, &level, sandbox) {
                Ok(b) => cells.push(format!("{sandbox} {:.1} MiB {} tags {} swapped {} dropped", b.bytes.len() as f64 / f64::from(1 << 20), b.tags, b.applied.swapped, b.applied.dropped)),
                Err(e) => {
                    cells.push(format!("{sandbox} FAILED: {e}"));
                    bad += 1;
                }
            }
        }
        rows.push(cells.join(" | "));
    }
    eprintln!("\n{}", rows.join("\n"));
    assert_eq!(bad, 0, "{bad} map or sandbox failures:\n{}", rows.join("\n"));
}

use crate::fixtures::*;

#[test]
fn explicit_campaign_source_requires_a_unique_known_header() {
    use std::io::Cursor;
    let mut maps = disc::map_kinds(Cursor::new(fixture_disc(&retail_listing()))).unwrap();
    let source = select_source(&maps, "010_Jungle").unwrap();
    assert_eq!(source.stem, "010_jungle");
    assert_eq!(source.level, LevelKind::Campaign);
    assert_eq!(select_source(&maps, "Guardian").unwrap().level, LevelKind::Multiplayer);
    assert_eq!(select_source(&maps, "100_citadel").unwrap().level, LevelKind::Campaign);
    // The two film levels have no player insertion, and import all the same.
    for stem in RETAIL_FILMS {
        assert_eq!(select_source(&maps, stem).unwrap().level, LevelKind::Campaign, "{stem}");
    }
    maps.push(disc::DiscMap { stem: "999_unknown".into(), kind: Ok(h3_map::MapType::Campaign) });
    assert!(select_source(&maps, "999_unknown").is_err());
    for rejected in ["mainmenu", "campaign", "shared", "broken", "missing"] {
        assert!(select_source(&maps, rejected).is_err(), "{rejected}");
    }
    maps.retain(|m| m.stem != source.stem);
    assert!(select_source(&maps, &source.stem).is_err());
    maps.push(disc::DiscMap { stem: source.stem.clone(), kind: Ok(h3_map::MapType::Multiplayer) });
    assert!(select_source(&maps, &source.stem).is_err());
    maps.push(disc::DiscMap { stem: source.stem.clone(), kind: Ok(h3_map::MapType::Campaign) });
    assert!(select_source(&maps, &source.stem).unwrap_err().to_string().contains("duplicate"));
}

#[test]
fn campaign_source_and_active_zone_packs_cannot_alias() {
    let data = Path::new("data");
    let source = source_pack_stem("010_jungle", true);
    assert_eq!(source, "010_jungle-source");
    assert_eq!(source_pack_stem("guardian", false), "guardian");
    assert_eq!(source_pack_stem("050_floodvoi", false), "050_floodvoi");
    for n in [0, 1] {
        assert_ne!(level_packs::texture_pack::path_for(data, &source, n),
            level_packs::texture_pack::path_for(data, "010_jungle", n));
        assert_ne!(level_packs::water_pack::path_for(data, &source, n),
            level_packs::water_pack::path_for(data, "010_jungle", n));
    }
}

#[test]
fn campaign_receipt_requires_both_opening_packs_and_their_checksums() {
    let receipt = CampaignReceipt {
        source: source_of("010_jungle", LevelKind::Campaign),
        sha: [0; 32],
        required: vec![(0, 41), (1, 42)],
    };
    let mut packs = BTreeMap::from([(0, Ok(41)), (2, Ok(42))]);
    assert!(receipt.verify(&packs).is_err());
    packs.insert(1, Ok(41));
    assert!(receipt.verify(&packs).is_err());
    packs.insert(1, Ok(42));
    receipt.verify(&packs).unwrap();
}

// 050_floodvoi and 070_waste: a source pack whose write failed was reported
// as "lacks a matching lightmap bundle and texture pack", like one that
// carries another checksum. Each case now says which it is.
#[test]
fn campaign_receipt_tells_a_failed_write_from_a_wrong_checksum() {
    let receipt = CampaignReceipt {
        source: source_of("050_floodvoi", LevelKind::Campaign),
        sha: [0; 32],
        required: vec![(6, 0x5), (7, 0x17140317), (8, 0x8)],
    };
    let path = "/data/materials/050_floodvoi-source-bsp7/textures.h2tp";
    let written = format!("halo3\\levels\\solo\\050_floodvoi\\050_bsp_070.ltmp: texture pack: {path}: No space left on device (os error 28)");
    let packs = BTreeMap::from([(6, Ok(0x6)), (7, Err(written.clone()))]);
    let why = receipt.verify(&packs).unwrap_err().to_string();
    assert!(why.contains("opening BSP 6: its lightmap bundle and texture pack carry checksum 0x6, the structure 0x5"), "{why}");
    assert!(why.contains(&format!("opening BSP 7 (checksum 0x17140317) not written: {written}")), "{why}");
    assert!(why.contains("opening BSP 8 (checksum 0x8): no lightmap bundle or texture pack was built"), "{why}");
    assert!(!why.contains("lacks"), "{why}");
    // Only the failed write: its tag, path and OS error, and nothing else.
    let packs = BTreeMap::from([(6, Ok(0x5)), (7, Err(written.clone())), (8, Ok(0x8))]);
    let why = receipt.verify(&packs).unwrap_err().to_string();
    assert_eq!(why, format!("opening BSP 7 (checksum 0x17140317) not written: {written}"));
}

/// Every campaign level refused by a new converter lost the import it had:
/// a failed conversion now leaves the level's entry and its packs as they
/// were, whether it failed before or after its own entry was in.
#[test]
fn a_failed_conversion_leaves_the_level_as_it_was_imported_before() {
    let data = tempfile::tempdir().unwrap();
    let root = content::store::tags_root(data.path());
    std::fs::create_dir_all(&root).unwrap();
    let mut store = Store::open_game(Game::Halo3, &root).unwrap();
    let source = source_of("010_jungle", LevelKind::Campaign);
    let scenario = TagKey::new(FourCC(*b"scnr"), r"halo3\levels\solo\010_jungle\010_jungle");
    let earlier = h1_store::LevelEntry {
        stem: "010_jungle".into(),
        kind: LevelKind::Campaign,
        source: source.kind,
        sandbox: "halo3".into(),
        scenario: scenario.clone(),
        variants: BTreeMap::new(),
        info: Default::default(),
    };
    let newer = h1_store::LevelEntry { sandbox: "newer".into(), ..earlier.clone() };
    let pack = data.path().join(level_packs::texture_pack::DIRECTORY).join("010_jungle-bsp0/textures.h2tp");
    std::fs::create_dir_all(pack.parent().unwrap()).unwrap();
    let write = |text: &str| {
        let tmp = pack.with_extension("tmp");
        std::fs::write(&tmp, text).unwrap();
        std::fs::rename(&tmp, &pack).unwrap();
    };
    let failed = || MapReport { stem: "010_jungle".into(), failed: Some("cluster 7".into()), ..MapReport::default() };

    for entered in [false, true] {
        write("earlier");
        store.put_back_level(earlier.clone()).unwrap();
        let held = Earlier::hold(data.path(), store.level("010_jungle").unwrap()).unwrap();
        write("new");
        if entered {
            store.put_back_level(newer.clone()).unwrap();
        }
        assert_eq!(refuse(&mut store, "010_jungle", &scenario, "cluster 7".into()), "cluster 7");
        let mut report = failed();
        let mut said = Vec::new();
        settle_earlier(&mut store, data.path(), Some(held), &mut report, &mut |l| said.push(l));
        assert!(report.kept, "entered {entered}");
        assert_eq!(store.level("010_jungle"), Some(&earlier), "entered {entered}");
        assert_eq!(std::fs::read_to_string(&pack).unwrap(), "earlier", "entered {entered}");
        assert_eq!(said, ["010_jungle: the new import failed; the level still plays as it was imported before"]);
        assert!(store.refused_levels().contains_key("010_jungle"), "and the failure is listed");
    }

    // One that holds keeps what it wrote.
    let held = Earlier::hold(data.path(), &earlier).unwrap();
    write("new");
    let mut report = MapReport { stem: "010_jungle".into(), ..MapReport::default() };
    let mut said = Vec::new();
    settle_earlier(&mut store, data.path(), Some(held), &mut report, &mut |l| said.push(l));
    assert!(!report.kept && said.is_empty(), "{said:?}");
    assert_eq!(std::fs::read_to_string(&pack).unwrap(), "new");

    // A level never imported before stays out, and nothing says it plays.
    store.withdraw_level("010_jungle").unwrap();
    let mut report = failed();
    settle_earlier(&mut store, data.path(), None, &mut report, &mut |l| said.push(l));
    assert!(!report.kept && said.is_empty(), "{said:?}");
}

/// A store that cannot write: every refusal and error record fails, as on
/// a full disk, naming the file it was writing.
struct FullDisk;

fn no_space(file: &str) -> StoreError {
    StoreError::Io(std::io::Error::new(
        std::io::ErrorKind::StorageFull,
        format!("{file}: {}", std::io::Error::from_raw_os_error(28)),
    ))
}

impl Refusals for FullDisk {
    fn refuse(&mut self, _: &str, _: &TagKey) -> h1_store::Result<()> {
        Err(no_space("/data/tags/halo3/errors.txt"))
    }
    fn record(&mut self, _: &str, _: &[(TagKey, String)]) -> h1_store::Result<()> {
        Err(no_space("/data/tags/halo3/index"))
    }
}

// 120_halo and 110_hc: a structure tag that did not store reached the
// report only as "BSP 0 did not convert", and a refusal whose commit failed
// replaced the cause with a bare "store I/O". Both causes now survive.
#[test]
fn a_failed_tag_write_and_a_failed_refusal_both_reach_the_map_report() {
    let tag_file = "/data/tags/halo3/levels/solo/120_halo/120_bsp_000_lighting.bitm";
    let pair = [
        built(Game::Halo3, "levels\\solo\\120_halo\\120_bsp_000", 1),
        built(Game::Halo3, "levels\\solo\\120_halo\\120_bsp_000_lighting", 2),
    ];
    let mut report = MapReport::default();
    let mut variants = BTreeMap::new();
    let mut put = |b: &Built| {
        if b.tag.key.path.ends_with("_lighting") { Err(no_space(tag_file)) } else { Ok(Outcome::New) }
    };
    let why = put_structure(&mut put, &pair, &mut report, &mut variants).unwrap_err();
    assert!(why.starts_with("halo3\\levels\\solo\\120_halo\\120_bsp_000_lighting.bitm: store I/O: "), "{why}");
    assert!(why.contains(tag_file) && why.contains("os error 28"), "{why}");
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert_eq!(report.bsps.new, 1);

    // The opening reads the BSP's cause, not only its absence.
    let mut members: Members = BTreeMap::from([(0, Err(why.clone()))]);
    let mut uses = BTreeMap::from([(0, 1)]);
    let cause = opening_member(&mut members, &mut uses, "120_halo", 0, 0).unwrap_err();
    assert_eq!(cause.to_string(), format!("120_halo: BSP 0 is missing for zone 0: {why}"));
    let mut uses = BTreeMap::from([(1, 1)]);
    let absent = opening_member(&mut members, &mut uses, "120_halo", 1, 0).unwrap_err();
    assert_eq!(absent.to_string(), "120_halo: BSP 1 did not convert for zone 0");

    // The refusal's commit and the error record fail too: the cause stays first.
    let scenario = TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\solo\\120_halo\\120_halo".to_owned());
    let failed = refused_opening(&mut FullDisk, "120_halo", &scenario, &cause, &report.errors);
    assert!(failed.starts_with(&format!("composing the opening: 120_halo: BSP 0 is missing for zone 0: {why}")), "{failed}");
    assert!(failed.contains("; refusing the level failed too: store I/O: /data/tags/halo3/errors.txt: "), "{failed}");
    assert!(failed.contains("; recording its errors failed too: store I/O: /data/tags/halo3/index: "), "{failed}");
    assert_eq!(refuse(&mut FullDisk, "120_halo", &scenario, "the cause".into()),
        "the cause; refusing the level failed too: store I/O: /data/tags/halo3/errors.txt: No space left on device (os error 28)");

    // each_map keeps it, and says a store error's OS error once.
    let reports = each_map(&s(&["120_halo", "110_hc"]), &mut |_| {}, |stem, _| match stem {
        "120_halo" => Ok(MapReport { stem: stem.to_owned(), failed: Some(failed.clone()), ..MapReport::default() }),
        _ => Err(anyhow::Error::from(no_space("/data/tags/halo3/index")).context("scenario refused: halo3\\levels\\solo\\110_hc\\110_hc.scnr")),
    });
    assert_eq!(reports[0].failed.as_deref(), Some(failed.as_str()));
    assert_eq!(reports[1].failed.as_deref(), Some(
        "scenario refused: halo3\\levels\\solo\\110_hc\\110_hc.scnr: store I/O: /data/tags/halo3/index: No space left on device (os error 28)"));
}

fn pack(checksum: u32, key: u64) -> level_packs::texture_pack::Pack {
    use level_packs::texture_pack::{Curve, Format, Pack, Texture};
    let texture = Texture {
        key,
        width: 8,
        height: 8,
        format: Format::Rgba8,
        curve: Curve::Srgb,
        levels: vec![(0..=255).collect(), (0..64).collect(), (0..16).collect(), (0..4).collect()],
    };
    Pack { structure_checksum: checksum, textures: vec![texture] }
}

// 100_citadel and Outskirts: slot packs of one zone hold the same maps
// (394 MB each before packs were indexes). The pixels are stored once; each
// pack is an index with its own checksum, and the raw prune keeps them.
#[test]
fn texture_packs_of_the_same_maps_store_their_pixels_once() {
    use crate::h3_store_packs::PackFiles;
    use level_packs::texture_pack::{Pack, Wrote, path_for};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let files = PackFiles::default();
    let (slot1, slot2) = (pack(0x1111, 7), pack(0xc5ca1d67, 7));
    let (p1, p2) = (path_for(data, "100_citadel", 1), path_for(data, "100_citadel", 2));
    let bytes = slot1.bytes() as u64;
    assert_eq!(files.write(&slot1, &p1).unwrap(), Wrote { bytes, new: bytes });
    assert_eq!(files.write(&slot2, &p2).unwrap(), Wrote { bytes, new: 0 });
    // A source pack of the same maps stores nothing new either.
    let source = path_for(data, "100_citadel-source", 9);
    assert_eq!(files.write(&pack(0x9, 7), &source).unwrap().new, 0);
    assert_eq!(files.totals(), Wrote { bytes: 3 * bytes, new: bytes });
    for (path, p) in [(&p1, &slot1), (&p2, &slot2), (&source, &pack(0x9, 7))] {
        assert_eq!(&Pack::read(path).unwrap(), p);
        assert!(std::fs::metadata(path).unwrap().len() < 100, "{} is an index", path.display());
    }
    // The raw prune counts the packs' hashes as named: the pixels stay, and
    // a raw file nothing names goes.
    let tags = content::store::tags_root(data);
    let stray = level_packs::texture_pack::raw_dir(data).join("00").join("00".repeat(32));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"stray").unwrap();
    let named = tags::repo::prune::named_raws(&tags, &[]).unwrap();
    assert!(named.contains(&slot1.textures[0].pixel_hash().to_string()));
    let pruned = tags::repo::prune::prune_raws(&tags, &[], std::time::Duration::ZERO, false).unwrap();
    assert_eq!(pruned.removed, ["00".repeat(32)]);
    assert_eq!(Pack::read(&p2).unwrap(), slot2);
}

// A store imported before packs were indexes: its version 1 packs are
// rewritten in place and read back the same, with no map converted again.
#[test]
fn version_1_texture_packs_upgrade_without_converting_their_maps() {
    use crate::h3_store_packs::{PackFiles, upgrade_all};
    use level_packs::texture_pack::{Pack, path_for};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let old = pack(0x5, 7);
    let mut v1 = b"H2TP".to_vec();
    for w in [1, old.structure_checksum, 1] {
        v1.extend_from_slice(&w.to_le_bytes());
    }
    let t = &old.textures[0];
    v1.extend_from_slice(&t.key.to_le_bytes());
    v1.extend_from_slice(&t.width.to_le_bytes());
    v1.extend_from_slice(&t.height.to_le_bytes());
    v1.extend_from_slice(&[t.format as u8, t.curve as u8, t.levels.len() as u8, 0]);
    for l in &t.levels {
        v1.extend_from_slice(&(l.len() as u32).to_le_bytes());
        v1.extend_from_slice(l);
    }
    let (p0, p1) = (path_for(data, "030_outskirts", 0), path_for(data, "030_outskirts-source", 1));
    for p in [&p0, &p1] {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, &v1).unwrap();
    }
    let broken = path_for(data, "030_outskirts", 2);
    std::fs::create_dir_all(broken.parent().unwrap()).unwrap();
    std::fs::write(&broken, &v1[..v1.len() - 1]).unwrap();
    let files = PackFiles::default();
    let (upgraded, failed) = upgrade_all(data, &files);
    assert_eq!(upgraded, 2);
    assert_eq!(failed.len(), 1);
    assert!(failed[0].starts_with(&broken.display().to_string()), "{failed:?}");
    let bytes = old.bytes() as u64;
    assert_eq!((files.totals().bytes, files.totals().new), (2 * bytes, bytes), "the two packs share one copy");
    assert_eq!(Pack::read(&p0).unwrap(), old);
    assert_eq!(Pack::read(&p1).unwrap(), old);
    // A second run finds nothing to do.
    assert_eq!(upgrade_all(data, &PackFiles::default()).0, 0);
}

#[test]
fn a_texture_pack_that_does_not_write_names_its_path_and_leaves_no_temporary() {
    use crate::h3_store_packs::PackFiles;
    use level_packs::texture_pack::path_for;
    let dir = tempfile::tempdir().unwrap();
    let files = PackFiles::default();
    let good = path_for(dir.path(), "120_halo", 0);
    files.write(&pack(0x1, 7), &good).unwrap();
    // A file where the pack's directory should be: the write fails.
    let blocked = path_for(dir.path(), "120_halo", 1);
    std::fs::write(blocked.parent().unwrap(), b"not a directory").unwrap();
    // The pixels store; the index does not.
    for (checksum, key) in [(0x2, 7), (0x3, 9)] {
        let why = files.write(&pack(checksum, key), &blocked).unwrap_err();
        assert!(why.starts_with(&format!("{}: ", blocked.display())), "{why}");
    }
    assert!(!blocked.exists());
}

// Walk the actual rebuilt references. A model path alone can still name
// a library export missing the mission's variant rows.
#[cfg(unix)]
fn check_jungle_cast<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, sandbox: &str) {
    use h1_campaign::ai::h2::{Character, ScenarioAi};
    use tags::geometry::TagView;

    let ai = ScenarioAi::read_map(map).unwrap();
    assert_eq!(ai.squads.len(), 103, "{sandbox}");
    let metadata = tags::object::Metadata::read(map).unwrap();
    let view = TagView::new(&metadata.bytes, metadata.base);
    let word = |b: &[u8], off: usize| u32::from_le_bytes(b[off..off + 4].try_into().unwrap());
    for (i, role, index, variant) in [
        (3, "brute_captain_major_no_grenade", 11, "captain_major"),
        (4, "brute_captain_major_no_grenade", 11, "captain_major"),
        (5, "grunt", 0, "minor"),
        (6, "grunt", 0, "minor"),
        (7, "brute_captain_no_grenade", 1, "captain"),
        (16, "jackal", 0, "minor"),
        (22, "jackal_sniper", 2, "sniper"),
        (26, "brute_captain_no_grenade", 1, "captain"),
        (30, "jackal_sniper", 2, "sniper"),
        (36, "jackal", 0, "minor"),
        (41, "brute_captain_no_grenade", 1, "captain"),
        (50, "jackal_sniper", 2, "sniper"),
        (55, "jackal", 0, "minor"),
        (62, "jackal_sniper", 2, "sniper"),
        (63, "jackal_sniper", 2, "sniper"),
        (68, "jackal_sniper", 2, "sniper"),
        (78, "jackal_sniper", 2, "sniper"),
        (80, "jackal_sniper", 2, "sniper"),
        (81, "brute_captain_no_grenade", 1, "captain"),
        (82, "brute_captain_no_grenade", 1, "captain"),
        (83, "grunt", 0, "minor"),
        (88, "brute_captain_no_grenade", 1, "captain"),
        (92, "jackal_sniper", 2, "sniper"),
        (102, "jackal_sniper", 2, "sniper"),
    ] {
        let squad = &ai.squads[i];
        assert!(squad.character >= 0, "{sandbox}: {} lacks a character", squad.name);
        assert!(squad.starting_locations.iter().all(|s| s.character == squad.character));
        let id = ai.character_palette[squad.character as usize];
        let tag = map.tag(id).unwrap();
        assert_eq!(tag.group, FourCC(*b"char"));
        // Other sandboxes may substitute their own cast.
        if sandbox != "halo3" {
            continue;
        }
        assert_eq!(tag.name.as_deref().unwrap().rsplit('\\').next(), Some(role));
        let root = view.range(tag.index_address, 0xec).unwrap();
        let character = Character::read(&TagView::new(root, tag.index_address)).unwrap();
        let variants = view.block(root, 0x2c, 0xc).unwrap();
        assert_eq!(variants.len(), 1);
        let name = tags::StringId(word(variants[0], 0));
        assert_eq!(name.resolve(map.strings()).unwrap(), Some(variant));
        assert_eq!(word(variants[0], 4) as u16 as usize, index);
        let biped = map.tag(character.unit).unwrap();
        assert_eq!(biped.group, FourCC(*b"bipd"));
        let model = map.tag(word(view.range(biped.index_address, 0x3c).unwrap(), 0x38)).unwrap();
        assert_eq!(model.group, FourCC(*b"hlmt"));
        let rows = view.block(view.range(model.index_address, 0x58).unwrap(), 0x50, 0x38).unwrap();
        assert_eq!(tags::StringId(word(rows[index], 0)), name);
    }
}

#[test]
#[cfg(unix)]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and a store with Halo 2 extracted ($H2_TAGS)"]
fn disc_sierra_opening_imports_into_a_temp_store() {
    use tags::repo::{Body, Node, TagSource, Value};
    use workspace::level_sandbox::{build_file, level_ref};
    use workspace::sandbox::{checkout_dirs, read_dirs, resolve_in};

    let iso = iso().expect("the explicit Sierra test requires a Halo 3 disc (set H3_ISO)");
    let extracted = std::env::var_os("H2_TAGS").map(PathBuf::from)
        .unwrap_or_else(|| content::store::tags_root(&content::store::default_data_root()));
    assert!(h1_import::import::halo2_extracted(&extracted),
        "the explicit Sierra test requires Halo 2 exports at {} (set H2_TAGS)", extracted.display());
    let data = tempfile::tempdir().unwrap();
    let root = content::store::tags_root(data.path());
    linked_store(&extracted, &root);
    let maps = s(&["010_jungle"]);
    let content = crate::repo_root().join("content");
    let req = Request { iso: &DiscRef::Path(iso.clone()), data: data.path(), maps: &maps, content: &content, force: false, dry_run: false, verbose: false, loose: &[] };
    let summary = import(&req, &mut |l| eprintln!("{l}")).unwrap();
    let result = &summary.maps[0];
    assert!(result.level.entered, "{:?} {:?}", result.failed, result.level.refused);
    assert_eq!(result.level.report.as_ref().unwrap().starts, 4);
    let mut store = Store::open_game(Game::Halo3, &root).unwrap();
    let entry = store.level("010_jungle").unwrap();
    assert_eq!(entry.kind, LevelKind::Campaign);
    assert_eq!(entry.scenario.path, r"halo3\levels\solo\010_jungle\010_jungle");
    assert_eq!(entry.sandbox, "halo3");
    assert_eq!(entry.info.names["en"], "Sierra 117");
    assert!(entry.info.teams.is_empty());
    // The continuous route skips source zone 8. Texture packs use dense
    // runtime slots while the structure keys retain the disc zone number.
    for (slot, zone) in [1, 2, 3, 4, 5, 6, 7, 9, 10].into_iter().enumerate() {
        for group in [*b"sbsp", *b"ltmp"] {
            let key = TagKey::new(FourCC(group), format!(r"{}\zone_{zone}", entry.scenario.path));
            assert!(store.keys().any(|k| *k == key), "missing composed {key}");
        }
        let pack = level_packs::texture_pack::path_for(data.path(), "010_jungle", slot as u16);
        assert!(pack.is_file(), "zone {zone} missing {}", pack.display());
    }
    for index in [0, 1] {
        let pack = level_packs::texture_pack::path_for(data.path(), "010_jungle-source", index);
        assert!(pack.is_file(), "missing {}", pack.display());
    }
    let chief = TagKey::new(FourCC(*b"bipd"), format!("{}{}", Game::Halo3.prefix(), h3_convert::characters::CHIEF.biped));
    assert!(store.keys().any(|k| *k == chief));
    // Check the actual stored tree, including the post-conversion squad pass.
    let scenario = entry.scenario.clone();
    let tag = store.repo().read(&scenario).unwrap().unwrap();
    let Body::Tree(tree) = tag.body else { panic!("expected a loose scenario") };
    let block = |parent: &Node, offset: u32| {
        let Some((_, Value::Block(index))) = parent.fields.iter().find(|(at, _)| *at == offset)
            else { panic!("missing scenario block at {offset:#x}") };
        &tree.nodes[*index as usize]
    };
    let scnr = &tree.nodes[0];
    assert_eq!(block(scnr, 0x210).count, 9);
    assert_eq!(block(scnr, 0x130).count, 10);
    let points = block(scnr, 0x1d8);
    assert_eq!((points.count, points.size), (1, 0x80));
    let schedule_failures: Vec<_> = result.level.losses.iter()
        .filter(|(_, reason)| reason.contains("not scheduled"))
        .collect();
    assert!(schedule_failures.is_empty(), "incomplete Sierra encounters: {schedule_failures:?}");
    assert_eq!(block(scnr, 0x1b8).count, 15);
    assert_eq!(block(scnr, 0x1c0).count, 15);
    assert_eq!(block(scnr, 0x238).size, 20);
    let squads = block(scnr, 0x160);
    // Crater through Brute Ambush, including the split sniper starts.
    assert_eq!((squads.count, squads.size), (103, 0x74));
    for (i, count) in [
        4, 1, 4, 1, 1, 4, 3,
        1, 1, 4, 8, 4, 4, 1, 1, 4, 2,
        1, 2, 4, 4, 2, 1, 1, 3, 3,
        1, 1, 3, 4, 2, 2, 1, 1, 1, 4, 2, 4,
        2, 2, 3, 1, 1, 6, 1, 1, 6, 1, 1, 6,
        3, 3, 1, 1, 1, 2, 1, 1, 6, 1, 1, 6, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 2, 4, 1, 1, 4, 1, 1, 4, 6, 6,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    ].into_iter().enumerate() {
        assert_eq!(block(squads, i as u32 * squads.size + 0x48).count, count);
    }
    let mut set = disc::open_set(|| File::open(&iso).map(BufReader::new), "010_jungle").unwrap();
    for name in structure::bsp_names(&mut set).unwrap().iter().take(2) {
        for group in [*b"sbsp", *b"ltmp"] {
            let key = structure::key(Game::Halo3.prefix(), FourCC(group), name);
            assert!(store.keys().any(|k| *k == key), "missing {key}");
        }
    }
    drop(store);
    let dirs = checkout_dirs(&crate::repo_root()).unwrap();
    let sandboxes = resolve_in(read_dirs(&dirs).unwrap(), &root).unwrap();
    let level = level_ref(&root, "010_jungle").unwrap();
    for (sandbox, player) in [
        ("halo1", r"halo1\characters\cyborg\cyborg"),
        ("halo2", r"objects\characters\masterchief\masterchief"),
        ("halo3", chief.path.as_str()),
    ] {
        if sandbox == "halo1" && sandboxes.get(sandbox).is_none() {
            continue;
        }
        let built = build_file(&root, &sandboxes, &level, sandbox).unwrap_or_else(|e| panic!("{sandbox}: {e}"));
        let mut map = map::Map::from_reader(std::io::Cursor::new(built.bytes)).unwrap();
        check_jungle_cast(&mut map, sandbox);
        for path in [scenario.path.as_str(), player] {
            assert!(map.tags().iter().any(|tag| tag.name.as_deref() == Some(path)), "{sandbox}: missing {path}");
        }
    }
    assert!(import(&req, &mut |_| {}).unwrap().maps[0].skipped);
}

#[test]
fn default_import_selects_multiplayer_then_the_missions_then_the_films() {
    let dir = tempfile::tempdir().unwrap();
    let iso = dir.path().join("halo3.iso");
    std::fs::write(&iso, fixture_disc(&retail_listing())).unwrap();
    let maps = disc_maps(&DiscRef::Path(iso.clone())).unwrap();
    assert_eq!(maps, retail_maps());
    // A partial source selects only the missions it actually holds.
    std::fs::write(&iso, fixture_disc(&[("010_jungle.map".into(), h3_header(0))])).unwrap();
    assert_eq!(disc_maps(&DiscRef::Path(iso)).unwrap(), ["010_jungle"]);
    let empty = dir.path().join("empty.iso");
    std::fs::write(&empty, fixture_disc(&[("shared.map".into(), h3_header(3))])).unwrap();
    assert!(disc_maps(&DiscRef::Path(empty)).unwrap_err().to_string().contains("no playable Halo 3 map"));
    assert!(disc_maps(&DiscRef::Path(dir.path().join("none.iso"))).is_err());
}

#[test]
fn every_retail_multiplayer_map_has_its_level_content() {
    let content = crate::repo_root().join("content");
    for m in RETAIL_MULTIPLAYER {
        let c = crate::h3_store_level::content_of(&content, m).unwrap_or_else(|e| panic!("{m}: {e}"));
        assert!(c.fog.is_some(), "{m}: no [fog]");
    }
}

#[test]
fn one_map_failing_or_panicking_leaves_the_others_imported() {
    let maps = s(&["chill", "nosuch", "guardian", "shrine"]);
    let mut said = Vec::new();
    let reports = each_map(&maps, &mut |l| said.push(l), |stem, say| match stem {
        "nosuch" => Err(anyhow!("reading nosuch.map from halo3.iso: not found")),
        "guardian" => panic!("a converter bug"),
        _ => {
            say(format!("{stem}: done"));
            Ok(MapReport { stem: stem.to_owned(), ..MapReport::default() })
        }
    });
    let stems: Vec<&str> = reports.iter().map(|m| m.stem.as_str()).collect();
    assert_eq!(stems, ["chill", "nosuch", "guardian", "shrine"]);
    assert_eq!((reports[0].failed.as_deref(), reports[3].failed.as_deref()), (None, None));
    assert!(reports[1].failed.as_deref().unwrap().contains("nosuch.map"), "{:?}", reports[1].failed);
    assert!(reports[2].failed.as_deref().unwrap().contains("panicked: a converter bug"), "{:?}", reports[2].failed);
    assert!(said.iter().any(|l| l.starts_with("nosuch: not imported: ")), "{said:?}");
    assert!(said.iter().any(|l| l == "shrine: done"), "{said:?}");
}

/// The disc tier: every multiplayer map of the owner's disc is listed and
/// has its menu data (names, descriptions, picture) and level content.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_multiplayer_map_is_listed_with_its_menu_data() {
    let Some(iso) = iso() else {
        eprintln!("skipped: no Halo 3 disc (set H3_ISO)");
        return;
    };
    let maps = disc_maps(&DiscRef::Path(iso.clone())).unwrap();
    assert_eq!(maps, retail_maps());
    let content = crate::repo_root().join("content");
    for m in &maps[..RETAIL_MULTIPLAYER.len()] {
        let menu = crate::h3_store_info::read(|| File::open(&iso).map(BufReader::new), m);
        assert!(menu.notes.is_empty(), "{m}: {:?}", menu.notes);
        assert!(menu.info.names.contains_key("en") && menu.info.descriptions.contains_key("en"), "{m}");
        assert!(menu.preview.is_some(), "{m}: no picture");
        crate::h3_store_level::content_of(&content, m).unwrap_or_else(|e| panic!("{m}: {e}"));
        eprintln!("{m}: {}", menu.info.names["en"]);
    }
}

type NoSet = (h3_map::resource::MapSet<std::io::Cursor<Vec<u8>>>, bool);

/// The lightmaps-only import writes bundles and nothing else: a dry run
/// writes nothing, and a map whose disc does not open is a named failure
/// with no store, tag or bundle folder made; the next map still runs.
#[test]
fn lightmaps_only_writes_no_store_and_names_a_map_it_cannot_open() {
    let data = tempfile::tempdir().unwrap();
    let mut said = Vec::new();
    let dry = lightmaps_only(&s(&["guardian"]), data.path(), true, |_| -> Result<NoSet> { unreachable!("a dry run opens nothing") }, &mut |l| said.push(l));
    assert!(dry.maps.is_empty());
    assert!(said[0].starts_with("would import guardian's lightmaps into"), "{said:?}");

    let mut asked = Vec::new();
    let sum = lightmaps_only(
        &s(&["guardian", "riverworld"]),
        data.path(),
        false,
        |stem| -> Result<NoSet> {
            asked.push(stem.to_owned());
            Err(anyhow!("no disc"))
        },
        &mut |_| {},
    );
    assert_eq!(asked, s(&["guardian", "riverworld"]));
    assert!(sum.maps.iter().all(|m| m.failed.as_deref().is_some_and(|w| w.contains("no disc"))), "{:?}", sum.maps);
    assert_eq!(std::fs::read_dir(data.path()).unwrap().count(), 0, "nothing was written");
}

#[test]
fn campaign_cast_sources_prefer_complete_coverage_and_resolve_split_roles_once() {
    let partial = vec![("a", vec![0, 2]), ("b", vec![1, 2]), ("c", vec![1])];
    assert_eq!(cast_sources(partial.clone()), [("a", vec![0, 2]), ("b", vec![1])]);
    let mut complete = partial;
    complete.push(("d", vec![0, 1, 2]));
    assert_eq!(cast_sources(complete), [("d", vec![0, 1, 2])]);
    assert!(cast_sources(vec![("empty", vec![])]).is_empty());
}

#[test]
fn rejected_tags_survive_cache_hits_with_a_smaller_cast_selection() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let mut source = MapReport { stem: "020_base".into(), ..MapReport::default() };
    source.level.entered = true;
    let missing = (TagKey::new(FourCC(*b"snd!"), "sample"), String::from("empty page"));
    let unrelated = (TagKey::new(FourCC(*b"bitm"), "hud"), String::from("no glyphs"));
    source.errors.extend([missing.clone(), unrelated]);
    source.cast_error_count = 1;
    store.record_errors(&source.stem, source.errors.iter().map(|(k, why)| (k, why.as_str()))).unwrap();
    let maps = [source];
    let mut cast = vec![MapReport { stem: "shared-020_base".into(), ..MapReport::default() }];
    assert!(cast_sounds(&maps, "020_base", &mut cast[0]).is_some());
    cast_diagnostics(&mut store, &mut cast, true).unwrap();
    distinct_cast_errors(&maps, &mut cast);
    assert_eq!(maps[0].rejection_count(), 2);
    assert_eq!(cast[0].rejection_count(), 0);
    store.commit().unwrap();
    drop(store);
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let mut warm = vec![];
    cast_diagnostics(&mut store, &mut warm, false).unwrap();
    distinct_cast_errors(&[MapReport::cached(&store, "guardian")], &mut warm);
    assert_eq!(warm[0].errors, [missing]);
    distinct_cast_errors(&[MapReport::cached(&store, "020_base")], &mut warm);
    assert_eq!(warm[0].rejection_count(), 0);
}

#[test]
fn campaign_cast_reuses_only_the_exact_completed_export() {
    let rows: Vec<_> = ["other", "skipped", "failed", "incomplete", "selected"]
        .into_iter()
        .map(|stem| {
            let mut report = MapReport { stem: stem.into(), ..MapReport::default() };
            report.level.entered = stem != "incomplete";
            report.skipped = stem == "skipped";
            report.failed = (stem == "failed").then(|| "failed conversion".into());
            report.sounds.stored.insert(TagKey::new(FourCC(*b"snd!"), stem.to_owned()));
            report
        })
        .collect();
    let mut cast = MapReport::default();
    let selected = cast_sounds(&rows, "selected", &mut cast).unwrap();
    assert_eq!(selected.len(), 1);
    assert!(selected.iter().all(|k| k.path == "selected"));
    for name in ["skipped", "failed", "incomplete", "absent"] {
        assert!(cast_sounds(&rows, name, &mut cast).is_none());
    }
}

/// A step run again on its own learns every key it gave, stored or
/// reused (`refresh`); the log stops when taken.
#[test]
fn the_put_log_names_stored_and_reused_keys_until_taken() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let src = source_of("guardian", LevelKind::Multiplayer);
    let (a, b) = (built(Game::Halo3, "ui\\chud\\a", 1), built(Game::Halo3, "ui\\chud\\b", 2));
    store.put_built(&src, CONVERTER, &a).unwrap();
    store.log_puts();
    assert_eq!(store.put_built(&src, CONVERTER, &a).unwrap(), Outcome::Reused { variant: None });
    assert_eq!(store.put_built(&src, CONVERTER, &b).unwrap(), Outcome::New);
    let log = store.take_put_log();
    assert_eq!(log, [a.tag.key.clone(), b.tag.key.clone()].into_iter().collect());
    store.put_built(&src, CONVERTER, &built(Game::Halo3, "ui\\chud\\c", 3)).unwrap();
    assert!(store.take_put_log().is_empty());
}

/// The line an import ends with: a map whose HUD alone was made again was
/// converted, and one left alone was not.
#[test]
fn the_end_counts_each_map_once() {
    let map = |skipped, refreshed: &[&'static str], failed: Option<&str>| MapReport {
        skipped,
        refreshed: refreshed.to_vec(),
        failed: failed.map(str::to_owned),
        level: LevelStep { entered: failed.is_none(), ..Default::default() },
        ..MapReport::default()
    };
    let all = [map(false, &[], None), map(true, &["hud"], None), map(true, &[], None), map(false, &[], Some("no map"))];
    let sum = Summary { maps: all.to_vec(), shared: Vec::new() };
    assert_eq!(
        sum.ending(5).words("Halo 3"),
        "Halo 3: 2 levels converted, 1 unchanged, 1 level could not be converted, stopped with 1 to go"
    );
    let same = Summary { maps: vec![map(true, &[], None); 24], shared: Vec::new() };
    assert_eq!(same.ending(24).words("Halo 3"), "Halo 3: nothing new, all 24 levels were already converted");
}
