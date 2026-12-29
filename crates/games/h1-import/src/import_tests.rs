use super::*;
use super::memo::{Reader, memo_difference};
use h1_map::testing::{Opts, build};
use h1_store::{Inputs, LevelEntry, MemoOut};
use tags::repo::{Body, LooseTag, Node, Tree, Value};

fn k(group: &[u8; 4], p: &str) -> TagKey {
    key::key(FourCC(*group), p).unwrap()
}

fn tag(k: &TagKey, refs: &[&TagKey]) -> LooseTag {
    LooseTag {
        key: k.clone(),
        body: Body::Tree(Tree {
            nodes: vec![Node {
                bytes: vec![0; 4 * refs.len() + 4],
                count: 1,
                size: 4 * refs.len() as u32 + 4,
                align: 4,
                fields: refs
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (4 * i as u32, Value::Ref((*r).clone())))
                    .collect(),
            }],
            ..Tree::default()
        }),
    }
}

fn source(stem: &str, kind: SourceKind) -> Source {
    Source {
        kind,
        stem: stem.into(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

fn hash(n: u8) -> h1_store::InputsHash {
    Inputs::new(1).source(&[n]).finish()
}

/// A store with one level that imported and one refused for an error.
fn store_with_levels(dir: &Path) -> Store {
    let mut s = Store::open(dir).unwrap();
    let src = source("bloodgulch", SourceKind::Disc);
    let sky = k(b"sky ", "sky\\a");
    let scnr = k(b"scnr", "levels\\a\\a");
    // A sky carries its payload (`Store::add_level` refuses one without).
    let mut sky_tag = tag(&sky, &[]);
    if let Body::Tree(t) = &mut sky_tag.body {
        t.raws.push(tags::repo::RawRes {
            origin: tags::repo::Origin::Local,
            len: 4,
            hash: tags::repo::sha256(b"sky!"),
        });
    }
    s.put(&src, 1, &sky_tag, hash(1)).unwrap();
    s.put(&src, 1, &tag(&scnr, &[&sky]), hash(2)).unwrap();
    s.add_level(LevelEntry {
        stem: "bloodgulch".into(),
        kind: LevelKind::Multiplayer,
        source: SourceKind::Disc,
        sandbox: "halo1".into(),
        scenario: scnr,
        variants: BTreeMap::new(),
        info: Default::default(),
    })
    .unwrap();
    let ce = source("timberland", SourceKind::CustomEdition);
    let rw = k(b"mode", "vehicles\\rwarthog\\rwarthog");
    s.record_error("timberland", &rw, "no converter handles mod2 vehicles\\rwarthog\\rwarthog")
        .unwrap();
    s.refuse_level("timberland", std::slice::from_ref(&rw)).unwrap();
    s.add_source(&src, "bloodgulch.map", &[1; 32], &["bloodgulch".into()])
        .unwrap();
    let _ = ce;
    s
}

#[test]
fn status_names_sources_levels_keys_and_errors() {
    let d = tempfile::tempdir().unwrap();
    let s = store_with_levels(d.path());
    let text = status_text(&s);
    assert!(text.contains("bloodgulch.map"), "{text}");
    assert!(text.contains("levels listed: 1"), "{text}");
    assert!(text.contains("bloodgulch (Multiplayer, disc, sandbox halo1"), "{text}");
    assert!(text.contains("keys: 2, variant files: 0"), "{text}");
    assert!(text.contains("sky \u{b7}h1"), "the group with the store's format: {text}");
    assert!(text.contains("scnr\u{b7}h1"), "{text}");
    assert!(text.contains("errors: 1; levels not listed: 1"), "{text}");
}

#[test]
fn errors_lists_each_level_by_its_errors_and_reached_keys() {
    let d = tempfile::tempdir().unwrap();
    let s = store_with_levels(d.path());
    let text = errors_text(&s);
    assert!(text.contains("timberland: NOT listed"), "{text}");
    assert!(
        text.contains("error halo1\\vehicles\\rwarthog\\rwarthog.mode: no converter handles mod2"),
        "{text}"
    );
    assert!(text.contains("reaches halo1\\vehicles\\rwarthog\\rwarthog.mode"), "{text}");
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(errors_text(&Store::open(empty.path()).unwrap()), "no errors\n");
}

/// A Custom Edition folder: one invented multiplayer map and its resource
/// maps' names, no Halo 2 beside it.
fn ce_folder(stem: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let mut file = build(&Opts {
        ce: true,
        ..Opts::default()
    })
    .file;
    file[0x60] = 1;
    std::fs::write(d.path().join(format!("{stem}.map")), file).unwrap();
    for r in h1_store::sources::CE_RESOURCE_MAPS {
        std::fs::write(d.path().join(format!("{r}.map")), b"x").unwrap();
    }
    d
}

#[test]
fn disc_prefetch_hashes_the_compressed_bytes_and_preserves_plan_order() {
    use h1_map::testing::{compress, disc_image};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("halo1.iso");
    let maps = ["alpha", "bravo", "gamma"].map(|stem| {
        let mut file = build(&Opts::default()).file;
        file[0x20..0x25].copy_from_slice(stem.as_bytes());
        compress(&file)
    });
    let image = disc_image(h1_map::disc::HALO1_TITLE_ID, &[
        ("alpha.map", maps[0].clone()),
        ("bravo.map", maps[1].clone()),
        ("gamma.map", maps[2].clone()),
    ]);
    std::fs::write(&path, image).unwrap();
    let src = DiscRef::Path(path);
    let mut iso = src.open().unwrap();
    let disc = Disc::open(&mut iso).unwrap();
    let mut original = DiscSource { src, iso, disc };
    let index = DiscIndex::from(&original);
    let sources = ["gamma", "alpha", "bravo"].map(|stem| source(stem, SourceKind::Disc));
    let mut seen = Vec::new();
    prefetch(sources.iter().collect(), Some(&index), &[], &Arc::default(), &BTreeMap::new(), |(s, read)| {
        let Read::Opened(opened) = read? else { panic!("{} was not opened", s.stem) };
        // Shared asset extraction can seek the original reader while
        // workers read other entries from their own handles.
        let entry = original.disc.map(&s.stem).unwrap();
        let bytes = original.iso.read(entry)?;
        let expected: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(opened.sha, expected);
        assert_eq!(opened.h1.header().name, s.stem);
        seen.push(opened.name);
        Ok(())
    }).unwrap();
    assert_eq!(seen, ["gamma.map", "alpha.map", "bravo.map"]);
}

#[test]
fn a_bad_prefetched_source_is_reported_in_place_and_does_not_block_the_others() {
    let ce = ce_folder("alpha");
    let mut file = std::fs::read(ce.path().join("alpha.map")).unwrap();
    // Discovery sees a valid header. Opening the map finds a short body.
    std::fs::write(ce.path().join("broken.map"), &file[..h1_map::HEADER_LEN]).unwrap();
    file[0x20..0x24].copy_from_slice(b"zulu");
    std::fs::write(ce.path().join("zulu.map"), file).unwrap();
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let request = request(data.path(), &dirs, &none);
    for _ in 0..2 {
        let summary = import(&request, &mut |_| {}).unwrap();
        let order: Vec<_> = summary.sources.iter().map(|s| s.stem.as_str()).collect();
        assert_eq!(order, ["alpha", "broken", "zulu"]);
        let LevelResult::Refused(why) = &summary.sources[1].result else { panic!("short map accepted") };
        assert!(why[0].contains("broken.map"), "{why:?}");
        for i in [0, 2] {
            // Tried both times: neither has a level to be built with.
            assert!(matches!(summary.sources[i].result, LevelResult::Refused(_)));
        }
        let store = Store::open(content::store::tags_root(data.path())).unwrap();
        let names: Vec<_> = store.sources().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["alpha.map", "zulu.map"]);
    }
}

/// A community folder holds a map and no resource maps: it borrows the
/// Halo PC folder's, and its stem is plain. With no folder holding them the
/// error names the file and each resource map it needs.
#[test]
fn a_community_map_borrows_the_halo_pc_folders_resource_maps() {
    let pc = ce_folder("alpha");
    let community = ce_folder("Yoyorast Island V2");
    for r in h1_store::sources::CE_RESOURCE_MAPS {
        std::fs::remove_file(community.path().join(format!("{r}.map"))).unwrap();
    }
    let file = community.path().join("Yoyorast Island V2.map");
    let bytes = std::fs::read(&file).unwrap();
    let dirs = [pc.path().to_owned(), community.path().to_owned()];
    let none = Arc::new(Vec::new());
    let h1 = open_pc_file(&file, &bytes, &dirs, &none, Err(NO_BUMP_PALETTE_CE.into())).unwrap();
    assert!(h1.resources().is_borrowed());
    let own =
        open_pc_file(&pc.path().join("alpha.map"), &bytes, &dirs, &none, Err(NO_BUMP_PALETTE_CE.into())).unwrap();
    assert!(!own.resources().is_borrowed());

    let data = tempfile::tempdir().unwrap();
    let h2 = data.path().join("no-halo2.iso");
    let sum = import(&request(data.path(), &dirs, &h2), &mut |_| {}).unwrap();
    let stems: Vec<&str> = sum.sources.iter().map(|s| s.stem.as_str()).collect();
    assert_eq!(stems, ["alpha", "yoyorast_island_v2"]);
    for s in &sum.sources {
        let LevelResult::Refused(why) = &s.result else { panic!("{:?}", s.result) };
        assert!(!why[0].contains("none has them"), "{}: {why:?}", s.stem);
    }

    let alone = [community.path().to_owned()];
    let sum = import(&request(data.path(), &alone, &h2), &mut |_| {}).unwrap();
    let LevelResult::Refused(why) = &sum.sources[0].result else { panic!() };
    assert!(
        why[0].contains("Yoyorast Island V2.map: needs bitmaps.map (1 bitmap tags)"),
        "{why:?}"
    );
    assert!(why[0].contains("none has them"), "{why:?}");
}

/// A level that did not open has its reason in the store until it does.
#[test]
fn a_level_that_does_not_open_says_why_in_the_store_until_it_opens() {
    let ce = ce_folder("alpha");
    let shared = ce.path().join("bitmaps.map");
    std::fs::remove_file(&shared).unwrap();
    let data = tempfile::tempdir().unwrap();
    let h2 = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let of_opening = |store: &Store| store.errors_in("alpha").iter().any(|(_, why)| why.contains("needs bitmaps.map"));
    let run = || {
        import(&request(data.path(), &dirs, &h2), &mut |_| {}).unwrap();
        Store::open(content::store::tags_root(data.path())).unwrap()
    };
    let store = run();
    assert!(of_opening(&store) && store.refused_levels().contains_key("alpha"));
    std::fs::write(shared, b"x").unwrap();
    let store = run();
    assert!(!of_opening(&store) && !store.refused_levels()["alpha"].contains(&unopened_key("alpha").unwrap()));
}

/// Halo PC's maps take Halo 1's Xbox bump palette from the disc; with no
/// disc a PC map opens with the reason, which its P8 bump image's
/// conversion fails with, and a palette given clears it.
#[test]
fn a_halo_pc_map_without_the_disc_names_the_missing_bump_palette() {
    let why = pc_bump_palette(None).unwrap_err();
    assert!(why.contains("halo1.iso") && why.contains("default.xbe"), "{why}");
    let pc = ce_folder("infinity");
    let file = pc.path().join("infinity.map");
    let bytes = std::fs::read(&file).unwrap();
    let dirs = [pc.path().to_owned()];
    let none = Arc::new(Vec::new());
    let h1 = open_pc_file(&file, &bytes, &dirs, &none, Err(why.clone())).unwrap();
    assert!(h1.bump_palette().is_none());
    assert_eq!(h1.no_bump_palette(), Some(why.as_str()));
    let palette = h1_map::BumpPalette::new(std::array::from_fn(|_| 0xff80_80ff)).unwrap();
    let h1 = open_pc_file(&file, &bytes, &dirs, &none, Ok(palette.clone())).unwrap();
    assert_eq!(h1.bump_palette(), Some(&palette));
    assert_eq!(h1.no_bump_palette(), None);
}

/// A Halo PC level is official (`pc`); one whose header names another
/// level is the community's.
#[test]
fn the_halo_pc_levels_import_as_pc() {
    let pc = ce_folder("dangercanyon");
    let file = pc.path().join("dangercanyon.map");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[0x20..0x40].fill(0);
    bytes[0x20..0x2c].copy_from_slice(b"dangercanyon");
    std::fs::write(&file, &bytes).unwrap();
    let sources = h1_store::sources::ce_sources(pc.path()).unwrap();
    assert_eq!(sources[0].kind, SourceKind::Pc);
    let line = SourceReport {
        stem: "dangercanyon".into(),
        kind: SourceKind::Pc,
        level: LevelKind::Multiplayer,
        counts: Counts::default(),
        errors: 0,
        result: LevelResult::Entered,
        kept: false,
        stages: Stages::default(),
    }
    .line();
    assert!(line.contains("pc"), "{line}");
}

/// The console prints one short line per map; the long ones are the log's.
#[test]
fn a_map_prints_one_short_line() {
    let mut r = SourceReport {
        stem: "a10".into(),
        kind: SourceKind::Disc,
        level: LevelKind::Campaign,
        counts: Counts { new: 5, reused: 2, variant: 1, disc_wins: 0 },
        errors: 3,
        result: LevelResult::Entered,
        kept: false,
        stages: Stages::default(),
    };
    r.stages.level.time = std::time::Duration::from_millis(1500);
    assert_eq!(r.console_line(), "a10: 1.5 s, new 5, reused 3, 3 error(s); level imported");
    r.result = LevelResult::Skipped(UNCHANGED.into());
    assert_eq!(r.console_line(), "a10: unchanged");
}

fn request<'a>(data: &'a Path, ce: &'a [PathBuf], h2: &'a Path) -> Request<'a> {
    Request {
        iso: None,
        ce,
        data,
        h2_disc: h2,
        force: false,
        only: &[],
        need_halo2: false,
        dry_run: false,
        verify_memo: false,
    }
}

