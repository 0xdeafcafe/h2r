//! What keeps a package on this Mac, in words, and a share over the fake
//! Live, which runs the server's own check over what arrives.

use std::sync::atomic::Ordering;

use super::*;
use crate::app::live_account::tests as live;
use crate::play::testing::Temp;

const EDITS: &str = "- tag: 'weap:objects\\weapons\\rifle'\n  set:\n    - {path: weapon_power_on_time, value: 1}\n";

/// Package `mine` under `data`, with `head` in its `[package]` table and
/// `items` after it.
pub(crate) fn package(data: &Path, head: &str, items: &str) {
    let dir = data.join("packages/mine");
    std::fs::create_dir_all(dir.join("edits")).unwrap();
    std::fs::write(dir.join("edits/kit.yaml"), EDITS).unwrap();
    std::fs::write(dir.join("package.toml"), format!("[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\n{head}\n{items}"))
        .unwrap();
}

pub(crate) const EDIT_ITEM: &str = "[[item]]\nkind = \"edits\"\nsource = \"edits/kit.yaml\"\n";

fn look(t: &Temp, who: bool) -> (Check, Option<Publish>) {
    check(&t.0, &t.0.join("store"), "mine", who.then_some(("Maker", Xuid(9))), 0)
}

fn stops(c: &Check) -> Vec<&str> {
    c.stops().map(|s| s.words.as_str()).collect()
}

fn says(c: &Check, words: &str) -> bool {
    c.said.iter().any(|s| s.words.contains(words))
}

/// A picture two pixels wide.
pub(crate) fn png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn a_package_with_something_in_it_is_ready_and_says_what_it_lacks() {
    let t = Temp::new("share-ready");
    package(&t.0, "", EDIT_ITEM);
    let (c, ready) = look(&t, true);
    assert_eq!(stops(&c), [] as [&str; 0]);
    assert!(says(&c, "no picture") && says(&c, "no description") && says(&c, "who made it"), "{:?}", c.said);
    assert_eq!((c.files, c.bytes, c.form), (1, EDITS.len() as u64, Form::Files));
    let p = ready.expect("ready");
    assert_eq!(p.files, [("edits/kit.yaml".to_owned(), EDITS.as_bytes().to_vec())]);
    assert_eq!(c.package_id, Some(p.document.id().unwrap().to_string()));
}

#[test]
fn every_reason_is_said_at_once() {
    let t = Temp::new("share-empty");
    package(&t.0, "", "");
    std::fs::write(t.0.join("packages/mine/level.map"), "not a map").unwrap();
    let (c, ready) = look(&t, false);
    assert!(ready.is_none());
    let all = stops(&c);
    assert!(all.contains(&"There is nothing in it yet."), "{all:?}");
    assert!(all.iter().any(|s| s.starts_with("level.map: a cache map")), "{all:?}");
    let sign_in = c.stops().find(|s| s.fix == Some(Fix::SignIn)).expect("signed out");
    assert!(sign_in.words.starts_with("Sign in to Live first"));
    assert_eq!(c.refusal().unwrap().lines().count(), all.len());
    assert_eq!(c.json()["ready"], false);
}

#[test]
fn a_package_built_from_the_disc_stays_here() {
    let t = Temp::new("share-disc");
    package(&t.0, "built_from_disc = true", EDIT_ITEM);
    let (c, ready) = look(&t, true);
    assert!(ready.is_none());
    assert!(stops(&c)[0].starts_with("Mine is built from your own disc, so it can't be published"), "{:?}", c.said);
    assert!(says(&c, &format!("stays on {}", host_shell::words::this_computer())));

    // The package does not say so, but a file in it does.
    let t = Temp::new("share-disc-file");
    package(&t.0, "", EDIT_ITEM);
    std::fs::write(t.0.join("packages/mine/edits/kit.yaml"), disc_mark::seal(EDITS.as_bytes())).unwrap();
    let (c, ready) = look(&t, true);
    assert!(ready.is_none());
    assert!(stops(&c)[0].contains("edits/kit.yaml in Mine is built from your own disc"), "{:?}", c.said);
    let finding = &c.file_findings["edits/kit.yaml"][0];
    assert!(finding.stops && finding.fix == Some(Fix::Item(0)));
    assert_eq!(c.json()["file_findings"]["edits/kit.yaml"][0]["item"], 0);
}

