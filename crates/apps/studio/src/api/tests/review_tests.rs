//! `review.*` and History's commands (docs/apps/studio/agent-api/agent-api.md,
//! "Reviews"): items added, listed, opened and given a verdict, a wait
//! parked by the socket, a generated picture queued by `image.generate`'s
//! `review`, and the list saved with the project or the workspace. The
//! pictures come from the fake source over the invented textured map
//! (floor: 4 by 4 of (200, 60, 20, 255)); no test runs a real generator.

use std::time::{Duration, Instant};

use super::*;
use crate::app::package_doc;
use crate::app::review::{FILE, ReviewAction, State};
use crate::app::{Doc, Pick, ToolKind};

/// The first of our screens and its first state.
fn first_screen() -> (String, String) {
    let tree = crate::app::UiScreens::tree();
    let (screen, states) = &tree[0];
    ((*screen).to_owned(), states.first().cloned().unwrap_or_default())
}

fn add_screen(api: &mut Api, app: &mut App, title: &str) -> u64 {
    let (screen, _) = first_screen();
    call(
        api,
        app,
        m::REVIEW_ADD,
        json!({"kind": "screen", "title": title, "note": "check the spacing", "target": {"screen": screen}}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// The invented textured map open, with the fake image source.
fn textured(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(
        &mut api,
        &mut app,
        m::SOURCE_OPEN,
        json!({"path": map.display().to_string()}),
    );
    image_gen_tests::fake(&mut app, t);
    (api, app)
}

fn floor_pixel(api: &mut Api, app: &mut App) -> String {
    let r = call(
        api,
        app,
        m::BITMAP_PIXELS,
        json!({"bitmap": "floor", "rect": {"x": 1, "y": 1, "w": 1, "h": 1}}),
    );
    r["rgba"].as_str().unwrap().to_owned()
}

/// A picture generated for the floor and queued for review: the job and
/// the item, the job finished.
fn queued(api: &mut Api, app: &mut App, extra: Value) -> (u64, u64) {
    let mut params = json!({
        "prompt": "a round blue badge",
        "references": [],
        "bitmap": "floor",
        "review": {"title": "Floor badge", "note": "Blue, as the others are"},
    });
    for (k, v) in extra.as_object().unwrap() {
        params[k] = v.clone();
    }
    let r = call(api, app, m::IMAGE_GENERATE, params);
    let job = r["id"].as_u64().unwrap();
    assert!(app.imagegen.wait(job, Duration::from_secs(20)), "image {job}");
    (job, r["review"].as_u64().expect("the item's id"))
}

#[test]
fn an_item_is_added_listed_and_read() {
    let t = Temp::new("review-add");
    let mut app = app(&t);
    let mut api = Api::new();
    let (screen, state) = first_screen();
    let added = call(
        &mut api,
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "screen", "title": " Lobby rows ", "note": "on the grid now", "target": {"screen": screen}}),
    );
    assert_eq!(added["id"], 1);
    assert_eq!(added["item"]["title"], "Lobby rows");
    assert_eq!(added["item"]["state"], "pending");
    // A screen with no state named is its first state.
    assert_eq!(added["item"]["target"], json!({"screen": screen, "state": state}));
    let tag = call(
        &mut api,
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "tag", "title": "Rifle recoil", "note": "", "target": {"tag": "weap:objects\\weapons\\rifle"}}),
    );
    assert_eq!(tag["id"], 2);
    let all = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!(all["items"].as_array().unwrap().len(), 2);
    assert_eq!(all["counts"]["pending"], 2);
    assert_eq!(all["counts"]["accepted"], 0);
    assert_eq!(all["seq"], 0);
    let none = call(&mut api, &mut app, m::REVIEW_LIST, json!({"state": "accepted"}));
    assert_eq!(none["items"], json!([]));
    let got = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": 2}));
    assert_eq!(got["kind"], "tag");
    assert_eq!(got["target"]["tag"], "weap:objects\\weapons\\rifle");
    assert_eq!(got["comment"], Value::Null);
    assert_eq!(got["image_job"], Value::Null);
    // What is refused, and how.
    for (params, why) in [
        (json!({"kind": "model", "title": "x", "note": "", "target": {"tag": "a:b"}}), "kind"),
        (json!({"kind": "screen", "title": "x", "note": "", "target": {"tag": "a:b"}}), "target"),
        (json!({"kind": "screen", "title": "x", "note": "", "target": {"screen": "no.such.screen"}}), "no screen"),
        (json!({"kind": "screen", "title": "x", "note": "", "target": {"screen": screen, "state": "no-such-state"}}), "no state"),
        (json!({"kind": "tag", "title": "x", "note": "", "target": {"tag": "no-group"}}), "group"),
        (json!({"kind": "tag", "title": "  ", "note": "", "target": {"tag": "a:b"}}), "title"),
        (json!({"kind": "tag", "title": "x", "note": "", "target": null}), "target is required"),
        (json!({"kind": "tag", "title": "x", "note": "", "target": {"tag": "a:b"}, "image_job": 1}), "image_job"),
        (json!({"kind": "image", "title": "x", "note": "", "target": null, "image_job": 9}), "no image 9"),
    ] {
        let e = api.call(&mut app, m::REVIEW_ADD, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}: {e}");
        assert!(e.message.contains(why), "{params}: {e}");
    }
    assert_eq!(code_of(api.call(&mut app, m::REVIEW_GET, json!({"id": 9}))), code::INVALID_PARAMS);
    assert_eq!(
        code_of(api.call(&mut app, m::REVIEW_LIST, json!({"state": "open"}))),
        code::INVALID_PARAMS
    );
    let after = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!(after["items"].as_array().unwrap().len(), 2, "a refused add adds nothing");
}

