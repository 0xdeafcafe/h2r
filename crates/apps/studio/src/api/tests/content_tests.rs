//! `content.*` over an invented disc folder: map headers written to a temp
//! folder, as cmd-ark's own tests write them (no real disc is read).
use super::*;

/// A map header of `version` (the `daeh` signature, little-endian) with the
/// Halo 2 build string `build` at 0x120.
fn head(version: u32, build: &str) -> Vec<u8> {
    let mut b = vec![0u8; 0x800];
    b[0..4].copy_from_slice(b"daeh");
    b[4..8].copy_from_slice(&version.to_le_bytes());
    b[0x120..0x120 + build.len()].copy_from_slice(build.as_bytes());
    b
}

/// An invented disc folder: a folder of two Custom Edition maps, a folder
/// of one Halo 2 Vista map, and a `.map` that is no map.
pub(super) fn folder(dir: &Path) {
    let ce = dir.join("ce");
    let vista = dir.join("vista");
    std::fs::create_dir_all(&ce).unwrap();
    std::fs::create_dir_all(&vista).unwrap();
    std::fs::write(ce.join("Alpha.map"), head(h1_map::CE_VERSION, "")).unwrap();
    std::fs::write(ce.join("beta.map"), head(h1_map::CE_VERSION, "")).unwrap();
    std::fs::write(vista.join("lockout.map"), head(8, "11081.07.04.30.0934.main")).unwrap();
    std::fs::write(dir.join("junk.map"), b"not a map at all").unwrap();
}

fn sources(api: &mut Api, app: &mut App, dir: &Path) -> Value {
    call(api, app, m::CONTENT_SOURCES, json!({"folder": dir.display().to_string(), "wait": true}))
}