#[test]
fn marked_geometry_and_its_inputs_are_reported_by_item_source() {
    let t = Temp::new("share-geometry");
    package(&t.0, "built_from_disc = true", EDIT_ITEM);
    let base = vec![0; 1_024];
    let patch = |marked| {
        let edited = if marked { disc_mark::seal(&base) } else { base.clone() };
        content::patch::diff(&base, &edited, "geometry").bytes
    };
    let sum = content_hash::Sha256::of(&base);
    let first = crate::app::package_doc::put_map_patch(&t.0, "mine", "alpha", sum, &patch(true)).unwrap();
    let second = crate::app::package_doc::put_map_patch(&t.0, "mine", "beta", sum, &patch(false)).unwrap();
    let base_file = t.0.join("packages/mine").join(&second.base);
    let text = std::fs::read_to_string(&base_file).unwrap();
    std::fs::write(&base_file, disc_mark::seal_toml(&text)).unwrap();

    let (check, ready) = look(&t, false);
    assert!(ready.is_none());
    assert!(check.stops().any(|said| said.fix == Some(Fix::SignIn)));
    assert!(check.file_findings[&first.patch].iter().any(|said| {
        said.words.contains(&first.patch) && said.fix == Some(Fix::Item(first.item))
    }));
    assert!(check.file_findings[&second.patch].iter().any(|said| {
        said.words.contains(&second.base) && said.fix == Some(Fix::Item(second.item))
    }));
    assert!(!check.file_findings.contains_key(&second.base));
    assert!(!check.file_findings.contains_key("edits/kit.yaml"));
}

#[test]
fn a_missing_source_has_its_own_finding() {
    let t = Temp::new("share-missing-source");
    package(&t.0, "", EDIT_ITEM);
    std::fs::remove_file(t.0.join("packages/mine/edits/kit.yaml")).unwrap();
    let (check, ready) = look(&t, true);
    assert!(ready.is_none());
    assert_eq!(check.file_findings["edits/kit.yaml"][0].fix, Some(Fix::Item(0)));
    assert!(check.file_findings["edits/kit.yaml"][0].words.contains("has no file"));
}

#[test]
fn marked_patch_list_blocks_both_export_preflight_and_archive() {
    let t = Temp::new("share-marked-list");
    package(&t.0, "", EDIT_ITEM);
    let list = ::workspace::patches::FILE;
    std::fs::write(t.0.join("packages/mine").join(list), disc_mark::seal_toml("[]")).unwrap();
    for store in [None, Some(t.0.as_path())] {
        let preflight = archive::exportable(&t.0, store, "mine").err().unwrap().to_string();
        let pack = archive::pack(&t.0, store, "mine").unwrap_err().to_string();
        assert_eq!(preflight, pack);
        assert!(pack.contains(list) && pack.contains("can't be exported"), "{pack}");
    }
    let (check, ready) = look(&t, true);
    assert!(ready.is_none() && says(&check, list));
    assert!(check.file_findings.is_empty());
}

#[test]
fn moving_an_item_out_of_a_disc_package_keeps_its_provenance() {
    use crate::app::changes_rows::RowKey;
    use crate::app::package_doc;

    let t = Temp::new("share-moved-disc");
    package(&t.0, "built_from_disc = true", EDIT_ITEM);
    package_doc::new(&t.0, "other", "Other").unwrap();
    let (mut app, _) = app(&t);
    let moved = app.move_rows("mine", "other", &[RowKey::Item("edits/kit.yaml".into())]).unwrap();
    assert_eq!(moved.rows, 1, "{moved:?}");
    let (loaded, _) = loaded_local(&t.0, "other").unwrap();
    assert!(loaded.package.manifest.package.built_from_disc);
    assert_eq!(loaded.files["edits/kit.yaml"], EDITS.as_bytes());
    assert!(app.share_now("other").unwrap_err().contains("built from your own disc"));
    assert!(archive::pack(&t.0, None, "other").unwrap_err().to_string().contains("built from your own disc"));
}

