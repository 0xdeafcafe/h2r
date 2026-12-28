//! A Halo 3 level of the tag store opening in Studio through the
//! [`StoreLevels`] seam, over an invented store: the card's three states
//! (opens, not imported, importing), the level landing as a Halo 2 map,
//! and a failed build saying why in one line.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cmd_import::Kind;
use editor_core::Status;
use h1_store::key::Game;
use scenario_edit::{MapSource, fixture};
use tags::repo::StoreFile;
use tags::repo::skeleton::{Extents, Skeleton};

fn image() -> (Skeleton, Extents) {
    let bytes = fixture::fixture();
    let len = bytes.len() as u64;
    let file = content_hash::Sha256::of(&bytes).to_string();
    (
        Skeleton { len, ranges: vec![(0, len)], bytes },
        Extents { file, len, extents: vec![] },
    )
}

use super::StoreLevels;
use crate::app::content_sources::Found;
use crate::app::level_catalog::{OpenWith, What};
use crate::app::{Action, App};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2-store-levels-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A store that holds `held` and builds an invented Halo 2 map for each,
/// or fails with `fail`.
struct Invented {
    held: Vec<&'static str>,
    fail: Option<&'static str>,
}
impl StoreLevels for Invented {
    fn holds(&self, _: &Path, game: Game, stem: &str) -> bool {
        game == Game::Halo3 && self.held.contains(&stem)
    }
    fn store_file(&self, _: &Path, game: Game, stem: &str) -> Result<StoreFile, String> {
        assert_eq!((game, self.held.contains(&stem)), (Game::Halo3, true), "only a held level is built");
        match self.fail {
            Some(why) => Err(why.to_owned()),
            None => {
                let (skel, ext) = image();
                StoreFile::from_parts(&game.map_name(stem), skel, ext, PathBuf::new())
                    .map_err(|e| e.to_string())
            }
        }
    }
}

/// An app with a Halo 2 source open (a folder with its shared map), a Halo 3
/// disc in the folder whose maps are `levels`, and the invented store.
fn app(t: &Temp, store: Invented) -> App {
    for name in ["alpha", "shared"] {
        std::fs::write(t.0.join(format!("{name}.map")), fixture::fixture()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.wait_loads();
    app.set_store_levels(Arc::new(store));
    let disc = level_sources::Found {
        game: "halo3",
        slug: "halo3",
        edition: "Xbox 360",
        path: t.0.join("halo3.iso"),
        levels: ["guardian", "zanzibar"]
            .iter()
            .map(|s| level_sources::Level { stem: (*s).to_owned(), mode: level_sources::Mode::Multiplayer })
            .collect(),
    };
    app.set_content_for_test(Found::for_test(t.0.clone(), cmd_import::Scan::default(), vec![disc]));
    app
}

fn card<'a>(app: &'a App, stem: &str) -> crate::app::level_catalog::Entry<'a> {
    let c = app.level_catalog("");
    let tab = c.tabs.into_iter().find(|t| t.key == "halo3").expect("the Halo 3 tab");
    tab.groups.into_iter().flat_map(|g| g.entries).find(|e| e.stem == stem).unwrap_or_else(|| panic!("no card {stem}"))
}

#[test]
fn an_imported_level_opens_as_the_game_builds_it() {
    let t = Temp::new("opens");
    let mut app = app(&t, Invented { held: vec!["guardian"], fail: None });
    let e = card(&app, "guardian");
    assert!(!e.current);
    let What::Open(open) = e.what else { panic!("{:?}", e.what) };
    assert!(matches!(&open, OpenWith::Content { kind: Kind::Halo3Xbox, map, .. } if map == "guardian"));
    app.dispatch(open.action());
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("halo3_guardian"));
    assert!(app.session.is_open());
    // Said once, in words: editing works, Save writes a package.
    let Some(Status::Info(note)) = app.status() else { panic!("{:?}", app.status()) };
    assert!(note.starts_with("Halo 3 guardian opened from the imported store"), "{note}");
    assert!(note.contains("Save writes a new package"), "{note}");
    assert!(card(&app, "guardian").current, "the card is the open level");
    assert!(!card(&app, "zanzibar").current);
    let source = app.session.source().unwrap();
    assert!(source.is_store() && source.bytes.is_none());
    assert_eq!(source.store_name(), Some("halo3_guardian"));
    assert!(app.session.is_derived());
    assert!(app.xbox_export_off().unwrap().contains("another Halo"));
    let saved = app.session.save_package(&scenario_edit::PackageForm {
        name: "Guardian copy".into(),
        dir: "guardian-edit".into(),
        ..Default::default()
    }).unwrap();
    assert!(saved.manifest.base.derived);
    assert_eq!(std::fs::read(saved.dir.join("halo3_guardian.map")).unwrap(), fixture::fixture());
}

