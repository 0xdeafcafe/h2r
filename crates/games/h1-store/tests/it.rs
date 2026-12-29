//! The Halo 1 store on invented maps and tags: one test per row of
//! "Sources and dedup" (docs/games/h1/asset-store.md), level entries, the
//! revision. No game data.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

use h1_map::testing::{Opts, build, campaign_disc};
use h1_store::sources::{ce_sources, disc_sources, plan};
use h1_store::{
    Action, Error, Inputs, InputsHash, LevelEntry, LevelKind, Outcome, Source, SourceKind, Store,
    key,
};
use map::FourCC;
use tags::repo::{Body, LooseTag, Node, TagKey, Tree, Value};

mod bridge;
mod made;
mod memo;

fn g(s: &[u8; 4]) -> FourCC {
    FourCC(*s)
}

/// A tag whose one element holds `marker` and names `refs`, marked with
/// the format of the game whose prefix its key has (Halo 1's for any
/// other), as the store keeps it.
fn tag(k: &TagKey, marker: u8, refs: &[&TagKey]) -> LooseTag {
    let mut t = unmarked(k, marker, refs);
    if let Body::Tree(tree) = &mut t.body {
        tree.format = if k.path.starts_with("halo3\\") {
            tags::repo::TagFormat::Halo3
        } else {
            tags::repo::TagFormat::Halo1
        };
    }
    t
}

