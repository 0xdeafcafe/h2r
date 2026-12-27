//! The Plan bench's sketch read over the socket (docs/apps/studio/concepts.md,
//! "Slices and proof", Sketch read): a calibrated sketch, marks staged over
//! it, the owner's approval of the read in the window and the transactional
//! Accept. No game, no disc.

use blockout_build::Document;
use plan_gen::fixtures::{BOARDING_LOCK_PLAN, BOARDING_LOCK_PROPOSAL};
use plan_gen::sketch::{Calibration, Record, Scale};
use plan_gen::{Plan, Receipt, Status};

use super::plan_tests::{MAP, on_disk, open};
use super::*;
use crate::app::plan_draft::{Lineage, encode_png};
use crate::app::review::{ReviewAction, State};

/// The Boarding Lock sheet: 200 x 130 pixels, a tenth of a world unit
/// each, the lower-left pixel's centre on the plan's origin.
const SIZE: [u32; 2] = [200, 130];

fn calibration(is: f64) -> Calibration {
    Calibration { scale: Scale { from: [0, 129], to: [199, 129], is }, origin: [-10.0, -6.5], turn: 0 }
}

/// A PNG of `w` x `h` plain pixels at `name`.
fn picture(t: &Temp, name: &str, w: u32, h: u32) -> PathBuf {
    let path = t.path(name);
    std::fs::write(&path, encode_png(&vec![230; (w * h * 4) as usize], [w, h]).unwrap()).unwrap();
    path
}

fn underlay_params(image: &Path, is: f64) -> Value {
    json!({
        "map": MAP,
        "image": image.display().to_string(),
        "scale": {"from": [0, 129], "to": [199, 129], "is": is},
        "origin": [-10.0, -6.5],
    })
}

/// The sketch under the package's draft; the draft's id.
fn underlay(t: &Temp, api: &mut Api, app: &mut App) -> u64 {
    let png = picture(t, "boarding-lock-sketch.png", SIZE[0], SIZE[1]);
    let d = call(api, app, m::PLAN_UNDERLAY, underlay_params(&png, 19.9));
    assert_eq!(d["underlay"]["size"], json!(SIZE));
    d["draft"].as_u64().unwrap()
}

/// The study's plan with the east crate and the east ramp as an owner
/// annotated them on the sheet, in pixels, carried to world units.
fn annotated() -> Plan {
    let t = calibration(19.9).transform(SIZE).unwrap();
    let crate_px = [[130, 58], [152, 58], [152, 48], [130, 48]];
    let ramp_px = [[165, 112], [125, 112]];
    let mut plan = Plan::parse(BOARDING_LOCK_PLAN).unwrap();
    let crate_world: Vec<[f64; 2]> = crate_px.iter().map(|p| t.centre(*p)).collect();
    let ramp_world: Vec<[f64; 2]> = ramp_px.iter().map(|p| t.centre(*p)).collect();
    // The hand annotations land on the study's own numbers.
    assert_eq!(plan.regions[1].id, "cargo-east");
    assert_eq!(plan.regions[1].outline.as_deref(), Some(&crate_world[..]));
    assert_eq!(plan.paths[1].id, "east-approach");
    assert_eq!(plan.paths[1].points.as_deref(), Some(&ramp_world[..]));
    plan.regions[1].outline = Some(crate_world);
    plan.paths[1].points = Some(ramp_world);
    plan
}

/// Stages the annotated plan in draft `draft`; the draft's answer.
fn stage(api: &mut Api, app: &mut App, draft: u64, plan: &Plan) -> Value {
    call(api, app, m::PLAN_DRAFT, json!({"draft": draft, "plan": plan}))
}

