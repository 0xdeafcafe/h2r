//! The inventory over invented maps of three games: an exact, a
//! normalised and a fuzzy match, a subtitle two tags claim, a tag with two
//! candidates, a transcribed clip, a subtitle no tag has, and the drops.

use super::*;
use crate::voice::fake::{FakeLines, FakeMap, Sound as Fake};

const L01: &str = r"sound\dialog\levels\l01\mission\";

fn voice(seconds: f64) -> Vec<Fake> {
    vec![Fake::Voice { f0: 200.0, seconds }]
}

fn sub(name: &str, text: &str) -> (String, String) {
    (name.into(), text.into())
}

pub(crate) fn three_games() -> FakeLines {
    FakeLines {
        maps: vec![
            FakeMap {
                name: "test_a".into(),
                sounds: vec![
                    (format!("{L01}l01_0010_cor"), voice(4.0)),
                    (format!("{L01}l01_0020_cor"), voice(5.0)),
                    (format!("{L01}l01_0030_cor"), voice(3.0)),
                    (r"sound\dialog\levels\l01\a\l01_0040_cor".into(), voice(3.0)),
                    (r"sound\dialog\levels\l01\b\l01_0040_cor".into(), voice(3.0)),
                    (format!("{L01}l01_0050_jon"), voice(3.0)),
                    (format!("{L01}grunt_short"), voice(0.4)),
                ],
                subtitles: vec![
                    sub("l01_0010_cor", "Hold on, Chief."),
                    sub("L01_0020_COR", "Second line."),
                    sub("l01_0030_cr", "Third line."),
                    sub("l01_0040_cor", "Shared line."),
                    sub("l01_0050_jon", "First take."),
                    sub("L01_0050_JON", "Second take."),
                    sub("l01_0990_cor", "Never said."),
                ],
                broken: false,
            },
            FakeMap {
                name: "halo1_a30".into(),
                sounds: vec![
                    (r"halo1\sound\dialog\a30\a30_0010_cor".into(), voice(3.0)),
                    (r"halo1\sound\dialog\a30\radio\a30_0020_cor".into(), voice(3.0)),
                ],
                subtitles: Vec::new(),
                broken: false,
            },
            FakeMap {
                name: "halo3_010_jungle".into(),
                sounds: vec![
                    (r"halo3\sound\dialog\010_jungle\mission\l010_0010_jon".into(), voice(2.0)),
                    (r"halo3\sound\dialog\010_jungle\mission\l010_0020_jon".into(), vec![Fake::Silent]),
                ],
                subtitles: Vec::new(),
                broken: false,
            },
        ],
    }
}

pub(crate) fn games() -> Vec<GameOf> {
    let g = |key: &str, name: &str, prefix: &str| GameOf { key: key.into(), name: name.into(), prefix: prefix.into() };
    vec![g("halo2", "Halo 2", ""), g("halo1", "Halo: Combat Evolved", r"halo1\"), g("halo3", "Halo 3", r"halo3\")]
}

fn game_of(map: &str) -> usize {
    if map.starts_with("halo1_") {
        1
    } else if map.starts_with("halo3_") {
        2
    } else {
        0
    }
}

fn run() -> Inventory {
    let mut known = Known::new();
    known.insert(
        dataset::clip_id(&format!("{L01}l01_0030_cor"), 0),
        (TextFrom::Asr, Some("Heard by the Whisper.".into())),
    );
    let mut seen = Vec::new();
    let inv = survey(
        &mut three_games(),
        &games(),
        &game_of,
        &known,
        &Filter::default(),
        &mut |done, total, map| seen.push((done, total, map.to_owned())),
    )
    .unwrap();
    assert_eq!(seen.first(), Some(&(0, 3, "test_a".to_owned())));
    assert_eq!(seen.last(), Some(&(3, 3, String::new())));
    inv
}

fn game<'a>(v: &'a Value, key: &str) -> &'a Value {
    v["games"].as_array().unwrap().iter().find(|g| g["game"] == key).unwrap()
}

#[test]
fn inventory_splits_three_games_by_text_source_and_match_kind() {
    let inv = run();
    let v = inv.json(&Query::default());
    let h2 = game(&v, "halo2");
    assert_eq!(h2["maps"], 1);
    assert_eq!(h2["clips"], 7);
    assert_eq!(h2["kept"]["clips"], 6);
    assert_eq!(h2["text"]["subtitle"]["clips"], 5);
    assert_eq!(h2["text"]["asr"]["clips"], 1);
    assert_eq!(h2["text"]["pending"]["clips"], 0);
    let a = &h2["alignment"];
    assert_eq!((a["exact"].as_u64(), a["normalised"].as_u64(), a["fuzzy"].as_u64()), (Some(4), Some(1), Some(1)));
    assert_eq!(a["unmatched_clips"], 0);
    assert_eq!(a["ambiguous_tags"], 1);
    assert_eq!(a["subtitles"], 7);
    assert_eq!(a["unmatched_subtitles"], 1);
    assert_eq!(a["contested_subtitles"], 1);
    assert_eq!(h2["coverage"]["by_count"], 0.833);
    assert!(h2["coverage"]["by_seconds"].as_f64().unwrap() > 0.8);
    assert_eq!(h2["dropped"]["too_short"], 1);

    let h1 = game(&v, "halo1");
    assert_eq!(h1["name"], "Halo: Combat Evolved");
    assert_eq!(h1["kept"]["clips"], 1);
    assert_eq!(h1["text"]["pending"]["clips"], 1);
    assert_eq!(h1["dropped"]["radio"], 1);
    assert_eq!(h1["coverage"]["by_seconds"], 0.0);

    let h3 = game(&v, "halo3");
    assert_eq!(h3["kept"]["clips"], 1);
    assert_eq!(h3["dropped"]["silent"], 1);

    assert_eq!(v["total"]["clips"], 11);
    assert_eq!(v["total"]["maps"], 3);
    let johnson: Vec<&Value> = v["characters"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["character"] == "johnson")
        .collect();
    assert_eq!(johnson.len(), 2, "Johnson in Halo 2 and Halo 3: {johnson:?}");
    assert!(v["maps"].as_array().unwrap().iter().any(|m| m["map"] == "halo1_a30" && m["game"] == "halo1"));
}