#[test]
fn a_verdict_is_given_once_and_asking_for_changes_needs_the_comment() {
    let t = Temp::new("review-resolve");
    let mut app = app(&t);
    let mut api = Api::new();
    let a = add_screen(&mut api, &mut app, "Lobby rows");
    let b = add_screen(&mut api, &mut app, "Lobby title");
    let no_comment = api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": a, "verdict": "changes_asked"}));
    assert_eq!(code_of(no_comment), code::INVALID_PARAMS);
    for verdict in ["pending", "approved"] {
        let r = api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": a, "verdict": verdict}));
        assert_eq!(code_of(r), code::INVALID_PARAMS, "{verdict}");
    }
    let asked = call(
        &mut api,
        &mut app,
        m::REVIEW_RESOLVE,
        json!({"id": a, "verdict": "changes_asked", "comment": " tighter rows "}),
    );
    assert_eq!(asked["state"], "changes_asked");
    assert_eq!(asked["seq"], 1);
    assert_eq!(asked["item"]["comment"], "tighter rows");
    assert_eq!(asked["item"]["seq"], 1);
    // Changes asked leaves the item open: the next verdict takes.
    let accepted = call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": a, "verdict": "accepted"}));
    assert_eq!(accepted["item"]["state"], "accepted");
    assert_eq!(accepted["item"]["comment"], "tighter rows", "the comment stays");
    assert_eq!(accepted["seq"], 2);
    // An accepted item takes no other verdict.
    let again = api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": a, "verdict": "discarded"}));
    assert_eq!(code_of(again), code::REFUSED);
    assert_eq!(
        code_of(api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": 9, "verdict": "accepted"}))),
        code::INVALID_PARAMS
    );
    // The panel's Discard is the same command as the call.
    app.dispatch(Action::Review(ReviewAction::Resolve {
        id: b,
        verdict: State::Discarded,
        comment: Some("not this one".into()),
    }));
    let list = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!(list["counts"], json!({"pending": 0, "accepted": 1, "changes_asked": 0, "discarded": 1}));
    assert_eq!(list["items"][1]["comment"], "not this one");
    assert_eq!(list["seq"], 3);
}

#[test]
fn a_call_answers_the_verdict_held_now_and_never_waits() {
    let t = Temp::new("review-wait");
    let mut app = app(&t);
    let mut api = Api::new();
    let a = add_screen(&mut api, &mut app, "Lobby rows");
    let b = add_screen(&mut api, &mut app, "Lobby title");
    let pending = call(&mut api, &mut app, m::REVIEW_WAIT, json!({"id": a, "timeout_ms": 60_000}));
    assert_eq!(pending["resolved"], false);
    assert_eq!(pending["item"], Value::Null);
    assert_eq!(api.waiting(), 0, "a direct call is not parked");
    call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": b, "verdict": "accepted"}));
    call(
        &mut api,
        &mut app,
        m::REVIEW_RESOLVE,
        json!({"id": a, "verdict": "changes_asked", "comment": "tighter"}),
    );
    let mine = call(&mut api, &mut app, m::REVIEW_WAIT, json!({"id": a, "timeout_ms": 0}));
    assert_eq!(mine["resolved"], true);
    assert_eq!(mine["item"]["state"], "changes_asked");
    assert_eq!(mine["seq"], 2);
    // Any: the earliest verdict past `after`; with none named, only one
    // given after the call.
    let first = call(&mut api, &mut app, m::REVIEW_WAIT, json!({"any": true, "after": 0, "timeout_ms": 0}));
    assert_eq!(first["item"]["id"], b);
    let second = call(&mut api, &mut app, m::REVIEW_WAIT, json!({"any": true, "after": 1, "timeout_ms": 0}));
    assert_eq!(second["item"]["id"], a);
    let later = call(&mut api, &mut app, m::REVIEW_WAIT, json!({"any": true, "timeout_ms": 0}));
    assert_eq!(later["resolved"], false);
    for params in [
        json!({"timeout_ms": 0}),
        json!({"id": a, "any": true, "timeout_ms": 0}),
        json!({"id": a, "after": 0, "timeout_ms": 0}),
        json!({"id": 9, "timeout_ms": 0}),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::REVIEW_WAIT, params.clone())),
            code::INVALID_PARAMS,
            "{params}"
        );
    }
}