/// [`tag`] as a converter that sets no marker leaves it: Halo 2's.
fn unmarked(k: &TagKey, marker: u8, refs: &[&TagKey]) -> LooseTag {
    let mut bytes = vec![0u8; 4 * refs.len() + 4];
    let last = bytes.len() - 1;
    bytes[last] = marker;
    LooseTag {
        key: k.clone(),
        body: Body::Tree(Tree {
            nodes: vec![Node {
                bytes,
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

fn src(kind: SourceKind, stem: &str) -> Source {
    Source {
        kind,
        stem: stem.into(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

fn h(n: u8) -> InputsHash {
    Inputs::new(1).source(&[n]).finish()
}

fn open() -> (tempfile::TempDir, Store) {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(d.path()).unwrap();
    (d, s)
}

fn k(p: &str) -> TagKey {
    key::key(g(b"bitm"), p).unwrap()
}

// ---- tag paths -----------------------------------------------------------

#[test]
fn keys_follow_the_tag_path_table() {
    let k = key::key(g(b"bitm"), "levels\\a10\\bitmaps\\sky").unwrap();
    assert_eq!(k.path, "halo1\\levels\\a10\\bitmaps\\sky");
    assert!(key::is_halo1(&k));
    assert_eq!(key::source_path(&k), Some("levels\\a10\\bitmaps\\sky"));
    let p = key::part(g(b"mode"), "vehicles\\x\\x", "lod1").unwrap();
    assert_eq!(p.path, "halo1\\vehicles\\x\\x\\lod1");
    // The same path in two groups is two keys: one file per group.
    assert_ne!(key::key(g(b"mode"), "a\\b").unwrap(), key::key(g(b"coll"), "a\\b").unwrap());
    // Halo 1 paths are case-insensitive: one key whatever the spelling.
    assert_eq!(
        key::key(g(b"shad"), "Characters\\Grunt\\grunt torso_permutation_0_Base").unwrap(),
        key::key(g(b"shad"), "characters\\grunt\\grunt torso_permutation_0_base").unwrap()
    );
    assert_eq!(
        key::part(g(b"mode"), "A\\X", "LOD1").unwrap().path,
        "halo1\\a\\x\\lod1"
    );
    for bad in ["", "HALO1\\a", "a/b", "halo1\\a", "a\\\\b", "a\\..\\b", "a\tb"] {
        assert!(
            matches!(key::key(g(b"bitm"), bad), Err(Error::BadPath { .. })),
            "{bad:?}"
        );
    }
}

#[test]
fn a_key_outside_halo1_is_refused() {
    let (_d, mut s) = open();
    let h2 = TagKey::new(g(b"bitm"), "globals\\x");
    let e = s
        .put(&src(SourceKind::Disc, "a10"), 1, &tag(&h2, 1, &[]), h(1))
        .unwrap_err();
    assert!(matches!(e, Error::NotOwn { .. }), "{e}");
}

// ---- sources and order ---------------------------------------------------

fn invented_disc() -> h1_map::disc::Disc {
    let mut iso = xiso::Xiso::open(Cursor::new(campaign_disc())).unwrap();
    h1_map::disc::Disc::open(&mut iso).unwrap()
}

fn write_ce(dir: &Path, name: &str, multiplayer: bool) {
    let mut file = build(&Opts {
        ce: true,
        ..Opts::default()
    })
    .file;
    file[0x60] = u8::from(multiplayer);
    std::fs::write(dir.join(name), file).unwrap();
}

#[test]
fn source_order_is_disc_campaign_then_multiplayer_then_ce_by_name() {
    let disc = disc_sources(&invented_disc()).unwrap();
    let d = tempfile::tempdir().unwrap();
    write_ce(d.path(), "zeta.map", true);
    write_ce(d.path(), "alpha.map", true);
    // The disc has bloodgulch; a CE map of that name is skipped and reported.
    write_ce(d.path(), "bloodgulch.map", true);
    // Resource maps and the UI map are not levels.
    std::fs::write(d.path().join("bitmaps.map"), b"not read").unwrap();
    std::fs::write(d.path().join("loc.map"), b"not read").unwrap();
    std::fs::write(d.path().join("readme.txt"), b"x").unwrap();
    let ce = ce_sources(d.path()).unwrap();
    assert_eq!(ce.len(), 3);
    let p = plan(disc.clone(), ce);
    let order: Vec<String> = p
        .sources
        .iter()
        .map(|s| format!("{}:{}", s.kind.as_str(), s.stem))
        .collect();
    let mut want: Vec<String> = h1_map::disc::CAMPAIGN_LEVELS
        .iter()
        .map(|l| format!("disc:{l}"))
        .collect();
    want.extend(["disc:bloodgulch".into(), "ce:alpha".into(), "ce:zeta".into()]);
    assert_eq!(order, want);
    assert_eq!(p.skipped.len(), 1);
    assert_eq!(p.skipped[0].stem, "bloodgulch");
    assert!(p.skipped[0].why.contains("disc"), "{}", p.skipped[0].why);
    assert!(p.sources[..10].iter().all(|s| s.level == LevelKind::Campaign));
}

/// `name` with its header's map name set to `header_name`.
fn write_named(dir: &Path, name: &str, header_name: &str) {
    write_ce(dir, name, true);
    let p = dir.join(name);
    let mut file = std::fs::read(&p).unwrap();
    file[0x20..0x40].fill(0);
    file[0x20..0x20 + header_name.len()].copy_from_slice(header_name.as_bytes());
    std::fs::write(p, file).unwrap();
}

#[test]
fn halo_pc_levels_are_official_and_import_before_the_communitys() {
    let d = tempfile::tempdir().unwrap();
    write_named(d.path(), "timberland.map", "timberland");
    write_named(d.path(), "dangercanyon.map", "dangercanyon");
    write_named(d.path(), "aardvark.map", "aardvark");
    // A PC level's file name on a map whose header names another level is
    // the community's.
    write_named(d.path(), "icefields.map", "my_icefields");
    let p = plan(Vec::new(), ce_sources(d.path()).unwrap());
    let order: Vec<String> = p
        .sources
        .iter()
        .map(|s| format!("{}:{}", s.kind.as_str(), s.stem))
        .collect();
    assert_eq!(
        order,
        ["pc:dangercanyon", "pc:timberland", "ce:aardvark", "ce:icefields"]
    );
    assert!(SourceKind::Disc.official() && SourceKind::Pc.official());
    assert!(!SourceKind::CustomEdition.official());
    assert!(SourceKind::Pc.is_pc_file() && SourceKind::CustomEdition.is_pc_file());
    assert!(!SourceKind::Disc.is_pc_file());
    for k in [SourceKind::Disc, SourceKind::Pc, SourceKind::CustomEdition] {
        assert_eq!(SourceKind::parse(k.as_str()), Some(k));
    }
}

#[test]
fn a_map_reads_its_own_folders_resource_maps_else_borrows_another_folders() {
    use h1_map::ResourceKind::{Bitmaps, Loc, Sounds};
    use h1_store::sources::resource_dir;
    let pc = tempfile::tempdir().unwrap();
    std::fs::write(pc.path().join("bitmaps.map"), b"x").unwrap();
    std::fs::write(pc.path().join("sounds.map"), b"x").unwrap();
    let community = tempfile::tempdir().unwrap();
    let others = [pc.path().to_owned(), community.path().to_owned()];
    // No loc.map anywhere: text tags need none up front.
    let uses = [(Bitmaps, 434), (Sounds, 338), (Loc, 103)];
    let own = resource_dir("dangercanyon.map", pc.path(), &others, &uses).unwrap();
    assert_eq!(own, (pc.path().to_owned(), false));
    let got = resource_dir("Yoyorast Island V2.map", community.path(), &others, &uses).unwrap();
    assert_eq!(got, (pc.path().to_owned(), true), "borrowed");
    // A map that uses none needs none, and reads its own folder.
    let none = resource_dir("x.map", community.path(), &others, &[]).unwrap();
    assert_eq!(none, (community.path().to_owned(), false));

    let alone = [community.path().to_owned()];
    let e = resource_dir("Yoyorast Island V2.map", community.path(), &alone, &uses).unwrap_err();
    let msg = e.to_string();
    assert!(matches!(&e, Error::NoResourceMaps { .. }), "{msg}");
    assert!(
        msg.starts_with(
            "Yoyorast Island V2.map: needs bitmaps.map (434 bitmap tags) and sounds.map (338 sound tags)"
        ),
        "{msg}"
    );
    assert!(!msg.contains("loc.map"), "{msg}");
    assert!(msg.contains(&community.path().display().to_string()), "{msg}");
}

#[test]
fn a_file_that_is_not_custom_edition_is_a_named_error() {
    let d = tempfile::tempdir().unwrap();
    let mut file = build(&Opts::default()).file;
    file[0x60] = 1;
    std::fs::write(d.path().join("xbox.map"), file).unwrap();
    let e = ce_sources(d.path()).unwrap_err();
    assert!(matches!(&e, Error::NotCustomEdition { file, .. } if file == "xbox.map"), "{e}");
}

#[test]
fn a_disc_without_a_campaign_map_is_a_named_error() {
    let mut disc = invented_disc();
    disc.maps.retain(|m| h1_map::disc::map_stem(m) != "c20");
    let e = disc_sources(&disc).unwrap_err();
    assert!(matches!(&e, Error::NoCampaignMap(l) if l == "c20"), "{e}");
}

// ---- dedup rows ----------------------------------------------------------

#[test]
fn row_a_key_seen_before_with_the_same_inputs_is_not_converted_again() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let b = src(SourceKind::Disc, "a30");
    let key = k("shared\\sky");
    assert_eq!(s.decide(&key, &a, h(1)).unwrap(), Action::Convert);
    assert_eq!(s.put(&a, 1, &tag(&key, 1, &[]), h(1)).unwrap(), Outcome::New);
    assert_eq!(
        s.decide(&key, &b, h(1)).unwrap(),
        Action::Reuse { variant: None }
    );
    assert_eq!(
        s.put(&b, 1, &tag(&key, 1, &[]), h(1)).unwrap(),
        Outcome::Reused { variant: None }
    );
    assert_eq!(s.entries(&key).len(), 1);
    assert_eq!(s.entries(&key)[0].map, "a10");
}

#[test]
fn row_same_kind_other_inputs_is_a_variant_named_for_that_level() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let b = src(SourceKind::Disc, "a30");
    let key = k("shared\\sky");
    s.put(&a, 1, &tag(&key, 1, &[]), h(1)).unwrap();
    let Outcome::Variant(v) = s.put(&b, 1, &tag(&key, 2, &[]), h(2)).unwrap() else {
        panic!("want a variant");
    };
    let main = s.repo().path_of(&key, None);
    let var = s.repo().path_of(&key, Some(&v));
    assert!(main.exists() && var.exists() && main != var);
    assert!(var.to_string_lossy().contains('~'));
    // Met again with those inputs: reused, naming the variant.
    assert_eq!(
        s.decide(&key, &b, h(2)).unwrap(),
        Action::Reuse { variant: Some(v) }
    );
}

#[test]
fn row_a_key_the_disc_holds_met_in_a_ce_map_is_the_discs() {
    let (_d, mut s) = open();
    let disc = src(SourceKind::Disc, "bloodgulch");
    let ce = src(SourceKind::CustomEdition, "timberland");
    let key = k("shared\\sky");
    s.put(&disc, 1, &tag(&key, 1, &[]), h(1)).unwrap();
    // Whatever the inputs: Xbox and CE bytes differ, the disc wins by key.
    assert_eq!(s.decide(&key, &ce, h(9)).unwrap(), Action::DiscWins);
    assert_eq!(
        s.put(&ce, 1, &tag(&key, 9, &[]), h(9)).unwrap(),
        Outcome::DiscWins
    );
    assert_eq!(s.disc_wins("timberland"), 2);
    assert_eq!(s.entries(&key).len(), 1);
    assert_eq!(s.entries(&key)[0].source, SourceKind::Disc);
    // The stored tag is still the disc's.
    let stored = tags::repo::TagSource::read(s.repo(), &key).unwrap().unwrap();
    assert_eq!(stored, tag(&key, 1, &[]));
}

#[test]
fn row_a_key_the_disc_holds_met_in_a_halo_pc_level_is_the_discs() {
    let (_d, mut s) = open();
    let disc = src(SourceKind::Disc, "bloodgulch");
    let pc = src(SourceKind::Pc, "dangercanyon");
    let key = k("shared\\sky");
    s.put(&disc, 1, &tag(&key, 1, &[]), h(1)).unwrap();
    assert_eq!(s.decide(&key, &pc, h(9)).unwrap(), Action::DiscWins);
    // A key only the PC level has is added; the disc after it takes the
    // main file (no order error, see the next test).
    let own = k("pc\\banshee");
    assert_eq!(s.decide(&own, &pc, h(2)).unwrap(), Action::Convert);
    s.put(&pc, 1, &tag(&own, 2, &[]), h(2)).unwrap();
    assert_eq!(s.entries(&own)[0].source, SourceKind::Pc);
    assert_eq!(s.decide(&own, &disc, h(3)).unwrap(), Action::Convert);
}

/// The disc's main file is the first disc map's copy, here a campaign
/// level's; the multiplayer maps read their own variant. A Halo PC
/// multiplayer level reads the multiplayer copy, so its graph and model
/// come from one consistent set (a campaign cyborg graph under the
/// multiplayer one broke walking and scattered vehicle pieces).
#[test]
fn a_halo_pc_level_reads_the_disc_copy_of_its_own_level_kind() {
    let (_d, mut s) = open();
    let campaign = Source {
        level: LevelKind::Campaign,
        ..src(SourceKind::Disc, "a10")
    };
    let mp = src(SourceKind::Disc, "bloodgulch");
    let pc = src(SourceKind::Pc, "dangercanyon");
    let key = k("vehicles\\ghost\\ghost");
    assert_eq!(s.put(&campaign, 1, &tag(&key, 1, &[]), h(1)).unwrap(), Outcome::New);
    // An older converter's line stays in the index; the latest one wins.
    assert!(matches!(s.put(&mp, 1, &tag(&key, 2, &[]), h(2)).unwrap(), Outcome::Variant(_)));
    let Outcome::Variant(v) = s.put(&mp, 2, &tag(&key, 3, &[]), h(3)).unwrap() else {
        panic!("want the multiplayer map's variant");
    };
    disc_level(&mut s, &campaign, &[]);
    disc_level(&mut s, &mp, &[(&key, &v)]);
    assert_eq!(s.decide(&key, &pc, h(9)).unwrap(), Action::Reuse { variant: Some(v) });
    // A Halo PC campaign level would read the campaign copy, the main file.
    let pc_campaign = Source {
        level: LevelKind::Campaign,
        ..src(SourceKind::Pc, "pc_a10")
    };
    assert_eq!(s.decide(&key, &pc_campaign, h(9)).unwrap(), Action::DiscWins);
}

/// A disc level's entry, as the import writes it after the level's puts:
/// its scenario, and the variants it reads.
fn disc_level(s: &mut Store, source: &Source, variants: &[(&TagKey, &String)]) {
    let scnr = key::key(g(b"scnr"), &format!("levels\\{0}\\{0}", source.stem)).unwrap();
    s.put(source, 1, &tag(&scnr, 0, &[]), Inputs::new(1).source(source.stem.as_bytes()).finish())
        .unwrap();
    let mut e = entry(&source.stem, &scnr);
    e.kind = source.level;
    e.variants = variants.iter().map(|(k, v)| ((*k).clone(), (*v).clone())).collect();
    s.add_level(e).unwrap();
}

#[test]
fn disc_variants_survive_an_unindexed_main_file_in_mixed_maps_and_pc_imports() {
    use tags::repo::TagSource;

    let (dir, mut s) = open();
    let key = key::key(g(b"nhdt"), "hud\\panel").unwrap();
    // A repository can outlive its import index. Both disc maps then put
    // variants beside an older HUD that has no index line.
    s.repo().put(&tag(&key, 0, &[])).unwrap();
    let mp = src(SourceKind::Disc, "bloodgulch");
    let campaign = Source {
        level: LevelKind::Campaign,
        ..src(SourceKind::Disc, "b30")
    };
    let maps = [(&mp, 1), (&campaign, 2)];
    for (source, marker) in maps {
        let hud = tag(&key, marker, &[]);
        let Outcome::Variant(v) = s.put(source, marker.into(), &hud, h(marker)).unwrap() else {
            panic!("expected a variant beside the old HUD");
        };
        disc_level(&mut s, source, &[(&key, &v)]);
    }
    assert!(s.entries(&key).iter().all(|e| e.variant.is_some()));
    for (source, marker) in maps {
        let copies = Store::exported_copies(s.game(), dir.path(), source.level).unwrap();
        let mut view = h1_store::View::new(s.repo(), &copies);
        assert_eq!(view.read(&key).unwrap(), Some(tag(&key, marker, &[])));
    }
    let pc = src(SourceKind::Pc, "timberland");
    let variant = Some(s.level(&mp.stem).unwrap().variants[&key].clone());
    assert_eq!(s.decide(&key, &pc, h(9)).unwrap(), Action::Reuse { variant });
}

/// A converter upgrade leaves the main file as the first converter's (a
/// campaign map put it), and the new copy a variant. A multiplayer disc
/// map with the same inputs reuses that variant and puts no index line,
/// so its last line is still the old converter's main file; its entry
/// names the variant. A Halo PC multiplayer level reads what the disc's
/// multiplayer levels read, not the stale main file: an old converter's
/// plasma grenade explosion damage, read on Gephyrophobia, hurt no one.
#[test]
fn a_halo_pc_level_reads_the_variant_disc_levels_reuse_not_a_stale_main_file() {
    let (_d, mut s) = open();
    let campaign = Source {
        level: LevelKind::Campaign,
        ..src(SourceKind::Disc, "a10")
    };
    let mp = src(SourceKind::Disc, "bloodgulch");
    let pc = src(SourceKind::Pc, "gephyrophobia");
    // `proj` stands in for the grenade's `jpt!`, whose root needs its extension.
    let key = key::key(g(b"proj"), "weapons\\plasma grenade\\explosion").unwrap();
    // Converter 1: both maps give the same tag, the main file.
    assert_eq!(s.put(&campaign, 1, &tag(&key, 1, &[]), h(1)).unwrap(), Outcome::New);
    assert_eq!(s.put(&mp, 1, &tag(&key, 1, &[]), h(2)).unwrap(), Outcome::Reused { variant: None });
    // Converter 2: the campaign map puts the new tag first, a variant.
    let new = Inputs::new(2).source(&[7]).finish();
    let Outcome::Variant(v) = s.put(&campaign, 2, &tag(&key, 2, &[]), new).unwrap() else {
        panic!("want converter 2's variant");
    };
    // The multiplayer map has the same inputs: reused, no line of its own.
    assert_eq!(s.decide(&key, &mp, new).unwrap(), Action::Reuse { variant: Some(v.clone()) });
    assert!(s.entries(&key).iter().filter(|e| e.map == "bloodgulch").all(|e| e.converter == 1));
    disc_level(&mut s, &campaign, &[(&key, &v)]);
    disc_level(&mut s, &mp, &[(&key, &v)]);
    assert_eq!(s.disc_copy(&key, LevelKind::Multiplayer), Some(v.clone()));
    assert_eq!(s.decide(&key, &pc, h(9)).unwrap(), Action::Reuse { variant: Some(v.clone()) });
    assert_eq!(s.disc_copies(LevelKind::Multiplayer).get(&key), Some(&v));
}

/// A key no disc level of the Halo PC level's kind reaches (the Banshee's
/// bolt is in campaign maps only) is read as the disc's other levels read
/// it: their current variant, not the stale main file.
#[test]
fn a_halo_pc_level_reads_a_key_only_other_kinds_reach_as_they_read_it() {
    let (_d, mut s) = open();
    let campaign = Source {
        level: LevelKind::Campaign,
        ..src(SourceKind::Disc, "b30")
    };
    let mp = src(SourceKind::Disc, "bloodgulch");
    let pc = src(SourceKind::Pc, "deathisland");
    let key = key::key(g(b"proj"), "vehicles\\banshee\\banshee bolt").unwrap();
    assert_eq!(s.put(&campaign, 1, &tag(&key, 1, &[]), h(1)).unwrap(), Outcome::New);
    let Outcome::Variant(v) = s.put(&campaign, 2, &tag(&key, 2, &[]), h(2)).unwrap() else {
        panic!("want converter 2's variant");
    };
    disc_level(&mut s, &campaign, &[(&key, &v)]);
    disc_level(&mut s, &mp, &[]);
    assert_eq!(s.decide(&key, &pc, h(9)).unwrap(), Action::Reuse { variant: Some(v) });
}

/// Where the disc's levels of one kind read different copies, the copy
/// most of them read wins: two multiplayer maps on the main file outvote
/// one map's own variant.
#[test]
fn a_halo_pc_level_reads_the_copy_most_disc_levels_of_its_kind_read() {
    let (_d, mut s) = open();
    let maps = ["bloodgulch", "sidewinder", "wizard"].map(|m| src(SourceKind::Disc, m));
    let pc = src(SourceKind::Pc, "timberland");
    let key = k("weapons\\plasma grenade\\bitmaps\\plasma grenade");
    assert_eq!(s.put(&maps[0], 1, &tag(&key, 1, &[]), h(1)).unwrap(), Outcome::New);
    assert_eq!(s.put(&maps[1], 1, &tag(&key, 1, &[]), h(2)).unwrap(), Outcome::Reused { variant: None });
    let Outcome::Variant(own) = s.put(&maps[2], 1, &tag(&key, 3, &[]), h(3)).unwrap() else {
        panic!("want wizard's own variant");
    };
    disc_level(&mut s, &maps[0], &[]);
    disc_level(&mut s, &maps[1], &[]);
    disc_level(&mut s, &maps[2], &[(&key, &own)]);
    assert_eq!(s.decide(&key, &pc, h(9)).unwrap(), Action::DiscWins);
    assert_eq!(s.disc_copy(&key, LevelKind::Multiplayer), None);
}

/// A level's BSP and lightmap are keyed by its base map's path, which every
/// level on that base shares: Blood Gulch (disc) and Timberland (Halo PC)
/// both put `halo1\scenarios\multi\halo\coagulation\coagulation.sbsp`.
/// Timberland's is its own, a variant its entry names; were the disc's to
/// win, Timberland would load Blood Gulch's structure and draw no world.
#[test]
fn row_a_levels_own_bsp_from_a_halo_pc_level_is_its_variant_not_the_discs() {
    let (_d, mut s) = open();
    let disc = src(SourceKind::Disc, "bloodgulch");
    let pc = src(SourceKind::Pc, "timberland");
    let ce = src(SourceKind::CustomEdition, "community");
    for group in [b"sbsp", b"ltmp", b"scnr"] {
        let key = key::key(g(group), "scenarios\\multi\\halo\\coagulation\\coagulation").unwrap();
        assert!(h1_store::level_own(&key));
        assert_eq!(s.put(&disc, 1, &tag(&key, 1, &[]), h(1)).unwrap(), Outcome::New);
        assert_eq!(s.decide(&key, &pc, h(2)).unwrap(), Action::Convert);
        let Outcome::Variant(v) = s.put(&pc, 1, &tag(&key, 2, &[]), h(2)).unwrap() else {
            panic!("{key}: want the Halo PC level's own variant");
        };
        let variant = std::fs::read(s.repo().path_of(&key, Some(&v))).unwrap();
        assert_eq!(tags::repo::format::decode(&variant).unwrap(), tag(&key, 2, &[]), "{key}");
        // The disc's main file stands for the disc's level.
        let main = tags::repo::TagSource::read(s.repo(), &key).unwrap().unwrap();
        assert_eq!(main, tag(&key, 1, &[]), "{key}");
        // A community map's is its own too.
        assert!(matches!(s.put(&ce, 1, &tag(&key, 3, &[]), h(3)).unwrap(), Outcome::Variant(_)));
    }
    assert_eq!(s.disc_wins("timberland"), 0);
}

/// A Halo PC level imported alone (`--only timberland`) puts the base's BSP
/// key first; a disc level on that base later is no source-order error: the
/// disc's takes the main file and Halo PC's stays as a variant.
#[test]
fn a_levels_own_bsp_put_by_halo_pc_first_gives_the_disc_the_main_file() {
    let (_d, mut s) = open();
    let disc = src(SourceKind::Disc, "bloodgulch");
    let pc = src(SourceKind::Pc, "timberland");
    let key = key::key(g(b"sbsp"), "scenarios\\multi\\halo\\coagulation\\coagulation").unwrap();
    assert_eq!(s.put(&pc, 1, &tag(&key, 2, &[]), h(2)).unwrap(), Outcome::New);
    assert_eq!(s.decide(&key, &disc, h(1)).unwrap(), Action::Convert);
    assert_eq!(s.put(&disc, 1, &tag(&key, 1, &[]), h(1)).unwrap(), Outcome::New);
    assert_eq!(s.entries(&key)[0].source, SourceKind::Disc);
    assert!(s.entries(&key)[1].variant.is_some(), "Halo PC's copy is kept as a variant");
}

#[test]
fn row_a_key_only_ce_holds_is_converted_and_stored_as_main() {
    let (_d, mut s) = open();
    let ce = src(SourceKind::CustomEdition, "timberland");
    let key = k("levels\\timberland\\sky");
    assert_eq!(s.decide(&key, &ce, h(5)).unwrap(), Action::Convert);
    assert_eq!(s.put(&ce, 1, &tag(&key, 5, &[]), h(5)).unwrap(), Outcome::New);
    assert!(s.repo().path_of(&key, None).exists());
    assert_eq!(s.entries(&key)[0].source, SourceKind::CustomEdition);
    assert_eq!(s.entries(&key)[0].variant, None);
    // A second CE map reaching it with the same inputs reuses it.
    let ce2 = src(SourceKind::CustomEdition, "dangercanyon");
    assert_eq!(
        s.decide(&key, &ce2, h(5)).unwrap(),
        Action::Reuse { variant: None }
    );
}

/// A disc map imported after Halo PC's (a retry of one level, say) takes
/// the main file of a key Halo PC holds: the disc wins whatever the order.
#[test]
fn the_disc_after_halo_pc_takes_the_main_file() {
    let (_d, mut s) = open();
    let key = k("only\\pc");
    s.put(&src(SourceKind::Pc, "x"), 1, &tag(&key, 1, &[]), h(1)).unwrap();
    let disc = src(SourceKind::Disc, "c10");
    assert_eq!(s.decide(&key, &disc, h(2)).unwrap(), Action::Convert);
    assert_eq!(s.put(&disc, 1, &tag(&key, 2, &[]), h(2)).unwrap(), Outcome::New);
    assert_eq!(s.entries(&key)[0].source, SourceKind::Disc);
    assert_eq!(s.entries(&key)[0].variant, None);
    let pc = s.entries(&key)[1].clone();
    assert_eq!(pc.source, SourceKind::Pc);
    assert!(pc.variant.is_some(), "Halo PC's copy is kept as a variant");
    let main = tags::repo::TagSource::read(s.repo(), &key).unwrap().unwrap();
    assert_eq!(main, tag(&key, 2, &[]));
}

/// Rule 3 ("Sources and dedup"): a key a community map gave first, met in
/// an official source with other inputs, takes the official tag as its
/// main file; the community copy becomes a variant its level names.
#[test]
fn an_official_tag_takes_the_main_file_from_a_community_maps() {
    for official in [SourceKind::Pc, SourceKind::Disc] {
        let (_d, mut s) = open();
        let ce = src(SourceKind::CustomEdition, "yoyorast_island");
        let fuel = key::key(g(b"weap"), "weapons\\plasma_cannon\\plasma_cannon").unwrap();
        let scnr = key::key(g(b"scnr"), "levels\\test\\yoyorast\\yoyorast").unwrap();
        s.put(&ce, 1, &tag(&fuel, 1, &[]), h(1)).unwrap();
        s.put(&ce, 1, &tag(&scnr, 1, &[&fuel]), h(2)).unwrap();
        let mut e = entry("yoyorast_island", &scnr);
        e.source = SourceKind::CustomEdition;
        s.add_level(e).unwrap();

        let pc = src(official, "dangercanyon");
        assert_eq!(s.decide(&fuel, &pc, h(9)).unwrap(), Action::Convert);
        assert_eq!(s.put(&pc, 1, &tag(&fuel, 9, &[]), h(9)).unwrap(), Outcome::New);
        // The main file is the official tag; the index names it first.
        let main = tags::repo::TagSource::read(s.repo(), &fuel).unwrap().unwrap();
        assert_eq!(main, tag(&fuel, 9, &[]));
        assert_eq!(s.entries(&fuel)[0].source, official);
        assert_eq!(s.entries(&fuel)[0].variant, None);
        let community = &s.entries(&fuel)[1];
        assert_eq!(community.source, SourceKind::CustomEdition);
        let v = community.variant.clone().expect("the community copy is a variant");
        // The community level reads its own copy through its entry.
        let reopened = Store::open(s.root()).unwrap();
        let entry = reopened.level("yoyorast_island").unwrap().clone();
        assert_eq!(entry.variants[&fuel], v);
        let mut view = s.view(&entry);
        let read = tags::repo::TagSource::read(&mut view, &fuel).unwrap().unwrap();
        assert_eq!(read, tag(&fuel, 1, &[]));
        // Met again in the community map: its own copy is reused, or the
        // disc's key wins and the level keeps reading its variant.
        let again = s.decide(&fuel, &ce, h(1)).unwrap();
        if official == SourceKind::Disc {
            assert_eq!(again, Action::DiscWins);
        } else {
            assert_eq!(again, Action::Reuse { variant: Some(v) });
        }
    }
}

/// The disc's copies of keys Halo PC gave first each take the main file, and
/// each listed level is walked once for all of them. It was once for every
/// key: a level's worth of tags read again for each tag that differed.
#[test]
fn taking_many_main_files_walks_each_listed_level_once() {
    let (_d, mut s) = open();
    let pc = src(SourceKind::Pc, "b40");
    let keys: Vec<TagKey> = (0..12).map(|i| k(&format!("shared\\bitmap_{i}"))).collect();
    for (i, key) in keys.iter().enumerate() {
        s.put(&pc, 1, &tag(key, 1, &[]), h(1 + i as u8)).unwrap();
    }
    let refs: Vec<&TagKey> = keys.iter().collect();
    for (i, stem) in ["b40", "c10"].into_iter().enumerate() {
        let scnr = key::key(g(b"scnr"), &format!("levels\\{stem}\\{stem}")).unwrap();
        s.put(&pc, 1, &tag(&scnr, i as u8, &refs), h(50 + i as u8)).unwrap();
        let mut e = entry(stem, &scnr);
        e.source = SourceKind::Pc;
        s.add_level(e).unwrap();
    }
    let disc = src(SourceKind::Disc, "a10");
    for (i, key) in keys.iter().enumerate() {
        assert_eq!(s.put(&disc, 1, &tag(key, 2, &[]), h(100 + i as u8)).unwrap(), Outcome::New);
    }
    assert_eq!(s.closures_worked_out(), 2, "one walk for a level, whatever number of keys");
    // Each level still reads Halo PC's copy of every one.
    for stem in ["b40", "c10"] {
        let entry = s.level(stem).unwrap().clone();
        for key in &keys {
            let mut view = s.view(&entry);
            let read = tags::repo::TagSource::read(&mut view, key).unwrap().unwrap();
            assert_eq!(read, tag(key, 1, &[]), "{stem}: {key}");
        }
    }
}

/// Rule 3: a community map's failure on a key never stands once an
/// official source stores it; the community level's own copy stays an
/// error only for itself when it is imported again.
#[test]
fn an_official_source_stores_a_key_a_community_map_failed_on() {
    let (_d, mut s) = open();
    let fuel = key::key(g(b"weap"), "weapons\\plasma_cannon\\plasma_cannon").unwrap();
    s.record_error("yoyorast_island", &fuel, "cannot convert Base bitmap e5090395")
        .unwrap();
    s.refuse_level("yoyorast_island", std::slice::from_ref(&fuel)).unwrap();
    let pc = src(SourceKind::Pc, "dangercanyon");
    assert!(!s.is_errored_in("dangercanyon", &fuel), "the community's error is not this level's");
    assert_eq!(s.decide(&fuel, &pc, h(9)).unwrap(), Action::Convert);
    s.put(&pc, 1, &tag(&fuel, 9, &[]), h(9)).unwrap();
    assert!(!s.is_errored(&fuel));
    assert!(s.refused_levels().is_empty());
    assert_eq!(s.entries(&fuel)[0].source, SourceKind::Pc);
}

#[test]
fn the_inputs_hash_moves_with_each_part() {
    let t = TagKey::new(g(b"shad"), "shaders\\template");
    let base = || Inputs::new(1).source(b"abc").inlined("p\\q", b"def").template(&t, &[7; 32]);
    assert_eq!(base().finish(), base().finish());
    assert_ne!(base().finish(), Inputs::new(2).source(b"abc").inlined("p\\q", b"def").template(&t, &[7; 32]).finish());
    assert_ne!(base().finish(), Inputs::new(1).source(b"abd").inlined("p\\q", b"def").template(&t, &[7; 32]).finish());
    assert_ne!(base().finish(), Inputs::new(1).source(b"abc").inlined("p\\q", b"deg").template(&t, &[7; 32]).finish());
    assert_ne!(base().finish(), Inputs::new(1).source(b"abc").inlined("p\\q", b"def").template(&t, &[8; 32]).finish());
    // Framing: moving a byte between parts is a different hash.
    assert_ne!(
        Inputs::new(1).source(b"ab").inlined("p", b"c").finish(),
        Inputs::new(1).source(b"a").inlined("p", b"bc").finish()
    );
    let x = base().finish();
    assert_eq!(InputsHash::parse(&x.hex()), Some(x));
}

// ---- level entries -------------------------------------------------------

fn entry(stem: &str, scenario: &TagKey) -> LevelEntry {
    LevelEntry {
        stem: stem.into(),
        kind: LevelKind::Multiplayer,
        source: SourceKind::Disc,
        sandbox: "halo1".into(),
        scenario: scenario.clone(),
        variants: BTreeMap::new(),
        info: Default::default(),
    }
}

/// A scenario naming a sky and a shared bitmap.
fn level(s: &mut Store, stem: &str, source: &Source, n: u8) -> (TagKey, TagKey, TagKey) {
    let scnr = key::key(g(b"scnr"), &format!("levels\\{stem}\\{stem}")).unwrap();
    let sky = k(&format!("levels\\{stem}\\sky"));
    let shared = k("shared\\bitmap");
    s.put(source, 1, &tag(&shared, 1, &[]), h(1)).unwrap();
    s.put(source, 1, &tag(&sky, n, &[&shared]), h(10 + n)).unwrap();
    s.put(source, 1, &tag(&scnr, n, &[&sky]), h(20 + n)).unwrap();
    (scnr, sky, shared)
}

/// A level's converted clouds sit in its folder, found by its stem or its
/// scenario's basename; `None` removes them; a level the store lacks has
/// no path.
#[test]
fn a_levels_clouds_are_kept_in_its_folder_and_found_by_its_map_name() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "bloodgulch");
    let scnr = key::key(g(b"scnr"), "levels\\test\\bloodgulch\\gulch").unwrap();
    s.put(&a, 1, &tag(&scnr, 1, &[]), h(1)).unwrap();
    s.add_level(entry("bloodgulch", &scnr)).unwrap();
    s.put_level_clouds("bloodgulch", Some("format: 1\ncoverage: 0.4\n")).unwrap();
    let file = s.root().join("halo1/levels/bloodgulch").join(h1_store::CLOUDS_FILE);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "format: 1\ncoverage: 0.4\n");
    assert_eq!(h1_store::clouds_path(s.root(), "bloodgulch"), Some(file.clone()));
    assert_eq!(h1_store::clouds_path(s.root(), "GULCH"), Some(file.clone()), "by the scenario's basename");
    assert_eq!(h1_store::clouds_path(s.root(), "a10"), None);
    s.put_level_clouds("bloodgulch", None).unwrap();
    assert!(!file.exists());
    s.put_level_clouds("bloodgulch", None).unwrap();
    // The world sits beside them, by the same names.
    s.put_level_world("bloodgulch", Some("format: 1\nkind: ring\n")).unwrap();
    let world = s.root().join("halo1/levels/bloodgulch").join(h1_store::WORLD_FILE);
    assert_eq!(std::fs::read_to_string(&world).unwrap(), "format: 1\nkind: ring\n");
    assert_eq!(h1_store::world_path(s.root(), "GULCH"), Some(world.clone()));
    assert_eq!(h1_store::world_path(s.root(), "a10"), None);
    s.put_level_world("bloodgulch", None).unwrap();
    assert!(!world.exists());
}

/// A campaign level's map name has its game in it, as a multiplayer
/// level's does: `LevelEntry::find` and `clouds_path` take it.
#[test]
fn a_campaign_levels_map_name_finds_its_entry() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a30");
    let scnr = key::key(g(b"scnr"), "levels\\a30\\a30").unwrap();
    s.put(&a, 1, &tag(&scnr, 1, &[]), h(1)).unwrap();
    let mut e = entry("a30", &scnr);
    e.kind = LevelKind::Campaign;
    s.add_level(e).unwrap();
    let (game, found) = h1_store::LevelEntry::find(s.root(), "halo1_a30").unwrap().expect("by its map name");
    assert_eq!((game, found.stem.as_str(), found.kind), (key::Game::Halo1, "a30", LevelKind::Campaign));
    assert!(h1_store::clouds_path(s.root(), "HALO1_a30").is_some());
    assert!(h1_store::LevelEntry::find(s.root(), "halo3_a30").unwrap().is_none());
}

#[test]
fn a_levels_map_name_carries_its_game_and_splits_back() {
    use h1_store::key::{Game, split_map_name};
    assert_eq!(Game::Halo3.map_name("zanzibar"), "halo3_zanzibar");
    assert_eq!(Game::Halo1.map_name("beavercreek"), "halo1_beavercreek");
    assert_eq!(split_map_name("halo3_zanzibar"), Some((Game::Halo3, "zanzibar")));
    assert_eq!(split_map_name("HALO1_Island_v2"), Some((Game::Halo1, "Island_v2")), "the stem keeps its underscores");
    assert_eq!(split_map_name("zanzibar"), None);
    assert_eq!(split_map_name("halo2_zanzibar"), None, "Halo 2's maps have no prefix");
    assert_eq!(split_map_name("halo3_"), None);
}

#[test]
fn rally_points_round_trip_without_other_menu_data() {
    let scnr = key::key(g(b"scnr"), "levels\\test\\yard\\yard").unwrap();
    let mut e = entry("yard", &scnr);
    e.kind = LevelKind::Campaign;
    let old = e.to_toml();
    assert!(!old.contains("rally_points"));
    assert!(h1_store::LevelEntry::from_toml("yard", &old).unwrap().info.rally_points.is_empty());
    e.info.rally_points.push(h1_store::RallyPoint {
        ordinal: 2,
        initial_zone: 7,
        names: [("en".into(), "Bravo".into())].into(),
        descriptions: [("de".into(), "Brücke".into())].into(),
    });
    assert_eq!(h1_store::LevelEntry::from_toml("yard", &e.to_toml()).unwrap(), e);
}

#[test]
fn a_levels_info_and_picture_are_kept_with_its_entry() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "yard");
    let scnr = key::key(g(b"scnr"), "levels\\test\\yard\\yard").unwrap();
    s.put(&a, 1, &tag(&scnr, 1, &[]), h(1)).unwrap();
    let mut e = entry("yard", &scnr);
    e.info.names.insert("en".into(), "Test Yard".into());
    e.info.descriptions.insert("en".into(), "2-8 players.".into());
    e.info.teams = vec![0, 2, 8, 8, 8, 0, 0, 0, 8, 2, 0, 0, 0, 0, 0, 0];
    s.add_level(e.clone()).unwrap();
    let read = h1_store::LevelEntry::read(s.root(), "yard").unwrap().unwrap();
    assert_eq!(read.info, e.info);
    // An entry with no info writes none, and reads back empty.
    s.add_level(entry("yard", &scnr)).unwrap();
    let text = std::fs::read_to_string(s.root().join("halo1/levels/yard.toml")).unwrap();
    assert!(!text.contains("info"), "{text}");
    assert!(h1_store::LevelEntry::read(s.root(), "yard").unwrap().unwrap().info.is_empty());
    // The picture: the JPEG, found by `preview_path`, over a stale PNG.
    let dir = s.root().join("halo1/levels/yard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("preview.png"), b"old").unwrap();
    assert_eq!(h1_store::preview_path(&s.root().join("halo1"), "yard"), Some(dir.join("preview.png")));
    s.put_level_preview("yard", &[0xff, 0xd8, 0xff]).unwrap();
    assert!(!dir.join("preview.png").exists());
    assert_eq!(h1_store::preview_path(&s.root().join("halo1"), "yard"), Some(dir.join("preview.jpg")));
    assert_eq!(h1_store::preview_path(&s.root().join("halo1"), "other"), None);
}

#[test]
fn a_level_entry_is_refused_while_a_key_of_its_closure_is_missing() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let scnr = key::key(g(b"scnr"), "levels\\a10\\a10").unwrap();
    let sky = k("levels\\a10\\sky");
    s.put(&a, 1, &tag(&scnr, 1, &[&sky]), h(1)).unwrap();
    let e = s.add_level(entry("a10", &scnr)).unwrap_err();
    let Error::Missing { map, keys } = &e else {
        panic!("{e}");
    };
    assert_eq!(map, "a10");
    assert_eq!(keys, &[(sky.clone(), scnr.clone())]);
    assert!(e.to_string().contains("levels\\a10\\sky"), "{e}");
    assert!(s.level("a10").is_none());
    assert!(!s.root().join("halo1/levels/a10.toml").exists());
    // The missing tag arrives: now it enters.
    s.put(&a, 1, &tag(&sky, 1, &[]), h(2)).unwrap();
    s.add_level(entry("a10", &scnr)).unwrap();
    assert_eq!(s.level("a10").unwrap().scenario, scnr);
    assert!(s.root().join("halo1/levels/a10.toml").exists());
}

#[test]
fn a_level_whose_closure_reaches_an_errored_key_is_listed_and_others_import() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let b = src(SourceKind::Disc, "a30");
    let (scnr_b, ..) = level(&mut s, "a30", &b, 2);
    // a10's scenario names a tag no converter handles: recorded, not stored.
    let scnr_a = key::key(g(b"scnr"), "levels\\a10\\a10").unwrap();
    let sk = k("levels\\a10\\weird");
    s.put(&a, 1, &tag(&scnr_a, 9, &[&sk]), h(99)).unwrap();
    let err = s.record_unhandled("a10", &sk).unwrap();
    assert_eq!(
        err.to_string(),
        "map a10: no converter handles halo1\\levels\\a10\\weird.bitm"
    );
    let e = s.add_level(entry("a10", &scnr_a)).unwrap_err();
    assert!(matches!(&e, Error::Errored { map, keys } if map == "a10" && keys == std::slice::from_ref(&sk)), "{e}");
    s.add_level(entry("a30", &scnr_b)).unwrap();
    assert!(s.level("a10").is_none());
    assert!(s.level("a30").is_some());
    // The game lists the entries without opening the store.
    let listed = LevelEntry::list(s.root());
    assert_eq!(listed.iter().map(|e| e.stem.as_str()).collect::<Vec<_>>(), ["a30"]);
    assert_eq!(listed[0].scenario, scnr_b);
    assert!(s.is_errored(&sk));
    let text = std::fs::read_to_string(s.root().join("halo1/errors.txt")).unwrap();
    assert!(text.contains("error\ta10\tbitm\thalo1\\levels\\a10\\weird"), "{text}");
    assert!(text.contains("refused\ta10\tbitm\thalo1\\levels\\a10\\weird"), "{text}");
    assert_eq!(s.refused_levels()["a10"], vec![sk.clone()]);
    // Reopening reads it all back.
    let root = s.root().to_path_buf();
    let s2 = Store::open(&root).unwrap();
    assert_eq!(s2.refused_levels(), s.refused_levels());
    assert!(s2.level("a30").is_some() && s2.level("a10").is_none());
    assert_eq!(s2.revision(), s.revision());
}

