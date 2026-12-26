//! The lobby's pick over a fake library and a temporary store
//! (docs/extensions/forge/forge-map-variants.md, slice V2).
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

use forge_doc::{BlockKind, BuilderVersions, Edit, MapRef, Op, OpId, Placement};

use super::*;


struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "h2-lobby-variant-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hash() -> Sha256 {
    Sha256::of(b"an invented map")
}

fn doc(title: &str) -> ForgeDoc {
    let mut doc = ForgeDoc {
        format: forge_doc::FORMAT,
        builder: BuilderVersions::CURRENT,
        base: MapRef {
            map: "fixture".into(),
            sha256: hash(),
        },
        sources: vec![],
        title: title.into(),
        author: "Editor".into(),
        description: String::new(),
        recipes: vec![],
        imports: vec![],
        ops: vec![Op {
            id: OpId(1),
            edit: Edit::Placement(Placement::Add {
                block: BlockKind::NetgameFlags,
                like: None,
                fields: vec![],
            }),
        }],
        expect: None,
        waves: None,
    };
    doc.format = doc.required_format();
    doc
}

/// A library of one machine: the installed map's hash, the packages built
/// (their receipts), and what the next build answers.
#[derive(Default)]
struct Fake {
    installed: Option<Sha256>,
    receipts: Vec<(MapId, PathBuf)>,
    builds: Arc<AtomicUsize>,
    fail: Option<Refusal>,
}

impl Maps for Fake {
    fn installed(&self, map: &str) -> Option<Sha256> {
        (map == "fixture").then_some(self.installed).flatten()
    }
    fn cached(&self, id: &MapId) -> Option<PathBuf> {
        self.receipts
            .iter()
            .find(|(r, _)| r == id)
            .map(|(_, dir)| dir.clone())
    }
    fn build(&mut self, doc: &ForgeDoc) -> Result<PathBuf, Refusal> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        if let Some(r) = self.fail.clone() {
            return Err(r);
        }
        let id = MapId::forge(doc.base.sha256, doc.id().unwrap());
        let dir = PathBuf::from(format!("maps/forge-{}", &id.to_string()[..16]));
        self.receipts.push((id, dir.clone()));
        Ok(dir)
    }
}

/// `fake`, its map's hash read, as the picker finds it.
fn library(fake: Fake) -> SharedMaps {
    let maps = unread(fake);
    known::read(&known::shared(), &maps, "fixture");
    maps
}

/// `fake` with nothing read yet.
fn unread(fake: Fake) -> SharedMaps {
    Arc::new(Mutex::new(Box::new(fake)))
}

fn store(title: &str) -> (Dir, String) {
    let dir = Dir::new();
    let file = variants::save(&dir.0, &doc(title), false).unwrap();
    (dir, file)
}

fn installed() -> Fake {
    Fake {
        installed: Some(hash()),
        ..Fake::default()
    }
}

#[test]
fn a_pick_builds_once_and_the_next_reuses_the_receipt() {
    clear();
    let (dir, file) = store("Castle");
    let fake = installed();
    let builds = fake.builds.clone();
    let maps = library(fake);
    let worker = pick(&dir.0, "fixture", Some(7), &file, &maps).expect("a build starts");
    worker.join().unwrap();
    let id = crate::lobby_start::map_variant().expect("the lobby holds the id");
    let (made, built) = package().expect("built");
    assert_eq!(made, id);
    assert!(built.to_string_lossy().starts_with("maps/forge-"));
    assert_eq!(hold(), None);
    // The same pick again, and after a map change and back, build nothing.
    assert!(pick(&dir.0, "fixture", Some(7), &file, &maps).is_none());
    assert_eq!(package(), Some((id, built.clone())));
    sync(Some(8));
    assert!(pick(&dir.0, "fixture", Some(7), &file, &maps).is_none());
    assert_eq!(builds.load(Ordering::SeqCst), 1);
}

