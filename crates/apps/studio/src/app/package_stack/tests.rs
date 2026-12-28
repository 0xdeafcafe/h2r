//! The package stack over the patch store's invented tree: `lockout` and
//! `midship` (multiplayer) hold the `jpt!` tag at 8.0, `05a` and `05b`
//! (campaign) at 6.0, `01a` lacks it. Two data roots stand for two people.
use ::workspace::patches::Patch;
use content::package::Maps;
use serde_json::json;

use super::*;
use crate::app::graph::tests::Temp;
use crate::app::package_doc;
use crate::app::patch_store::tests::{FIELD, TAG, guarded, names, tree};

/// An app over its own data root and tree, with package `br` holding one
/// guarded patch (8.0 to 10.0) over `maps`.
fn person(t: &Temp, root: &str, maps: Maps) -> App {
    let mut app = App::new();
    app.set_data_root(t.path(root));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    let data = app.data_root();
    package_doc::new(&data, "br", "BR").unwrap();
    app.patches_edit("br", |l| {
        l.push(guarded("p-0001", maps));
        Ok(())
    })
    .unwrap();
    app
}

fn off(app: &App) -> Vec<String> {
    let text = std::fs::read_to_string(app.data_root().join("packages/set.toml")).unwrap_or_default();
    content::package::SetFile::from_toml(&text).unwrap().off
}

#[test]
fn a_toggle_writes_the_set_and_names_the_maps_and_the_effects() {
    let t = Temp::new("stack-toggle");
    let mut app = person(&t, "a", names(&["lockout", "midship"]));
    app.map_reloaded();

    let r = app.stack_toggle("br", false).unwrap();
    assert_eq!(off(&app), ["br"]);
    assert_eq!(r["on"], false);
    assert_eq!(r["effect"]["live"], 1);
    assert_eq!(r["effect"]["reload"], 0);
    assert_eq!(r["effect"]["maps"], json!(["lockout", "midship"]));
    // The game has the old values until the map is reloaded.
    assert_eq!(app.waiting_count(), 1);
    let row = app.package_stack().into_iter().find(|r| r.id == "br").unwrap();
    assert!(!row.on);
    assert_eq!((row.patches_on, row.patches_total), (1, 1));

    app.map_reloaded();
    assert_eq!(app.waiting_count(), 0);
    let r = app.stack_toggle("br", true).unwrap();
    assert!(off(&app).is_empty());
    assert_eq!(r["effect"]["maps"], json!(["lockout", "midship"]));
    assert!(app.package_stack().into_iter().find(|r| r.id == "br").unwrap().on);
}

#[test]
fn an_always_on_package_and_an_unknown_one_refuse_the_toggle() {
    let t = Temp::new("stack-refuse");
    let mut app = person(&t, "a", Maps::default());
    assert!(app.stack_toggle("core", false).is_err());
    assert!(app.stack_toggle("no-such", true).is_err());
    assert!(off(&app).is_empty());
}

#[test]
fn a_patch_toggle_and_a_reload_write_wait_on_a_reload_and_a_live_write_does_not() {
    let t = Temp::new("stack-waiting");
    let mut app = person(&t, "a", Maps::default());
    // The write above was a live `set`: nothing waits.
    assert_eq!(app.waiting_count(), 0);
    app.patches_edit("br", |l| ::workspace::patches::toggle(l, "p-0001", false).map(|_| ())).unwrap();
    assert_eq!(app.waiting_count(), 1);
    app.map_reloaded();
    // A change of maps is live too.
    app.patches_edit("br", |l| ::workspace::patches::rescope(l, "p-0001", names(&["lockout"]))).unwrap();
    assert_eq!(app.waiting_count(), 0);
}