#[test]
fn a_level_not_imported_offers_the_import_and_opens_after_it() {
    let t = Temp::new("import");
    let mut app = app(&t, Invented { held: vec![], fail: None });
    let e = card(&app, "zanzibar");
    assert_eq!(e.line, "zanzibar.map \u{b7} import to open");
    let What::ImportOpen { id, open } = e.what else { panic!("{:?}", e.what) };
    assert_eq!(id, format!("halo3:{}", t.0.join("halo3.iso").display()));
    // Opening it without the import says so, in one line.
    app.dispatch(open.clone().action());
    assert!(matches!(app.status(), Some(Status::Error(m)) if m == "Halo 3 zanzibar is not imported yet: use its Import card"));
    // The import ends and the level opens.
    app.set_store_levels(Arc::new(Invented { held: vec!["zanzibar"], fail: None }));
    app.open_after_install(open);
    app.install_for_test(&id, Some(Ok(vec![])));
    app.poll_content();
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("halo3_zanzibar"));
}

#[test]
fn a_failed_import_says_why_and_opens_nothing() {
    let t = Temp::new("import-fails");
    let mut app = app(&t, Invented { held: vec![], fail: None });
    let What::ImportOpen { id, open } = card(&app, "zanzibar").what else { panic!() };
    app.open_after_install(open);
    app.install_for_test(&id, Some(Err("the disc is unreadable".into())));
    app.poll_content();
    assert!(matches!(app.status(), Some(Status::Error(m)) if m.contains("the disc is unreadable") && m.contains("did not open")), "{:?}", app.status());
    assert_eq!(app.loaded_map(), None);
}

#[test]
fn an_importing_source_dims_its_cards_and_says_so() {
    let t = Temp::new("importing");
    let mut app = app(&t, Invented { held: vec!["guardian"], fail: None });
    let id = format!("halo3:{}", t.0.join("halo3.iso").display());
    app.install_for_test(&id, None);
    let e = card(&app, "zanzibar");
    assert!(matches!(&e.what, What::Locked(why) if why.starts_with("Importing now")), "{:?}", e.what);
    assert_eq!(e.line, "zanzibar.map \u{b7} importing");
    assert!(e.tooltip().is_some_and(|t| t.contains("when it is done")));
    // A level the store already holds still opens.
    assert!(matches!(card(&app, "guardian").what, What::Open(_)));
}

#[test]
fn a_build_that_fails_says_what_is_wrong_in_one_line() {
    let t = Temp::new("fails");
    let why = "level halo3_guardian: the store has no manifest for Halo 2's shared map; extract Halo 2 into the store (h2 tags extract)";
    let mut app = app(&t, Invented { held: vec!["guardian"], fail: Some(why) });
    let What::Open(open) = card(&app, "guardian").what else { panic!() };
    app.dispatch(open.action());
    app.wait_loads();
    let Some(Status::Error(m)) = app.status() else { panic!("{:?}", app.status()) };
    assert_eq!(m, &format!("Halo 3 guardian: {why}"));
    assert!(!m.contains('\n'));
    assert_eq!(app.loaded_map(), None);
}