/// Without exported gameplay tags the level cannot be built. The
/// import names why, and a second import tries the level again: only one
/// that is in the store without errors is left alone.
#[test]
fn a_level_that_cannot_convert_is_listed_with_its_error_and_a_rerun_tries_it_again() {
    let ce = ce_folder("alpha");
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let mut said = Vec::new();
    let first = import(&request(data.path(), &dirs, &none), &mut |s| said.push(s)).unwrap();
    assert_eq!(first.sources.len(), 1);
    let LevelResult::Refused(why) = &first.sources[0].result else {
        panic!("{:?}", first.sources[0].result)
    };
    assert!(why[0].contains("alpha"), "{why:?}");
    assert_eq!(first.entered(), 0);
    assert_eq!(first.refused(), 1);
    let store = Store::open(content::store::tags_root(data.path())).unwrap();
    assert!(store.level("alpha").is_none());
    assert!(store.refused_levels().contains_key("alpha"), "listed in errors.txt");
    assert!(errors_text(&store).contains("alpha: NOT listed"));
    let again = import(&request(data.path(), &dirs, &none), &mut |_| {}).unwrap();
    assert!(matches!(again.sources[0].result, LevelResult::Refused(_)));
}

/// A level an earlier import entered is still in the store, whole, after a
/// new import of it fails, and the report and `errors.txt` say both.
#[test]
fn a_level_whose_new_import_fails_plays_as_it_was_imported_before() {
    let ce = ce_folder("alpha");
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let root = content::store::tags_root(data.path());
    let scnr = k(b"scnr", "levels\\test\\alpha\\alpha");
    let earlier = LevelEntry {
        stem: "alpha".into(),
        kind: LevelKind::Multiplayer,
        source: SourceKind::CustomEdition,
        sandbox: "halo1".into(),
        scenario: scnr.clone(),
        variants: BTreeMap::new(),
        info: Default::default(),
    };
    {
        let mut s = Store::open(&root).unwrap();
        s.put(&source("alpha", SourceKind::CustomEdition), 1, &tag(&scnr, &[]), hash(1)).unwrap();
        s.add_level(earlier.clone()).unwrap();
    }
    let mut again = request(data.path(), &dirs, &none);
    again.force = true;
    let sum = import(&again, &mut |_| {}).unwrap();
    assert!(matches!(sum.sources[0].result, LevelResult::Refused(_)), "{:?}", sum.sources[0].result);
    assert!(sum.sources[0].kept);
    let line = sum.sources[0].console_line();
    assert!(line.contains("the level still plays as it was imported before") && !line.contains("NOT listed"), "{line}");
    let store = Store::open(&root).unwrap();
    assert_eq!(store.level("alpha"), Some(&earlier));
    assert!(store.refused_levels().contains_key("alpha"), "the failure is listed");
    let text = errors_text(&store);
    assert!(text.contains("alpha: listed as it was imported before; the new import failed"), "{text}");
    assert!(status_text(&store).contains("levels not listed: 0"), "{}", status_text(&store));
}