/// A plan_read review of draft `draft`; its id.
fn ask(api: &mut Api, app: &mut App, draft: u64) -> u64 {
    call(
        api,
        app,
        m::REVIEW_ADD,
        json!({"kind": "plan_read", "title": "Boarding Lock read", "note": "Marks read from the sheet", "target": {"draft": draft}}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// The owner's verdict, given in the window.
fn owner(app: &mut App, id: u64, verdict: State) {
    app.dispatch(Action::Review(ReviewAction::Resolve { id, verdict, comment: None }));
}

fn generate(api: &mut Api, app: &mut App, draft: u64) -> Reply {
    api.call(app, m::PLAN_GENERATE, json!({"draft": draft}))
}

fn bytes(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

#[test]
fn a_hand_annotated_rectangle_and_ramp_read_from_the_sheet_make_the_studys_proposal() {
    let t = Temp::new("plan-draft-read");
    let (mut app, mut api, file) = open(&t);
    let draft = underlay(&t, &mut api, &mut app);

    let sheet = call(&mut api, &mut app, m::PLAN_SKETCH, json!({"draft": draft, "grid": 1.0}));
    assert!(Path::new(sheet["sheet"].as_str().unwrap()).is_file(), "{sheet}");
    assert!((sheet["transform"]["units_per_pixel"].as_f64().unwrap() - 0.1).abs() < 1e-12);
    assert_eq!(sheet["transform"]["origin"], json!([-10.0, -6.5]));

    let plan = annotated();
    let d = stage(&mut api, &mut app, draft, &plan);
    assert_eq!(d["lineage"], json!("agent"));
    assert_eq!(d["approved"], json!(false));
    assert_eq!(d["unread"], json!(["boarding-beat"]), "the unread point is kept in the draft");
    assert_eq!(d["unsupported"], json!(["service-way"]));
    let digest = d["digest"].as_str().unwrap().to_owned();
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED, "not before the owner approves the read");

    let review = ask(&mut api, &mut app, draft);
    assert_eq!(app.reviews.get(review).unwrap().json()["target"]["digest"], json!(digest));
    owner(&mut app, review, State::Accepted);
    assert_eq!(app.reviews.get(review).unwrap().state, State::Accepted);
    let g = generate(&mut api, &mut app, draft).expect("an approved read generates");
    assert_eq!(g["state"], json!("ready"));
    let id = g["id"].as_u64().unwrap();
    let r = call(&mut api, &mut app, m::PLAN_RESULT, json!({"id": id}));
    assert_eq!((r["draft"].clone(), r["draft_digest"].clone()), (json!(draft), json!(digest)));
    assert_eq!(r["changed"], json!(["cargo-cover-b"]));
    assert_eq!(r["unread"], json!(["boarding-beat"]));
    let named = |f: &str| file.with_file_name(f).display().to_string();
    assert_eq!(
        r["will_write"],
        json!([named("blockout.yaml"), named("plan.receipt.json"), named("plan.yaml"), named("sketch.png"), named("sketch.yaml")])
    );
    assert!(!file.with_file_name("sketch.png").exists(), "nothing is written before Accept");

    let a = call(&mut api, &mut app, m::PLAN_ACCEPT, json!({"id": id}));
    assert_eq!(a["written"], r["will_write"]);
    assert_eq!(on_disk(&file), Document::parse(BOARDING_LOCK_PROPOSAL).unwrap());
    let staged = d["underlay"]["staged"].as_str().unwrap();
    assert_eq!(bytes(&file.with_file_name("sketch.png")), bytes(Path::new(staged)));
    let record = Record::parse(&std::fs::read_to_string(file.with_file_name("sketch.yaml")).unwrap()).unwrap();
    assert_eq!(record.read_digest, digest);
    assert_eq!((record.lineage.as_str(), record.review), ("agent", Some(review)));
    assert_eq!(record.calibration, calibration(19.9));
    assert_eq!(record.image_digest, d["underlay"]["digest"].as_str().unwrap());
    let written = Plan::parse(&std::fs::read_to_string(file.with_file_name("plan.yaml")).unwrap()).unwrap();
    assert_eq!(written, plan);
    assert_eq!(written.points[0].id, "boarding-beat", "the unread point is published as it was read");
    let receipt: Receipt = serde_json::from_str(&std::fs::read_to_string(file.with_file_name("plan.receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt.mark("boarding-beat").map(|m| m.status), Some(Status::Unread));
    assert_eq!(app.plan.plan.as_ref(), Some(&plan), "the published plan is the package's plan");
}

#[test]
fn editing_the_scale_or_the_marks_takes_the_approval_away() {
    let t = Temp::new("plan-draft-revoke");
    let (mut app, mut api, file) = open(&t);
    let draft = underlay(&t, &mut api, &mut app);
    let plan = annotated();
    stage(&mut api, &mut app, draft, &plan);
    let first = ask(&mut api, &mut app, draft);
    owner(&mut app, first, State::Accepted);
    let early = generate(&mut api, &mut app, draft).expect("approved")["id"].as_u64().unwrap();

    // A new scale: the approval is gone, and so is the proposal's.
    let mut again = underlay_params(Path::new("unused"), 39.8);
    again.as_object_mut().unwrap().remove("image");
    again["draft"] = json!(draft);
    let d = call(&mut api, &mut app, m::PLAN_UNDERLAY, again);
    assert_eq!(d["approved"], json!(false));
    assert!((d["underlay"]["units_per_pixel"].as_f64().unwrap() - 0.2).abs() < 1e-12);
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED);
    let before = on_disk(&file);
    let e = api.call(&mut app, m::PLAN_ACCEPT, json!({"id": early})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("has changed since proposal"), "{}", e.message);
    assert_eq!(on_disk(&file), before);
    assert!(!file.with_file_name("plan.yaml").exists());

    // Approved again, then a mark moves: refused again.
    let second = ask(&mut api, &mut app, draft);
    owner(&mut app, second, State::Accepted);
    generate(&mut api, &mut app, draft).expect("approved again");
    let mut moved = plan.clone();
    moved.regions[1].outline = Some(vec![[3.1, 0.6], [5.2, 0.6], [5.2, 1.6], [3.1, 1.6]]);
    assert_eq!(stage(&mut api, &mut app, draft, &moved)["approved"], json!(false));
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED);

    // A review asked before an edit cannot approve the draft after it.
    let stale = ask(&mut api, &mut app, draft);
    stage(&mut api, &mut app, draft, &plan);
    owner(&mut app, stale, State::Accepted);
    assert_eq!(app.reviews.get(stale).unwrap().state, State::Pending, "the verdict is refused");
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED);
}

#[test]
fn the_agent_cannot_approve_a_read() {
    let t = Temp::new("plan-draft-agent");
    let (mut app, mut api, _file) = open(&t);
    let draft = underlay(&t, &mut api, &mut app);
    // No marks yet: nothing to read.
    let empty = api.call(
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "plan_read", "title": "t", "note": "n", "target": {"draft": draft}}),
    );
    assert_eq!(code_of(empty), code::INVALID_PARAMS);
    stage(&mut api, &mut app, draft, &annotated());
    let wrong = api.call(
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "plan_read", "title": "t", "note": "n", "target": {"draft": draft, "digest": "00"}}),
    );
    assert_eq!(code_of(wrong), code::INVALID_PARAMS, "a digest given is the draft's now");
    let review = ask(&mut api, &mut app, draft);
    for verdict in ["accepted", "changes_asked", "discarded"] {
        let r = api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": review, "verdict": verdict, "comment": "fine"}));
        assert_eq!(code_of(r), code::REFUSED, "{verdict}");
    }
    assert_eq!(app.reviews.get(review).unwrap().state, State::Pending);
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED);
    let d = call(&mut api, &mut app, m::PLAN_DRAFT, json!({"draft": draft}));
    assert_eq!((d["approved"].clone(), d["review"].clone()), (json!(false), Value::Null));
}