/// The window's loop between frames, while `done` is not yet so.
fn pump_until(
    api: &mut Api,
    app: &mut App,
    rx: &std::sync::mpsc::Receiver<server::Incoming>,
    what: &str,
    done: &dyn Fn(&Api) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(api) {
        api.pump(app, rx);
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_socket_parks_a_wait_and_answers_it_when_the_owner_gives_the_verdict() {
    let t = Temp::new("review-park");
    let mut app = app(&t);
    let mut api = Api::new();
    api.window = true;
    let item = add_screen(&mut api, &mut app, "Lobby rows");
    let sock = t.path("w.sock");
    let (_l, rx) = server::listen(&sock).unwrap();
    let rx = &rx;
    let waiter = {
        let sock = sock.clone();
        std::thread::spawn(move || {
            let mut c = studio_proto::cli::connect(&sock).unwrap();
            c.call(m::REVIEW_WAIT, json!({"id": item, "timeout_ms": 60_000}))
                .unwrap()
        })
    };
    pump_until(&mut api, &mut app, rx, "the wait is parked", &|api| api.waiting() == 1);
    // The window is live while it waits: another connection is answered.
    let other = {
        let sock = sock.clone();
        std::thread::spawn(move || {
            let mut c = studio_proto::cli::connect(&sock).unwrap();
            c.call(m::REVIEW_LIST, json!({})).unwrap()
        })
    };
    pump_until(&mut api, &mut app, rx, "the list is answered", &|_| other.is_finished());
    assert_eq!(other.join().unwrap()["counts"]["pending"], 1);
    assert!(!waiter.is_finished(), "no verdict yet");
    // The owner's Accept in the panel.
    app.dispatch(Action::Review(ReviewAction::Resolve {
        id: item,
        verdict: State::Accepted,
        comment: None,
    }));
    pump_until(&mut api, &mut app, rx, "the wait is answered", &|_| waiter.is_finished());
    let answer = waiter.join().unwrap();
    assert_eq!(answer["resolved"], true);
    assert_eq!(answer["item"]["state"], "accepted");
    assert_eq!(api.waiting(), 0);
    // A wait whose time passes answers unresolved; a bad one is not parked.
    let timed = {
        let sock = sock.clone();
        std::thread::spawn(move || {
            let mut c = studio_proto::cli::connect(&sock).unwrap();
            let none = c
                .call(m::REVIEW_WAIT, json!({"any": true, "timeout_ms": 40}))
                .unwrap();
            let bad = c.call(m::REVIEW_WAIT, json!({"id": 9, "timeout_ms": 40}));
            (none, bad.is_err())
        })
    };
    pump_until(&mut api, &mut app, rx, "the timed wait is answered", &|_| timed.is_finished());
    let (none, refused) = timed.join().unwrap();
    assert_eq!(none["resolved"], false);
    assert!(none["waited_ms"].as_u64().unwrap() >= 40, "{none}");
    assert!(refused, "an unknown item is an error at once");
    assert_eq!(api.waiting(), 0);
}

#[test]
fn opening_an_item_selects_it_and_shows_its_target() {
    let t = Temp::new("review-open");
    let (mut api, mut app) = textured(&t);
    let screen_item = add_screen(&mut api, &mut app, "Lobby rows");
    let opened = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": screen_item, "open": true}));
    assert_eq!(opened["opened"], true);
    let (screen, state) = first_screen();
    assert_eq!(app.tool, ToolKind::UiScreens);
    assert_eq!(app.ui_screens.pick, Some(Pick::Native { screen, state }));
    assert_eq!(app.past.page.picked, Some(format!("review:{screen_item}")));
    assert_eq!(app.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::History));
    // The screen is drawn there, the picture ui.render writes.
    assert!(app.ui_screens.shot().is_some());
    // An image item: its bitmap's image in the Textures tool.
    let picture = call(
        &mut api,
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "image", "title": "Floor", "note": "painted by hand", "target": {"bitmap": "floor"}}),
    )["id"]
        .as_u64()
        .unwrap();
    app.dispatch(Action::Review(ReviewAction::Open(picture)));
    let floor = app.resolve_bitmap("floor").unwrap();
    assert_eq!(app.tool, ToolKind::Textures);
    assert_eq!(app.textures.selected, Some(floor));
    assert_eq!(app.textures.image, 0);
    assert_eq!(app.past.page.picked, Some(format!("review:{picture}")));
    assert_eq!(code_of(api.call(&mut app, m::REVIEW_GET, json!({"id":picture, "details":true}))), code::INVALID_PARAMS);
    app.past.page.saves_open = true;
    for details in [true, false] {
        let opened = call(&mut api, &mut app, m::REVIEW_GET, json!({"id":picture, "open":true, "details":details}));
        assert_eq!(opened["state"], "pending");
        assert_eq!(app.past.page.review_details, Some(details));
        assert!(!app.past.page.saves_open);
    }
    // A tag the open map does not hold is named, and nothing else moves.
    let tag = call(
        &mut api,
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "tag", "title": "Rifle", "note": "", "target": {"tag": "weap:no\\such\\rifle"}}),
    )["id"]
        .as_u64()
        .unwrap();
    let missing = api.call(&mut app, m::REVIEW_GET, json!({"id": tag, "open": true}));
    assert_eq!(code_of(missing), code::NO_DOCUMENT);
    assert_eq!(app.tool, ToolKind::Textures);
}