#[test]
fn halo_2_not_extracted_stops_the_import_and_says_so() {
    let ce = ce_folder("alpha");
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let mut r = request(data.path(), &dirs, &none);
    r.need_halo2 = true;
    let e = import(&r, &mut |_| {}).unwrap_err().to_string();
    assert!(e.contains("h2 tags extract"), "{e}");
    assert!(!content::store::tags_root(data.path()).join("halo1").exists(), "nothing written");
}

#[test]
fn only_picks_levels_and_a_dry_run_writes_nothing() {
    let ce = ce_folder("alpha");
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let only = ["nothere".to_owned()];
    let mut r = request(data.path(), &dirs, &none);
    r.only = &only;
    assert!(import(&r, &mut |_| {}).unwrap_err().to_string().contains("--only"));
    let mut r = request(data.path(), &dirs, &none);
    r.dry_run = true;
    let mut said = Vec::new();
    let sum = import(&r, &mut |s| said.push(s)).unwrap();
    assert!(sum.sources.is_empty());
    assert!(said[0].contains("would import alpha"), "{said:?}");
    assert!(!content::store::tags_root(data.path()).exists());
}

#[test]
fn a_level_puts_the_shaders_the_asset_stage_left_to_it() {
    // The glass shader and the stems it generates are the level's, while
    // nothing holds them; an asset the store has (or errored) is not.
    for g in [b"shad", b"stem", b"spas", b"bitm", b"unic"] {
        assert!(level_made(&k(g, "h1\\transparent\\glass_background_tint"), false));
        assert!(!level_made(&k(g, "h1\\transparent\\glass_background_tint"), true));
    }
    assert!(!level_made(&k(b"matg", "globals\\globals"), false));
}

