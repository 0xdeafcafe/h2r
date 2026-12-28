//! The art bible's review (docs/apps/studio/visual-bible.md, slice 4): the
//! `reference` review kind and its verdicts over invented cards, and the
//! card page drawn through `shell.capture`. The picture skips cleanly
//! without a GPU adapter.

use std::path::{Path, PathBuf};

use super::*;

/// An invented card in the kit's pretty layout, so a verdict changes one line.
fn card_text(id: &str, state: &str) -> String {
    format!(
        "{{\n  \"id\": \"{id}\",\n  \"kind\": \"assembly\",\n  \"faction\": \"human\",\n  \"title\": \"Steel gate\",\n  \"state\": \"{state}\",\n  \"feels\": \"heavy plate and a narrow opening\",\n  \"rules\": [\n    {{\"text\": \"The opening is 40 % of the wall\", \"uses\": []}}\n  ],\n  \"avoid\": [\"warm lights\"]\n}}\n"
    )
}

fn write_card(dir: &Path, id: &str, state: &str) -> PathBuf {
    let file = dir.join("human").join(format!("{id}.card.json"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, card_text(id, state)).unwrap();
    file
}

fn state_in(file: &Path) -> String {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    v["state"].as_str().unwrap().to_owned()
}

fn add(api: &mut Api, app: &mut App, card: &str) -> Value {
    call(
        api,
        app,
        m::REVIEW_ADD,
        json!({"kind": "reference", "title": "Steel gate", "note": "The sheet and the captures", "target": {"card": card}}),
    )
}

#[test]
fn a_card_verdict_moves_its_state_and_only_the_owner_approves() {
    let t = Temp::new("reference-review");
    let mut app = app(&t);
    let mut api = Api::new();
    let cards = t.path("cards");
    app.reference.dir = Some(cards.clone());
    let accepted = write_card(&cards, "accepted-gate", "proposed");
    let asked = write_card(&cards, "asked-gate", "proposed");
    let dropped = write_card(&cards, "dropped-gate", "proposed");
    let draft = write_card(&cards, "draft-gate", "draft");

    // Only a proposed card goes to review, and the target must be a card.
    let refused = api.call(
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "reference", "title": "Draft", "note": "n", "target": {"card": "draft-gate"}}),
    );
    assert_eq!(code_of(refused), code::INVALID_PARAMS);
    let missing = api.call(
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "reference", "title": "Nobody", "note": "n", "target": {"card": "no-such-card"}}),
    );
    assert_eq!(code_of(missing), code::INVALID_PARAMS);
    let wrong = api.call(
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "reference", "title": "Tag", "note": "n", "target": {"tag": "weap:x"}}),
    );
    assert_eq!(code_of(wrong), code::INVALID_PARAMS);
    assert_eq!(state_in(&draft), "draft");

    // An agent's accepted is refused and leaves the card as it was.
    let a = add(&mut api, &mut app, "accepted-gate")["id"].as_u64().unwrap();
    let agent = api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": a, "verdict": "accepted"}));
    assert_eq!(code_of(agent), code::REFUSED);
    assert_eq!(state_in(&accepted), "proposed");

    // The owner's accepted approves; the rest of the file is as it was.
    app.review_resolve(a, crate::app::review::State::Accepted, None).unwrap();
    assert_eq!(state_in(&accepted), "approved");
    assert_eq!(
        std::fs::read_to_string(&accepted).unwrap(),
        card_text("accepted-gate", "approved")
    );

    // Changes asked sends the card back to measured; discarded retires it.
    let b = add(&mut api, &mut app, "asked-gate")["id"].as_u64().unwrap();
    let got = call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": b, "verdict": "changes_asked", "comment": "The opening is too wide"}));
    assert_eq!(got["state"], "changes_asked");
    assert_eq!(state_in(&asked), "measured");
    let c = add(&mut api, &mut app, "dropped-gate")["id"].as_u64().unwrap();
    call(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": c, "verdict": "discarded"}));
    assert_eq!(state_in(&dropped), "retired");

    // The item names the card, and an approved card takes no second review.
    let item = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": a}));
    assert_eq!((item["kind"].as_str(), item["target"]["card"].as_str()), (Some("reference"), Some("accepted-gate")));
    let again = api.call(
        &mut app,
        m::REVIEW_ADD,
        json!({"kind": "reference", "title": "Again", "note": "n", "target": {"card": "accepted-gate"}}),
    );
    assert_eq!(code_of(again), code::INVALID_PARAMS);
}

/// The card page, drawn headless: no overlap, cut-off or unreachable
/// widget. Skipped (NO_GPU) on a machine with no renderer.
#[test]
fn the_card_page_draws_with_no_findings() {
    let t = Temp::new("reference-page");
    let mut app = app(&t);
    let mut api = Api::new();
    let cards = t.path("cards");
    app.reference.dir = Some(cards.clone());
    write_card(&cards, "steel-gate", "proposed");
    // The fixture's level opens first: its first frame starts the chain at
    // the scenario, so the card opens after it, as a person's click does.
    app.sync_bench();
    app.reference_open("steel-gate");
    let out = t.path("card.png");
    let params = json!({"size": [1440, 900], "out": out.display().to_string()});
    let got = match api.call(&mut app, m::SHELL_CAPTURE, params) {
        Ok(got) => got,
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("{e}"),
    };
    assert!(out.exists());
    let windows = got["windows"].as_array().unwrap();
    assert!(windows.iter().any(|w| w["name"].as_str().is_some_and(|n| n.ends_with("###screen-reading"))), "{got}");
    assert_eq!(got["findings"].as_array().unwrap().len(), 0, "{}", got["findings"]);
}

#[test]
fn the_article_opens_its_card_and_back_returns_to_the_article() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
    let t = Temp::new("reference-reader");
    let mut app = app(&t);
    super::reference_articles_tests::setup(&t);
    let cards = t.path("out/cards");
    write_card(&cards, "steel-gate", "proposed");
    app.reference.dir = Some(cards);
    app.sync_bench();
    app.article_open("steel-plate");
    h.capture(&mut app, 4).unwrap();
    let click = |name: &str| Step::Click(name.into(), Button::Left);
    h.step(&mut app, &click("##article-card-steel-gate")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.frame.chain.current().unwrap().address.to_string(), "reference:steel-gate");
    h.step(&mut app, &click("###card-plan")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(app.reference.plan.contains("steel-gate"));
    h.step(&mut app, &click("##reading-back")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.frame.chain.current().unwrap().address.to_string(), "article:steel-plate");
    h.scene.find("##article-card-steel-gate").unwrap();
}