#[test]
fn a_generated_picture_queued_for_review_stays_out_of_its_slot_until_accepted() {
    let t = Temp::new("review-image");
    let (mut api, mut app) = textured(&t);
    let before = floor_pixel(&mut api, &mut app);
    assert_eq!(before, "c83c14ff");
    let (job, item) = queued(&mut api, &mut app, json!({}));
    let got = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}));
    assert_eq!(got["kind"], "image");
    assert_eq!(got["title"], "Floor badge");
    assert_eq!(got["note"], "Blue, as the others are");
    assert_eq!(got["target"], json!({"bitmap": "levels\\test\\bitmaps\\floor", "image": 0}));
    assert_eq!(got["image_job"], job);
    assert_eq!(got["image_state"], "done");
    assert_eq!(got["prompt"], "a round blue badge");
    let candidate = got["candidate"].as_str().expect("the fitted picture");
    assert!(std::path::Path::new(candidate).is_file());
    // Queued, not applied.
    assert_eq!(floor_pixel(&mut api, &mut app), before);
    assert_eq!(call(&mut api, &mut app, m::IMAGE_RESULT, json!({"id": job}))["applied"], false);
    // Accept writes it as image.accept does: one undo step back to before.
    let accepted = call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": item, "verdict": "accepted"}));
    assert_eq!(accepted["item"]["state"], "accepted");
    let after = floor_pixel(&mut api, &mut app);
    assert_ne!(after, before, "the candidate is in the slot");
    let result = call(&mut api, &mut app, m::IMAGE_RESULT, json!({"id": job}));
    assert_eq!(result["applied"], true);
    assert!(result["accepted"].is_array(), "{result}");
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "bitmaps"}));
    assert_eq!(floor_pixel(&mut api, &mut app), before);
}