#[test]
fn a_build_holds_the_start_until_it_is_done() {
    clear();
    let (dir, file) = store("Castle");
    let (release, wait) = std::sync::mpsc::channel::<()>();
    struct Slow(std::sync::mpsc::Receiver<()>);
    impl Maps for Slow {
        fn installed(&self, _: &str) -> Option<Sha256> {
            Some(hash())
        }
        fn cached(&self, _: &MapId) -> Option<PathBuf> {
            None
        }
        fn build(&mut self, _: &ForgeDoc) -> Result<PathBuf, Refusal> {
            self.0.recv().unwrap();
            Ok("built".into())
        }
    }
    let maps: SharedMaps = Arc::new(Mutex::new(Box::new(Slow(wait))));
    let worker = pick(&dir.0, "fixture", None, &file, &maps).unwrap();
    assert_eq!(hold().as_deref(), Some("Building Castle\u{2026}"));
    assert_eq!(package(), None);
    release.send(()).unwrap();
    worker.join().unwrap();
    assert_eq!(hold(), None);
}

/// The build holds the maps until the test lets it go, so a wait anywhere
/// below would never end.
#[test]
fn nothing_the_game_thread_asks_waits_for_a_build() {
    clear();
    let (dir, file) = store("Castle");
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (began, building) = std::sync::mpsc::channel::<()>();
    struct Held(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
    impl Maps for Held {
        fn installed(&self, _: &str) -> Option<Sha256> {
            Some(hash())
        }
        fn cached(&self, _: &MapId) -> Option<PathBuf> {
            None
        }
        fn build(&mut self, _: &ForgeDoc) -> Result<PathBuf, Refusal> {
            self.0.send(()).unwrap();
            self.1.recv().unwrap();
            Ok("built".into())
        }
    }
    let maps: SharedMaps = Arc::new(Mutex::new(Box::new(Held(began, wait))));
    known::read(&known::shared(), &maps, "fixture");
    let first = pick(&dir.0, "fixture", None, &file, &maps).unwrap();
    building.recv().unwrap();

    // The map being built is known, and another is asked for.
    assert_eq!(known::hash(&maps, "fixture"), Installed::Read(Some(hash())));
    assert_eq!(known::hash(&maps, "other"), Installed::Unread);
    assert!(known::reading());
    // A game that loaded a package starts, and other picks are held.
    assert_eq!(run_from(&maps, MapId([9; 32])), Ok(None));
    let kit = pick_kit("fixture", None, "Builder", &maps).unwrap();
    assert_eq!(hold().as_deref(), Some("Building fixture\u{2026}"));
    let other = pick_kit("other", None, "Builder", &maps).unwrap();
    assert_eq!(hold().as_deref(), Some("Building other\u{2026}"));

    for _ in 0..3 {
        release.send(()).unwrap();
    }
    for worker in [first, kit, other] {
        worker.join().unwrap();
    }
    assert_eq!(hold(), None);
    assert_eq!(picked().unwrap().map, "other", "the builds before it left the pick alone");
    assert_eq!(known::hash(&maps, "other"), Installed::Read(Some(hash())));
}

#[test]
fn a_pick_on_a_map_not_hashed_yet_opens_on_the_builds_thread() {
    clear();
    let (dir, file) = ground_store("Basin");
    let before = known::changes();
    let maps = unread(installed());
    // The maps are held so the hash cannot be read before the pick is made.
    let held = maps.lock().unwrap();
    let worker = pick(&dir.0, "fixture", Some(7), &file, &maps).expect("a thread reads the hash");
    drop(held);
    assert!(ground_on(Some(7)), "the list says so already");
    worker.join().unwrap();
    assert!(known::changes() > before, "an open picker looks again");
    let id = picked().unwrap().id.expect("the document opened");
    assert_eq!(package().unwrap().0, id);
    sync(Some(7));
    assert_eq!(crate::lobby_start::map_variant(), Some(id));

    // One this machine cannot use is refused there too.
    clear();
    let maps = unread(Fake::default());
    let held = maps.lock().unwrap();
    let worker = pick(&dir.0, "fixture", Some(7), &file, &maps).unwrap();
    drop(held);
    worker.join().unwrap();
    assert_eq!(refusal().unwrap().code, "variant_base_missing");
}

#[test]
fn each_refusal_gives_its_sentence_and_holds_the_start() {
    let (dir, file) = store("Castle");
    // The base map of another hash, and no such map installed.
    let cases = [
        (
            Fake {
                installed: Some(Sha256::of(b"another version")),
                ..Fake::default()
            },
            "variant_base_hash",
            "Castle was made for another version of fixture.",
        ),
        (
            Fake::default(),
            "variant_base_missing",
            "Castle needs fixture, which is not installed.",
        ),
    ];
    for (fake, code, sentence) in cases {
        clear();
        assert!(pick(&dir.0, "fixture", None, &file, &library(fake)).is_none());
        let r = refusal().expect(code);
        assert_eq!((r.code, r.sentence.as_str()), (code, sentence));
        assert_eq!(hold().as_deref(), Some(sentence));
        assert_eq!(package(), None);
    }
    // A file that is not there is `variant_missing`.
    clear();
    pick(&dir.0, "fixture", None, "gone", &library(installed()));
    assert_eq!(refusal().unwrap().code, "variant_missing");
    // A build that the author's map id disagrees with is `variant_expect`.
    clear();
    let expect = Refusal::new(
        "variant_expect",
        "Castle did not build to the map its author saved.",
    );
    let worker = pick(
        &dir.0,
        "fixture",
        None,
        &file,
        &library(Fake {
            fail: Some(expect.clone()),
            ..installed()
        }),
    )
    .unwrap();
    worker.join().unwrap();
    assert_eq!(refusal(), Some(expect));
    assert!(hold().unwrap().ends_with("saved."));
    assert_eq!(package(), None);
}

#[test]
fn a_map_change_or_leaving_clears_the_pick() {
    clear();
    let (dir, file) = store("Castle");
    let maps = library(installed());
    pick(&dir.0, "fixture", Some(7), &file, &maps).unwrap().join().unwrap();
    sync(Some(7));
    assert!(picked().is_some(), "the same map keeps it");
    sync(Some(9));
    assert_eq!(picked(), None);
    assert_eq!(crate::lobby_start::map_variant(), None);
    pick(&dir.0, "fixture", Some(9), &file, &maps);
    clear();
    assert_eq!((picked(), hold(), package()), (None, None, None));
}

#[test]
fn a_pick_with_no_builder_is_refused_by_name() {
    clear();
    pick_installed(Path::new("none"), "fixture", None, "Castle");
    let r = refusal().unwrap();
    assert_eq!(r.code, "variant_build");
    assert_eq!(hold().as_deref(), Some("Castle cannot be built in this game."));
}

#[test]
fn a_members_refusal_names_whose_it_is() {
    let inner = Refusal::new("variant_base_missing", "Castle needs fixture, which is not installed.");
    let r = Refusal::member("Gamer", &inner);
    assert_eq!(r.code, "variant_member");
    assert_eq!(r.sentence, "Gamer: Castle needs fixture, which is not installed.");
}

/// The empty draft of `fixture` the kit start builds, in its session form.
fn kit_draft() -> ForgeDoc {
    let mut draft = doc("fixture");
    draft.ops.clear();
    draft.author = "Builder".into();
    draft.format = draft.required_format();
    forge_doc::session_form(&draft)
}

#[test]
fn a_forge_start_builds_the_new_map_with_the_kit_and_resolves_to_its_package() {
    clear();
    let fake = installed();
    let builds = fake.builds.clone();
    let maps = library(fake);
    let worker = pick_kit("fixture", Some(7), "Builder", &maps).expect("a build starts");
    worker.join().unwrap();

    let draft = kit_draft();
    assert!(draft.recipes.contains(&forge_doc::kit()));
    let id = MapId::forge(hash(), draft.id().unwrap());
    assert_eq!(kit_start(), Some(id));
    assert_eq!(crate::lobby_start::map_variant(), Some(id));
    let (made, dir) = package().expect("built");
    assert_eq!(made, id);
    assert!(dir.to_string_lossy().starts_with("maps/forge-"));
    assert_eq!(hold(), None);

    // The same start again builds nothing.
    assert!(pick_kit("fixture", Some(7), "Builder", &maps).is_none());
    assert_eq!(builds.load(Ordering::SeqCst), 1);
    // A variant of the store is not a kit start.
    clear();
    assert_eq!(kit_start(), None);
}

#[test]
fn a_forge_start_on_a_map_this_machine_lacks_is_refused_by_name() {
    clear();
    assert!(pick_kit("fixture", None, "Builder", &library(Fake::default())).is_none());
    assert_eq!(refusal().unwrap().code, "variant_base_missing");
    assert!(hold().unwrap().contains("fixture is not installed"));
    assert_eq!(kit_start(), None);
    assert_eq!(package(), None);
}

#[test]
fn the_lobbys_mode_keeps_the_kit_start_or_drops_it() {
    clear();
    let maps = library(installed());
    pick_kit("fixture", Some(7), "Builder", &maps)
        .unwrap()
        .join()
        .unwrap();
    let held = kit_start();
    assert!(held.is_some());
    let built = package().expect("the kit package is ready");
    // Forge mode on the same map keeps it, and asks nothing of the author.
    follow_mode(true, Some(7), Some("fixture"), || panic!("no new pick"));
    assert_eq!(kit_start(), held);
    // An installed offer opens in its own cache slot, with no disc kit.
    follow_mode(true, Some(8), None, || panic!("offer keeps its own slot"));
    assert_eq!(package(), None);
    assert_eq!(picked(), None);
    assert!(
        pick_kit("fixture", Some(7), "Builder", &maps).is_none(),
        "returning to the disc map reuses the cached kit"
    );
    assert_eq!(kit_start(), held);
    assert_eq!(package(), Some(built));
    // Leaving Forge mode drops it.
    follow_mode(false, Some(7), Some("fixture"), || panic!("no new pick"));
    assert_eq!(kit_start(), None);
    assert_eq!(picked(), None);
    // A game with no builder has no kit start: nothing is picked.
    follow_mode(true, Some(7), Some("fixture"), || "Builder".into());
    assert_eq!(picked(), None);
}

fn ground_store(title: &str) -> (Dir, String) {
    let mut d = doc(title);
    d.recipes.push(
        forge_doc::GroundRecipe {
            kit_version: 3,
            home: 0,
            probe: false,
            classes: vec![],
        }
        .to_recipe(),
    );
    d.format = d.required_format();
    let dir = Dir::new();
    let file = variants::save(&dir.0, &d, false).unwrap();
    (dir, file)
}

#[test]
fn a_pick_keeps_whether_its_document_has_ground() {
    clear();
    let (dir, file) = ground_store("Basin");
    let maps = library(installed());
    pick(&dir.0, "fixture", Some(7), &file, &maps).unwrap().join().unwrap();
    assert!(picked().unwrap().ground);
    assert!(ground_on(Some(7)));
    assert!(!ground_on(Some(8)), "another lobby map");
    let (plain, file) = store("Castle");
    pick(&plain.0, "fixture", Some(7), &file, &maps).unwrap().join().unwrap();
    assert!(!picked().unwrap().ground);
    assert!(!ground_on(Some(7)));
}

#[test]
fn clearing_the_pick_refuses_the_start_again() {
    use crate::lobby_start::KitMaps;
    use crate::map_select::{Catalogue, Map};
    clear();
    let cat = Catalogue::new([Map {
        id: 7,
        name: "Fixture".into(),
        sort: 0,
        path: r"d:\maps\fixture".into(),
        custom: false,
        community: false,
    }]);
    let (dir, file) = ground_store("Basin");
    let maps = library(installed());
    pick(&dir.0, "fixture", Some(7), &file, &maps).unwrap().join().unwrap();
    let lobby = || KitMaps::for_pick(Some(&cat), Some(7), None, ground_on(Some(7))).lobby;
    assert!(lobby(), "the pick makes the map a kit map");
    clear();
    assert!(!lobby(), "no pick, no ground");
    pick(&dir.0, "fixture", Some(7), &file, &maps);
    assert!(lobby());
    sync(Some(8));
    assert!(!lobby(), "a change of map drops the pick");
}

#[test]
fn a_pick_keeps_its_wave_set_and_a_game_keeps_the_pick_it_started_from() {
    clear();
    set_running(None);
    let set = forge_doc::waves::default_set();
    let d = doc("Basin").with_waves(Some(set.clone()));
    let dir = Dir::new();
    let file = variants::save(&dir.0, &d, false).unwrap();
    let maps = library(installed());
    pick(&dir.0, "fixture", Some(7), &file, &maps).unwrap().join().unwrap();
    assert_eq!(picked().unwrap().waves, Some(set.clone()));
    assert!(waves_on(Some(7)));
    assert!(!waves_on(Some(8)), "another lobby map");
    assert_eq!(running(), None, "nothing has started");
    begin_run();
    assert_eq!(running().unwrap().waves, Some(set.clone()));
    // The lobby moves on; the game keeps the pick it was built from.
    clear();
    assert!(!waves_on(Some(7)));
    assert_eq!(running().unwrap().waves, Some(set));
    // The next game starts from no pick.
    begin_run();
    assert_eq!(running(), None);
    // A variant without a set has none to play.
    let (plain, file) = store("Castle");
    pick(&plain.0, "fixture", Some(7), &file, &maps).unwrap().join().unwrap();
    assert_eq!(picked().unwrap().waves, None);
    assert!(!waves_on(Some(7)));
    begin_run();
    assert_eq!(running().unwrap().waves, None);
}

/// A package on disk as `forge_build` writes it: the manifest, the
/// document it was built from and a stand-in for the map. Its id.
fn write_package(dir: &Path, doc: &ForgeDoc) -> MapId {
    use content::manifest::{FORGE_FORMAT, ForgeLayer, MANIFEST_FILE, Manifest};
    let map = b"an invented materialised map";
    let mut manifest = Manifest::retail("fixture", doc.base.sha256);
    manifest.package.format = FORGE_FORMAT;
    manifest.package.name = doc.title.clone();
    manifest.forge.push(ForgeLayer {
        document: doc.id().unwrap(),
        document_file: "document.h2forge".into(),
        file: "materialised.map".into(),
        sha256: Sha256::of(map),
        game: None,
        build: content::FORGE_BUILD,
    });
    fs::write(dir.join("materialised.map"), map).unwrap();
    fs::write(dir.join("document.h2forge"), doc.canonical_json().unwrap()).unwrap();
    fs::write(dir.join(MANIFEST_FILE), manifest.to_toml()).unwrap();
    manifest.map_id()
}

/// The document a Live lobby's members are sent is the one the pick was
/// built from, which the session names: not what the file holds after
/// another save. A package that lost it sends nothing.
#[test]
fn the_lobbys_pick_is_shared_from_its_package() {
    use live_hle::map_variants::LiveMapVariant;
    let d = doc("Basin");
    let package = Dir::new();
    let id = write_package(&package.0, &d);
    // The store holds no file of that name at all.
    let mut pick = Picked {
        map: "fixture".into(),
        lobby_map: Some(7),
        file: "basin".into(),
        name: "Basin".into(),
        id: Some(id),
        prep: Prep::Ready(package.0.clone()),
        kit: false,
        ground: false,
        waves: None,
    };
    let sent = std::cell::RefCell::new(Vec::new());
    let send = |id: &str, text: &str| {
        assert_eq!(id, d.id().unwrap().to_string());
        sent.borrow_mut().push(text.to_owned());
        Ok(LiveMapVariant { id: String::new(), name: "Basin".into(), base_map: "fixture".into(), unlisted: true })
    };
    assert_eq!(crate::map_variants_live::share_with(&pick, send), Ok(()));
    assert_eq!(*sent.borrow(), [d.canonical_json().unwrap()]);
    fs::remove_file(package.0.join("document.h2forge")).unwrap();
    assert!(crate::map_variants_live::share_with(&pick, send).is_err());
    pick.prep = Prep::Building;
    assert!(crate::map_variants_live::share_with(&pick, send).is_err());
    assert_eq!(sent.borrow().len(), 1);
}

/// A replica or a film has no pick: the package it loaded names the
/// document, and the running pick is that document's, wave set and
/// ground as the host's pick had them. A package it cannot read, or none,
/// leaves no running pick (a refusal says why for the first).
#[test]
fn a_replica_runs_the_document_of_the_package_it_loaded() {
    clear();
    set_running(None);
    let set = forge_doc::waves::default_set();
    let d = doc("Basin").with_waves(Some(set.clone()));
    let package = Dir::new();
    let id = write_package(&package.0, &d);
    let fake = Fake { receipts: vec![(id, package.0.clone())], ..installed() };
    install(Box::new(fake));
    // Nothing loaded: nothing runs.
    set_loaded(None);
    assert_eq!(begin_run_replica(), Ok(()));
    assert_eq!(running(), None);
    set_loaded(Some(id));
    assert_eq!(begin_run_replica(), Ok(()));
    let ran = running().expect("the package's document is the running pick");
    assert_eq!((ran.id, ran.name.as_str(), ran.kit), (Some(id), "Basin", false));
    assert_eq!(ran.waves, Some(set));
    assert_eq!(ran.prep, Prep::Ready(package.0.clone()));
    // A package whose document is gone is refused by name, and runs nothing.
    fs::remove_file(package.0.join("document.h2forge")).unwrap();
    assert_eq!(begin_run_replica().unwrap_err().code, "variant_unreadable");
    assert_eq!(running(), None);
    // A package this machine has not: nothing runs.
    set_loaded(Some(MapId([9; 32])));
    assert_eq!(begin_run_replica(), Ok(()));
    assert_eq!(running(), None);
    set_loaded(None);
}

/// A game that starts while a build holds the maps finds its package where
/// the builds write them.
#[test]
fn a_built_package_is_found_on_disk_by_its_id() {
    let data = Dir::new();
    let maps = content::store::maps_dir(&data.0);
    let staged = maps.join("staged");
    fs::create_dir_all(&staged).unwrap();
    let id = write_package(&staged, &doc("Basin"));
    assert_eq!(known::on_disk(&data.0, &id), None);
    let dir = maps.join(format!("forge-{}", &id.to_string()[..16]));
    fs::rename(&staged, &dir).unwrap();
    assert_eq!(known::on_disk(&data.0, &id), Some(dir));
}

/// `MapGate` builds a member's variant through the installed maps: the
/// document's bytes in, the package's directory out, and a document that
/// is not one is the build's named error.
#[test]
fn a_member_builds_the_document_through_the_installed_maps() {
    let fake = installed();
    let builds = fake.builds.clone();
    install(Box::new(fake));
    let d = doc("Basin");
    let dir = build_document(d.canonical_json().unwrap().as_bytes()).unwrap();
    assert!(dir.to_string_lossy().starts_with("maps/forge-"));
    assert_eq!(builds.load(Ordering::SeqCst), 1);
    assert!(build_document(b"not a document").is_err());
    assert_eq!(builds.load(Ordering::SeqCst), 1, "an unreadable document builds nothing");
}

/// The refusal a member is shown keeps the table's name and sentence.
#[test]
fn a_members_build_is_refused_by_name() {
    install(Box::new(Fake {
        fail: Some(Refusal::new("variant_print", "Basin does not match this map (vehicles 3).")),
        ..installed()
    }));
    let refused = |doc: &ForgeDoc| build_document(doc.canonical_json().unwrap().as_bytes()).unwrap_err();
    let mut d = doc("Basin");
    let print = refused(&d);
    assert_eq!(print.code, "variant_print");
    assert_eq!(print.sentence, "Basin does not match this map (vehicles 3).");
    d.builder.forge_build += 1;
    let builder = refused(&d);
    assert_eq!(builder.code, "variant_builder");
    assert_eq!(builder.sentence, "Basin was made with another version of Forge.");
    assert_eq!(build_document(b"not a document").unwrap_err().code, "variant_unreadable");
}

/// A built variant is what its lobby's session names and what a game there
/// loads; a Forge session loads its kit start, which it does not name.
#[test]
fn a_built_pick_is_the_map_its_lobby_plays() {
    use crate::lobby_start::Mode;
    clear();
    let (dir, file) = store("Castle");
    let maps = library(installed());
    assert_eq!(playing(7), None);
    pick(&dir.0, "fixture", Some(7), &file, &maps).unwrap().join().unwrap();
    let held = picked().unwrap();
    assert_eq!(playing(7), held.id);
    assert!(held.id.is_some());
    assert_eq!(playing(8), None, "another map's lobby");
    assert!(loads(&held, Mode::Multiplayer) && loads(&held, Mode::Firefight));
    assert!(!loads(&held, Mode::Forge));
    let kit = Picked { kit: true, ..held.clone() };
    assert!(loads(&kit, Mode::Forge) && !loads(&kit, Mode::Multiplayer));
    assert!(!loads(&Picked { prep: Prep::Building, ..held }, Mode::Multiplayer));
    pick_kit("fixture", Some(7), "Editor", &maps).unwrap().join().unwrap();
    assert_eq!(playing(7), None);
    clear();
}

#[test]
fn a_queued_kit_replaces_both_fields_only_on_the_matching_base() {
    let slot = crate::map_select::Map {
        path: r"t:\$C\4d53006400000201\kit_alias".into(),
        id: 9001,
        ..Default::default()
    };
    let field = kit_options(80, br"scenarios\multi\ascension\Ascension", "ascension", &slot).unwrap();
    assert_eq!(&field[..4], &slot.id.to_le_bytes());
    assert_eq!(&field[4..4 + slot.path.len()], slot.path.as_bytes());
    assert!(field[4 + slot.path.len()..].iter().all(|b| *b == 0));
    assert!(kit_options(80, b"other", "ascension", &slot).is_none());
    assert!(kit_options(80, slot.path.as_bytes(), "ascension", &slot).is_none());
}