#[test]
fn content_sources_names_each_source_by_its_contents() {
    let t = Temp::new("content-sources");
    let dir = t.path("disc");
    folder(&dir);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let r = sources(&mut api, &mut app, &dir);
    assert_eq!(r["scanning"], false, "{r}");
    assert_eq!(r["folder"], dir.display().to_string());
    let rows = r["sources"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{r}");
    let ce = rows.iter().find(|s| s["kind"] == "ce").expect("the Custom Edition folder");
    assert_eq!(ce["game"], "Halo 1");
    assert_eq!(ce["maps"], json!(["alpha", "beta"]));
    assert_eq!(ce["opens"], true);
    // Maps for Windows convert without the Halo 1 disc.
    assert_eq!(ce["state"], "new");
    assert_eq!(ce["id"], format!("ce:{}", dir.join("ce").display()));
    let vista = rows.iter().find(|s| s["kind"] == "halo2-vista").expect("the Vista folder");
    assert_eq!(vista["game"], "Halo 2");
    // Vista installs (the halo2-vista converter), but its probe cannot read
    // this invented header; ick does not open its maps itself.
    assert_eq!(vista["state"], "probe_failed");
    assert_eq!(vista["opens"], false);
    let why = vista["why_not"].as_str().unwrap();
    assert!(why.contains("Vista") && why.contains("Install converts"), "{why}");
    let unknown = r["unknown"].as_array().unwrap();
    assert_eq!(unknown.len(), 1, "{r}");
    assert!(unknown[0]["reason"].as_str().unwrap().contains("not a map"));
    // Another folder replaces the look.
    let empty = t.path("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let r = sources(&mut api, &mut app, &empty);
    assert_eq!(r["sources"], json!([]));
    assert_eq!(r["folder"], empty.display().to_string());
}

#[test]
fn content_install_refuses_what_it_cannot_install() {
    let t = Temp::new("content-install");
    let dir = t.path("disc");
    folder(&dir);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    // Nothing read yet: no folder named.
    assert_eq!(code_of(api.call(&mut app, m::CONTENT_INSTALL, json!({"source": "ce"}))), code::REFUSED);
    sources(&mut api, &mut app, &dir);
    for source in ["halo3", "nope", "ce:/not/there"] {
        assert_eq!(
            code_of(api.call(&mut app, m::CONTENT_INSTALL, json!({"source": source}))),
            code::REFUSED,
            "{source}"
        );
    }
    // A kind the folder does not hold says so.
    let e = api.call(&mut app, m::CONTENT_INSTALL, json!({"source": "halo3"})).unwrap_err();
    assert!(e.message.contains("holds no"), "{e}");
    // The install job's form is in the catalogue the console shows.
    let forms = call(&mut api, &mut app, m::JOB_LIST, json!({}));
    assert!(forms["catalog"].as_array().unwrap().iter().any(|f| f["key"] == "install-content"));
}

#[test]
fn a_kind_names_its_source_when_the_folder_holds_one() {
    let t = Temp::new("content-kind");
    let dir = t.path("disc");
    folder(&dir);
    // A second Custom Edition folder: `ce` is no longer one source.
    let more = dir.join("ce2");
    std::fs::create_dir_all(&more).unwrap();
    std::fs::write(more.join("gamma.map"), head(h1_map::CE_VERSION, "")).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.set_content_folder(dir.clone());
    assert!(app.content_wait(std::time::Duration::from_secs(10)));
    let e = app.content_source("ce").unwrap_err();
    assert!(e.contains("more than one"), "{e}");
    let id = format!("ce:{}", more.display());
    assert_eq!(app.content_source(&id).unwrap().maps, vec!["gamma".to_owned()]);
}

/// `doc.open {"level"}` names a tag store level of Halo 1 or Halo 3 by its
/// game: a folder with neither game's source refuses both, naming the game,
/// and any other game is no level at all.
#[test]
fn doc_open_level_names_halo1_and_halo3_and_nothing_else() {
    let t = Temp::new("content-open-level");
    let dir = t.path("disc");
    std::fs::create_dir_all(dir.join("vista")).unwrap();
    std::fs::write(dir.join("vista/lockout.map"), head(8, "11081.07.04.30.0934.main")).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    sources(&mut api, &mut app, &dir);
    for (level, game) in [("halo1:a10", "halo1"), ("halo3:guardian", "halo3")] {
        let e = api.call(&mut app, m::DOC_OPEN, json!({"level": level})).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{level}: {}", e.message);
        assert!(e.message.contains(&format!("no {game} source")), "{}", e.message);
    }
    let e = api.call(&mut app, m::DOC_OPEN, json!({"level": "halo2:lockout"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{}", e.message);
}

/// Every material of three imported Halo 3 levels is drawn with its own light,
/// pictures and water, and the water is listed. `H2_DATA` names a data folder
/// they were imported to, where opening one writes the level it makes, and
/// `H2_DISC` a Halo 2 disc with the Halo 3 one beside it.
#[test]
#[ignore = "needs a GPU, the discs (H2_DISC) and Halo 3 levels imported to H2_DATA"]
fn an_imported_halo_3_level_leaves_nothing_undrawn() {
    use ::level_view::{imported::Imported, scene::files};
    let named = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let (data, disc) = (named("H2_DATA"), named("H2_DISC"));
    let ctx = gfx::GfxContext::headless().expect("a GPU adapter");
    let mut api = Api::new();
    let mut lacks = Vec::new();
    for level in ["zanzibar", "guardian", "010_jungle"] {
        let mut app = App::new();
        app.set_data_root(data.clone());
        app.session.build_scenes = false;
        call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": disc}));
        sources(&mut api, &mut app, disc.parent().expect("the folder of the discs"));
        call(&mut api, &mut app, m::DOC_OPEN, json!({"level": format!("halo3:{level}"), "discard": true}));
        let source = app.session.source().expect("it is open").clone();
        let imported = Imported::of(&ctx, files(&source).unwrap(), Some(&data), &|| Ok(())).unwrap();
        assert!(!imported.draws().is_empty(), "{level} has no material of Halo 3's");
        lacks.extend(imported.gaps().into_iter().map(|gap| format!("{level}: {gap}")));
        let water = call(&mut api, &mut app, m::WATER_LIST, json!({}));
        assert!(app.water.listed(), "{level}: {:?}", app.water.short());
        println!("{level}: {} BSPs, {} waters", imported.draws().len(), water["built_in"].as_array().unwrap().len());
        assert!(level != "zanzibar" || !app.water.built_in.is_empty(), "Last Resort has a sea");
    }
    assert!(lacks.is_empty(), "{lacks:#?}");
}

#[test]
fn content_list_splits_the_library_into_sections() {
    let t = Temp::new("content-list");
    let dir = t.path("disc");
    folder(&dir);
    let data = t.path("data");
    crate::app::content_library_tests::write_packages(&data);
    let mut app = App::new();
    app.set_data_root(data);
    let mut api = Api::new();
    sources(&mut api, &mut app, &dir);
    let r = call(&mut api, &mut app, m::CONTENT_LIST, json!({}));
    let count = |r: &Value, section: &str| {
        r["sections"].as_array().unwrap().iter().find(|s| s["section"] == section).unwrap()["count"]
            .as_u64()
            .unwrap()
    };
    // My: the package ick made. Official: two Custom Edition maps, the
    // Vista map and the converted Halo 1 map. Downloaded: the other package.
    assert_eq!((count(&r, "my"), count(&r, "official"), count(&r, "downloaded")), (1, 4, 1), "{r}");
    let official = call(&mut api, &mut app, m::CONTENT_LIST, json!({"section": "official"}));
    let rows = official["items"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "{official}");
    let alpha = rows.iter().find(|i| i["title"] == "Alpha").expect("the Custom Edition map");
    assert_eq!(alpha["game"], "Halo 1");
    assert_eq!(alpha["source"], "Custom Edition");
    assert_eq!(alpha["opens"], true);
    let vista = rows.iter().find(|i| i["title"] == "lockout").expect("the Vista map");
    assert_eq!(vista["opens"], false);
    assert!(vista["why_not"].as_str().unwrap().contains("Vista"));
    // One search filters every section's count.
    let found = call(&mut api, &mut app, m::CONTENT_LIST, json!({"query": "their"}));
    assert_eq!((count(&found, "my"), count(&found, "official"), count(&found, "downloaded")), (0, 0, 1), "{found}");
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    // A section that is not one is refused.
    let bad = api.call(&mut app, m::CONTENT_LIST, json!({"section": "mine"})).unwrap_err();
    assert_eq!(bad.code, code::INVALID_PARAMS, "{}", bad.message);
}