#[test]
fn moving_a_package_writes_the_order() {
    let t = Temp::new("stack-order");
    let mut app = person(&t, "a", Maps::default());
    package_doc::new(&app.data_root(), "second", "Second").unwrap();
    app.packages_changed();
    let ids = |app: &mut App| -> Vec<String> {
        app.package_stack().into_iter().map(|r| r.id).collect()
    };
    let before = ids(&mut app);
    let at = before.iter().position(|i| i == "second").unwrap();
    assert!(at > 0);
    let r = app.stack_move("second", -1).unwrap();
    assert!(r["order"].as_array().unwrap().iter().any(|i| i == "second"));
    let after = ids(&mut app);
    assert_eq!(after.iter().position(|i| i == "second").unwrap(), at - 1, "{before:?} {after:?}");
    assert!(app.stack_move("no-such", 1).is_err());
}

#[test]
fn the_later_package_wins_a_field_and_the_loser_is_named() {
    let a = guarded("p-0001", Maps::default());
    let mut b = guarded("p-0007", names(&["lockout"]));
    b.set[0] = ::workspace::SetLine::from_json(FIELD, &json!(12.0)).unwrap();
    let stack = vec![("first".to_owned(), vec![a]), ("second".to_owned(), vec![b.clone()])];
    let o = overrides(&stack);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].path, FIELD);
    assert_eq!(o[0].tag, TAG);
    assert_eq!(o[0].winner, ("second".to_owned(), "p-0007".to_owned()));
    assert_eq!(o[0].loser, ("first".to_owned(), "p-0001".to_owned()));
    // Off, or other maps of a class apart: no override.
    b.on = false;
    assert!(overrides(&[stack[0].clone(), ("second".into(), vec![b])]).is_empty());
    let mp = Patch { maps: Maps::Scope(content::package::MapScope::Multiplayer), ..guarded("p-0001", Maps::default()) };
    let cp = Patch { maps: Maps::Scope(content::package::MapScope::Campaign), ..guarded("p-0002", Maps::default()) };
    assert!(overrides(&[("a".into(), vec![mp]), ("b".into(), vec![cp])]).is_empty());
}

/// The archive's files with the manifest changed by `f`.
fn with_manifest(
    archive: &[u8],
    f: impl FnOnce(&mut content::package::Manifest),
) -> Vec<u8> {
    use ::workspace::h2pkg;
    let mut files = h2pkg::unpack(archive).unwrap();
    let text = String::from_utf8(files["package.toml"].clone()).unwrap();
    let mut manifest = content::package::Manifest::from_toml(&text).unwrap();
    f(&mut manifest);
    files.insert("package.toml".into(), manifest.to_toml().into_bytes());
    h2pkg::pack(&files).unwrap()
}

#[test]
fn a_package_round_trips_between_two_data_roots_off_until_ticked() {
    let t = Temp::new("stack-round");
    let mut sender = person(&t, "sender", names(&["lockout", "midship"]));
    let file = t.path("out/br.h2pkg");
    let written = sender.export_h2pkg("br", Some(&file)).unwrap();
    assert_eq!(written, file);
    let size = std::fs::metadata(&file).unwrap().len();
    assert!(size < 16 * 1024, "a few KB of text: {size}");

    // The receiver has the same tree and no `br`.
    let mut taker = App::new();
    taker.set_data_root(t.path("taker"));
    tree(&taker.tags_root());
    taker.start_index();
    taker.wait_index();
    let view = taker.import_read(&file).unwrap();
    assert_eq!(view["package"]["id"], "br");
    assert_eq!(view["summary"], "1 patch, 2 maps, every guard holds");
    assert_eq!(view["skipped"], json!([]));
    assert_eq!(view["replaces"], false);
    // Reading writes nothing.
    assert!(!taker.data_root().join("packages/br").exists());

    let done = taker.import_apply(false).unwrap();
    assert_eq!(done["on"], false);
    assert!(taker.import_apply(false).is_err(), "the archive is spent");
    assert_eq!(off(&taker), ["br"]);
    let got = taker.patches_read("br").unwrap();
    let sent = sender.patches_read("br").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(serde_json::to_value(&got[0]).unwrap(), serde_json::to_value(&sent[0]).unwrap());
    // Its files are the sender's.
    let a = ::workspace::Loaded::from_dir(&sender.data_root().join("packages/br")).unwrap();
    let b = ::workspace::Loaded::from_dir(&taker.data_root().join("packages/br")).unwrap();
    assert_eq!(a.package.lock, b.package.lock);
    assert_eq!(a.files, b.files);
    // Ticked, it is a package of the stack with its patch.
    taker.stack_toggle("br", true).unwrap();
    let row = taker.package_stack().into_iter().find(|r| r.id == "br").unwrap();
    assert!(row.on);
    assert_eq!(row.patches_total, 1);
    let receipt = taker.patch_receipt("br").unwrap();
    assert_eq!(receipt.maps["lockout"].applies, ["p-0001"]);
}

