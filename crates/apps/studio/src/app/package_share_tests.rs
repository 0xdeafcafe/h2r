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
    assert!(says(&c, "stays on this Mac"));

    // The package does not say so, but a file in it does.
    let t = Temp::new("share-disc-file");
    package(&t.0, "", EDIT_ITEM);
    std::fs::write(t.0.join("packages/mine/edits/kit.yaml"), disc_mark::seal(EDITS.as_bytes())).unwrap();
    let (c, ready) = look(&t, true);
    assert!(ready.is_none());
    assert!(stops(&c)[0].contains("edits/kit.yaml in Mine is built from your own disc"), "{:?}", c.said);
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
    assert_eq!(fake.packages.lock().unwrap()[0].description.as_deref(), Some("Good"));

    // They go with a change to what is in it.
    std::fs::write(&toml, was.replace("Good", "Better")).unwrap();
    std::fs::write(t.0.join("packages/mine/picture.png"), png()).unwrap();
    std::fs::write(t.0.join("packages/mine/edits/kit.yaml"), EDITS.replace("value: 1", "value: 2")).unwrap();
    assert!(app.share_now("mine").unwrap().created);
    assert_eq!(app.shared("mine").unwrap()["on_live"], "same");
    assert_eq!(fake.packages.lock().unwrap()[1].description.as_deref(), Some("Better"));
}

#[test]
fn the_page_compares_the_words_once_they_are_read() {
    fn looked(app: &mut App) -> Option<OnLive> {
        let c = app.share_shown("mine");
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
    let start = |parts: &[Part]| kept_words(parts).split(". ").next().unwrap().to_owned();
    assert_eq!(start(&[Part::Description]), "Its description is newer here");
    assert_eq!(start(&[Part::Title, Part::Picture]), "Its title and picture are newer here");
    assert_eq!(
        start(&[Part::Title, Part::Description, Part::Credit]),
        "Its title, description and credit are newer here"
    );
    assert!(kept_words(&[Part::Title]).contains(WORDS_STAY));
    assert!(WORDS_STAY.chars().count() <= 90);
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