/// A level's own bitmap (its lightmap) that its first import put is put
/// again: Gephyrophobia's kept the Halo PC page layout asset converter 14
/// restates, since the store's file made it "held". A key another map put
/// is put again too (b30 read a30's payload-less main file of
/// `halo1\h1\ui\shell\solo_game\player_help\player_help_text_b30`); only
/// this source's asset step's key stays that step's.
#[test]
fn a_levels_tag_another_import_put_is_put_again() {
    let lightmap = k(b"bitm", "scenarios\\multi\\h1_gephyrophobia\\h1_gephyrophobia_lightmap");
    assert!(!level_held(false));
    assert!(level_made(&lightmap, level_held(false)));
    let help = k(b"unic", "h1\\ui\\shell\\solo_game\\player_help\\player_help_text_b30");
    assert!(level_made(&help, level_held(false)));
    // This source's asset step gave it this run.
    assert!(level_held(true));
    assert!(!level_made(&lightmap, level_held(true)));
}

/// The b30 failure at the store: a30 put the help text's main file under
/// level converter 17 without its rows, then under 20 with them (a
/// variant). b30, which makes the same list, puts it again: the store reuses
/// a30's converter-20 copy and b30 names it, so its entry is accepted.
/// Naming nothing (the payload-less main file) is refused at entry, not at
/// load.
#[test]
fn a_level_names_the_payload_copy_another_map_put() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Store::open(d.path()).unwrap();
    let help = k(b"unic", "h1\\ui\\shell\\solo_game\\player_help\\player_help_text_b30");
    let a30 = Source { level: LevelKind::Campaign, ..source("a30", SourceKind::Disc) };
    let b30 = Source { level: LevelKind::Campaign, ..source("b30", SourceKind::Disc) };
    let root = map::build::Block::new(vec![0; 8]);
    let refs = h1_store::Refs::new();
    let bare = h1_store::Built::new(help.clone(), &root, &[], None, &refs, None).unwrap();
    let rows = h1_store::Built::new(help.clone(), &root, &[], None, &refs, Some(&b"rows"[..])).unwrap();
    assert_eq!(s.put_built(&a30, 17, &bare).unwrap(), Outcome::New);
    let Outcome::Variant(v) = s.put_built(&a30, 20, &rows).unwrap() else {
        panic!("a30's converter-20 copy is a variant beside the old main file")
    };
    let out = s.put_built(&b30, 20, &rows).unwrap();
    assert_eq!(out, Outcome::Reused { variant: Some(v.clone()) });
    let mut variants = BTreeMap::new();
    note_variant(&mut variants, &help, &out);
    assert_eq!(variants.get(&help), Some(&v));

    let scnr = k(b"scnr", "levels\\b30\\b30");
    s.put(&b30, 20, &tag(&scnr, &[&help]), hash(9)).unwrap();
    let entry = |variants: BTreeMap<TagKey, String>| LevelEntry {
        stem: "b30".into(),
        kind: LevelKind::Campaign,
        source: SourceKind::Disc,
        sandbox: "halo1".into(),
        scenario: scnr.clone(),
        variants,
        info: Default::default(),
    };
    let e = s.add_level(entry(BTreeMap::new())).unwrap_err();
    assert!(matches!(&e, StoreError::NoPayload { keys, .. } if keys == std::slice::from_ref(&help)), "{e}");
    s.add_level(entry(variants)).unwrap();
}

#[test]
fn a_level_puts_the_collections_its_spawns_name() {
    // Halo 1 has no tag a collection converts from: the level builds it.
    for g in [b"itmc", b"vehc", b"hmt ", b"char"] {
        assert!(level_made(&k(g, "h1\\item collections\\single weapons\\pistol"), false));
        // Another level's error for it refuses nothing before this one runs.
        assert!(only_level_made(FourCC(*g)));
    }
    assert!(!only_level_made(FourCC(*b"bitm")));
    // An effect only a script names is the level's while nothing holds it.
    // The particles an effect only the level names is built with go with it
    // (c20's `cyborg chip insertion`, dangercanyon's flame `pmov`s), unless
    // another step holds them.
    for g in [b"prt3", b"pmov", b"cont", b"pphy"] {
        let key = k(g, "h1\\effects\\particles\\flash\\cyborg chip insertion");
        assert!(level_made(&key, false), "{}", String::from_utf8_lossy(g));
        assert!(!level_made(&key, true));
    }
    // So is a light such an effect names (d40's `large explosion small
    // flare`), unless the object step or another map holds it.
    let light = k(b"ligh", "h1\\effects\\lights\\large explosion small flare");
    assert!(level_made(&light, false));
    assert!(!level_made(&light, true));
    assert!(!only_level_made(FourCC(*b"ligh")));
    let fixture = k(b"mach", r"h1\fixtures\lamp_placed");
    assert!(level_made(&fixture, false));
    assert!(!level_made(&fixture, true));
    assert!(level_made(&k(b"effe", "h1\\effects\\explosions\\large explosion no objects"), false));
    assert!(!only_level_made(FourCC(*b"effe")));
}

