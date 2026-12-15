//! Slices 3 and 5 of docs/apps/studio/visual-bible.md over invented data:
//! a synthetic picture's colour shares, an invented structure's areas, the
//! measure door, a brief cut twice to the same bytes, and the sources
//! catalogue searched.

use serde_json::{Value, json};

use crate::brief::{self, Ask, Brief, For};
use crate::card::{Card, Row};
use crate::index::Loaded;
use crate::measure;
use crate::sample::{Rect, Rgba};
use crate::sources;
use crate::survey::{Aabb, survey};

/// 8 by 8: the top six rows red, the bottom two blue, and the last pixel
/// fully transparent (left out of every share).
fn red_over_blue() -> Vec<u8> {
    let mut px = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            let c = if y < 6 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
            let c = if (x, y) == (7, 7) { [0, 255, 0, 0] } else { c };
            px.extend_from_slice(&c);
        }
    }
    px
}

#[test]
fn a_synthetic_pictures_palette_has_its_shares() {
    let px = red_over_blue();
    let img = Rgba { width: 8, height: 8, pixels: &px };
    let p = img.palette(img.all(), 4);
    // Two colours only, however many are asked for: 48 red of 63 opaque.
    assert_eq!(p.len(), 2, "{p:?}");
    assert_eq!(p[0].srgb, "#ff0000");
    assert_eq!(p[0].pixels, 48);
    assert!((p[0].share - 48.0 / 63.0).abs() < 1e-12);
    assert_eq!(p[1].srgb, "#0000ff");
    assert!((p[0].share + p[1].share - 1.0).abs() < 1e-12);
    // A region of the top rows is all red; one across the seam is half.
    let top = img.inside(Rect::from_xywh([0, 0, 8, 4])).unwrap();
    assert_eq!(img.mean(top).as_deref(), Some("#ff0000"));
    let seam = img.inside(Rect::from_xywh([0, 4, 4, 4])).unwrap();
    let half = img.palette(seam, 2);
    assert_eq!(half.iter().map(|s| s.share).collect::<Vec<_>>(), [0.5, 0.5]);
    assert_eq!(img.mean(seam).as_deref(), Some("#800080"));
    // One colour asked for: everything joins the fullest bin.
    let one = img.palette(img.all(), 1);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].share, 1.0);
    assert_eq!(img.at(7, 7), Some([0, 255, 0, 0]));
    assert!(img.inside(Rect::from_xywh([4, 4, 5, 1])).is_err());
    assert!(img.inside(Rect::from_xywh([0, 0, 0, 1])).is_err());
}

/// A floor 4 by 2 and a wall 2 by 2 standing on its edge, two triangles each.
fn structure() -> Vec<(&'static str, [[f32; 3]; 3])> {
    vec![
        ("floor", [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 2.0, 0.0]]),
        ("floor", [[0.0, 0.0, 0.0], [4.0, 2.0, 0.0], [0.0, 2.0, 0.0]]),
        ("wall", [[0.0, 2.0, 0.0], [2.0, 2.0, 0.0], [2.0, 2.0, 2.0]]),
        ("wall", [[0.0, 2.0, 0.0], [2.0, 2.0, 2.0], [0.0, 2.0, 2.0]]),
        // Degenerate: no area, not counted.
        ("trim", [[1.0, 1.0, 0.0], [1.0, 1.0, 0.0], [2.0, 1.0, 0.0]]),
    ]
}

#[test]
fn an_invented_structures_areas_and_shares() {
    let s = survey(structure(), None, 10);
    assert!((s.area - 12.0).abs() < 1e-9);
    let names: Vec<_> = s.materials.iter().map(|m| m.shader.as_str()).collect();
    assert_eq!(names, ["floor", "wall"]);
    assert!((s.materials[0].area - 8.0).abs() < 1e-9);
    assert!((s.materials[0].share - 2.0 / 3.0).abs() < 1e-9);
    assert_eq!(s.materials[1].triangles, 2);
    let b = s.bounds.unwrap();
    assert_eq!((b.min, b.max), ([0.0, 0.0, 0.0], [4.0, 2.0, 2.0]));
    assert!(!s.truncated);
    // A box around the floor only: centroids decide.
    let floor = survey(structure(), Some(Aabb { min: [0.0, 0.0, -0.5], max: [4.0, 2.0, 0.5] }), 10);
    assert_eq!(floor.materials.len(), 1);
    assert_eq!(floor.materials[0].share, 1.0);
    // One listed, the share still of the whole.
    let one = survey(structure(), None, 1);
    assert!(one.truncated);
    assert!((one.materials[0].share - 2.0 / 3.0).abs() < 1e-9);
}