#[test]
fn a_level_entry_needs_its_scenario() {
    let (_d, mut s) = open();
    let scnr = key::key(g(b"scnr"), "levels\\a10\\a10").unwrap();
    let e = s.add_level(entry("a10", &scnr)).unwrap_err();
    assert!(matches!(e, Error::NoScenario { .. }), "{e}");
}

#[test]
fn a_level_entry_names_its_variants_and_reads_them() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let b = src(SourceKind::Disc, "a30");
    let (_, _, shared) = level(&mut s, "a10", &a, 1);
    // a30 has its own bitmap by the same key: a variant, which names a
    // key only the variant reaches.
    let extra = k("shared\\only_in_variant");
    let scnr = key::key(g(b"scnr"), "levels\\a30\\a30").unwrap();
    s.put(&b, 1, &tag(&scnr, 1, &[&shared]), h(40)).unwrap();
    let Outcome::Variant(v) = s.put(&b, 1, &tag(&shared, 7, &[&extra]), h(41)).unwrap() else {
        panic!("variant");
    };
    // With the main file only, the level is fine; with the variant it misses `extra`.
    let mut e = entry("a30", &scnr);
    s.add_level(e.clone()).unwrap();
    e.variants.insert(shared.clone(), v.clone());
    let err = s.add_level(e.clone()).unwrap_err();
    assert!(matches!(&err, Error::Missing { keys, .. } if keys[0].0 == extra), "{err}");
    s.put(&b, 1, &tag(&extra, 3, &[]), h(42)).unwrap();
    s.add_level(e.clone()).unwrap();
    let again = Store::open(s.root()).unwrap();
    assert_eq!(again.level("a30"), Some(&e));
    assert_eq!(again.level("a30").unwrap().variants[&shared], v);
}