#[test]
fn a_discarded_picture_never_reaches_its_slot() {
    let t = Temp::new("review-discard");
    let (mut api, mut app) = textured(&t);
    let before = floor_pixel(&mut api, &mut app);
    let (job, item) = queued(&mut api, &mut app, json!({}));
    call(
        &mut api,
        &mut app,
        m::REVIEW_RESOLVE,
        json!({"id": item, "verdict": "discarded", "comment": "wrong colour"}),
    );
    assert_eq!(floor_pixel(&mut api, &mut app), before);
    let result = call(&mut api, &mut app, m::IMAGE_RESULT, json!({"id": job}));
    assert_eq!(result["discarded"], true);
    assert_eq!(result["applied"], false);
    // A picture still being made cannot be accepted.
    let (source, go) = crate::imagegen::fake::FakeSource::gated();
    app.imagegen.set_source(std::sync::Arc::new(source));
    let r = call(
        &mut api,
        &mut app,
        m::IMAGE_GENERATE,
        json!({"prompt": "another", "references": [], "bitmap": "floor", "review": {"title": "Another"}}),
    );
    let (job, item) = (r["id"].as_u64().unwrap(), r["review"].as_u64().unwrap());
    let running = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}));
    assert_eq!(running["image_state"], "running");
    assert_eq!(running["candidate"], Value::Null);
    assert_eq!(running["note"], "", "a review with no note");
    let early = api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": item, "verdict": "accepted"}));
    assert_eq!(code_of(early), code::REFUSED);
    assert_eq!(call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}))["state"], "pending");
    go.send(()).unwrap();
    assert!(app.imagegen.wait(job, Duration::from_secs(20)));
    let done = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}));
    assert_eq!(done["image_state"], "done");
    assert!(done["candidate"].is_string());
    // `review` takes a title.
    for review in [json!({}), json!({"title": " "}), json!("Floor"), json!({"title": "x", "note": 3})] {
        let r = api.call(
            &mut app,
            m::IMAGE_GENERATE,
            json!({"prompt": "x", "references": [], "bitmap": "floor", "review": review}),
        );
        assert_eq!(code_of(r), code::INVALID_PARAMS, "{review}");
    }
}

