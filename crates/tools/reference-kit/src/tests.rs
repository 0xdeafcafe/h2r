//! Invented cards: the good one passes every check, and each check fails
//! on a fixture that breaks only its rule. Two index builds over the same
//! files are equal.

use serde_json::{Value, json};

use crate::card::{Card, Receipt, Row};
use crate::check::{Context, Resolver, StarterOnly, check_card, check_set, has_coordinates, names_a_level};
use crate::index::{Index, Loaded};
use crate::join::join;

/// A card that breaks nothing: invented, named for a role.
fn good() -> Value {
    json!({
        "id": "steel-gate",
        "kind": "assembly",
        "faction": "shared",
        "title": "Steel gate",
        "applies_to": {"game": "Halo 2", "edition": "Xbox", "use": ["base"]},
        "state": "proposed",
        "evidence": [
            {"type": "published", "title": "A Talk", "author": "A. Person", "url": "https://example.com/talk",
             "section": "Gates", "observation": "plain plates around a narrow opening"},
            {"type": "local", "map": "invented_map", "bsp": 0, "tags": ["starter/steel_floor", "shad:invented\\floor"]}
        ],
        "captures": [
            {"id": "context", "method": "view.snapshot", "params": {"size": [640, 360]}, "lighting": "game"},
            {"id": "elevation", "method": "view.snapshot", "params": {"projection": "ortho", "axis": "-y", "span": 12}, "lighting": "flat"},
            {"id": "swatch", "method": "shader.preview", "params": {"rig": "neutral", "shape": "quad"}}
        ],
        "values": {
            "opening_width": {"value": 1.6, "unit": "wu", "source": "authored"},
            "opening_share": {"key": "elevation.opening_share", "unit": "share", "source": "measured"},
            "accent_share": {"key": "context.accent_share", "unit": "share", "source": "estimated"}
        },
        "feels": "heavy plate and a narrow opening",
        "rules": [
            {"text": "The opening is {opening_share} of the wall, {opening_width} wide", "uses": ["opening_share", "opening_width"]},
            {"text": "Accent strips stay under {accent_share} of any view", "uses": ["accent_share"]},
            {"text": "Supports stand outside the clear passage, 30 degrees or more off vertical", "uses": []}
        ],
        "avoid": ["warm lights"],
        "swaps": [],
        "bindings": {"floor": "starter/steel_floor", "wall": "shad:invented\\wall", "fallback": "dev"},
        "params": {},
        "preserve": ["route clearance"],
        "check": ["both routes stay walkable"],
        "review": {"item": null, "by": null, "application": null},
        "index_revision": null
    })
}

struct Machine {
    starters: Vec<String>,
}

impl Resolver for Machine {
    fn starter(&self, name: &str) -> bool {
        self.starters.iter().any(|s| s == name)
    }
    fn shad(&self, map: &str, path: &str) -> Option<bool> {
        (map == "invented_map").then(|| path == "invented\\floor" || path == "invented\\wall")
    }
    fn tag(&self, map: &str, tag: &str) -> Option<bool> {
        (map == "invented_map").then(|| tag == "shad:invented\\floor")
    }
}

fn machine() -> Machine {
    Machine { starters: vec!["steel_floor".into()] }
}

fn card(v: &Value) -> Card {
    Card::parse(&v.to_string()).expect("an invented card reads")
}

/// The checks that fail on `v`, as `check` names, sorted and unique.
fn failing(v: &Value, rows: Option<&[Row]>, receipt: Option<&Receipt>) -> Vec<&'static str> {
    let m = machine();
    let ctx = Context { resolver: &m, measures: rows, receipt, disc: Some("disc-a"), renderer: Some("r1") };
    let mut names: Vec<_> = check_card(&card(v), &ctx).problems.iter().map(|p| p.check).collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn row(key: &str, source: &str, method: &str, capture: Option<&str>) -> Row {
    serde_json::from_value(json!({
        "key": key, "value": 0.4, "unit": "share", "source": source, "method": method,
        "capture": capture, "region": null, "note": null
    }))
    .unwrap()
}

#[test]
fn the_good_card_passes_every_check() {
    assert_eq!(failing(&good(), None, None), Vec::<&str>::new());
    let rows = [row("elevation.opening_share", "measured", "geometry.read", None)];
    let receipt: Receipt = serde_json::from_value(json!({"disc": "disc-a", "renderer": "r1", "captures": []})).unwrap();
    assert_eq!(failing(&good(), Some(&rows), Some(&receipt)), Vec::<&str>::new());
}

#[test]
fn source_fails_on_a_value_with_no_source_and_on_an_authored_key() {
    let mut v = good();
    v["values"]["opening_width"] = json!({"value": 1.6, "unit": "wu"});
    assert_eq!(failing(&v, None, None), ["source"]);
    let mut v = good();
    v["values"]["opening_width"] = json!({"key": "x.y", "unit": "wu", "source": "authored"});
    assert_eq!(failing(&v, None, None), ["source"]);
}

