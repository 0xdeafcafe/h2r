//! A map with something built from the disc in it, on each way out of
//! Studio, beside the same map without it.
use std::path::Path;

use scenario_edit::fixture;
use structure_import::level::ExportOptions;

use super::*;
use crate::app::Action;
use crate::app::extract::{Item, Kind};
use crate::app::structure::StructureError;
use crate::app::tag_bundle;
use crate::app::tag_tests;
use crate::play::testing::Temp;

/// The invented map with the mark after its last tag.
pub(crate) fn marked_map() -> Vec<u8> {
    let mut map = fixture::fixture();
    let end = map.len();
    map[end - disc_mark::MARK.len()..].copy_from_slice(&disc_mark::MARK);
    map
}

/// An app with `alpha`, which holds the mark, or `beta`, which does not,
/// open from one folder.
fn open(t: &Temp, name: &str) -> App {
    std::fs::write(t.0.join("alpha.map"), marked_map()).unwrap();
    std::fs::write(t.0.join("beta.map"), fixture::fixture()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap(name.into()));
    assert_eq!(app.loaded_map(), Some(name));
    app
}

fn says_why(app: &App) -> bool {
    app.status()
        .is_some_and(|s| s.text().contains("built from your own disc"))
}

#[test]
fn the_structure_library_stays_local_on_export_and_share() {
    use crate::app::{package_doc, package_share};
    use live_proto::Xuid;
    use structure_pack::pack::{FOLDER, INDEX, PACKAGE};

    // Use the pack writer so a change to its manifest or index is caught here too.
    let t = Temp::new("mark-library");
    let dir = t.0.join(FOLDER);
    std::fs::create_dir_all(&dir).unwrap();
    level_read::pack::finish(&dir, &structure_pack::Index::default()).unwrap();
    let (loaded, _) = package_doc::loaded_local(&t.0, PACKAGE).unwrap();
    assert!(loaded.package.manifest.package.built_from_disc);
    assert!(disc_mark::holds(&std::fs::read(dir.join(INDEX)).unwrap()));

    let mut app = App::new();
    app.set_data_root(t.0.clone());
    let file = t.0.join("library.h2pkg");
    let why = app.export_h2pkg(PACKAGE, Some(&file)).unwrap_err();
    assert!(why.contains("built from your own disc"), "{why}");
    assert!(!file.exists());

    let (check, upload) = package_share::check(&t.0, &t.0.join("store"), PACKAGE, Some(("Maker", Xuid(9))), 0);
    assert!(upload.is_none());
    let why = check.refusal().unwrap();
    assert!(why.contains("built from your own disc"), "{why}");
}

#[test]
fn a_marked_map_is_saved_with_its_mark_and_not_exported() {
    let t = Temp::new("mark-export");
    let mut app = open(&t, "alpha");
    let (own, copy) = (t.0.join("own.map"), t.0.join("copy.map"));
    app.dispatch(Action::ExportMap(copy.clone()));
    assert!(!copy.exists());
    assert!(says_why(&app));
    app.dispatch(Action::SaveMapAs(own.clone()));
    assert!(
        disc_mark::holds(&std::fs::read(&own).unwrap()),
        "the save keeps the mark"
    );

    let mut app = open(&t, "beta");
    app.dispatch(Action::ExportMap(copy.clone()));
    assert!(copy.is_file());
}

/// A model's shape that is the disc's (`GeometryChanges::from_disc`), saved in
/// a package, and before it is.
#[test]
fn a_shape_of_the_disc_marks_the_package_it_is_saved_in() {
    use crate::app::bsp_edit::geometry_map;
    use crate::app::package_doc;
    use crate::app::package_share::tests::{EDIT_ITEM, package};
    use scenario_edit::GeometryChanges;

    let t = Temp::new("mark-shape");
    std::fs::write(t.0.join("gamma.map"), fixture::fixture_at_end()).unwrap();
    let mut app = open(&t, "gamma");
    let data = app.data_root();
    package(&data, "", EDIT_ITEM);
    let source = app.session.source().unwrap().clone();
    let base = source.read_base().unwrap();
    let away = [Way::Publish, Way::Upload, Way::Export, Way::Lab, Way::CloudSave];
    let out = t.0.join("mine.h2pkg");
    for from_disc in [false, true] {
        let edited = geometry_map(&source, &GeometryChanges { from_disc, ..Default::default() }).unwrap();
        let patch = content::patch::diff(&base, &edited, "gamma").bytes;
        package_doc::put_map_patch(&data, "mine", "gamma", content_hash::Sha256::of(&base), &patch).unwrap();
        let (loaded, _) = package_doc::loaded_local(&data, "mine").unwrap();
        let check = |way| {
            let files = loaded.files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
            disc_mark::check_package(&loaded.package.manifest, files, way)
        };
        for way in away {
            assert_eq!(check(way).is_err(), from_disc, "{way:?}");
        }
        assert_eq!(check(Way::OwnDevice), Ok(()));
        let why = app.export_h2pkg("mine", Some(&out)).err().unwrap_or_default();
        assert_eq!(why.contains("built from your own disc"), from_disc, "{why}");
    }

    // The same edit, not saved yet.
    assert_eq!(app.open_map_stays(Way::Export), None);
    app.session.set_geometry_changes(GeometryChanges { from_disc: true, ..Default::default() }).unwrap();
    for way in away {
        assert!(app.open_map_stays(way).is_some_and(|why| why.contains("built from your own disc")), "{way:?}");
    }
    assert_eq!(app.open_map_stays(Way::OwnDevice), None);
}