#[test]
fn a_bad_sketch_or_scale_is_refused_and_nothing_is_staged() {
    let t = Temp::new("plan-draft-bad");
    let (mut app, mut api, file) = open(&t);
    let good = picture(&t, "good.png", SIZE[0], SIZE[1]);
    let garbage = t.path("garbage.png");
    std::fs::write(&garbage, b"not a picture at all").unwrap();
    let wide = picture(&t, "wide.png", 4097, 1);

    let refused = |api: &mut Api, app: &mut App, params: Value| {
        let e = api.call(app, m::PLAN_UNDERLAY, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}: {}", e.message);
        e.message
    };
    assert!(refused(&mut api, &mut app, underlay_params(&garbage, 19.9)).contains("image"));
    assert!(refused(&mut api, &mut app, underlay_params(&wide, 19.9)).contains("4096"));
    assert!(refused(&mut api, &mut app, underlay_params(&good, 0.0)).contains("scale.is"));
    assert!(refused(&mut api, &mut app, underlay_params(&good, -1.0)).contains("scale.is"));
    let mut same = underlay_params(&good, 19.9);
    same["scale"]["to"] = json!([0, 129]);
    assert!(refused(&mut api, &mut app, same).contains("same pixel"));
    let mut outside = underlay_params(&good, 19.9);
    outside["scale"]["to"] = json!([200, 129]);
    assert!(refused(&mut api, &mut app, outside).contains("outside"));
    let mut turned = underlay_params(&good, 19.9);
    turned["turn"] = json!(4);
    assert!(refused(&mut api, &mut app, turned).contains("turn"));
    let mut none = underlay_params(&good, 19.9);
    none.as_object_mut().unwrap().remove("image");
    assert!(refused(&mut api, &mut app, none).contains("image"));

    let d = call(&mut api, &mut app, m::PLAN_DRAFT, json!({"map": MAP}));
    assert_eq!(d["underlay"], Value::Null, "no refused sketch is kept");
    for f in ["sketch.png", "sketch.yaml", "plan.yaml", "plan.receipt.json"] {
        assert!(!file.with_file_name(f).exists(), "{f}");
    }
}