#[test]
fn a_guard_that_fails_on_the_receivers_maps_is_skipped_and_said_before_it_is_on() {
    let t = Temp::new("stack-guard");
    let mut sender = person(&t, "sender", Maps::default());
    let file = t.path("br.h2pkg");
    sender.export_h2pkg("br", Some(&file)).unwrap();
    let mut taker = App::new();
    taker.set_data_root(t.path("taker"));
    tree(&taker.tags_root());
    taker.start_index();
    taker.wait_index();
    let view = taker.import_read(&file).unwrap();
    // `all`: 05a and 05b hold 6.0, the patch was made over 8.0.
    assert_eq!(view["maps_applied"], 2);
    let skipped = view["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 2, "{view}");
    assert_eq!(skipped[0]["map"], "05a");
    assert!(skipped[0]["why"].as_str().unwrap().starts_with("was 6"));
    assert!(view["summary"].as_str().unwrap().contains("skipped 05a, 05b"));
}

#[test]
fn the_preflight_refuses_what_a_package_may_not_be() {
    use ::workspace::h2pkg;
    let t = Temp::new("stack-refusals");
    let mut sender = person(&t, "sender", Maps::default());
    let file = t.path("br.h2pkg");
    sender.export_h2pkg("br", Some(&file)).unwrap();
    let good = std::fs::read(&file).unwrap();
    let mut taker = App::new();
    taker.set_data_root(t.path("taker"));
    tree(&taker.tags_root());

    // Not an archive.
    assert!(taker.import_bytes("x".into(), b"PK\x03\x04").is_err());
    // A changed byte.
    let mut bad = good.clone();
    let n = bad.len();
    bad[n - 3] ^= 0xff;
    assert!(taker.import_bytes("x".into(), &bad).is_err());
    // A path out of the package, and a cache map.
    let mut files = h2pkg::unpack(&good).unwrap();
    files.insert("../escape.txt".into(), vec![1]);
    assert!(h2pkg::pack(&files).is_err());
    files.remove("../escape.txt");
    // A lock for other bytes: a file changed and the archive's own hash made
    // to match, so only the package's lock says it is not what was locked.
    let mut files = h2pkg::unpack(&good).unwrap();
    let derived = files.keys().find(|k| k.starts_with("patches/")).unwrap().clone();
    files.get_mut(&derived).unwrap().extend(b"# changed\n");
    let e = taker.import_bytes("x".into(), &h2pkg::pack(&files).unwrap()).unwrap_err();
    assert!(e.contains("lock"), "{e}");
    // No manifest.
    let mut files = h2pkg::unpack(&good).unwrap();
    files.remove("package.toml");
    assert!(taker.import_bytes("x".into(), &h2pkg::pack(&files).unwrap()).is_err());
    // A patch list that does not read.
    let mut files = h2pkg::unpack(&good).unwrap();
    files.insert("patches.yaml".into(), b"- id: Not Plain\n".to_vec());
    assert!(taker.import_bytes("x".into(), &h2pkg::pack(&files).unwrap()).is_err());
    // Nothing of the above wrote a package.
    assert!(!taker.data_root().join("packages/br").exists());
    assert!(taker.patch_state.import.is_none());

    // An id that is here: refused unless it replaces.
    taker.import_bytes("x".into(), &good).unwrap();
    taker.import_apply(false).unwrap();
    let view = taker.import_bytes("x".into(), &good).unwrap();
    assert_eq!(view["replaces"], true);
    assert!(taker.import_apply(false).unwrap_err().contains("already here"));
    taker.import_apply(true).unwrap();
    assert_eq!(off(&taker), ["br"]);

    // A built-in id is never replaced.
    let core = with_manifest(&good, |m| m.package.id = "core".into());
    let e = taker.import_bytes("x".into(), &core).unwrap_err();
    assert!(e.contains("built-in"), "{e}");
}

#[test]
fn a_package_that_an_archive_replaced_comes_back_from_the_history() {
    use crate::app::past::{Ask, Stands};
    let t = Temp::new("stack-replaced");
    let mut sender = person(&t, "sender", names(&["lockout", "midship"]));
    let file = t.path("br.h2pkg");
    sender.export_h2pkg("br", Some(&file)).unwrap();
    let mut app = person(&t, "taker", names(&["lockout"]));
    let dir = app.data_root().join("packages/br");
    std::fs::write(dir.join("notes.txt"), "mine").unwrap();
    let maps = |app: &App| app.patches_read("br").unwrap()[0].maps.clone();
    let mine = maps(&app);

    app.import_read(&file).unwrap();
    app.import_apply(true).unwrap();
    assert_eq!(maps(&app), names(&["lockout", "midship"]));
    assert!(!dir.join("notes.txt").exists());
    assert_eq!(app.change_list("br").unwrap().len(), 2, "its history goes on");

    app.past_follow();
    let book = app.past.book.clone().unwrap();
    let words: Vec<&str> = book.entries().iter().map(|e| e.words.as_str()).collect();
    assert_eq!(words[..2], ["BR was replaced by the one from a file", "Before BR was replaced"]);
    assert_eq!(book.entries()[1].stands, Stands::Point { by_itself: true });
    app.run_past(Ask::Undo { key: book.entries()[0].key.clone(), thing: None });
    assert_eq!(maps(&app), mine);
    assert_eq!(std::fs::read_to_string(dir.join("notes.txt")).unwrap(), "mine");
}

#[test]
fn what_an_archive_requires_and_is_missing_is_listed() {
    let t = Temp::new("stack-requires");
    let mut sender = person(&t, "sender", Maps::default());
    let file = t.path("br.h2pkg");
    sender.export_h2pkg("br", Some(&file)).unwrap();
    let wants = with_manifest(&std::fs::read(&file).unwrap(), |m| {
        m.package.requires = vec!["not-here".into()];
    });
    let mut taker = App::new();
    taker.set_data_root(t.path("taker"));
    tree(&taker.tags_root());
    let view = taker.import_bytes(file, &wants).unwrap();
    assert_eq!(view["requires_missing"], json!(["not-here"]));
}

#[test]
fn what_is_built_from_the_disc_is_not_exported() {
    use content::disc_mark;
    let t = Temp::new("stack-disc");
    let mut app = person(&t, "a", names(&["lockout"]));
    let dir = app.data_root().join("packages/br");
    let manifest = dir.join(content::package::MANIFEST_FILE);
    let plain = std::fs::read_to_string(&manifest).unwrap();
    let (file, folder) = (t.path("br.h2pkg"), t.path("folder"));
    let refused = |app: &mut App| {
        let why = app.export_h2pkg("br", Some(&file)).unwrap_err();
        assert!(why.contains("built from your own disc"), "{why}");
        let (data, store) = (app.data_root(), app.data_root().join("store"));
        assert!(package_doc::export(&data, &store, "br", &folder).is_err());
        assert!(!file.exists() && !folder.exists());
    };

    // The package says so.
    let mut marked = content::package::Manifest::from_toml(&plain).unwrap();
    marked.package.built_from_disc = true;
    std::fs::write(&manifest, marked.to_toml()).unwrap();
    refused(&mut app);

    // A marked file put into a package that says nothing.
    std::fs::write(&manifest, &plain).unwrap();
    let (loaded, _) = package_doc::loaded_local(&app.data_root(), "br").unwrap();
    let (name, bytes) = loaded.files.first_key_value().expect("the package's patch");
    std::fs::write(dir.join(name), [&bytes[..], &disc_mark::MARK].concat()).unwrap();
    refused(&mut app);

    std::fs::write(dir.join(name), bytes).unwrap();
    app.export_h2pkg("br", Some(&file)).unwrap();
    assert!(file.is_file());
}