#[test]
fn measured_fails_on_a_pixel_sample_of_a_perspective_capture() {
    let rows = [row("context.accent_share", "measured", "reference.sample", Some("context"))];
    assert_eq!(failing(&good(), Some(&rows), None), ["measured"]);
    // The orthographic elevation and the neutral swatch are fine; so is a tag read.
    let fine = [
        row("elevation.opening_share", "measured", "reference.sample", Some("elevation")),
        row("swatch.mean", "measured", "reference.sample", Some("swatch")),
        row("context.accent_share", "estimated", "reference.sample", Some("context")),
    ];
    assert_eq!(failing(&good(), Some(&fine), None), Vec::<&str>::new());
}

#[test]
fn rules_fail_on_count_length_numbers_and_coordinates() {
    let mut v = good();
    v["rules"].as_array_mut().unwrap().pop();
    assert_eq!(failing(&v, None, None), ["rules"]);

    let mut v = good();
    v["rules"][2]["text"] = json!("x".repeat(131) + " 3");
    assert_eq!(failing(&v, None, None), ["rules"]);

    let mut v = good();
    v["rules"][2]["text"] = json!("Supports stand outside the clear passage");
    assert_eq!(failing(&v, None, None), ["rules"]);

    let mut v = good();
    v["rules"][2]["text"] = json!("Put the post at (12.5, -3, 0) by the door");
    assert_eq!(failing(&v, None, None), ["rules"]);

    let mut v = good();
    v["rules"][0]["uses"] = json!(["not_a_value"]);
    assert_eq!(failing(&v, None, None), ["rules"]);
}

#[test]
fn coordinates_are_found_and_shares_are_not() {
    assert!(has_coordinates("at (1, 2, 3) near"));
    assert!(has_coordinates("at [1.5, -2] near"));
    assert!(has_coordinates("where x = 4 meets"));
    assert!(!has_coordinates("the opening is 40 % of the wall (about half)"));
    assert!(!has_coordinates("a 30 degree lean, 1.6 wu wide"));
}

#[test]
fn bindings_fail_on_an_unknown_starter_and_a_shader_not_on_the_map() {
    let mut v = good();
    v["bindings"]["floor"] = json!("starter/not_a_material");
    assert_eq!(failing(&v, None, None), ["bindings"]);
    let mut v = good();
    v["bindings"]["wall"] = json!("shad:invented\\missing");
    assert_eq!(failing(&v, None, None), ["bindings"]);
    let mut v = good();
    v["bindings"]["wall"] = json!("plain-text");
    assert_eq!(failing(&v, None, None), ["bindings"]);
}

#[test]
fn a_shader_on_an_unreadable_map_is_skipped_not_failed() {
    let only = StarterOnly(&["steel_floor".to_owned()]);
    let ctx = Context { resolver: &only, measures: None, receipt: None, disc: None, renderer: None };
    let report = check_card(&card(&good()), &ctx);
    assert!(report.ok(), "{:?}", report.problems);
    assert!(report.skipped.iter().any(|s| s.check == "bindings"));
    assert!(report.skipped.iter().any(|s| s.check == "evidence"));
}

#[test]
fn evidence_fails_on_a_published_entry_without_an_author_and_an_unresolved_tag() {
    let mut v = good();
    v["evidence"][0]["author"] = json!("");
    assert_eq!(failing(&v, None, None), ["evidence"]);
    let mut v = good();
    v["evidence"][1]["tags"] = json!(["shad:invented\\gone"]);
    assert_eq!(failing(&v, None, None), ["evidence"]);
    let mut v = good();
    // With no evidence a `shad:` binding has no map to resolve on, which is
    // the bindings check's own finding: bind only starters here.
    v["evidence"] = json!([]);
    v["bindings"] = json!({"floor": "starter/steel_floor"});
    assert_eq!(failing(&v, None, None), ["evidence"]);
}

#[test]
fn repo_fails_on_a_number_under_a_measured_value() {
    let mut v = good();
    v["values"]["opening_share"]["value"] = json!(0.4);
    assert_eq!(failing(&v, None, None), ["repo"]);
}