/// An invented card named for its role, in `state`, with its measured key.
fn card(id: &str, kind: &str, state: &str, uses: &[&str], feels: &str) -> Value {
    json!({
        "id": id,
        "kind": kind,
        "faction": "shared",
        "title": format!("Steel {id}"),
        "applies_to": {"game": "Halo 2", "edition": "Xbox", "use": uses},
        "state": state,
        "evidence": [{"type": "local", "map": "invented_map", "bsp": 0, "tags": []}],
        "captures": [
            {"id": "context", "method": "view.snapshot", "params": {"size": [64, 64]}, "lighting": "game"},
            {"id": "elevation", "method": "view.snapshot", "params": {"projection": "ortho", "axis": "-y", "span": 12}, "lighting": "flat"}
        ],
        "values": {
            "opening_width": {"value": 1.6, "unit": "wu", "source": "authored"},
            "opening_share": {"key": "elevation.opening_share", "unit": "share", "source": "measured"},
            "accent_share": {"key": "context.accent_share", "unit": "share", "source": "estimated"}
        },
        "feels": feels,
        "rules": [
            {"text": "The opening is {opening_share} of the wall, {opening_width} wide", "uses": ["opening_share", "opening_width"]},
            {"text": "Accent strips stay under {accent_share} of any view", "uses": ["accent_share"]},
            {"text": "Supports stand outside the clear passage, 30 degrees or more off vertical", "uses": []}
        ],
        "avoid": ["warm lights"],
        "bindings": {"floor": "starter/steel_floor"},
        "params": {"base.door_width": "opening_width"}
    })
}

fn rows() -> Vec<Row> {
    serde_json::from_value(json!([
        {"key": "context.accent_share", "value": 0.05, "unit": "share", "source": "estimated", "method": "reference.sample", "capture": "context"},
        {"key": "elevation.opening_share", "value": 0.4, "unit": "share", "source": "measured", "method": "geometry.survey"}
    ]))
    .unwrap()
}

fn row(v: Value) -> Row {
    serde_json::from_value(v).unwrap()
}

#[test]
fn the_measure_door_takes_only_what_the_card_names() {
    let c = Card::parse(&card("gate", "assembly", "proposed", &["base"], "plate").to_string()).unwrap();
    let ok = row(json!({"key": "elevation.opening_share", "value": 0.4, "unit": "share", "source": "measured", "method": "geometry.survey"}));
    let put = measure::put(&c, &[], ok.clone()).unwrap();
    assert_eq!(put, std::slice::from_ref(&ok));
    // The same key again replaces its row; rows stay sorted by key.
    let other = row(json!({"key": "context.accent_share", "value": 0.05, "unit": "share", "source": "estimated", "method": "reference.sample", "capture": "context"}));
    let both = measure::put(&c, &put, other).unwrap();
    assert_eq!(both.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["context.accent_share", "elevation.opening_share"]);
    let again = measure::put(&c, &both, row(json!({"key": "elevation.opening_share", "value": 0.5, "unit": "share", "source": "measured", "method": "geometry.survey"}))).unwrap();
    assert_eq!(again.len(), 2);
    assert_eq!(again[1].value, json!(0.5));
    let refused = |v: Value| measure::put(&c, &[], row(v)).unwrap_err();
    assert!(refused(json!({"key": "elevation.opening_share", "value": 0.4, "unit": "share", "source": "authored", "method": "x"})).starts_with("source"));
    assert!(refused(json!({"key": "nope", "value": 0.4, "unit": "share", "source": "measured", "method": "x"})).starts_with("key"));
    assert!(refused(json!({"key": "elevation.opening_share", "value": 0.4, "unit": "share", "source": "estimated", "method": "x"})).starts_with("source"));
    assert!(refused(json!({"key": "elevation.opening_share", "value": 0.4, "unit": "wu", "source": "measured", "method": "x"})).starts_with("unit"));
    assert!(refused(json!({"key": "elevation.opening_share", "value": 0.4, "unit": "inches", "source": "measured", "method": "x"})).starts_with("unit"));
    assert!(refused(json!({"key": "elevation.opening_share", "value": "big", "unit": "share", "source": "measured", "method": "x"})).starts_with("value"));
    // A measured pixel sample of the game-lit perspective frame is an estimate.
    let e = refused(json!({"key": "elevation.opening_share", "value": 0.4, "unit": "share", "source": "measured", "method": "reference.sample", "capture": "context"}));
    assert!(e.contains("perspective"), "{e}");
    // Of the orthographic elevation it is measured.
    let ortho = row(json!({"key": "elevation.opening_share", "value": 0.4, "unit": "share", "source": "measured", "method": "reference.sample", "capture": "elevation"}));
    assert!(measure::put(&c, &[], ortho).is_ok());
}