#[test]
fn accept_is_one_undo_step_and_undo_restores_every_byte() {
    let t = Temp::new("plan-draft-undo");
    let (mut app, mut api, file) = open(&t);
    let plan_file = file.with_file_name("plan.yaml");
    std::fs::write(&plan_file, BOARDING_LOCK_PLAN).unwrap();
    let files = ["blockout.yaml", "plan.yaml", "sketch.png", "sketch.yaml", "plan.receipt.json"].map(|f| file.with_file_name(f));
    let prior: Vec<Option<Vec<u8>>> = files.iter().map(|f| bytes(f)).collect();
    assert_eq!(prior.iter().filter(|b| b.is_some()).count(), 2, "the block-out and its plan");

    let draft = underlay(&t, &mut api, &mut app);
    let mut plan = annotated();
    plan.note = Some("Read from the owner's sheet.".into());
    stage(&mut api, &mut app, draft, &plan);
    let review = ask(&mut api, &mut app, draft);
    owner(&mut app, review, State::Accepted);
    let id = generate(&mut api, &mut app, draft).unwrap()["id"].as_u64().unwrap();
    assert_eq!(files.iter().map(|f| bytes(f)).collect::<Vec<_>>(), prior, "generation writes nothing");
    call(&mut api, &mut app, m::PLAN_ACCEPT, json!({"id": id}));
    let accepted: Vec<Option<Vec<u8>>> = files.iter().map(|f| bytes(f)).collect();
    assert!(accepted.iter().all(Option::is_some), "all five files are written");
    assert_ne!(accepted[1], prior[1], "the plan is the draft's");

    app.dispatch(Action::Undo);
    assert_eq!(files.iter().map(|f| bytes(f)).collect::<Vec<_>>(), prior, "Undo restores every byte, and removes what was new");
    assert!(app.plan.accepted(MAP).is_none());
    assert_eq!(app.plan.plan, Some(Plan::parse(BOARDING_LOCK_PLAN).unwrap()));
    app.dispatch(Action::Redo);
    assert_eq!(files.iter().map(|f| bytes(f)).collect::<Vec<_>>(), accepted);
    assert!(app.plan.accepted(MAP).is_some());
    assert_eq!(app.plan.plan.as_ref(), Some(&plan));

    // A file changed outside Studio since stops the step and is left as it is.
    let record = file.with_file_name("sketch.yaml");
    std::fs::write(&record, "edited by hand\n").unwrap();
    app.dispatch(Action::Undo);
    assert_eq!(bytes(&record), Some(b"edited by hand\n".to_vec()));
    assert_eq!(bytes(&files[0]), accepted[0], "the block-out stays as accepted");
    assert_eq!(bytes(&files[2]), accepted[2]);
}