// ---- revision ------------------------------------------------------------

#[test]
fn revision_moves_when_a_tag_or_an_entry_changes_and_not_otherwise() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let b = src(SourceKind::Disc, "a30");
    let r0 = s.revision().to_string();
    let (scnr, ..) = level(&mut s, "a10", &a, 1);
    s.commit().unwrap();
    let r1 = s.revision().to_string();
    assert_ne!(r0, r1, "new tags");
    s.add_level(entry("a10", &scnr)).unwrap();
    let r2 = s.revision().to_string();
    assert_ne!(r1, r2, "a new entry");
    // Reuse of every key, errors and sources: no change.
    level(&mut s, "a10", &b, 1);
    s.record_error("a30", &k("x\\y"), "boom").unwrap();
    s.add_source(&b, "a30.map", &[3; 32], &["a30".into()]).unwrap();
    s.commit().unwrap();
    assert_eq!(s.revision(), r2);
    assert_eq!(std::fs::read_to_string(s.root().join("halo1/revision")).unwrap(), r2);
    // An edited entry moves it.
    let mut e = entry("a10", &scnr);
    e.sandbox = "halo2".into();
    s.add_level(e).unwrap();
    let r3 = s.revision().to_string();
    assert_ne!(r2, r3);
    // A changed tag (same key, other inputs) moves it.
    let (_, sky, _) = level(&mut s, "a10", &b, 1);
    s.put(&b, 1, &tag(&sky, 50, &[]), h(50)).unwrap();
    s.commit().unwrap();
    assert_ne!(s.revision(), r3);
    // Reopened, the same.
    assert_eq!(Store::open(s.root()).unwrap().revision(), s.revision());
}