#[test]
fn a_marked_map_exports_no_structure() {
    let t = Temp::new("mark-structure");
    let out = t.0.join("level.glb");
    let export = |name| open(&t, name).export_structure(&out, 0, &ExportOptions::default());
    match export("alpha") {
        Err(StructureError::Refused(why)) => {
            assert!(why.contains("built from your own disc"), "{why}")
        }
        other => panic!("{other:?}"),
    }
    // The invented map has no structure, which is as far as an unmarked one gets.
    assert!(!matches!(export("beta"), Err(StructureError::Refused(_))));
    assert!(!out.exists());
}

#[test]
fn a_marked_map_exports_no_tags_open_or_browsed() {
    let t = Temp::new("mark-tags");
    let out = t.0.join("tag.h2tag");
    let export = |app: &mut App| {
        app.export_tags(
            &[tag_tests::weap_id()],
            Some(out.as_path()),
            &tag_bundle::ExportOptions::default(),
        )
    };

    let mut app = open(&t, "alpha");
    let why = export(&mut app).unwrap_err();
    assert!(why.contains("built from your own disc"), "{why}");

    let mut app = open(&t, "beta");
    app.dispatch(Action::BrowseTags(Some("alpha".into())));
    assert_eq!(app.browsing(), Some("alpha"));
    let why = export(&mut app).unwrap_err();
    assert!(
        why.starts_with("alpha is built from your own disc"),
        "{why}"
    );
    assert!(!out.exists());

    app.dispatch(Action::BrowseTags(None));
    assert_eq!(app.shown_map_stays(Way::Export), None);
}

#[test]
fn extract_leaves_a_marked_maps_geometry() {
    let t = Temp::new("mark-extract");
    let item = |kind| Item {
        tag: tag_tests::weap_id(),
        id: "x:x".into(),
        name: "x".into(),
        group: "x".into(),
        kind,
    };
    let why = |app: &mut App, kind| {
        let rows = app.extract_now(
            &[item(kind)],
            Path::new("/no/such/folder"),
            &Default::default(),
        );
        rows[0].error.clone().unwrap_or_default()
    };
    let mut app = open(&t, "alpha");
    for kind in [Kind::Structure, Kind::Model] {
        assert!(why(&mut app, kind).contains("built from your own disc"));
    }
    assert!(!why(&mut app, Kind::Bitmap).contains("built from your own disc"));
    let mut app = open(&t, "beta");
    assert!(!why(&mut app, Kind::Model).contains("built from your own disc"));
}

#[test]
fn geometry_is_the_discs_unless_it_was_made_here() {
    let t = Temp::new("mark-whose");
    let item = |kind, name: &str| Item {
        tag: tag_tests::weap_id(),
        id: format!("x:{name}"),
        name: name.into(),
        group: "x".into(),
        kind,
    };
    let level = item(Kind::Structure, r"levels\test\test");
    let mut app = open(&t, "beta");
    assert!(app.is_of_the_disc(&level));
    assert!(app.is_of_the_disc(&item(Kind::Model, r"objects\test\blaster")));
    assert!(!app.is_of_the_disc(&item(Kind::Model, r"forge\blockout\box_1")));

    // A map New map made, and one built from a recipe someone shared.
    app.open_package_for_test("yard");
    let dir = app.structure_package_dir("yard").unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    assert!(app.is_of_the_disc(&level), "a package that edits the disc's map");
    std::fs::write(dir.join("report.json"), "{}").unwrap();
    assert!(!app.is_of_the_disc(&level));
    std::fs::remove_file(dir.join("report.json")).unwrap();
    let sum = content_hash::Sha256::of(b"yard");
    let mut m = content::Manifest::retail("yard", sum);
    (m.base.sha256, m.base.derived) = (None, true);
    m.patches = vec![content::manifest::Layer { file: "yard.map".into(), sha256: sum }];
    m.recipe = Some(content::manifest::Layer { file: "yard.h2recipe".into(), sha256: sum });
    std::fs::write(dir.join(content::manifest::MANIFEST_FILE), m.to_toml()).unwrap();
    assert!(!app.is_of_the_disc(&level));

    app.dispatch(Action::BrowseTags(Some("alpha".into())));
    assert!(app.is_of_the_disc(&level), "a map of the disc in front");
}

#[test]
fn only_the_players_own_machines_are_their_own() {
    let at = |s: &str| Endpoint::parse(s).unwrap();
    let consoles = ["192.0.2.1".to_owned()];
    for own in [
        "/tmp/h2.sock",
        "tcp://127.0.0.1:4720",
        "tcp://localhost:4720",
        "tcp://[::1]:4720",
        "tcp://192.0.2.1:4720",
    ] {
        assert!(!on_another_machine(&at(own), &consoles), "{own}");
    }
    for other in [
        "lab://host/player?act=1",
        "lab://host/0001",
        "tcp://192.0.2.2:4720",
        "tcp://192.0.2.11:4720",
    ] {
        assert!(on_another_machine(&at(other), &consoles), "{other}");
    }
    assert!(on_another_machine(&at("tcp://192.0.2.1:4720"), &[]));
}