fn loaded(cards: &[Value]) -> Loaded {
    let texts: Vec<(String, String)> =
        cards.iter().map(|c| (format!("shared/{}.card.json", c["id"].as_str().unwrap()), c.to_string())).collect();
    let refs: Vec<(&str, &str)> = texts.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    Loaded::from_texts(&refs)
}

fn set() -> Vec<Value> {
    vec![
        card("gate", "assembly", "approved", &["base"], "heavy plate and a narrow opening"),
        card("yard", "space", "approved", &["base", "bridge"], "open ground ringed by plate"),
        card("plate", "material", "approved", &[], "grey plate, cool trim"),
        card("draft-hall", "assembly", "proposed", &["base"], "a long hall"),
        card("old-hall", "assembly", "retired", &["base"], "a hall"),
    ]
}

#[test]
fn a_frozen_brief_is_byte_equal_on_a_second_cut() {
    let have = |_: &str| Some(rows());
    let mut ask = Ask::new(For::Plan);
    ask.uses = vec!["base".into()];
    let first = brief::cut(&loaded(&set()), &have, &ask);
    let frozen = first.to_json();
    // Read again from the same files: the same bytes, the same digest.
    let second = brief::cut(&loaded(&set()), &have, &ask);
    assert_eq!(second.to_json(), frozen);
    assert_eq!(Brief::parse(&frozen).unwrap(), first);
    assert_eq!(first.sha256.len(), 64);
    assert_eq!(first.sha256, first.digest());
    // A hand-edited frozen brief no longer matches its digest.
    let tampered = frozen.replace("heavy plate", "light plate");
    assert!(Brief::parse(&tampered).unwrap_err().contains("does not match"));
    // A changed card moves the revision and so the brief.
    let mut moved = set();
    moved[0]["feels"] = json!("heavy plate");
    assert_ne!(brief::cut(&loaded(&moved), &have, &ask).sha256, first.sha256);

    // Order: space, then assembly, then material; approved only.
    assert_eq!(first.cards, ["yard", "gate", "plate"]);
    assert_eq!(first.index_revision, loaded(&set()).revision());
    assert!(first.text.starts_with("Steel yard (space, shared): open ground ringed by plate\n- The opening is 40 % of the wall, 1.6 wu wide"));
    assert!(first.text.contains("- Accent strips stay under ~5 % of any view"));
    assert!(first.text.contains("Avoid: warm lights"));
    assert_eq!(first.bindings["gate"]["floor"], "starter/steel_floor");
    assert_eq!(first.params["gate"]["base.door_width"], json!(1.6));
    let why = |b: &Brief, id: &str| b.dropped.iter().find(|d| d.id == id).map(|d| d.why.clone());
    assert!(why(&first, "draft-hall").unwrap().contains("allow_proposed"));
    assert!(why(&first, "old-hall").unwrap().contains("retired"));
    assert!(first.proposed.is_empty());
}