#[test]
fn marked_picture_cannot_go_via_update_or_forge_upload() {
    let t = Temp::new("share-marked-picture");
    package(&t.0, "", EDIT_ITEM);
    let (mut app, fake) = app(&t);
    app.share_now("mine").unwrap();
    let marked = disc_mark::seal_png(&png()).unwrap();
    let path = t.0.join("picture.png");
    std::fs::write(&path, &marked).unwrap();
    crate::app::package_doc::picture(&t.0, "mine", Some(&path)).unwrap();
    let why = app.share_words_now("mine").unwrap_err();
    assert!(why.contains("picture.png") && why.contains("built from your own disc"), "{why}");

    // A caller with a prepared payload must still pass the transfer check.
    let (loaded, _) = loaded_local(&t.0, "mine").unwrap();
    let publish = Publish {
        document: PackageDocument { manifest: loaded.package.manifest, lock: loaded.package.lock, credit: None },
        files: loaded.files.into_iter().collect(),
    };
    assert!(app.live_account.publish("mine", &publish).unwrap_err().contains("built from your own disc"));
    assert!(app.live_account.reword("mine", &publish).unwrap_err().contains("built from your own disc"));
    assert!(app.live_account.upload("{}", Some(&marked)).unwrap_err().contains("can't be uploaded"));
    assert_eq!(fake.published.load(Ordering::Relaxed), 1);
    assert!(fake.reworded.lock().unwrap().is_empty());
    assert!(fake.sent.lock().unwrap().is_empty());
}

#[test]
fn unsorted_and_the_built_in_packages_are_not_shared() {
    let t = Temp::new("share-unsorted");
    let c = check(&t.0, &t.0, "core", Some(("Maker", Xuid(9))), 0).0;
    assert!(c.refusal().unwrap().contains("built in"), "{:?}", c.said);

    let dir = t.0.join("packages").join(SCRATCH);
    std::fs::create_dir_all(dir.join("edits")).unwrap();
    std::fs::write(dir.join("edits/kit.yaml"), EDITS).unwrap();
    std::fs::write(
        dir.join("package.toml"),
        format!("[package]\nformat = 1\nid = \"{SCRATCH}\"\nname = \"Unsorted\"\n{EDIT_ITEM}"),
    )
    .unwrap();
    let c = check(&t.0, &t.0, SCRATCH, Some(("Maker", Xuid(9))), 0).0;
    assert_eq!(stops(&c), [UNSORTED_OFF]);
}

#[test]
fn unsaved_edits_and_packages_it_needs_are_worth_knowing() {
    let t = Temp::new("share-notes");
    package(&t.0, "requires = [\"core\", \"friends\"]", EDIT_ITEM);
    let (c, _) = check(&t.0, &t.0.join("store"), "mine", Some(("Maker", Xuid(9))), 2);
    assert!(says(&c, "It needs friends too"), "{:?}", c.said);
    let unsaved = c.said.iter().find(|s| s.fix == Some(Fix::Save)).expect("unsaved");
    assert_eq!((unsaved.stops, unsaved.words.as_str()), (false, "2 edits are not saved yet, and won't be in it."));
}

/// An app over `t` signed in to a fake Live.
fn app(t: &Temp) -> (App, std::sync::Arc<live::Fake>) {
    let mut app = App::new();
    app.set_data_root(t.0.clone());
    let (mut account, _, fake) = live::account();
    account.sign_in("Maker", "123456", "https://live.test").unwrap();
    app.live_account = account;
    (app, fake)
}