#[test]
fn only_the_extracted_disc_region_opens_from_the_archive() {
    let t = Temp::new("archive");
    let maps = t.0.join("maps");
    std::fs::create_dir(&maps).unwrap();
    let (skel, mut ext) = image();
    std::fs::write(maps.join("alpha.skel"), skel.encode().unwrap()).unwrap();
    std::fs::write(maps.join("alpha.extents"), ext.to_text()).unwrap();

    let path = t.0.join("disc.iso");
    let mut disc = vec![0; 2048];
    disc.extend_from_slice(&skel.bytes);
    std::fs::write(&path, disc).unwrap();
    let md = std::fs::metadata(&path).unwrap();
    let mtime = md.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    std::fs::write(
        t.0.join(tag_repo_build::compile::STAMPS_FILE),
        format!("alpha\t{}\t{mtime}\t2048\t{}\t{}\n", md.len(), ext.len, ext.file),
    ).unwrap();
    let open = |source| super::disc_source(&t.0, source, "alpha").unwrap();
    let source = MapSource::region(&path, Some((2048, ext.len)));
    let matched = open(source.clone());
    assert_eq!(matched.store_name(), Some("alpha"));
    assert_eq!(matched.store_hash(), Some(ext.file.as_str()));
    assert!(matched.bytes.is_none());
    assert_eq!(matched.read_base().unwrap(), skel.bytes);
    assert!(!open(MapSource::file(&path)).is_store());
    assert!(!open(MapSource::region(&path, Some((0, ext.len)))).is_store());
    assert!(!open(source.clone().with_shared(Some(t.0.clone()))).is_store());

    ext.file = "0".repeat(64);
    std::fs::write(maps.join("alpha.extents"), ext.to_text()).unwrap();
    assert_eq!(open(source.clone()), source);
}

/// The disc's own levels are read from the store too once it is extracted,
/// and they go to the original Xbox.
#[test]
fn a_level_of_the_disc_read_from_the_store_goes_to_the_original_xbox() {
    let t = Temp::new("own-from-store");
    let mut app = app(&t, Invented { held: vec![], fail: None });
    let (skel, ext) = image();
    let file = StoreFile::from_parts("alpha", skel, ext, PathBuf::new()).unwrap();
    app.session.open(MapSource::file(t.0.join("alpha.map")).with_store(file)).unwrap();
    assert!(app.session.source().unwrap().is_store());
    assert_eq!(app.xbox_export_off(), None);
}

#[test]
fn guardian_restores_from_the_store_before_following_its_scenario_link() {
    let t = Temp::new("restore-guardian");
    let fresh = || app(&t, Invented { held: vec!["guardian"], fail: None });
    let mut original = fresh();
    original.dispatch(Action::OpenStoreLevel { game: Game::Halo3, map: "guardian".into() });
    original.wait_loads();
    original.sync_bench();
    let mut snapshot = original.restore_snapshot();
    assert_eq!(snapshot["store_level"], true);
    for _ in 0..2 {
        let mut next = fresh();
        next.apply_restore(&snapshot);
        next.wait_loads();
        next.sync_bench();
        assert_eq!(next.loaded_map(), Some("halo3_guardian"), "{:?}", next.status());
        assert!(next.session.source().unwrap().is_store());
        assert!(next.scenario_key().is_some());
        assert!(!matches!(next.status(), Some(Status::Error(_))), "{:?}", next.status());
        snapshot.as_object_mut().unwrap().remove("store_level");
    }
}

#[test]
fn imports_and_documents_open_the_store_without_the_conversion_disc() {
    let t = Temp::new("store-only");
    let fresh = || {
        let mut editor = app(&t, Invented { held: vec!["guardian"], fail: None });
        editor.set_content_for_test(Found::for_test(t.0.clone(), cmd_import::Scan::default(), vec![]));
        editor
    };
    let mut app = fresh();
    let levels = content::store::tags_root(&app.data_root()).join("halo3/levels");
    std::fs::create_dir_all(&levels).unwrap();
    std::fs::write(levels.join("guardian.toml"),
        r#"stem = "guardian"
kind = "multiplayer"
source = "disc"
sandbox = "halo2"
scenario = 'scnr:halo3\levels\multi\guardian\guardian'
"#).unwrap();
    app.imports_open(Game::Halo3, "guardian").unwrap();
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("halo3_guardian"));

    // A direct Api::call has no socket pump to hold and replay a worker
    // load. Use the synchronous path on an independent, unopened session.
    let mut app = fresh();
    app.loads.background = false;
    let mut api = crate::api::Api::new();
    let opened = api.call(&mut app, studio_proto::method::DOC_OPEN, serde_json::json!({"level":"halo3:guardian"})).unwrap();
    assert_eq!(opened["name"], "halo3_guardian");
    assert_eq!(app.session.source().unwrap().store_name(), Some("halo3_guardian"));
}