#[test]
fn inventory_lists_ambiguous_pairs_with_paths_names_and_scores() {
    let inv = run();
    let v = inv.json(&Query { ambiguous_only: true, ..Query::default() });
    let items = v["rows"]["items"].as_array().unwrap();
    assert_eq!(v["rows"]["list"], "ambiguous");
    let tag = items.iter().find(|r| r["kind"] == "tag").unwrap();
    assert_eq!(tag["tag"], format!("{L01}l01_0050_jon"));
    let names: Vec<&str> = tag["candidates"].as_array().unwrap().iter().map(|c| c["string_id"].as_str().unwrap()).collect();
    assert_eq!(names, ["l01_0050_jon", "L01_0050_JON"]);
    assert_eq!(tag["candidates"][1]["kind"], "normalised");
    let shared = items.iter().find(|r| r["kind"] == "subtitle").unwrap();
    assert_eq!(shared["string_id"], "l01_0040_cor");
    assert_eq!(shared["claimed_by"].as_array().unwrap().len(), 2);
    assert_eq!(shared["claimed_by"][0]["score"], 1.0);
    // Only the ambiguous tag's clip counts.
    assert_eq!(v["total"]["clips"], 1);

    let fuzzy = inv.detail(&format!("{L01}l01_0030_cor"), 0).unwrap();
    assert_eq!(fuzzy["match"]["kind"], "fuzzy");
    assert_eq!(fuzzy["match"]["string_id"], "l01_0030_cr");
    assert_eq!(fuzzy["match"]["score"], 0.9);
}

#[test]
fn inventory_unmatched_filters_and_paging() {
    let inv = run();
    let v = inv.json(&Query { list: List::UnmatchedSubtitles, ..Query::default() });
    let ids: Vec<&Value> = v["rows"]["items"].as_array().unwrap().iter().map(|r| &r["string_id"]).collect();
    assert_eq!(ids, ["l01_0990_cor"]);
    let v = inv.json(&Query { list: List::UnmatchedClips, ..Query::default() });
    assert_eq!(v["rows"]["total"], 2, "the Halo 1 and Halo 3 clips have no subtitle");

    let asr = inv.json(&Query { text: Some(TextFrom::Asr), ..Query::default() });
    assert_eq!(asr["total"]["kept"]["clips"], 1);
    let h3 = inv.json(&Query { game: Some("Halo 3".into()), character: Some("johnson".into()), ..Query::default() });
    assert_eq!(h3["games"].as_array().unwrap().len(), 1);
    assert_eq!(h3["total"]["clips"], 2);

    let page = inv.json(&Query { offset: 1, limit: 2, ..Query::default() });
    assert_eq!(page["rows"]["total"], 11);
    assert_eq!(page["rows"]["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["rows"]["items"][0]["tag"], format!("{L01}l01_0020_cor"));
}

#[test]
fn inventory_keeps_texts_out_of_the_aggregate() {
    let inv = run();
    for q in [
        Query::default(),
        Query { ambiguous_only: true, ..Query::default() },
        Query { list: List::UnmatchedSubtitles, ..Query::default() },
    ] {
        let s = inv.json(&q).to_string();
        for text in ["Hold on", "Heard by the Whisper", "Never said", "Shared line", "Second take"] {
            assert!(!s.contains(text), "{text:?} in {s}");
        }
    }
    let one = inv.detail(&format!("{L01}l01_0010_cor"), 0).unwrap();
    assert_eq!(one["text"], "Hold on, Chief.");
    assert_eq!(one["text_from"], "subtitle");
    let heard = inv.detail(&format!("{L01}l01_0030_cor"), 0).unwrap();
    assert_eq!(heard["text"], "Heard by the Whisper.");
    assert_eq!(heard["text_from"], "asr");
    // The builder pairs the last of two same-named subtitles.
    let two = inv.detail(&format!("{L01}l01_0050_jon"), 0).unwrap();
    assert_eq!(two["paired"], "L01_0050_JON");
    assert_eq!(two["text"], "Second take.");
    assert!(inv.detail(r"sound\dialog\nowhere", 0).is_none());
}