#[test]
fn regenerating_gives_the_item_a_new_candidate_and_makes_it_pending_again() {
    let t = Temp::new("review-regenerate");
    let (mut api, mut app) = textured(&t);
    let (first, item) = queued(&mut api, &mut app, json!({}));
    call(
        &mut api,
        &mut app,
        m::REVIEW_RESOLVE,
        json!({"id": item, "verdict": "changes_asked", "comment": "make it green"}),
    );
    // The panel's Regenerate, with the prompt as edited.
    app.dispatch(Action::Review(ReviewAction::Regenerate {
        id: item,
        prompt: "a round green badge".into(),
    }));
    let got = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}));
    let second = got["image_job"].as_u64().unwrap();
    assert_ne!(second, first);
    assert_eq!(got["state"], "pending");
    assert_eq!(got["prompt"], "a round green badge");
    assert_eq!(got["comment"], "make it green", "what was asked stays to read");
    assert!(app.imagegen.wait(second, Duration::from_secs(20)));
    let job = call(&mut api, &mut app, m::IMAGE_RESULT, json!({"id": second}));
    assert_eq!(job["from"], first);
    assert_eq!(job["prompt"], "a round green badge");
    assert_eq!(job["slot"]["image"], 0);
    // The agent's own way: image.generate from the candidate, for review
    // again. The item is the same one.
    call(
        &mut api,
        &mut app,
        m::REVIEW_RESOLVE,
        json!({"id": item, "verdict": "changes_asked", "comment": "darker"}),
    );
    let (third, same) = queued(&mut api, &mut app, json!({"from": second, "prompt": "a dark green badge"}));
    assert_eq!(same, item);
    let got = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}));
    assert_eq!(got["image_job"], third);
    assert_eq!(got["state"], "pending");
    assert_eq!(got["image_state"], "done");
    assert_eq!(call(&mut api, &mut app, m::REVIEW_LIST, json!({}))["items"].as_array().unwrap().len(), 1);
    // A closed item keeps its verdict; a new picture from it is a new item.
    call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": item, "verdict": "accepted"}));
    assert!(app.review_regenerate(item, "again").unwrap_err().contains("already accepted"));
    let (_, other) = queued(&mut api, &mut app, json!({"from": third}));
    assert_ne!(other, item);
    // Only a picture for a slot regenerates.
    let screen = add_screen(&mut api, &mut app, "Lobby rows");
    assert!(app.review_regenerate(screen, "x").unwrap_err().contains("bitmap slot"));
}

/// The list as the file keeps it: every item without its session's job.
fn kept(list: &Value) -> Vec<Value> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let mut i = i.clone();
            let o = i.as_object_mut().unwrap();
            o.remove("image_job");
            o.remove("image_state");
            i
        })
        .collect()
}

#[test]
fn the_list_is_saved_with_the_workspace_and_read_by_the_next_session() {
    let t = Temp::new("review-persist");
    let before;
    let candidate;
    {
        let (mut api, mut app) = textured(&t);
        add_screen(&mut api, &mut app, "Lobby rows");
        call(
            &mut api,
            &mut app,
            m::REVIEW_ADD,
            json!({"kind": "tag", "title": "Rifle recoil", "note": "less kick", "target": {"tag": "weap:objects\\weapons\\rifle"}}),
        );
        call(
            &mut api,
            &mut app,
            m::REVIEW_RESOLVE,
            json!({"id": 2, "verdict": "changes_asked", "comment": "still too much"}),
        );
        let (_, picture) = queued(&mut api, &mut app, json!({}));
        assert_eq!(picture, 3);
        before = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
        candidate = before["items"][2]["candidate"].as_str().unwrap().to_owned();
        // No project: the list is the workspace's.
        let file = app.data_root().join("workspace").join(FILE);
        assert_eq!(before["file"], file.display().to_string());
        assert!(file.is_file());
    }
    // The next session, on the same data root.
    let (mut api, mut app) = textured(&t);
    let after = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!(kept(&after), kept(&before));
    assert_eq!(after["counts"], before["counts"]);
    assert_eq!(after["seq"], 1);
    // A job belongs to its session: the picture is kept, the job is not.
    assert_eq!(after["items"][2]["image_job"], Value::Null);
    assert_eq!(after["items"][2]["image_state"], "kept");
    assert_eq!(after["items"][2]["candidate"], candidate);
    // Ids and verdict numbers go on from the file's.
    assert_eq!(add_screen(&mut api, &mut app, "Lobby title"), 4);
    let resolved = call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": 1, "verdict": "accepted"}));
    assert_eq!(resolved["seq"], 2);
    // Accepting the kept picture imports it into its slot, one undo step.
    let pixel = floor_pixel(&mut api, &mut app);
    call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": 3, "verdict": "accepted"}));
    assert_ne!(floor_pixel(&mut api, &mut app), pixel);
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "bitmaps"}));
    assert_eq!(floor_pixel(&mut api, &mut app), pixel);
}