#[test]
fn sources_are_recorded_with_hash_and_levels() {
    let (_d, mut s) = open();
    let a = src(SourceKind::CustomEdition, "timberland");
    s.add_source(&a, "timberland.map", &[0xab; 32], &["timberland".into()])
        .unwrap();
    let text = std::fs::read_to_string(s.root().join("halo1/sources.txt")).unwrap();
    assert_eq!(text, format!("ce\t{}\ttimberland.map\ttimberland\n", "ab".repeat(32)));
}

#[test]
fn a_source_is_done_under_its_hash_and_the_converter_version() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    assert!(!s.source_done(SourceKind::Disc, &[7; 32], "1.1.1"));
    s.add_source(&a, "a10.map", &[7; 32], &["a10".into()]).unwrap();
    // The hash alone is not enough: the converters' version is recorded too.
    assert!(!s.source_done(SourceKind::Disc, &[7; 32], "1.1.1"));
    s.set_converter("1.1.1").unwrap();
    assert!(s.source_done(SourceKind::Disc, &[7; 32], "1.1.1"));
    assert!(!s.source_done(SourceKind::Disc, &[7; 32], "1.1.2"), "another version");
    assert!(!s.source_done(SourceKind::Disc, &[8; 32], "1.1.1"), "another file");
    assert!(!s.source_done(SourceKind::CustomEdition, &[7; 32], "1.1.1"), "another kind");
    let reopened = Store::open(s.root()).unwrap();
    assert!(reopened.source_done(SourceKind::Disc, &[7; 32], "1.1.1"));
    assert_eq!(reopened.sources()[0].levels, ["a10"]);
}