#[test]
fn repo_fails_on_a_png_or_measures_file_under_the_cards_directory() {
    let dir = std::env::temp_dir().join(format!("reference-kit-repo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shared/steel-gate/captures")).unwrap();
    std::fs::write(dir.join("shared/steel-gate.card.json"), good().to_string()).unwrap();
    let loaded = crate::index::load(&dir).unwrap();
    assert!(check_set(&loaded, &dir).ok());
    std::fs::write(dir.join("shared/steel-gate/captures/context.png"), b"png").unwrap();
    std::fs::write(dir.join("shared/steel-gate/measures.json"), b"[]").unwrap();
    let report = check_set(&loaded, &dir);
    assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
    assert!(report.problems.iter().all(|p| p.check == "repo"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_fail_on_a_retail_level_in_an_id_or_a_key() {
    let mut v = good();
    v["id"] = json!("steel-zanzibar-gate");
    assert_eq!(failing(&v, None, None), ["names"]);
    let mut v = good();
    let w = v["values"]["opening_width"].take();
    v["values"].as_object_mut().unwrap().remove("opening_width");
    v["values"]["midship_width"] = w;
    v["rules"][0]["uses"] = json!(["opening_share"]);
    v["rules"][0]["text"] = json!("The opening is {opening_share} of the wall, {midship_width} wide");
    assert_eq!(failing(&v, None, None), ["names"]);
    assert!(names_a_level("08a_deltacliffs"));
    assert!(names_a_level("human-oldmombasa-street"));
    assert!(!names_a_level("forerunner-industrial-intake"));
}

#[test]
fn an_id_is_its_files_stem_and_unique() {
    let a = good().to_string();
    let loaded = Loaded::from_texts(&[("shared/other.card.json", &a), ("shared/steel-gate.card.json", &a)]);
    let dir = std::env::temp_dir().join("reference-kit-no-such-dir");
    let report = check_set(&loaded, &dir);
    let texts: Vec<_> = report.problems.iter().map(|p| p.text.as_str()).collect();
    assert!(texts.iter().any(|t| t.contains("not its file's stem")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("more than one card")), "{texts:?}");
}

#[test]
fn stale_fails_on_another_disc_or_renderer() {
    let other_disc: Receipt = serde_json::from_value(json!({"disc": "disc-b", "renderer": "r1", "captures": []})).unwrap();
    assert_eq!(failing(&good(), None, Some(&other_disc)), ["stale"]);
    let other_renderer: Receipt = serde_json::from_value(json!({
        "disc": "disc-a", "renderer": "r1",
        "captures": [{"id": "context", "method": "view.snapshot", "params": {}, "renderer": "r0", "png": "context.png", "sha256": "00"}]
    }))
    .unwrap();
    assert_eq!(failing(&good(), None, Some(&other_renderer)), ["stale"]);
}

#[test]
fn two_index_builds_are_equal_and_a_changed_card_moves_the_revision() {
    let a = good().to_string();
    let mut second = good();
    second["id"] = json!("steel-hall");
    second["faction"] = json!("human");
    let b = second.to_string();
    let files = [("shared/steel-gate.card.json", a.as_str()), ("human/steel-hall.card.json", b.as_str())];
    // The order the files are handed over does not matter: paths sort.
    let one = Index::build(&Loaded::from_texts(&files));
    let two = Index::build(&Loaded::from_texts(&[files[1], files[0]]));
    assert_eq!(one, two);
    assert_eq!(one.to_json(), two.to_json());
    assert_eq!(one.cards[0].id, "steel-hall");
    assert_eq!(one.by_faction["human"], ["steel-hall"]);
    assert_eq!(one.by_binding["starter/steel_floor"], ["steel-hall", "steel-gate"]);

    let mut changed = good();
    changed["feels"] = json!("a different line");
    let c = changed.to_string();
    let three = Index::build(&Loaded::from_texts(&[("shared/steel-gate.card.json", &c), files[1]]));
    assert_ne!(one.revision, three.revision);
}

#[test]
fn a_card_that_does_not_read_is_listed_unreadable_and_moves_the_revision() {
    let a = good().to_string();
    let with = Index::build(&Loaded::from_texts(&[("shared/steel-gate.card.json", &a), ("shared/broken.card.json", "{")]));
    let without = Index::build(&Loaded::from_texts(&[("shared/steel-gate.card.json", &a)]));
    assert_eq!(with.unreadable.len(), 1);
    assert_ne!(with.revision, without.revision);
}

#[test]
fn a_join_puts_numbers_in_and_names_what_is_missing() {
    let c = card(&good());
    let none = join(&c, None);
    assert_eq!(none.missing, ["context.accent_share", "elevation.opening_share"]);
    assert_eq!(none.rules[0], "The opening is <elevation.opening_share> of the wall, 1.6 wu wide");
    let rows = [row("elevation.opening_share", "measured", "geometry.read", None), row("context.accent_share", "estimated", "reference.sample", Some("context"))];
    let all = join(&c, Some(&rows));
    assert!(all.missing.is_empty());
    assert_eq!(all.rules[0], "The opening is 40 % of the wall, 1.6 wu wide");
    assert_eq!(all.rules[1], "Accent strips stay under ~40 % of any view");
}