#[test]
fn a_hand_drawn_draft_needs_no_read_approval() {
    let t = Temp::new("plan-draft-hand");
    let (mut app, mut api, file) = open(&t);
    app.plan_follow(Some(MAP)).unwrap();
    let i = app.plan_draft_index(None).unwrap();
    app.plan.draft_set(i, Plan::parse(BOARDING_LOCK_PLAN).unwrap(), Lineage::Hand).unwrap();
    let draft = app.plan.drafts[i].id;
    let g = generate(&mut api, &mut app, draft).expect("a hand-drawn draft generates");
    let id = g["id"].as_u64().unwrap();
    let a = call(&mut api, &mut app, m::PLAN_ACCEPT, json!({"id": id}));
    let named = |f: &str| file.with_file_name(f).display().to_string();
    assert_eq!(a["written"], json!([named("blockout.yaml"), named("plan.receipt.json"), named("plan.yaml")]));
    assert!(!file.with_file_name("sketch.png").exists(), "no sketch, no picture");
    // Once the socket stages marks in it, it is an agent's read.
    let d = stage(&mut api, &mut app, draft, &annotated());
    assert_eq!(d["lineage"], json!("agent"));
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED);
}

// The Plan tool (docs/apps/studio/concepts.md, "Flow 1", row Correct;
// app/plan_marks.rs): a gesture is the `plan.place` or `plan.draft` edit it
// stands for, the draft's Undo steps its marks, and any edit takes an
// agent read's approval away.

/// The draft's staged plan.
fn marks_of(app: &App) -> Plan {
    app.plan.draft_of(MAP).and_then(|d| d.plan.clone()).expect("the draft has marks")
}

/// The open block-out as Studio holds it.
fn held(app: &App) -> Document {
    app.blockout.doc().cloned().unwrap()
}

#[test]
fn a_plan_tool_gesture_is_the_plan_place_or_plan_draft_edit_it_stands_for() {
    let (t1, t2) = (Temp::new("plan-gesture-hand"), Temp::new("plan-gesture-api"));
    let (mut hand, _, _) = open(&t1);
    let (mut agent, mut api, _) = open(&t2);

    // A Region drag, a Path's clicks and a Point's click, off the hundredths.
    hand.plan.tool.set_tip(plan_gen::Section::Paths, "road");
    let rect = hand.desk_mut().plan_draw_rect([1.004, 1.0], [3.0, 2.0]).unwrap();
    let path = hand.desk_mut().plan_draw_path(&[[-2.0, -1.0], [4.333, -1.0]]).unwrap();
    let point = hand.desk_mut().plan_draw_point([0.5, 0.25]).unwrap();
    assert_eq!((rect.as_str(), path.as_str(), point.as_str()), ("cover-1", "road-1", "sniper-perch-1"));
    let place = |api: &mut Api, app: &mut App, params: Value| call(api, app, m::PLAN_PLACE, params);
    place(&mut api, &mut agent, json!({"kind": "region", "tip": "cover", "from": [1.004, 1.0], "to": [3.0, 2.0]}));
    place(&mut api, &mut agent, json!({"kind": "path", "tip": "road", "points": [[-2.0, -1.0], [4.333, -1.0]]}));
    let d = place(&mut api, &mut agent, json!({"kind": "point", "tip": "sniper-perch", "at": [0.5, 0.25]}));
    assert_eq!(d["mark"], json!("sniper-perch-1"));
    assert_eq!(marks_of(&hand), marks_of(&agent), "a gesture and plan.place make one plan");
    assert_eq!(marks_of(&hand).regions[0].outline, Some(vec![[1.0, 1.0], [3.0, 1.0], [3.0, 2.0], [1.0, 2.0]]));
    assert_eq!(hand.plan.draft_of(MAP).unwrap().lineage, Lineage::Hand);
    assert_eq!(d["lineage"], json!("agent"));

    // A handle carried: the plan.draft of the same plan, moved by hand.
    hand.desk_mut().plan_drop_handle("cover-1", 2, [3.456, 2.004]).unwrap();
    let mut moved = marks_of(&agent);
    moved.regions[0].outline.as_mut().unwrap()[2] = [3.46, 2.0];
    let id = agent.plan.draft_of(MAP).unwrap().id;
    stage(&mut api, &mut agent, id, &moved);
    assert_eq!(marks_of(&hand), marks_of(&agent));
    // And plan.place's move, the same again.
    hand.desk_mut().plan_drop_handle("road-1", 1, [5.0, -1.0]).unwrap();
    place(&mut api, &mut agent, json!({"op": "move", "id": "road-1", "handle": 1, "to": [5.0, -1.0]}));
    assert_eq!(marks_of(&hand), marks_of(&agent));
}