#[test]
fn a_refused_level_is_listed_and_loses_its_old_entry() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let (scnr, _, _) = level(&mut s, "a10", &a, 1);
    s.add_level(entry("a10", &scnr)).unwrap();
    assert!(s.level("a10").is_some());
    s.refuse_level("a10", std::slice::from_ref(&scnr)).unwrap();
    assert!(s.level("a10").is_none());
    assert!(!s.root().join("halo1/levels/a10.toml").exists());
    assert_eq!(s.refused_levels()["a10"], std::slice::from_ref(&scnr));
    let lines = s.error_lines();
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].0, lines[0].2), ("a10", None));
    // A later import that gets through clears the listing.
    s.add_level(entry("a10", &scnr)).unwrap();
    assert!(s.refused_levels().is_empty());
}

#[test]
fn a_refused_conversion_is_listed_and_keeps_the_old_entry() {
    let (d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let (scnr, _, _) = level(&mut s, "a10", &a, 1);
    s.add_level(entry("a10", &scnr)).unwrap();
    s.refuse_conversion("a10", std::slice::from_ref(&scnr)).unwrap();
    assert_eq!(s.level("a10"), Some(&entry("a10", &scnr)));
    assert_eq!(s.refused_levels()["a10"], std::slice::from_ref(&scnr));
    // A level never entered is listed and stays out.
    s.refuse_conversion("b30", std::slice::from_ref(&scnr)).unwrap();
    assert!(s.level("b30").is_none());
    drop(s);
    let s = Store::open(d.path()).unwrap();
    assert_eq!(s.level_names(), ["a10"]);
    assert_eq!(s.refused_levels().len(), 2);
}

#[test]
fn an_earlier_entry_goes_back_over_a_newer_one_even_with_errors_on_its_tags() {
    let (d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let (scnr, sky, _) = level(&mut s, "a10", &a, 1);
    let earlier = entry("a10", &scnr);
    s.add_level(earlier.clone()).unwrap();
    let mut newer = earlier.clone();
    newer.sandbox = "newer".into();
    s.add_level(newer.clone()).unwrap();
    assert_eq!(s.level("a10"), Some(&newer));
    s.record_error("a10", &sky, "the new copy did not convert").unwrap();
    s.put_back_level(earlier.clone()).unwrap();
    assert_eq!(s.level("a10"), Some(&earlier));
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    assert_eq!(s.level("a10"), Some(&earlier));
    // Withdrawn, and withdrawing nothing is no error.
    s.withdraw_level("a10").unwrap();
    s.withdraw_level("a10").unwrap();
    assert!(s.level("a10").is_none() && !s.root().join("halo1/levels/a10.toml").exists());
}

#[test]
fn source_errors_keep_every_distinct_reason_across_passes_and_reopen() {
    let (d, mut store) = open();
    let x = k("zone");
    store.start_source_import("v1", false);
    store.record_errors("map", [(&x, "wave 5"), (&x, "wave 6"), (&x, "wave 5")]).unwrap();
    store.record_errors("map", [(&x, "wave 6"), (&x, "missing page")]).unwrap();
    store.record_error("other", &x, "wave 5").unwrap();
    drop(store);

    let mut store = Store::open(d.path()).unwrap();
    assert_eq!(store.errors_in("map"), [(&x, "wave 5"), (&x, "wave 6"), (&x, "missing page")]);
    store.start_source_import("v1", false);
    store.clear_level_errors("map");
    store.record_error("map", &x, "wave 6").unwrap();
    let store = Store::open(d.path()).unwrap();
    assert_eq!(store.errors_in("map"), [(&x, "wave 6")]);
    assert_eq!(store.errors_in("other"), [(&x, "wave 5")]);
}

#[test]
fn batch_errors_retain_the_last_report_per_level_and_key() {
    let (d, mut s) = open();
    let x = k("x");
    let y = k("y");
    s.record_error("a10", &x, "old").unwrap();
    s.record_error("b30", &x, "other").unwrap();
    s.record_errors("a10", [(&x, "first"), (&y, "second"), (&x, "last")]).unwrap();
    let s = Store::open(d.path()).unwrap();
    assert_eq!(s.errors_in("a10"), [(&y, "second"), (&x, "last")]);
    assert_eq!(s.errors_in("b30"), [(&x, "other")]);
}

#[test]
fn a_key_that_is_stored_later_is_no_longer_errored() {
    let (_d, mut s) = open();
    let a = src(SourceKind::Disc, "a10");
    let x = k("x\\y");
    s.record_error("a10", &x, "boom").unwrap();
    assert!(s.is_errored(&x));
    s.put(&a, 1, &tag(&x, 1, &[]), h(1)).unwrap();
    assert!(!s.is_errored(&x), "stored from a later import");
    // Reused from the same inputs clears it too.
    s.record_error("a10", &x, "boom again").unwrap();
    assert!(matches!(s.decide(&x, &a, h(1)).unwrap(), Action::Reuse { .. }));
    assert!(!s.is_errored(&x));
}

/// Rule 1: a source reaching an errored key converts it again; stored, the
/// key's error and refusal lines go from every level. Failing again, the
/// error is this level's.
#[test]
fn a_key_converted_again_clears_its_errors_and_refusals_in_every_level() {
    let (_d, mut s) = open();
    let x = k("weapons\\x");
    let other = k("weapons\\other");
    for level in ["yoyorast_island", "dangercanyon"] {
        s.record_error(level, &x, "boom").unwrap();
        s.refuse_level(level, std::slice::from_ref(&x)).unwrap();
    }
    s.record_error("dangercanyon", &other, "boom").unwrap();
    assert!(s.is_errored_in("yoyorast_island", &x));
    assert!(!s.is_errored_in("timberland", &x));
    // Imported again, the level's own error is dropped and the key
    // converts: the other level's error does not stop it.
    s.clear_level_errors("dangercanyon");
    let pc = src(SourceKind::Pc, "dangercanyon");
    assert_eq!(s.decide(&x, &pc, h(1)).unwrap(), Action::Convert);
    s.put(&pc, 1, &tag(&x, 1, &[]), h(1)).unwrap();
    assert!(!s.is_errored(&x));
    assert!(s.refused_levels().is_empty(), "{:?}", s.refused_levels());
    s.commit().unwrap();
    let reopened = Store::open(s.root()).unwrap();
    assert!(reopened.error_lines().iter().all(|(_, k, _)| *k != &x));
    // A failure is recorded for the level that met it.
    s.record_error("timberland", &other, "boom again").unwrap();
    assert!(s.is_errored_in("timberland", &other));
    assert!(!s.is_errored_in("dangercanyon", &other), "dropped as dangercanyon ran again");
}

/// Rule 2: errors carry the converters' version; `--force` or a new
/// version drops those of an older one (or none), and the refusals left
/// with no error.
#[test]
fn errors_of_an_older_converter_are_dropped_by_a_forced_or_new_import() {
    let (d, s) = open();
    drop(s);
    let x = k("weapons\\x");
    let y = k("weapons\\y");
    let z = k("weapons\\z");
    std::fs::create_dir_all(d.path().join("halo1")).unwrap();
    std::fs::write(
        d.path().join("halo1/errors.txt"),
        "error\tyoyorast_island\tbitm\thalo1\\weapons\\x\tcannot convert Base bitmap\n\
         refused\tyoyorast_island\tbitm\thalo1\\weapons\\x\n\
         error\tdangercanyon\tbitm\thalo1\\weapons\\y\tOgg decode problem\t11.13.5\n\
         refused\tdangercanyon\tbitm\thalo1\\weapons\\y\n\
         error\ttimberland\tbitm\thalo1\\weapons\\z\tstill\t11.14.5\n\
         refused\ttimberland\tbitm\thalo1\\weapons\\z\n",
    )
    .unwrap();
    let mut s = Store::open(d.path()).unwrap();
    assert_eq!(s.error_converter("yoyorast_island", &x), None);
    assert_eq!(s.error_converter("dangercanyon", &y), Some("11.13.5"));
    // Same version, not forced: all stand.
    s.start_import("11.14.5", false);
    assert!(s.is_errored(&x) && s.is_errored(&y) && s.is_errored(&z));
    s.start_import("11.14.5", true);
    assert!(!s.is_errored(&x) && !s.is_errored(&y));
    assert!(s.is_errored(&z), "recorded under this version");
    assert_eq!(s.refused_levels().keys().collect::<Vec<_>>(), ["timberland"]);
    // A new error carries the version, and reads back.
    s.record_error("dangercanyon", &y, "again").unwrap();
    let text = std::fs::read_to_string(d.path().join("halo1/errors.txt")).unwrap();
    assert!(
        text.contains("error\tdangercanyon\tbitm\thalo1\\weapons\\y\tagain\t11.14.5\n"),
        "{text}"
    );
    let reopened = Store::open(d.path()).unwrap();
    assert_eq!(reopened.error_converter("dangercanyon", &y), Some("11.14.5"));
    assert_eq!(reopened.error_lines(), s.error_lines());
}

#[test]
fn a_level_imported_again_drops_only_its_own_errors() {
    let (_d, mut s) = open();
    // A key no converter makes any more (a shader now in its own group).
    let gone = k("x\\old");
    let other = k("x\\other");
    s.record_error("a10", &gone, "boom").unwrap();
    s.record_error("a30", &other, "boom").unwrap();
    s.clear_level_errors("a10");
    assert!(!s.is_errored(&gone), "found again, or not at all");
    assert!(s.is_errored(&other), "another level's error stands");
}

// ---- the game a store is for ----------------------------------------------

#[test]
fn a_game_names_its_prefix_and_folder() {
    use h1_store::key::Game;
    assert_eq!((Game::Halo1.prefix(), Game::Halo1.dir()), ("halo1\\", "halo1"));
    assert_eq!((Game::Halo3.prefix(), Game::Halo3.dir()), ("halo3\\", "halo3"));
    assert_eq!(Game::default(), Game::Halo1);
    let h1 = TagKey::new(g(b"bitm"), "halo1\\a");
    let h3 = TagKey::new(g(b"bitm"), "halo3\\a");
    assert!(Game::Halo1.owns(&h1) && !Game::Halo1.owns(&h3));
    assert!(Game::Halo3.owns(&h3) && !Game::Halo3.owns(&h1));
    assert!(key::is_halo1(&h1) && !key::is_halo1(&h3));
}

#[test]
fn a_halo3_store_is_apart_from_the_halo1_one_in_the_same_root() {
    use h1_store::key::Game;
    let d = tempfile::tempdir().unwrap();
    let a = TagKey::new(g(b"bitm"), "halo1\\a");
    let b = TagKey::new(g(b"bitm"), "halo3\\a");
    let mut s1 = Store::open(d.path()).unwrap();
    s1.put(&src(SourceKind::Disc, "a10"), 1, &tag(&a, 1, &[]), h(1)).unwrap();
    s1.commit().unwrap();
    let mut s3 = Store::open_game(Game::Halo3, d.path()).unwrap();
    assert_eq!(s3.keys().count(), 0, "the Halo 1 index is not the Halo 3 one");
    let e = s3.put(&src(SourceKind::Disc, "guardian"), 1, &tag(&a, 1, &[]), h(1)).unwrap_err();
    assert!(matches!(e, Error::NotOwn { game: Game::Halo3, .. }), "{e}");
    s3.put(&src(SourceKind::Disc, "guardian"), 1, &tag(&b, 1, &[]), h(2)).unwrap();
    s3.commit().unwrap();
    assert_eq!(Store::open(d.path()).unwrap().keys().count(), 1);
    assert_eq!(Store::open_game(Game::Halo3, d.path()).unwrap().keys().count(), 1);
    assert!(d.path().join("halo1").join("index").is_file());
    assert!(d.path().join("halo3").join("index").is_file());
    assert!(LevelEntry::list_in(Game::Halo3, d.path()).is_empty());
}

/// Each game's store marks what it holds with the game's format: a tag a
/// converter left as Halo 2's takes it at `put`, one marked as the game's
/// is kept, and one marked as another game's is refused by name.
#[test]
fn a_stored_tag_carries_its_games_format_marker() {
    use h1_store::key::Game;
    use tags::repo::{TagFormat, TagSource};
    let d = tempfile::tempdir().unwrap();
    assert_eq!((Game::Halo1.format(), Game::Halo3.format()), (TagFormat::Halo1, TagFormat::Halo3));
    let a = TagKey::new(g(b"bipd"), "halo1\\a");
    // eqip carries a Halo 3 engine extension: its root is written with the definition.
    let b = TagKey::new(g(b"eqip"), "halo3\\b");
    let mut s1 = Store::open(d.path()).unwrap();
    assert_eq!(unmarked(&a, 1, &[]).format(), TagFormat::Halo2);
    s1.put(&src(SourceKind::Disc, "a10"), 1, &unmarked(&a, 1, &[]), h(1)).unwrap();
    assert_eq!(s1.repo().read(&a).unwrap(), Some(tag(&a, 1, &[])), "stamped Halo 1's");
    assert_eq!(s1.repo().read(&a).unwrap().unwrap().format(), TagFormat::Halo1);
    assert_eq!(s1.repo().format_of(&a).unwrap(), Some(TagFormat::Halo1));
    assert_eq!(s1.repo().group_label(&a), "bipd\u{b7}h1");
    s1.commit().unwrap();
    let mut s3 = Store::open_game(Game::Halo3, d.path()).unwrap();
    let eqip = tags::defs::Defs::builtin().group(g(b"eqip")).unwrap();
    let marked = tags::defs::encode_as(
        eqip,
        b.clone(),
        &tags::defs::default_record(eqip),
        tags::repo::Region::Metadata,
        TagFormat::Halo3,
    )
    .unwrap();
    assert_eq!(marked.format(), TagFormat::Halo3);
    s3.put(&src(SourceKind::Disc, "guardian"), 1, &marked, h(2)).unwrap();
    assert_eq!(s3.repo().read(&b).unwrap(), Some(marked.clone()));
    assert_eq!(s3.repo().group_label(&b), "eqip\u{b7}h3");
    // A whole record, so the format is what refuses it.
    let c = TagKey::new(g(b"eqip"), "halo3\\c");
    let wrong = tags::defs::encode_as(eqip, c.clone(), &tags::defs::default_record(eqip), tags::repo::Region::Metadata, TagFormat::Halo1).unwrap();
    assert_eq!(wrong.format(), TagFormat::Halo1);
    let e = s3.put(&src(SourceKind::Disc, "guardian"), 1, &wrong, h(3)).unwrap_err();
    assert!(matches!(e, Error::Format { format: TagFormat::Halo1, game: Game::Halo3, .. }), "{e}");
    assert_eq!(s3.repo().format_of(&c).unwrap(), None, "nothing was written");
}

#[test]
fn level_entries_of_every_game_are_read_and_listed() {
    use h1_store::key::Game;
    let d = tempfile::tempdir().unwrap();
    let mut s1 = Store::open(d.path()).unwrap();
    let a = src(SourceKind::Disc, "a30");
    let (scnr_a, ..) = level(&mut s1, "a30", &a, 2);
    s1.add_level(entry("a30", &scnr_a)).unwrap();
    let mut s3 = Store::open_game(Game::Halo3, d.path()).unwrap();
    let g3 = src(SourceKind::Disc, "guardian");
    let scnr_g = TagKey::new(g(b"scnr"), "halo3\\levels\\multi\\guardian\\guardian");
    s3.put(&g3, 1, &tag(&scnr_g, 1, &[]), h(3)).unwrap();
    let mut e = entry("guardian", &scnr_g);
    e.sandbox = "halo2".into();
    s3.add_level(e).unwrap();
    assert!(d.path().join("halo3/levels/guardian.toml").is_file());
    let listed = LevelEntry::list(d.path());
    let stems: Vec<&str> = listed.iter().map(|e| e.stem.as_str()).collect();
    assert_eq!(stems, ["a30", "guardian"]);
    let (game, found) = LevelEntry::find(d.path(), "guardian").unwrap().unwrap();
    assert_eq!((game, &found.scenario, found.sandbox.as_str()), (Game::Halo3, &scnr_g, "halo2"));
    assert_eq!(LevelEntry::find(d.path(), "a30").unwrap().unwrap().0, Game::Halo1);
    assert!(LevelEntry::read(d.path(), "guardian").unwrap().is_some());
    assert!(LevelEntry::read(d.path(), "nowhere").unwrap().is_none());
}

/// A level whose closure reaches a Halo 1 `unic`, `snd!` or `sky ` without
/// its payload in the copy it names is refused at entry, as the build would
/// refuse it on load (`level_sandbox::settle`). Naming the variant with the
/// payload enters it. A Halo 2 template of those groups needs none.
#[test]
fn a_level_naming_a_payload_less_copy_is_not_entered() {
    let (_d, mut s) = open();
    let a30 = src(SourceKind::Disc, "a30");
    let text = key::key(g(b"unic"), "h1\\ui\\shell\\solo_game\\player_help\\player_help_text_b30").unwrap();
    let h2_text = TagKey::new(g(b"unic"), "ui\\shell\\strings".to_owned());
    s.repo().put(&tag(&h2_text, 0, &[])).unwrap();
    let mut with_rows = tag(&text, 2, &[]);
    if let Body::Tree(t) = &mut with_rows.body {
        t.raws.push(tags::repo::RawRes {
            origin: tags::repo::Origin::Local,
            len: 4,
            hash: tags::repo::sha256(b"rows"),
        });
    }
    assert_eq!(s.put(&a30, 17, &tag(&text, 1, &[]), h(1)).unwrap(), Outcome::New);
    let Outcome::Variant(v) = s.put(&a30, 20, &with_rows, h(2)).unwrap() else {
        panic!("other bytes under the same key are a variant")
    };
    let scnr = key::key(g(b"scnr"), "levels\\b30\\b30").unwrap();
    s.put(&a30, 20, &tag(&scnr, 1, &[&text, &h2_text]), h(3)).unwrap();
    let e = s.add_level(entry("b30", &scnr)).unwrap_err();
    assert!(matches!(&e, Error::NoPayload { keys, .. } if keys == std::slice::from_ref(&text)), "{e}");
    assert!(s.level("b30").is_none());
    let mut named = entry("b30", &scnr);
    named.variants.insert(text.clone(), v);
    s.add_level(named).unwrap();
    assert!(s.level("b30").is_some());
}

#[test]
fn a_levels_picture_is_stored_as_a_bitmap_and_reads_back() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Store::open_game(key::Game::Halo3, d.path()).unwrap();
    let rgba: Vec<u8> = (0..h1_store::picture::WIDTH * h1_store::picture::HEIGHT)
        .flat_map(|i| [i as u8, (i >> 8) as u8, 7, 255])
        .collect();
    assert_eq!(h1_store::picture::read(d.path(), key::Game::Halo3, "guardian"), None);
    let built = h1_store::picture::built(key::Game::Halo3, "Guardian", &rgba).unwrap();
    assert_eq!(built.tag.key, h1_store::picture::key(key::Game::Halo3, "guardian"));
    assert_eq!(built.tag.key.path, "halo3\\level_pictures\\guardian");
    s.put_built(&src(SourceKind::Disc, "guardian"), 1, &built).unwrap();
    assert_eq!(h1_store::picture::read(d.path(), key::Game::Halo3, "guardian").unwrap(), rgba);
    assert!(h1_store::picture::built(key::Game::Halo3, "guardian", &rgba[4..]).is_err());
}

// ---- a stopped import and superseded versions ----------------------------

/// An import under a new converter records the version as it forgets the
/// sources, so each source it records after that is done at once: a run
/// stopped part way, with no commit at its end, keeps what it finished.
#[test]
fn a_new_converter_is_recorded_as_the_sources_are_forgotten() {
    let (d, mut s) = open();
    s.add_source(&src(SourceKind::Disc, "a10"), "a10.map", &[7; 32], &["a10".into()]).unwrap();
    s.set_converter("1.1.1").unwrap();
    s.forget_sources("1.1.2").unwrap();
    assert_eq!(s.converter().as_deref(), Some("1.1.2"));
    assert!(!s.source_done(SourceKind::Disc, &[7; 32], "1.1.2"), "done under the old converter only");
    s.add_source(&src(SourceKind::Disc, "a30"), "a30.map", &[8; 32], &["a30".into()]).unwrap();
    // Stopped here.
    drop(s);
    let again = Store::open(d.path()).unwrap();
    assert!(again.source_done(SourceKind::Disc, &[8; 32], "1.1.2"), "the finished source stays done");
    assert!(!again.source_done(SourceKind::Disc, &[7; 32], "1.1.2"));
}

/// After a converter bump each map puts its keys again. A variant that only
/// older lines of maps which put the key again name goes, with those lines;
/// the main file, the newest line's variant and a variant a level entry
/// still names stay. A variant no line names (a run stopped before its
/// commit) and a stopped write's temporary file go. A file younger than the
/// grace stays (docs/games/h1/asset-store.md, "Sweeping old variants").
#[test]
fn the_sweep_removes_what_a_reconversion_superseded() {
    use std::time::Duration;
    let (_d, mut s) = open();
    let (a10, a30, b30) = (src(SourceKind::Disc, "a10"), src(SourceKind::Disc, "a30"), src(SourceKind::Disc, "b30"));
    let variant = |o: Outcome| match o {
        Outcome::Variant(v) => v,
        o => panic!("{o:?}"),
    };
    let shared = k("shared\\bitmap");
    let held = k("held\\bitmap");
    // Converter 1: a10 gives the main files, a30 and b30 copies of their own.
    s.put(&a10, 1, &tag(&shared, 1, &[]), h(1)).unwrap();
    let old = variant(s.put(&a30, 1, &tag(&shared, 2, &[]), h(2)).unwrap());
    s.put(&a10, 1, &tag(&held, 1, &[]), h(3)).unwrap();
    let named = variant(s.put(&b30, 1, &tag(&held, 2, &[]), h(4)).unwrap());
    let scnr = key::key(g(b"scnr"), "levels\\b30\\b30").unwrap();
    s.put(&b30, 1, &tag(&scnr, 1, &[&held]), h(5)).unwrap();
    let mut level = entry("b30", &scnr);
    level.variants.insert(held.clone(), named.clone());
    s.add_level(level).unwrap();
    // Converter 2: a30 and b30 put their keys again; b30's entry still
    // names its old copy.
    let bumped = |n: u8| Inputs::new(2).source(&[n]).finish();
    let new = variant(s.put(&a30, 2, &tag(&shared, 3, &[]), bumped(2)).unwrap());
    let newer = variant(s.put(&b30, 2, &tag(&held, 3, &[]), bumped(4)).unwrap());
    s.commit().unwrap();
    let orphan = s.repo().path_of(&shared, Some("0123456789ab"));
    std::fs::write(&orphan, b"orphan").unwrap();
    let temp = s.root().join("halo1/index.tmp4242");
    std::fs::write(&temp, b"half").unwrap();

    assert!(s.sweep(h1_store::SWEEP_GRACE).unwrap().is_empty(), "too young");
    let swept = s.sweep(Duration::ZERO).unwrap();
    let mut gone = vec![s.repo().path_of(&shared, Some(old.as_str())), orphan];
    gone.sort();
    assert_eq!(swept.files, gone);
    assert_eq!(swept.temps, [temp]);
    assert_eq!(swept.lines, 1);
    for (key, v) in [(&shared, None), (&shared, Some(&new)), (&held, None), (&held, Some(&named)), (&held, Some(&newer))] {
        let p = s.repo().path_of(key, v.map(String::as_str));
        assert!(p.is_file(), "{} stays", p.display());
    }
    let reopened = Store::open(s.root()).unwrap();
    assert_eq!(reopened.entries(&shared).len(), 2);
    assert!(reopened.entries(&shared).iter().all(|e| e.variant.as_ref() != Some(&old)));
    assert_eq!(reopened.entries(&held).len(), 3, "no line of a kept copy goes");
    assert!(s.sweep(Duration::ZERO).unwrap().is_empty(), "nothing left");
}