#[test]
fn a_share_lands_on_live_and_the_same_one_again_adds_nothing() {
    let t = Temp::new("share-live");
    package(&t.0, "", EDIT_ITEM);
    let (mut app, fake) = app(&t);
    assert_eq!(app.shared("mine").unwrap()["on_live"], "nothing");

    let first = app.share_now("mine").unwrap();
    assert!(first.created);
    let again = app.share_now("mine").unwrap();
    assert_eq!((again.created, &again.package_id), (false, &first.package_id));
    assert_eq!(fake.packages.lock().unwrap().len(), 1);
    assert_eq!(app.shared("mine").unwrap()["on_live"], "same");

    // The second share sent nothing.
    assert_eq!(fake.published.load(Ordering::Relaxed), 1);

    // A package with something else in it is another one beside it.
    std::fs::write(t.0.join("packages/mine/edits/kit.yaml"), EDITS.replace("value: 1", "value: 2")).unwrap();
    let older = app.shared("mine").unwrap();
    assert_eq!((older["on_live"].as_str(), older["count"].as_u64()), (Some("older"), Some(1)));
    assert!(app.share_now("mine").unwrap().created);
    assert_eq!(app.shared("mine").unwrap()["on_live"], "same");
}

#[test]
fn words_and_a_picture_changed_after_a_share_are_newer_here() {
    use crate::app::package_doc::picture;
    let t = Temp::new("share-words");
    let head = "description = \"Good\"\nimage = \"picture.png\"";
    let toml = t.0.join("packages/mine/package.toml");
    package(&t.0, head, EDIT_ITEM);
    let shot = t.0.join("packages/mine/picture.png");
    std::fs::write(&shot, png()).unwrap();
    let (mut app, fake) = app(&t);
    let first = app.share_now("mine").unwrap();
    let was = std::fs::read_to_string(&toml).unwrap();

    let credited = format!("{was}\n[credit]\nauthors = [\"Someone\"]\n");
    let changes = [
        ("title", was.replace("\"Mine\"", "\"Mine too\"")),
        ("description", was.replace("Good", "Better")),
        ("description", was.replace("description = \"Good\"\n", "")),
        ("picture", was.replace("image = \"picture.png\"\n", "")),
        ("credit", credited),
    ];
    for (part, text) in changes {
        std::fs::write(&toml, text).unwrap();
        let on = app.shared("mine").unwrap();
        assert_eq!((on["on_live"].as_str(), &on["newer"]), (Some("words"), &json!([part])), "{on}");
        assert_eq!(on["package_id"], json!(first.package_id), "the contents are the same");
        assert!(on["words"].as_str().unwrap().starts_with(&format!("Its {part} is newer here. ")), "{on}");
        let why = app.share_now("mine").unwrap_err();
        assert_eq!(on["words"], json!(why));
    }

    // Another picture in the same file. The same one in another file is not newer.
    std::fs::write(&toml, &was).unwrap();
    let from = t.0.join("shot.png");
    std::fs::write(&from, png()).unwrap();
    std::fs::rename(&shot, t.0.join("packages/mine/view.png")).unwrap();
    std::fs::write(&toml, was.replace("picture.png", "view.png")).unwrap();
    assert_eq!(app.shared("mine").unwrap()["on_live"], "same");
    picture(&t.0, "mine", Some(&from)).unwrap();
    assert_eq!(app.shared("mine").unwrap()["on_live"], "same");
    let mut other = png();
    other.extend_from_slice(b"more");
    std::fs::write(&from, other).unwrap();
    picture(&t.0, "mine", Some(&from)).unwrap();
    assert_eq!(app.shared("mine").unwrap()["newer"], json!(["picture"]));

    // Nothing was sent for any of it, and Live has the first words.
    assert_eq!(fake.published.load(Ordering::Relaxed), 1);
    assert!(fake.reworded.lock().unwrap().is_empty());
    assert_eq!(fake.packages.lock().unwrap()[0].description.as_deref(), Some("Good"));

    // A change to what is in it takes them along.
    std::fs::write(&toml, was.replace("Good", "Better")).unwrap();
    std::fs::write(t.0.join("packages/mine/picture.png"), png()).unwrap();
    std::fs::write(t.0.join("packages/mine/edits/kit.yaml"), EDITS.replace("value: 1", "value: 2")).unwrap();
    assert!(app.share_now("mine").unwrap().created);
    assert_eq!(app.shared("mine").unwrap()["on_live"], "same");
    assert_eq!(fake.packages.lock().unwrap()[1].description.as_deref(), Some("Better"));
}