/// The invented textured map on disk, its folder the source (as the disc is
/// in the owner's Studio) and no map open: a Studio that has just started,
/// on a data root an earlier session left its review list in.
///
/// Boxed, for a test that opens several: an `App` is over 100 KB, and an
/// unoptimised build keeps room on the stack for every copy of each.
fn unopened(t: &Temp) -> (Api, Box<App>) {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    std::fs::write(t.path("textured.map"), fixture::fixture_with_textured_bsp()).unwrap();
    app.dispatch(Action::OpenSource(t.path("")));
    assert!(!app.session.is_open());
    image_gen_tests::fake(&mut app, t);
    (Api::new(), Box::new(app))
}

/// The pixels of image `image` of the floor.
fn image_pixel(api: &mut Api, app: &mut App, image: u32) -> String {
    call(
        api,
        app,
        m::BITMAP_PIXELS,
        json!({"bitmap": "floor", "image": image, "rect": {"x": 0, "y": 0, "w": 4, "h": 4}}),
    )["rgba"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A Studio that has just started has no map open. A picture for a bitmap
/// slot is opened, regenerated and accepted in the map it was queued in:
/// each opens that map, and the image the earlier session added for the
/// picture, which the map on disk never had, is added back empty. An item
/// from a list older than its map tries the main menu.
#[test]
fn a_kept_picture_opens_its_map_and_adds_its_slot_back() {
    let t = Temp::new("review-map");
    let (map, first, second, opened, older) = {
        let (mut api, mut app) = textured(&t);
        let (_, opened) = queued(&mut api, &mut app, json!({"image": "new", "like": 0}));
        let (_, older) = queued(&mut api, &mut app, json!({"image": "new", "like": 0}));
        let got = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": opened}));
        assert_eq!(got["map"], app.loaded_map().unwrap());
        let first = got["target"]["image"].as_u64().unwrap() as u32;
        let second =
            call(&mut api, &mut app, m::REVIEW_GET, json!({"id": older}))["target"]["image"].as_u64().unwrap() as u32;
        assert_eq!((first, second), (1, 2), "two images after the floor's own");
        (app.loaded_map().unwrap().to_owned(), first, second, opened, older)
    };
    // The next session, nothing open: opening the item opens the map, and
    // its slot is back, empty, and no other.
    let (mut api, mut app) = unopened(&t);
    assert!(app.loaded_map().is_none());
    assert_eq!(call(&mut api, &mut app, m::REVIEW_GET, json!({"id": opened}))["image_state"], "kept");
    app.dispatch(Action::Review(ReviewAction::Open(opened)));
    assert_eq!(app.loaded_map(), Some(map.as_str()), "the picture's map opened");
    let floor = app.resolve_bitmap("floor").unwrap();
    assert_eq!(app.textures.open[&floor].images.len(), first as usize + 1, "its slot, and no other");
    assert_eq!(app.tool, ToolKind::Textures);
    assert_eq!(app.textures.image, first as usize);
    assert!(image_pixel(&mut api, &mut app, first).chars().all(|c| c == '0'), "empty until accepted");
    drop(app);
    // Regenerating in a session with nothing open: the second picture's
    // slot is added for its new job.
    let (_, mut app2) = unopened(&t);
    app2.dispatch(Action::Review(ReviewAction::Regenerate { id: older, prompt: "a green badge".into() }));
    assert_eq!(app2.loaded_map(), Some(map.as_str()));
    assert_eq!(app2.textures.open[&floor].images.len(), second as usize + 1);
    drop(app2);
    // Accepting with nothing open: the kept picture goes into the slot
    // that comes back for it.
    let (mut api, mut app) = unopened(&t);
    assert!(app.loaded_map().is_none());
    call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": opened, "verdict": "accepted"}));
    assert_eq!(app.loaded_map(), Some(map.as_str()));
    assert!(!image_pixel(&mut api, &mut app, first).chars().all(|c| c == '0'), "the picture is in its slot");
    // An item from a list that does not say which map: the main menu is
    // tried, and this source has none of it, so the reason is named and
    // nothing else is opened.
    let file = app.data_root().join("workspace").join(FILE);
    drop(app);
    let mut list: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for item in list["items"].as_array_mut().unwrap() {
        if item["id"].as_u64() == Some(older) {
            item.as_object_mut().unwrap().remove("map");
        }
    }
    std::fs::write(&file, serde_json::to_vec(&list).unwrap()).unwrap();
    let (mut api, mut app) = unopened(&t);
    let refused = api.call(&mut app, m::REVIEW_GET, json!({"id": older, "open": true})).unwrap_err();
    assert!(refused.message.contains("mainmenu"), "{}", refused.message);
    assert!(app.loaded_map().is_none(), "nothing else was opened");
}

#[test]
fn a_project_has_its_own_list_in_its_package() {
    let t = Temp::new("review-project");
    let mut app = app(&t);
    let mut api = Api::new();
    add_screen(&mut api, &mut app, "For the workspace");
    // An edit target is the project: its list is its package's file.
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    let checks = call(&mut api, &mut app, m::PROBLEMS_LIST, json!({"source": "package"}));
    let empty = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!(empty["items"], json!([]));
    let file = data.join("packages").join("mine").join(FILE);
    let named = std::path::PathBuf::from(empty["file"].as_str().unwrap());
    assert_eq!(named.file_name(), file.file_name());
    assert_eq!(
        named.parent().unwrap().canonicalize().unwrap(),
        file.parent().unwrap().canonicalize().unwrap()
    );
    assert_eq!(add_screen(&mut api, &mut app, "For the project"), 1);
    assert!(file.is_file());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("For the project") && !text.contains("For the workspace"));
    // The package checks as it did: the list is not one of its items.
    let problems = call(&mut api, &mut app, m::PROBLEMS_LIST, json!({"source": "package"}));
    assert_eq!(problems["problems"], checks["problems"], "{problems}");
    // With the target cleared the workspace's list is back.
    package_doc::edit_target(&data, None, true).unwrap();
    let back = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!(back["items"][0]["title"], "For the workspace");
    assert_eq!(back["items"].as_array().unwrap().len(), 1);
}

#[test]
fn a_list_that_does_not_read_is_kept_aside_and_named() {
    let t = Temp::new("review-unread");
    let mut app = app(&t);
    let mut api = Api::new();
    let file = app.data_root().join("workspace").join(FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{ not json").unwrap();
    let list = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!(list["items"], json!([]));
    let line = app.log().last().unwrap().status.clone();
    assert!(line.is_error() && line.text().contains("does not read"), "{}", line.text());
    let aside = file.with_extension("json.unread");
    assert_eq!(std::fs::read_to_string(&aside).unwrap(), "{ not json");
    // The next item starts a new file; the old one is still aside.
    add_screen(&mut api, &mut app, "Lobby rows");
    assert!(std::fs::read_to_string(&file).unwrap().contains("Lobby rows"));
    assert!(aside.is_file());
}

#[test]
fn what_was_discarded_waits_again_from_the_history() {
    use crate::app::past::{Ask, Stands};
    let t = Temp::new("review-again");
    let mut app = app(&t);
    let mut api = Api::new();
    let id = add_screen(&mut api, &mut app, "Lobby rows");
    let key = format!("review:{id}");
    let stands = |app: &mut App| {
        app.past_follow();
        app.past.book.as_ref().and_then(|b| b.entry(&key)).map(|e| e.stands)
    };
    app.run_past(Ask::Discard(key.clone()));
    assert_eq!(stands(&mut app), Some(Stands::Undone), "it stays in its day");
    app.run_past(Ask::Again(key.clone()));
    assert_eq!(stands(&mut app), Some(Stands::Waiting));
    let list = call(&mut api, &mut app, m::REVIEW_LIST, json!({}));
    assert_eq!((&list["items"][0]["state"], &list["items"][0]["comment"]), (&json!("pending"), &Value::Null));
    assert!(app.review_undiscard(id).is_err(), "it waits already");
}