#[test]
fn a_level_puts_the_bipeds_its_actor_variants_colour() {
    // `Converter::actor_biped` keys a coloured variant's biped by its
    // `actv` path (Silent Cartographer's elite commander with the sword):
    // no Halo 1 biped converts to it, so the level puts it.
    let variant = k(b"bipd", "h1\\characters\\elite\\elite commander\\elite commander energy sword");
    assert!(level_made(&variant, false));
    // A Halo 1 biped the object step gave, or another map put, stays its.
    assert!(!level_made(&variant, true));
    assert!(!only_level_made(FourCC(*b"bipd")));
}

#[test]
fn a_ce_folder_may_hold_its_maps_in_a_maps_folder() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(ce_dir(d.path()), d.path());
    std::fs::create_dir(d.path().join("maps")).unwrap();
    assert_eq!(ce_dir(d.path()), d.path().join("maps"));
}

/// Rule 1: the closure check counts only this level's errors. Another
/// level's error for a key (a community map's mangled copy) refuses
/// nothing: this level converted the key itself first.
#[test]
fn the_closure_check_counts_only_the_levels_own_errors() {
    let h1 = H1Map::from_decompressed(build(&Opts::default()).file).unwrap();
    let scnr = h1.tags().iter().find(|t| t.group == Group::new(b"scnr")).unwrap();
    let g = h2_group(scnr.group).unwrap_or(scnr.group.0.to_be_bytes());
    let key = key::key(FourCC(g), &scnr.name.to_ascii_lowercase()).unwrap();
    let d = tempfile::tempdir().unwrap();
    let mut store = Store::open(d.path()).unwrap();
    store.record_error("yoyorast_island", &key, "cannot convert Base bitmap").unwrap();
    assert!(errored_in_closure(&h1, scnr, &store, "dangercanyon").is_empty());
    store.record_error("dangercanyon", &key, "its own").unwrap();
    let blocked = errored_in_closure(&h1, scnr, &store, "dangercanyon");
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].1, key);
}

/// Rule 2: a forced import drops another level's errors recorded under an
/// older converter (here a line from before errors carried one) and the
/// refusals they caused; the errors it records carry its version.
#[test]
fn a_forced_import_drops_errors_of_an_older_converter_and_stamps_its_own() {
    let ce = ce_folder("alpha");
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let root = content::store::tags_root(data.path());
    let fuel = k(b"weap", "weapons\\plasma_cannon\\plasma_cannon");
    {
        let mut s = Store::open(&root).unwrap();
        s.record_error("yoyorast_island", &fuel, "cannot convert Base bitmap e5090395")
            .unwrap();
        s.refuse_level("yoyorast_island", std::slice::from_ref(&fuel)).unwrap();
        // The store's converters are this build's: not stale.
        s.set_converter(&converter_version()).unwrap();
    }
    // Not forced, the converters unchanged: the old line stands.
    import(&request(data.path(), &dirs, &none), &mut |_| {}).unwrap();
    assert!(Store::open(&root).unwrap().is_errored(&fuel));
    let mut forced = request(data.path(), &dirs, &none);
    forced.force = true;
    import(&forced, &mut |_| {}).unwrap();
    let store = Store::open(&root).unwrap();
    assert!(!store.is_errored(&fuel), "{}", errors_text(&store));
    assert!(!store.refused_levels().contains_key("yoyorast_island"));
    // alpha fails (no Halo 2): its error is recorded under this version.
    let (_, key, _) = store
        .error_lines()
        .into_iter()
        .find(|(l, _, why)| *l == "alpha" && why.is_some())
        .expect("alpha's error");
    assert_eq!(store.error_converter("alpha", key), Some(converter_version().as_str()));
}

/// Rule 3: Halo PC's levels import before the community's, whatever their
/// names, so an official source converts a key both hold first.
#[test]
fn halo_pc_levels_import_before_a_community_map_named_before_them() {
    let pc = ce_folder("dangercanyon");
    let file = pc.path().join("dangercanyon.map");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[0x20..0x40].fill(0);
    bytes[0x20..0x2c].copy_from_slice(b"dangercanyon");
    std::fs::write(&file, &bytes).unwrap();
    let community = ce_folder("aaa_community");
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [community.path().to_owned(), pc.path().to_owned()];
    let sum = import(&request(data.path(), &dirs, &none), &mut |_| {}).unwrap();
    let order: Vec<(&str, SourceKind)> =
        sum.sources.iter().map(|s| (s.stem.as_str(), s.kind)).collect();
    assert_eq!(
        order,
        [("dangercanyon", SourceKind::Pc), ("aaa_community", SourceKind::CustomEdition)]
    );
}

// ---- the conversion memo ---------------------------------------------------

fn built(fill: u8) -> h1_store::Built {
    let root = map::build::Block::new(vec![fill; 16]);
    h1_store::Built::new(k(b"bitm", "x\\one"), &root, &[], None, &h1_store::Refs::new(), None).unwrap()
}

type Put = std::result::Result<Vec<(TagKey, Outcome)>, String>;

/// A conversion whose fingerprint is this, needing nothing else.
struct Known(Option<std::result::Result<h1_store::Fingerprint, String>>);

impl Reader for Known {
    fn fingerprint(&mut self, _version: &str) -> Option<std::result::Result<h1_store::Fingerprint, String>> {
        self.0.clone()
    }
}

fn put_built(store: &mut Store, src: &Source, b: &h1_store::Built) -> Put {
    let out = store.put_built(src, 1, b).map_err(|e| e.to_string())?;
    Ok(vec![(b.tag.key.clone(), out)])
}