#[test]
fn a_plan_handle_moves_onto_the_hundredths() {
    let t = Temp::new("plan-handle-snap");
    let (mut app, _, _) = open(&t);
    app.desk_mut().plan_draw_point([0.0, 0.0]).unwrap();
    app.desk_mut().plan_drop_handle("sniper-perch-1", 0, [1.23456, -7.891]).unwrap();
    assert_eq!(marks_of(&app).points[0].at, Some([1.23, -7.89]));
    // A handle that is not there is refused, and the marks stay.
    assert!(app.desk_mut().plan_drop_handle("sniper-perch-1", 1, [2.0, 2.0]).is_err());
    assert_eq!(marks_of(&app).points[0].at, Some([1.23, -7.89]));
}

#[test]
fn deleting_a_plan_mark_takes_it_out_of_the_draft() {
    let t = Temp::new("plan-delete");
    let (mut app, mut api, _) = open(&t);
    app.desk_mut().plan_draw_rect([0.0, 0.0], [2.0, 2.0]).unwrap();
    app.desk_mut().plan_draw_point([1.0, 5.0]).unwrap();
    assert_eq!(app.plan.tool.picked.as_deref(), Some("sniper-perch-1"));
    app.desk_mut().plan_gesture(&crate::app::plan_marks::Op::Remove { id: "sniper-perch-1".into() }).unwrap();
    assert!(marks_of(&app).points.is_empty());
    assert_eq!(app.plan.tool.picked, None, "the removed mark is not picked");
    let d = call(&mut api, &mut app, m::PLAN_PLACE, json!({"op": "remove", "id": "cover-1"}));
    assert_eq!(d["marks"], json!(0));
    let e = api.call(&mut app, m::PLAN_PLACE, json!({"op": "remove", "id": "cover-1"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn the_drafts_undo_and_redo_step_its_marks() {
    let t = Temp::new("plan-undo");
    let (mut app, mut api, _) = open(&t);
    app.plan_tool(Some(plan_gen::Section::Regions));
    assert!(!app.plan_takes_undo(), "no draft yet: Undo is the block-out's");
    app.desk_mut().plan_draw_rect([0.0, 0.0], [2.0, 2.0]).unwrap();
    let one = marks_of(&app);
    app.desk_mut().plan_draw_point([1.0, 5.0]).unwrap();
    let two = marks_of(&app);
    assert!(app.plan_takes_undo());
    let blockout = held(&app);

    app.dispatch(Action::Undo);
    assert_eq!(marks_of(&app), one);
    app.dispatch(Action::Undo);
    assert!(app.plan.draft_of(MAP).unwrap().plan.is_none(), "back to no marks");
    app.dispatch(Action::Redo);
    app.dispatch(Action::Redo);
    assert_eq!(marks_of(&app), two);
    assert_eq!(held(&app), blockout, "the block-out is not stepped");
    // A socket edit is a step too, and a new edit drops the redo.
    call(&mut api, &mut app, m::PLAN_PLACE, json!({"op": "tip", "id": "cover-1", "tip": "high-ground"}));
    app.dispatch(Action::Undo);
    assert_eq!(marks_of(&app), two);
    app.desk_mut().plan_draw_point([3.0, 3.0]).unwrap();
    let d = call(&mut api, &mut app, m::PLAN_DRAFT, json!({"map": MAP}));
    assert_eq!((d["undo"].clone(), d["redo"].clone()), (json!(3), json!(0)));
}

#[test]
fn a_hand_edit_takes_an_agent_reads_approval_away() {
    let t = Temp::new("plan-hand-revokes");
    let (mut app, mut api, _) = open(&t);
    let draft = underlay(&t, &mut api, &mut app);
    stage(&mut api, &mut app, draft, &annotated());
    let review = ask(&mut api, &mut app, draft);
    owner(&mut app, review, State::Accepted);
    generate(&mut api, &mut app, draft).expect("approved");
    assert!(app.plan_bench(MAP).approved);
    // One handle carried by hand: the read is the agent's still, unapproved.
    app.desk_mut().plan_drop_handle("cargo-east", 0, [3.01, 0.6]).unwrap();
    let d = call(&mut api, &mut app, m::PLAN_DRAFT, json!({"draft": draft}));
    assert_eq!((d["lineage"].clone(), d["approved"].clone()), (json!("agent"), json!(false)));
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED);
    assert!(app.plan_bench(MAP).generate_off.is_some());
    // Undo is an edit too: back to the approved marks, still unapproved.
    app.plan_undo_redo(true);
    assert_eq!(marks_of(&app), annotated());
    assert_eq!(code_of(generate(&mut api, &mut app, draft)), code::REFUSED);
}

#[test]
fn a_hand_drawn_draft_generates_from_the_plan_bench() {
    let t = Temp::new("plan-bench-generate");
    let (mut app, _, _) = open(&t);
    assert_eq!(app.plan_bench(MAP).generate_off, Some("Draw a mark first"));
    app.desk_mut().plan_draw_rect([2.0, 0.1], [4.0, 1.0]).unwrap();
    let b = app.plan_bench(MAP);
    assert_eq!((b.generate_off, b.rows.len()), (None, 1));
    assert_eq!(b.rows[0].status, crate::app::plan_draft::Status::Makes);
    let id = app.plan_bench_generate().expect("a hand-drawn draft needs no approval");
    let p = app.plan_bench(MAP).proposal.expect("the bench shows the proposal");
    assert_eq!((p.id, p.ready), (id, true));
    app.plan_discard(id).unwrap();
    assert!(!app.plan_bench(MAP).proposal.unwrap().ready);
}

/// The Plan bench drawn headless with a sketch, marks of each status and a
/// proposal: no overlap, cut-off or unreachable widget. Skipped (NO_GPU) on
/// a machine with no renderer.
#[test]
fn the_plan_bench_draws_with_no_findings() {
    let t = Temp::new("plan-bench-capture");
    let (mut app, mut api, _) = open(&t);
    app.sync_bench();
    let png = picture(&t, "sketch.png", SIZE[0], SIZE[1]);
    app.plan_import_sketch(&png).unwrap();
    app.desk_mut().plan_draw_rect([-2.0, -2.0], [1.0, 1.0]).unwrap();
    app.plan.tool.set_tip(plan_gen::Section::Paths, "tunnel");
    app.desk_mut().plan_draw_path(&[[-3.0, 2.0], [2.0, 2.0]]).unwrap();
    app.desk_mut().plan_gesture(&crate::app::plan_marks::Op::point("story-beat", [0.0, 3.0])).unwrap();
    app.plan_bench_generate().unwrap();
    app.plan_tool(Some(plan_gen::Section::Regions));
    assert_eq!(
        app.frame.chain.current().map(|l| l.address.clone()),
        Some(crate::app::plan_marks::address(MAP)),
        "the Plan tool brings the plan forward"
    );
    let out = t.path("plan-bench.png");
    let params = json!({"size": [1440, 900], "out": out.display().to_string()});
    let got = match api.call(&mut app, m::SHELL_CAPTURE, params) {
        Ok(got) => got,
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("{e}"),
    };
    // The plan is a part of the World's Block-out pane, which comes in front
    // with the marks to pick, and the brushes to make or to take.
    let pane = got["panes"].as_array().unwrap().iter().any(|p| p["id"] == "blockout");
    assert!(pane, "{}", got["panes"]);
    let label = |id: &str| {
        let items = got["items"].as_array().unwrap();
        items.iter().any(|i| i["label"].as_str().is_some_and(|l| l.contains(id)) && i["window"].as_str().is_some_and(|w| w.contains("pane-world-blockout")))
    };
    for id in ["blockout-plan", "plan-tool", "plan-mark-story-beat", "plan-generate"] {
        assert!(label(id), "the Block-out pane has no {id}");
    }
    assert_eq!(got["findings"].as_array().unwrap().len(), 0, "{}", got["findings"]);
}