#[test]
fn only_the_newer_words_and_picture_go_to_live() {
    use crate::app::package_doc::picture;
    let t = Temp::new("share-reword");
    package(&t.0, "description = \"Good\"", EDIT_ITEM);
    let (mut app, fake) = app(&t);
    let why = app.share_words_now("mine").unwrap_err();
    assert!(why.starts_with("Live does not have it as it is here"), "{why}");
    let first = app.share_now("mine").unwrap();
    let was = fake.documents.lock().unwrap()[0].clone();
    // Nothing is newer, so nothing goes.
    assert!(app.share_words_now("mine").unwrap().words.is_empty());
    assert!(fake.reworded.lock().unwrap().is_empty());

    let credit = format!("{EDIT_ITEM}\n[credit]\nauthors = [\"Someone\"]\n");
    package(&t.0, "description = \"Better\"", &credit);
    let sent = app.share_words_now("mine").unwrap();
    assert_eq!((sent.words, sent.package_id, sent.created), (vec![Part::Description], first.package_id, false));
    assert_eq!(*fake.reworded.lock().unwrap(), [false], "no file went with it");
    // The credit is the one it was shared with, and the page still says so.
    let on = app.shared("mine").unwrap();
    assert_eq!(on["newer"], json!(["credit"]));
    assert!(on["words"].as_str().unwrap().contains(CREDIT_STAYS), "{on}");
    assert!(app.share_words_now("mine").unwrap().words.is_empty());

    // A picture goes as its file and its name, off the page's own button.
    package(&t.0, "description = \"Better\"", EDIT_ITEM);
    let from = t.0.join("shot.png");
    std::fs::write(&from, png()).unwrap();
    picture(&t.0, "mine", Some(&from)).unwrap();
    app.share_words_start("mine");
    assert!(app.live_account.sending.as_ref().is_some_and(|s| s.words));
    assert_eq!(live::finished(&mut app.live_account).unwrap(), "Live has the new picture of Mine");
    assert_eq!(*fake.reworded.lock().unwrap(), [false, true]);
    assert_eq!(app.shared("mine").unwrap()["on_live"], "same");

    // What is in it is as it was shared, and nothing was shared again.
    let now = fake.documents.lock().unwrap()[0].clone();
    assert_eq!((now.package.id, &now.manifest.items), (was.package.id, &was.manifest.items));
    assert_eq!(now.lock.files["edits/kit.yaml"], was.lock.files["edits/kit.yaml"]);
    assert_eq!(now.manifest.package.description.as_deref(), Some("Better"));
    assert_eq!(fake.published.load(Ordering::Relaxed), 1);

    // Words over Live's limit are said here, before anything is sent.
    let long = "x".repeat(packages::MAX_DESCRIPTION + 1);
    package(&t.0, &format!("description = \"{long}\""), EDIT_ITEM);
    let why = app.share_words_now("mine").unwrap_err();
    assert_eq!(why, "The description is over 2000 characters.");
    assert!(look(&t, true).0.stops().any(|s| s.words == why && s.fix == Some(Fix::Words)));
    // Live's own refusal is told as it is.
    package(&t.0, "description = \"Best\"", EDIT_ITEM);
    *fake.refuse_with.lock().unwrap() = Some("Live refused: only its publisher changes a package's words".into());
    app.share_words_start("mine");
    assert!(live::finished(&mut app.live_account).unwrap_err().contains("only its publisher"));
    assert_eq!(fake.reworded.lock().unwrap().len(), 2);
}