/// "Conversion memo": a miss converts and records, a hit converts nothing
/// and gives the outcome a conversion would, and `--verify-memo` converts
/// a hit anyway and names a difference.
#[test]
fn a_memo_hit_converts_nothing_and_verify_names_a_difference() {
    let d = tempfile::tempdir().unwrap();
    let mut store = Store::open(d.path()).unwrap();
    store.start_import("1.1.1", false);
    let fp = || Known(Some(Ok(h1_store::Fingerprint([1; 32]))));
    let (a, b) = (source("a", SourceKind::Disc), source("b", SourceKind::Disc));
    let mut memo = MemoCounts::default();
    let mut mismatches = Vec::new();
    let first = memoised(&mut store, &a, Converter::Assets, &mut fp(), false, &mut memo, &mut mismatches, "senv x", |s, _| {
        put_built(s, &a, &built(1))
    })
    .unwrap();
    assert_eq!(first, [(k(b"bitm", "x\\one"), Outcome::New)]);
    let hit = memoised(&mut store, &b, Converter::Assets, &mut fp(), false, &mut memo, &mut mismatches, "senv x", |_, _| -> Put {
        panic!("a hit converts nothing")
    })
    .unwrap();
    assert_eq!(hit, [(k(b"bitm", "x\\one"), Outcome::Reused { variant: None })]);
    assert_eq!((memo.hit, memo.miss), (1, 1));
    // The same conversion again under --verify-memo: checked, no difference.
    memoised(&mut store, &b, Converter::Assets, &mut fp(), true, &mut memo, &mut mismatches, "senv x", |s, _| {
        put_built(s, &b, &built(1))
    })
    .unwrap();
    assert_eq!((memo.checked, memo.mismatched), (1, 0));
    // A conversion that puts other bytes is named.
    memoised(&mut store, &b, Converter::Assets, &mut fp(), true, &mut memo, &mut mismatches, "senv x", |s, _| {
        put_built(s, &b, &built(2))
    })
    .unwrap();
    assert_eq!((memo.checked, memo.mismatched), (2, 1));
    assert_eq!(mismatches.len(), 1);
    assert!(mismatches[0].starts_with("b: senv x: "), "{mismatches:?}");
    assert!(mismatches[0].contains("bytes differ"), "{mismatches:?}");
}

#[test]
fn a_tag_with_no_fingerprint_or_a_failed_conversion_is_not_memoised() {
    let d = tempfile::tempdir().unwrap();
    let mut store = Store::open(d.path()).unwrap();
    store.start_import("1.1.1", false);
    let a = source("a", SourceKind::Disc);
    let mut memo = MemoCounts::default();
    let mut mismatches = Vec::new();
    let mut ran = 0;
    let no_data = Some(Err("bitm y: no data".to_string()));
    memoised(&mut store, &a, Converter::Assets, &mut Known(no_data), false, &mut memo, &mut mismatches, "senv x", |s, _| {
        ran += 1;
        put_built(s, &a, &built(1))
    })
    .unwrap();
    memoised(&mut store, &a, Converter::Assets, &mut Known(None), false, &mut memo, &mut mismatches, "bitm x", |s, _| {
        ran += 1;
        put_built(s, &a, &built(1))
    })
    .unwrap();
    assert_eq!((ran, memo.off, memo.miss, memo.hit), (2, 1, 0, 0));
    let fp = h1_store::Fingerprint([2; 32]);
    let failed = memoised(&mut store, &a, Converter::Assets, &mut Known(Some(Ok(fp))), false, &mut memo, &mut mismatches, "senv x", |_, _| -> Put {
        Err("no template".into())
    });
    assert_eq!(failed, Err("no template".into()));
    assert_eq!(store.memo(Converter::Assets, &fp, &mut |_| None), None);
}

#[test]
fn memo_difference_names_the_first_key_that_differs() {
    let out = |p: &str, n: u8| MemoOut {
        key: k(b"bitm", p),
        inputs: hash(n),
        content: [n; 32],
    };
    assert_eq!(memo_difference(&[out("a", 1)], &[out("a", 1)]), None);
    let why = memo_difference(&[out("a", 1)], &[out("b", 1)]).unwrap();
    assert!(why.contains("halo1\\a.bitm") && why.contains("halo1\\b.bitm"), "{why}");
    let why = memo_difference(&[out("a", 1)], &[out("a", 1), out("b", 1)]).unwrap();
    assert!(why.contains("1 key(s)") && why.contains("put 2"), "{why}");
}

/// A source done under another converter is not done under this one, even
/// when this run imports another source: the store forgets it, so its next
/// import converts it rather than counting it as imported already.
#[test]
fn a_new_converter_forgets_the_sources_this_run_leaves_alone() {
    let ce = ce_folder("alpha");
    let data = tempfile::tempdir().unwrap();
    let none = data.path().join("no-halo2.iso");
    let dirs = [ce.path().to_owned()];
    let root = content::store::tags_root(data.path());
    {
        let mut s = Store::open(&root).unwrap();
        s.add_source(&source("beta", SourceKind::Disc), "beta.map", &[7; 32], &["beta".into()]).unwrap();
        s.set_converter("an older converter").unwrap();
    }
    import(&request(data.path(), &dirs, &none), &mut |_| {}).unwrap();
    let store = Store::open(&root).unwrap();
    assert_eq!(store.converter().as_deref(), Some(converter_version().as_str()));
    assert!(!store.source_done(SourceKind::Disc, &[7; 32], &converter_version()), "beta counts as done under the new converter");
}

