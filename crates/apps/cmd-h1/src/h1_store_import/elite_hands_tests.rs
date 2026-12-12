use super::*;
use std::fs::File;
use std::io::BufReader;

use h1_map::disc::Disc;
use h1_store::SourceKind;
use map::build::Block;
use xiso::Xiso;

fn tag(k: &TagKey, refs: &[&TagKey]) -> LooseTag {
    let mut ids = h1_store::Refs::new();
    let mut root = Block::zeroed(4 * (refs.len() + 1));
    for (i, target) in refs.iter().enumerate() {
        root.tag_id((4 * i) as u32, ids.id(target));
    }
    h1_store::Built::new(k.clone(), &root, &[], None, &ids, None)
        .unwrap()
        .tag
}

#[test]
fn elite_dependencies_follow_derived_assets_once_and_stop_at_templates() {
    let body = body_key().unwrap();
    let model = key::key(FourCC(*b"mode"), elite_arms::SOURCE).unwrap();
    let shader = key::key(FourCC(*b"shad"), elite_arms::ARM_SHADER).unwrap();
    let bitmap = key::key(FourCC(*b"bitm"), r"derived\reflection").unwrap();
    let template = TagKey::new(FourCC(*b"stem"), r"shaders\template");
    let mut tags = BTreeMap::from([
        (body.clone(), tag(&body, &[&model, &bitmap])),
        (model.clone(), tag(&model, &[&model, &shader])),
        (shader.clone(), tag(&shader, &[&bitmap, &template])),
        (bitmap.clone(), tag(&bitmap, &[])),
    ]);
    let keys = elite_closure(&[body], |k| Ok(tags.remove(k).unwrap())).unwrap();
    assert!(tags.is_empty());
    assert_eq!(keys.len(), 4);
}

#[test]
fn elite_dependencies_reject_level_tags_and_sounds_without_samples() {
    let body = body_key().unwrap();
    for group in h1_store::LEVEL_OWN.into_iter().chain([FourCC(*b"snd!")]) {
        let bad = key::key(group, r"donor\unexpected").unwrap();
        let err = elite_closure(std::slice::from_ref(&body), |k| {
            if k == &body {
                return Ok(tag(k, &[&bad]));
            }
            assert_eq!(group, FourCC(*b"snd!"), "read a donor level tag");
            Ok(tag(k, &[]))
        })
        .unwrap_err();
        assert!(err.to_string().contains(&bad.to_string()), "{err}");
    }
}

#[test]
fn elite_selects_its_disc_copies_and_preserves_shared_multiplayer_copies() {
    let body = body_key().unwrap();
    let graph = key::key(FourCC(*b"jmad"), elite_arms::SOURCE).unwrap();
    let shared = key::key(FourCC(*b"weap"), r"weapons\shared").unwrap();
    let main = key::key(FourCC(*b"bitm"), r"effects\shared").unwrap();
    let sound = key::key(FourCC(*b"snd!"), r"sound\dialog\elite").unwrap();
    let keys = BTreeSet::from([
        body.clone(),
        graph.clone(),
        shared.clone(),
        main.clone(),
        sound.clone(),
    ]);
    let map_keys = BTreeSet::from([body.clone(), graph.clone(), shared.clone(), main.clone()]);
    let mut variants = BTreeMap::from([(body, "old".into()), (shared.clone(), "mp".into())]);
    let donor = BTreeMap::from([
        (graph.clone(), "rig".into()),
        (shared.clone(), "campaign".into()),
        (main, "campaign".into()),
        (sound.clone(), "voice".into()),
    ]);
    select_elite(&mut variants, &map_keys, &keys, &donor);
    assert_eq!(
        variants,
        BTreeMap::from([
            (graph, "rig".into()),
            (shared, "mp".into()),
            (sound, "voice".into()),
        ])
    );
}

/// Keep the output empty of campaign levels, even when the template repo
/// contains a full earlier import. No Halo 2 map or scripting table is read.
#[test]
#[ignore = "reads H1_ISO and the exported gameplay tags in H2_TAGS"]
fn multiplayer_only_elite_has_a_complete_loose_body_and_fitted_arms() {
    use super::super::open_source;
    let path = std::path::PathBuf::from(std::env::var_os("H1_ISO").expect("set H1_ISO"));
    let mut iso = Xiso::open(BufReader::new(File::open(&path).unwrap())).unwrap();
    let disc = Disc::open(&mut iso).unwrap();
    let mut disc = DiscSource { path, iso, disc };
    let source = Source {
        kind: SourceKind::Disc,
        stem: "bloodgulch".into(),
        level: LevelKind::Multiplayer,
        file: None,
    };
    let opened = open_source(Some(&mut disc), &source, &[], &Default::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut bases = Bases {
        root: std::env::var_os("H2_TAGS").expect("set H2_TAGS").into(),
        disc: dir.path().join("absent.iso"),
        files: Default::default(),
        modes: Default::default(),
    };
    let map = &opened.h1;
    let cyborg = map
        .find(Group::new(b"mode"), r"characters\cyborg\fp\fp")
        .unwrap();
    let mut ctx = AssetCtx {
        map,
        source: &source,
        store: &mut store,
    };
    let env = Env::new(&ctx, StoreTemplates::default()).unwrap();
    h1_convert::store::to_store(&mut ctx, cyborg, &env).unwrap();
    let mut variants = BTreeMap::new();
    Cx {
        store: &mut store,
        bases: &mut bases,
        source: &source,
        opened: &opened,
        h1_path: None,
        disc: Some(&mut disc),
        shared_elite: &mut None,
        menu: &BTreeMap::new(),
        h2_disc: dir.path(),
        scripting: &mut None,
        say: &mut |_| {},
        verify_memo: false,
        mismatches: &mut Vec::new(),
        asset_keys: BTreeSet::new(),
    }
    .elite_player(&mut Counts::default(), &mut variants)
    .unwrap();

    assert!(store.level_names().is_empty());
    assert!(store.sources().is_empty());
    assert!(!store.keys().any(h1_store::level_own));
    let mut view = View::new(store.repo(), &variants);
    let arms = key::key(FourCC(*b"mode"), elite_arms::NAME).unwrap();
    let body = body_key().unwrap();
    let closure = tags::repo::closure(&mut view, &[body.clone(), arms.clone()]).unwrap();
    assert!(
        !closure.missing.keys().any(key::is_halo1),
        "{:?}",
        closure.missing
    );
    for group in [b"hlmt", b"mode", b"coll", b"phmo", b"jmad", b"h1mv"] {
        let k = key::key(FourCC(*group), elite_arms::SOURCE).unwrap();
        assert!(closure.get(&k).is_some(), "missing {k}");
    }
    let cyborg_key = key::key(FourCC(*b"mode"), &cyborg.name).unwrap();
    let target = view.read(&cyborg_key).unwrap().unwrap();
    assert_eq!(
        elite_arms::target::read(closure.get(&arms).unwrap()).unwrap(),
        elite_arms::target::read(&target).unwrap()
    );
}
