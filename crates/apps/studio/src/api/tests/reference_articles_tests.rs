//! The encyclopedia's methods (`reference.articles`, `.article`,
//! `.articles.check`) and `reference.brief`'s `articles`, over invented
//! articles in a temporary cards directory.

use std::path::Path;

use super::*;

const PLATE: &str = "---\ntitle: Steel plate\nfaction: human\nkind: aesthetic\nsummary: Plain steel plates.\nsee_also: [hall]\ncards: [steel-gate]\nsources:\n  - title: A Talk\n    author: A. Person\n    date: 2004\n    url: https://example.test/talk\n---\nPlates beside the [[hall|big hall]] and the [[ghost]].\n\n## Look\n\n- Plain **steel** plates\n- Hazard stripes, never warm lights\n\n## Notes\n\nNot a rule.\n";
const HALL: &str = "---\ntitle: Hall\nfaction: covenant\nkind: place\nsummary: A hall.\n---\nSee [[steel-plate]].\n";

fn write(dir: &Path, folder: &str, slug: &str, text: &str) {
    let file = dir.join("encyclopedia").join(folder).join(format!("{slug}.md"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// The `reference.article*` examples' articles, in `$OUT/cards/encyclopedia`.
pub(super) fn setup(t: &Temp) {
    write(&t.path("out/cards"), "human", "steel-plate", PLATE);
    write(&t.path("out/cards"), "covenant", "hall", HALL);
}

#[test]
fn the_encyclopedia_lists_reads_and_checks_over_invented_articles() {
    let t = Temp::new("reference-articles");
    let mut app = app(&t);
    let mut api = Api::new();
    let dir = t.path("cards");
    write(&dir, "human", "steel-plate", PLATE);
    write(&dir, "covenant", "hall", HALL);
    let dir = dir.display().to_string();

    let all = call(&mut api, &mut app, m::REFERENCE_ARTICLES, json!({"dir": dir}));
    let slugs: Vec<&str> = all["articles"].as_array().unwrap().iter().map(|a| a["slug"].as_str().unwrap()).collect();
    assert_eq!(slugs, ["hall", "steel-plate"]);
    assert_eq!(all["total"], 2);
    let human = call(&mut api, &mut app, m::REFERENCE_ARTICLES, json!({"dir": dir, "faction": "human", "query": "PLAIN steel"}));
    assert_eq!(human["articles"][0]["title"], "Steel plate");
    assert_eq!(human["total"], 1);
    let none = call(&mut api, &mut app, m::REFERENCE_ARTICLES, json!({"dir": dir, "kind": "weapon"}));
    assert_eq!(none["total"], 0);
    for bad in [json!({"dir": dir, "faction": "shared"}), json!({"dir": dir, "kind": "gadget"})] {
        assert_eq!(code_of(api.call(&mut app, m::REFERENCE_ARTICLES, bad)), code::INVALID_PARAMS);
    }

    let a = call(&mut api, &mut app, m::REFERENCE_ARTICLE, json!({"slug": "steel-plate", "dir": dir}));
    assert_eq!(a["front"]["kind"], "aesthetic");
    assert_eq!(a["front"]["sources"][0]["author"], "A. Person");
    assert!(a["body"].as_str().unwrap().starts_with("Plates beside"));
    assert_eq!(a["links"][0], json!({"slug": "hall", "title": "Hall", "faction": "covenant", "kind": "place", "resolved": true}));
    assert_eq!(a["links"][1]["resolved"], false);
    assert_eq!(a["see_also"][0]["slug"], "hall");
    assert_eq!(a["backlinks"][0]["slug"], "hall");
    assert_eq!(a["look"], json!(["- Plain steel plates", "- Hazard stripes, never warm lights"]));
    // No cards in this directory: the cited one is not known.
    assert_eq!(a["cards"], json!([{"id": "steel-gate", "known": false}]));
    let e = api.call(&mut app, m::REFERENCE_ARTICLE, json!({"slug": "steel", "dir": dir})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("near: steel-plate"), "{}", e.message);

    let check = call(&mut api, &mut app, m::REFERENCE_ARTICLES_CHECK, json!({"dir": dir}));
    assert_eq!(check["ok"], false);
    assert_eq!(check["checked"], 2);
    let found: Vec<(&str, &str)> =
        check["problems"].as_array().unwrap().iter().map(|p| (p["slug"].as_str().unwrap(), p["check"].as_str().unwrap())).collect();
    assert_eq!(found, [("steel-plate", "broken-link"), ("steel-plate", "unknown-card")]);
}

#[test]
fn no_encyclopedia_directory_is_an_empty_encyclopedia() {
    let t = Temp::new("reference-articles-none");
    let mut app = app(&t);
    let mut api = Api::new();
    let dir = t.path("cards").display().to_string();
    let all = call(&mut api, &mut app, m::REFERENCE_ARTICLES, json!({"dir": dir}));
    assert_eq!(all["total"], 0);
    assert_eq!(call(&mut api, &mut app, m::REFERENCE_ARTICLES_CHECK, json!({"dir": dir}))["ok"], true);
}

#[test]
fn a_brief_carries_the_look_rules_of_the_articles_it_is_asked_for() {
    let t = Temp::new("reference-articles-brief");
    let mut app = app(&t);
    let mut api = Api::new();
    let dir = t.path("cards");
    write(&dir, "human", "steel-plate", PLATE);
    write(&dir, "covenant", "hall", HALL);
    let dir = dir.display().to_string();
    let b = call(
        &mut api,
        &mut app,
        m::REFERENCE_BRIEF,
        json!({"for": "image", "cards": [], "articles": ["steel-plate", "hall", "ghost"], "dir": dir}),
    );
    assert_eq!(b["articles"], json!(["steel-plate"]));
    assert_eq!(b["text"], "Steel plate (human aesthetic, look):\n- Plain steel plates\n- Hazard stripes, never warm lights");
    assert_eq!(b["dropped"][0], json!({"id": "article:hall", "why": "hall has no ## Look section"}));
    assert_eq!(b["dropped"][1], json!({"id": "article:ghost", "why": "no article ghost"}));
    let bad = api.call(&mut app, m::REFERENCE_BRIEF, json!({"for": "image", "articles": "steel-plate", "dir": dir}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}