/// Exercise the full multiplayer level conversion with only the CE source
/// disc and extracted gameplay tags. The test never opens a Halo 2 disc.
#[test]
#[ignore = "reads H1_ISO and the exported gameplay tags in H2_TAGS"]
fn bloodgulch_builds_its_level_from_exported_tags() {
    let path = PathBuf::from(std::env::var_os("H1_ISO").expect("set H1_ISO"));
    let root = PathBuf::from(std::env::var_os("H2_TAGS").expect("set H2_TAGS"));
    let src = DiscRef::Path(path);
    let mut iso = src.open().unwrap();
    let disc = Disc::open(&mut iso).unwrap();
    let disc = DiscIndex { src, disc };
    let opened = open_source(
        Some(&disc),
        &source("bloodgulch", SourceKind::Disc),
        &[],
        &Arc::default(),
    ).unwrap();
    let mut repo = tags::repo::TagRepo::gameplay(root, map::CacheType::Multiplayer).unwrap();
    let base = h1_objects::base::Base::from_repo(&mut repo).unwrap();
    let path = opened.h1.scenario().name.to_ascii_lowercase();
    let level = opened.multiplayer_level(&path, &base).unwrap();
    assert!(level.set.pinned.is_none());
    let tags = h1_convert::level::to_loose(&level, &|k| only_level_made(k.group)).unwrap();
    assert_eq!(tags.scenario, k(b"scnr", &path));
    for group in [b"sbsp", b"ltmp"] {
        assert!(tags.reaches.contains(&k(group, &path)));
    }
    for group in [b"itmc", b"vehc", b"hmt ", b"sky ", b"lsnd", b"snde"] {
        assert!(tags.reaches.iter().any(|key| key.group == FourCC(*group)), "{group:?}");
    }
    assert!(tags.templates.iter().all(|key| !matches!(&key.group.0, b"sbsp" | b"ltmp" | b"scnr")));
}

/// A data root whose store holds the community level `alpha` as this import
/// would make it, and the folder its map is in.
struct HeldLevel {
    data: tempfile::TempDir,
    ce: tempfile::TempDir,
}

impl HeldLevel {
    fn new() -> Self {
        let (data, ce) = (tempfile::tempdir().unwrap(), ce_folder("alpha"));
        let root = content::store::tags_root(data.path());
        let mut store = Store::open(&root).unwrap();
        std::fs::write(root.join("extract.toml"), "extractor = 1").unwrap();
        std::fs::create_dir_all(root.join("maps")).unwrap();
        let list = tags::repo::store::Manifest { map: "shared".into(), ..Default::default() };
        std::fs::write(root.join("maps/shared.txt"), list.to_text()).unwrap();
        let dirs = [ce.path().to_owned()];
        let s = ce_sources(ce.path()).unwrap().remove(0);
        let scnr = k(b"scnr", "levels\\alpha\\alpha");
        store.put(&s, 1, &tag(&scnr, &[]), hash(1)).unwrap();
        store
            .add_level(LevelEntry {
                stem: s.stem.clone(),
                kind: s.level,
                source: s.kind,
                sandbox: NATIVE.into(),
                scenario: scnr,
                variants: BTreeMap::new(),
                info: Default::default(),
            })
            .unwrap();
        let sha: [u8; 32] = Sha256::digest(std::fs::read(s.file.as_ref().unwrap()).unwrap()).into();
        let halo2 = DiscRef::Path(data.path().join("no-halo2.iso"));
        let made = recipe::Ingredients::new(&root, None, &halo2, &dirs).recipe(&s, &sha, None, &store).unwrap();
        store.level_made(&s.stem, made);
        store.add_source(&s, "alpha.map", &sha, std::slice::from_ref(&s.stem)).unwrap();
        store.set_converter(&converter_version()).unwrap();
        Self { data, ce }
    }

    /// What an import, as `ask` changes it, made of the level, and what it
    /// said.
    fn import(&self, ask: impl FnOnce(&mut Request)) -> (LevelResult, Vec<String>) {
        let (dirs, none) = ([self.ce.path().to_owned()], self.data.path().join("no-halo2.iso"));
        let mut r = request(self.data.path(), &dirs, &none);
        ask(&mut r);
        let mut said = Vec::new();
        let sum = import(&r, &mut |s| said.push(s)).unwrap();
        (sum.sources[0].result.clone(), said)
    }
}

#[test]
fn a_level_held_as_it_would_be_made_is_unchanged_and_the_import_says_so_plainly() {
    let held = HeldLevel::new();
    for _ in 0..2 {
        let (result, said) = held.import(|_| {});
        assert_eq!(result, LevelResult::Skipped(UNCHANGED.into()), "{said:?}");
        assert_eq!(said.last().unwrap(), "Halo 1: nothing new, the level was already converted");
        assert!(!said.iter().any(|l| l.contains("reused")), "counts are the log's: {said:?}");
        let log = content::store::tags_root(held.data.path()).join("halo1/import.log");
        let log = std::fs::read_to_string(log).unwrap();
        assert!(log.contains("Halo 1: nothing new"), "{log}");
    }
}

#[test]
fn a_level_is_converted_when_asked_or_when_anything_it_is_made_from_moved() {
    let converts = |ask: fn(&mut Request), change: fn(&HeldLevel)| {
        let held = HeldLevel::new();
        change(&held);
        let (result, said) = held.import(ask);
        !matches!(result, LevelResult::Skipped(_)) && !said.iter().any(|l| l.contains("nothing new"))
    };
    assert!(!converts(|_| {}, |_| {}));
    assert!(converts(|r| r.force = true, |_| {}), "--force");
    assert!(converts(|r| r.verify_memo = true, |_| {}), "--verify-memo");
    assert!(converts(|_| {}, |h| {
        let file = h.ce.path().join("alpha.map");
        let mut bytes = std::fs::read(&file).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(file, bytes).unwrap();
    }), "its map");
    assert!(converts(|_| {}, |h| std::fs::write(h.ce.path().join("sounds.map"), "other").unwrap()), "the maps beside it");
    assert!(converts(|_| {}, |h| {
        std::fs::write(content::store::tags_root(h.data.path()).join("extract.toml"), "extractor = 2").unwrap();
    }), "Halo 2's tags");
    assert!(converts(|_| {}, |h| {
        let mut store = Store::open(content::store::tags_root(h.data.path())).unwrap();
        store.put(&source("a10", SourceKind::Disc), 1, &tag(&k(b"bitm", "sky"), &[]), hash(5)).unwrap();
        store.commit().unwrap();
    }), "the disc's tags");
    assert!(converts(|_| {}, |h| {
        let mut store = Store::open(content::store::tags_root(h.data.path())).unwrap();
        let file = store.repo().path_of(&k(b"scnr", "levels\\alpha\\alpha"), None);
        std::fs::remove_file(file).unwrap();
    }), "a file of it gone");
}