#[test]
fn the_page_compares_the_words_once_they_are_read() {
    fn looked(app: &mut App) -> Option<OnLive> {
        let c = app.share_shown("mine").unwrap();
        app.live_account.look_at_packages(c.live_id());
        for _ in 0..5000 {
            app.live_account.poll();
            if let Some(on) = app.on_live(&c) {
                return Some(on);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        None
    }
    let t = Temp::new("share-look");
    package(&t.0, "", EDIT_ITEM);
    let (mut app, _) = app(&t);
    // The list is read while Live has none of it, then again after the share.
    assert_eq!(looked(&mut app), Some(OnLive::Nothing));
    app.share_now("mine").unwrap();
    assert!(matches!(looked(&mut app), Some(OnLive::Same { .. })));

    package(&t.0, "description = \"Better\"", EDIT_ITEM);
    app.package_document.revision += 1;
    let Some(OnLive::Words { newer, .. }) = looked(&mut app) else { panic!("not newer") };
    assert_eq!(newer, [Part::Description]);

    // Other contents here, then the shared ones again.
    let edits = t.0.join("packages/mine/edits/kit.yaml");
    std::fs::write(&edits, EDITS.replace("value: 1", "value: 2")).unwrap();
    app.package_document.revision += 1;
    assert!(matches!(looked(&mut app), Some(OnLive::Older { count: 1, .. })));
    package(&t.0, "", EDIT_ITEM);
    app.package_document.revision += 1;
    assert!(matches!(looked(&mut app), Some(OnLive::Same { .. })));
}

#[test]
fn several_newer_parts_are_one_sentence() {
    assert_eq!(newer_words(&[Part::Description]), "Its description is newer here. Update on Live sends only that.");
    assert_eq!(
        newer_words(&[Part::Title, Part::Description, Part::Picture]),
        "Its title, description and picture are newer here. Update on Live sends only those."
    );
    // The credit does not go that way, so it is said apart.
    let both = newer_words(&[Part::Title, Part::Credit]);
    assert!(both.starts_with("Its title is newer here. Update on Live sends only that. Its credit is newer here."), "{both}");
    assert!(newer_words(&[Part::Credit]).contains(CREDIT_STAYS) && !newer_words(&[Part::Credit]).contains(UPDATE));
    assert!(CREDIT_STAYS.chars().count() <= 90);
}

#[test]
fn a_refusal_from_live_is_kept_for_the_page() {
    let t = Temp::new("share-refused");
    package(&t.0, "", EDIT_ITEM);
    let (mut app, fake) = app(&t);
    *fake.refuse_with.lock().unwrap() = Some("Live refused: an admin took this content down".into());
    app.share_start("mine");
    assert_eq!(app.live_account.sending.as_ref().map(|s| (s.id.as_str(), s.files)), Some(("mine", 1)));
    let line = live::finished(&mut app.live_account);
    assert_eq!(line.unwrap_err(), "Live refused: an admin took this content down");
    assert!(app.live_account.sending.is_none());
    let (id, how) = app.live_account.shared.clone().expect("kept");
    assert_eq!((id.as_str(), how.is_err()), ("mine", true));

    // Nothing reaches Live when the check stops it here.
    package(&t.0, "built_from_disc = true", EDIT_ITEM);
    *fake.refuse_with.lock().unwrap() = None;
    assert!(app.share_now("mine").unwrap_err().contains("built from your own disc"));
    assert!(fake.packages.lock().unwrap().is_empty());
}

#[test]
fn a_package_takes_a_picture_and_gives_it_back() {
    use crate::app::package_doc::picture;
    let t = Temp::new("share-picture");
    package(&t.0, "", EDIT_ITEM);
    let (from, png) = (t.0.join("shot.png"), png());
    std::fs::write(&from, &png).unwrap();

    assert_eq!(picture(&t.0, "mine", Some(&from)).unwrap()["image"], "picture.png");
    assert_eq!(std::fs::read(t.0.join("packages/mine/picture.png")).unwrap(), png);
    let (c, ready) = look(&t, true);
    assert!(!says(&c, "no picture"));
    assert_eq!(ready.unwrap().files.len(), 2, "the picture goes with it");

    std::fs::write(&from, "words").unwrap();
    assert!(picture(&t.0, "mine", Some(&from)).unwrap_err().to_string().contains("not a PNG or JPEG"));
    picture(&t.0, "mine", None).unwrap();
    assert!(says(&look(&t, true).0, "no picture"));
}