#[test]
fn a_brief_keeps_to_four_cards_the_budget_and_the_states() {
    let have = |_: &str| Some(rows());
    let mut many = set();
    for i in 0..4 {
        many.push(card(&format!("bay-{i}"), "assembly", "approved", &["base"], "a bay"));
    }
    let mut ask = Ask::new(For::Plan);
    ask.uses = vec!["base".into()];
    let b = brief::cut(&loaded(&many), &have, &ask);
    assert_eq!(b.cards.len(), brief::CARDS_MAX);
    assert!(b.dropped.iter().any(|d| d.why == "over 4 cards"));
    assert!(b.text.chars().count() <= brief::BUDGET_MAX);

    // A small budget holds the first card only.
    ask.budget = 300;
    let small = brief::cut(&loaded(&set()), &have, &ask);
    assert_eq!(small.cards, ["yard"]);
    assert!(small.dropped.iter().any(|d| d.why.starts_with("over the budget")));

    // allow_proposed takes the proposed card and says so in its text.
    let mut ask = Ask::new(For::Plan);
    ask.cards = Some(vec!["draft-hall".into(), "nope".into()]);
    ask.allow_proposed = true;
    let p = brief::cut(&loaded(&set()), &have, &ask);
    assert_eq!(p.cards, ["draft-hall"]);
    assert_eq!(p.proposed, ["draft-hall"]);
    assert!(p.text.starts_with("Steel draft-hall (assembly, shared, proposed):"));
    assert_eq!(p.dropped[0].why, "no such card");

    // Not measured here: dropped, never printed with a key in its place.
    let none = |_: &str| None;
    let bare = brief::cut(&loaded(&set()), &none, &Ask::new(For::Material));
    assert_eq!(bare.cards, Vec::<String>::new());
    assert!(bare.dropped.iter().any(|d| d.id == "plate" && d.why.contains("not measured")));

    // An image brief takes material and palette cards, and no bindings.
    let image = brief::cut(&loaded(&set()), &have, &Ask::new(For::Image));
    assert_eq!(image.cards, ["plate"]);
    assert!(image.bindings.is_empty() && image.params.is_empty());
    let mut ask = Ask::new(For::Image);
    ask.cards = Some(vec!["gate".into()]);
    assert!(brief::cut(&loaded(&set()), &have, &ask).dropped[0].why.contains("not briefed for image"));
}

#[test]
fn a_brief_never_carries_a_picture_a_path_or_a_digest() {
    assert_eq!(brief::leak("grey plate, cool trim"), None);
    assert_eq!(brief::leak("the opening is 40 % of the wall, 1/2 a jump"), None);
    assert!(brief::leak("like captures/context.png").is_some());
    assert!(brief::leak("see /Users/me/data/reference/abc/gate").is_some());
    assert!(brief::leak("from ~/Library/Caches/h2recomp").is_some());
    assert!(brief::leak(&"a".repeat(64)).is_some());
    let have = |_: &str| Some(rows());
    let mut bad = set();
    bad[2]["avoid"] = json!(["anything like context.png"]);
    let b = brief::cut(&loaded(&bad), &have, &Ask::new(For::Material));
    assert!(b.cards.is_empty());
    assert!(b.dropped[0].why.contains("picture"), "{:?}", b.dropped);
}

const CATALOGUE: &str = "\
# Sources

## Halo 2 (original Xbox target)

| # | Title | Author | URL | What it gives |
|---|---|---|---|---|
| H2-1 | Map Design 101 | A. Designer | https://example.com/maps | routes and orientation |
| H2-2 | An Art Feature | A. Painter | https://example.com/art | per-race design style |

Some prose between tables.

## Retro notes (post-Bungie recollections)

| Post | Date | What he says |
|---|---|---|
| A post | 2026-08-13 | Forerunner tech was metal, not stone |
";

#[test]
fn the_sources_catalogue_is_searched_by_every_word() {
    let all = sources::parse(CATALOGUE);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].id, "H2-1");
    assert_eq!(all[0].fields["URL"], "https://example.com/maps");
    assert_eq!(all[0].line, 7);
    assert!(!all[0].retro);
    assert!(all[2].retro);
    let art = sources::search(CATALOGUE, "RACE style");
    assert_eq!(art.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["H2-2"]);
    assert_eq!(sources::search(CATALOGUE, "forerunner metal")[0].section, "Retro notes (post-Bungie recollections)");
    assert!(sources::search(CATALOGUE, "routes zanzibar").is_empty());
    assert_eq!(sources::search(CATALOGUE, "").len(), 3);
}

/// The committed catalogue reads, holds rows and marks its retro notes.
#[test]
fn the_committed_catalogue_reads() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/reference/sources.md");
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let rows = sources::parse(&text);
    assert!(rows.len() > 20, "{} rows", rows.len());
    assert!(rows.iter().any(|r| r.retro));
    assert!(!rows.is_empty() && rows.iter().all(|r| !r.id.is_empty()));
    assert!(!sources::search(&text, "Halo 3 lighting").is_empty());
}