/// A map whose file is the one its level was made from is not opened.
#[test]
fn a_known_map_is_hashed_and_not_opened() {
    let ce = ce_folder("alpha");
    let s = ce_sources(ce.path()).unwrap().remove(0);
    let file = s.file.clone().unwrap();
    // Not a map any more: opening it would fail.
    std::fs::write(&file, b"no map").unwrap();
    let sha: [u8; 32] = Sha256::digest(b"no map").into();
    let dirs = [ce.path().to_owned()];
    let read = |known| read_source(None, &s, &dirs, &Arc::default(), known);
    assert!(matches!(read(Some(&sha)), Ok(Read::Same(h)) if h == sha));
    assert!(read(Some(&[0; 32])).is_err());
    assert!(read(None).is_err());
}

/// A map with `picture` for the one part of the globals a conversion reads.
struct OnMap {
    picture: u8,
    reads: bool,
}

impl Reader for OnMap {
    fn fingerprint(&mut self, version: &str) -> Option<std::result::Result<h1_store::Fingerprint, String>> {
        assert_eq!(version, Converter::Assets.of(&converter_version()));
        Some(Ok(h1_store::Fingerprint([1; 32])))
    }

    fn shared(&mut self, versions: &str) -> Option<h1_store::Fingerprint> {
        assert_eq!(versions, converter_version());
        Some(h1_store::Fingerprint([2; 32]))
    }

    fn holds(&mut self, what: &str) -> Option<[u8; 32]> {
        assert!(["globals", "globals+picture"].contains(&what), "{what}");
        Some([self.picture; 32])
    }

    fn end(&mut self) -> Option<Vec<h1_store::Need>> {
        let need = || h1_store::Need { what: "globals+picture".into(), hash: [self.picture; 32] };
        Some(self.reads.then(need).into_iter().collect())
    }
}

/// How often a conversion on each map in turn ran.
fn runs(store: &mut Store, maps: &[(u8, bool)]) -> usize {
    let a = source("a", SourceKind::Disc);
    let mut ran = 0;
    for &(picture, reads) in maps {
        let mut on = OnMap { picture, reads };
        let (mut memo, mut mismatches) = (MemoCounts::default(), Vec::new());
        memoised(store, &a, Converter::Assets, &mut on, false, &mut memo, &mut mismatches, "senv x", |s, _| {
            ran += 1;
            put_built(s, &a, &built(picture))
        })
        .unwrap();
    }
    ran
}

#[test]
fn maps_with_other_globals_share_what_does_not_read_the_difference() {
    let store = |d: &tempfile::TempDir| {
        let mut s = Store::open(d.path()).unwrap();
        s.start_import(&converter_version(), false);
        s
    };
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    assert_eq!(runs(&mut store(&one), &[(1, false), (2, false), (3, false)]), 1);
    assert_eq!(runs(&mut store(&two), &[(1, true), (2, true), (1, true), (2, true)]), 2);
}

/// A store from before the converters had versions of their own serves what
/// it holds to a map with the same globals, and is not asked again.
#[test]
fn an_older_stores_result_is_kept_under_the_new_fingerprint() {
    let d = tempfile::tempdir().unwrap();
    {
        let mut s = Store::open(d.path()).unwrap();
        s.start_import(&converter_version(), false);
        s.trace_begin();
        put_built(&mut s, &source("a", SourceKind::Disc), &built(1)).unwrap();
        let outs = s.trace_end();
        s.memo_put(Converter::Assets, h1_store::Fingerprint([2; 32]), Vec::new(), outs);
        s.commit().unwrap();
    }
    let file = d.path().join("halo1/memo");
    let version = converter_version();
    let stamp = format!("assets:{}\t1/0", Converter::Assets.of(&version));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains(&stamp), "{text}");
    std::fs::write(&file, text.replace(&stamp, &format!("{version}\t1"))).unwrap();
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(&version, false);
    assert_eq!(runs(&mut s, &[(1, true)]), 0);
    let mut holds = |what: &str| (what == "globals").then_some([1; 32]);
    assert!(s.memo(Converter::Assets, &h1_store::Fingerprint([1; 32]), &mut holds).is_some());
}

/// The whole asset step is another when the asset converter, the map or
/// what is left to the disc is, and the same whatever else is raised.
#[test]
fn an_asset_step_is_the_same_whatever_the_other_converters_are() {
    let made = |versions: &str, map: &[u8], tags: &[u8]| {
        Recipe::new().with("its map", map).with(recipe::DISC_TAGS, tags).with_converters(versions)
    };
    let mut env = Env {
        templates: StoreTemplates::default(),
        sky: Default::default(),
        native: Vec::new(),
        model_markers: HashMap::new(),
        model_rounds: HashMap::new(),
    };
    let none = BTreeSet::new();
    let step = asset_step(&made("26.68.53", b"a", b"x"), &env, &none).unwrap();
    for same in [made("26.69.53", b"a", b"x"), made("26.68.54", b"a", b"x"), made("26.68.53", b"a", b"y")] {
        assert_eq!(asset_step(&same, &env, &none), Some(step));
    }
    for other in [made("27.68.53", b"a", b"x"), made("26.68.53", b"b", b"x")] {
        assert_ne!(asset_step(&other, &env, &none), Some(step));
    }
    let left = BTreeSet::from([k(b"bitm", "x")]);
    assert_ne!(asset_step(&made("26.68.53", b"a", b"x"), &env, &left), Some(step));
    env.model_rounds.insert(h1_map::TagId(1), 60);
    assert_ne!(asset_step(&made("26.68.53", b"a", b"x"), &env, &none), Some(step));
}
