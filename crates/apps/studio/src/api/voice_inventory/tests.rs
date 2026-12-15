//! `voice.inventory` over invented maps of three games, after a dataset
//! was built and one of its clips transcribed: the report, and every file
//! under the voices directory the same bytes after it.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::api::voice_clone::test_setup;
use crate::voice::dataset::{self, TextFrom};
use crate::voice::fake::FakeLines;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-inventory-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn call(api: &mut Api, app: &mut App, params: Value) -> Value {
    match api.call(app, m::VOICE_INVENTORY, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("voice.inventory {params}: {e}"),
    }
}

/// Every file under `dir`, by path, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

/// Cortana's dataset built from the invented maps, its first clip with no
/// text marked as transcribed, and two store games' maps added.
fn setup(t: &Temp) -> (App, String, usize) {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    test_setup(&mut app, false, true);
    let manifest = app.voices_dir().join("cortana").join(dataset::MANIFEST);
    let mut lines = dataset::read_manifest(&manifest).unwrap();
    let heard = lines.iter_mut().find(|l| l.text_from == TextFrom::Pending).expect("a clip to transcribe");
    heard.text_from = TextFrom::Asr;
    heard.text = Some("An invented transcript.".into());
    let tag = heard.source_tag.clone();
    let perm = heard.permutation;
    dataset::write_manifest(&manifest, &lines).unwrap();
    let store = crate::voice::inventory::tests::three_games();
    // The invented maps the dataset was built from, and the three games'.
    let mut both = FakeLines::sample();
    both.maps.extend(store.maps.into_iter().filter(|m| m.name != "test_a"));
    app.voices.lines = Some(std::sync::Arc::new(std::sync::Mutex::new(both)));
    (app, tag, perm)
}

#[test]
fn voice_inventory_reads_three_games_and_writes_nothing() {
    let t = Temp::new("three");
    let (mut app, heard, perm) = setup(&t);
    let voices = app.voices_dir();
    let before = files(&voices);
    assert!(before.keys().any(|p| p.ends_with(dataset::MANIFEST)));
    let mut api = Api::new();

    let v = call(&mut api, &mut app, json!({"wait": true}));
    assert_eq!(v["state"], "ready", "{v}");
    let keys: Vec<&str> = v["games"].as_array().unwrap().iter().map(|g| g["game"].as_str().unwrap()).collect();
    for k in ["halo1", "halo2", "halo3"] {
        assert!(keys.contains(&k), "{k} in {keys:?}");
    }
    let game = |k: &str| v["games"].as_array().unwrap().iter().find(|g| g["game"] == k).unwrap().clone();
    assert!(game("halo2")["text"]["subtitle"]["clips"].as_u64().unwrap() > 0);
    assert_eq!(game("halo2")["text"]["asr"]["clips"], 1, "the transcribed clip");
    assert_eq!(game("halo1")["text"]["pending"]["clips"], 1);
    assert_eq!(game("halo3")["dropped"]["silent"], 1);
    assert_eq!(v["maps_failed"].as_array().unwrap().len(), 1, "the broken map");

    // The transcript only in the one clip's detail.
    assert!(!v.to_string().contains("An invented transcript"));
    let d = call(&mut api, &mut app, json!({"detail": {"tag": heard, "perm": perm}, "text": "asr"}));
    assert_eq!(d["detail"]["text"], "An invented transcript.");
    assert_eq!(d["rows"]["total"], 1);
    assert_eq!(d["rows"]["items"][0]["tag"], heard.as_str());

    let amb = call(&mut api, &mut app, json!({"ambiguous_only": true, "game": "halo1"}));
    assert_eq!(amb["rows"]["total"], 0);
    let bad = api.call(&mut app, m::VOICE_INVENTORY, json!({"list": "everything"})).unwrap_err();
    assert_eq!(bad.code, code::INVALID_PARAMS);

    // Read again: the same files, byte for byte, and no new one.
    call(&mut api, &mut app, json!({"refresh": true, "wait": true}));
    assert_eq!(files(&voices), before);
}
