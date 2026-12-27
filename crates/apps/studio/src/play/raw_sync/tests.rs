//! Geometry and pixels against the fake game (docs/apps/studio/realtime-edits.md,
//! slice R5): the invented textured map with its metadata last (so a
//! grown section can be appended), its floor cluster `cluster:e1000004:0`
//! and its 4 by 4 `A8R8G8B8` floor bitmap. The fake game's `edit.batch`
//! and `edit.raw.append` record what they are sent, in order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::{Endpoint, RpcError, code, sim::SessionKind};
use scenario_edit::fixture;
use serde_json::{Value, json};
use studio_proto::method as m;

use super::super::testing::Temp;
use super::super::testing::fake::{Game, until};
use super::*;
use crate::api::Api;
use crate::app::textures::BitmapAction;
use crate::app::{Action, App};

mod copies;

const CLUSTER: &str = "cluster:e1000004:0";
/// The pointer the fake game gives an appended block.
const POINTER: u32 = 0x0000_9000;

/// The fake game's raw methods: every call in order, and a switch that
/// makes the next batches answer `MISMATCH`.
#[derive(Clone, Default)]
struct RawGame {
    log: Arc<Mutex<Vec<(String, Value)>>>,
    mismatch: Arc<AtomicBool>,
}

impl RawGame {
    fn install(game: &Game) -> RawGame {
        let raw = RawGame::default();
        let (log, mismatch) = (raw.log.clone(), raw.mismatch.clone());
        game.agent
            .add_game_method("edit.batch", Access::Act, move |params, _| {
                log.lock().unwrap().push(("edit.batch".into(), params.clone()));
                if mismatch.load(Ordering::Relaxed) {
                    let first = &params["raw"][0];
                    return Err(RpcError {
                        code: code::MISMATCH,
                        message: "the game holds other bytes".into(),
                        data: Some(json!({"fields": [], "raw": [{
                            "owner": first["owner"], "offset": first["offset"],
                            "holds_hash": "0", "why": "the file view differs"
                        }]})),
                    });
                }
                let n = params["writes"].as_array().map_or(0, Vec::len);
                Ok(json!({"id": 1, "applied": n, "changes": [], "raw": [],
                    "evicted": params.get("evict").cloned().unwrap_or(json!([]))}))
            });
        let log = raw.log.clone();
        game.agent
            .add_game_method("edit.raw.append", Access::Act, move |params, _| {
                log.lock().unwrap().push(("edit.raw.append".into(), params.clone()));
                let len = agent_proto::hot::decode_base64(params["bytes"].as_str().unwrap())
                    .unwrap()
                    .len();
                Ok(json!({"id": 2, "pointer": POINTER, "len": len}))
            });
        raw
    }

    fn calls(&self, name: &str) -> Vec<Value> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    fn names(&self) -> Vec<String> {
        self.log.lock().unwrap().iter().map(|(n, _)| n.clone()).collect()
    }
}

/// The editor with the textured map open as `example`, paired in View
/// mode with a local game that has loaded it.
fn paired(tag: &str) -> (Temp, Game, RawGame, App, Play, Api) {
    paired_on(tag, &fixture::fixture_with_textured_bsp_last())
}

/// [`paired`] over the map `file`.
fn paired_on(tag: &str, file: &[u8]) -> (Temp, Game, RawGame, App, Play, Api) {
    let t = Temp::new(tag);
    let game = Game::start(tag, "example", SessionKind::Local);
    let raw = RawGame::install(&game);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let map = t.0.join("example.map");
    std::fs::write(&map, file).unwrap();
    app.dispatch(Action::OpenSource(map));
    assert_eq!(app.loaded_map(), Some("example"));
    game.edits.lock().unwrap().checksum = app.session.source_checksum().unwrap();
    let mut play = Play::new();
    play.pair(&mut app, Endpoint::Unix(game.path.clone()));
    until(&mut play, &mut app, "the loaded map and its journal", |p, a| {
        p.edits.journal_ready && p.edit_refusal(a).is_none()
    });
    (t, game, raw, app, play, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    api.call(app, method, params)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

/// Open the floor cluster, select its `(4, 4, 0)` corner and lift it by 1.
fn lift_corner(api: &mut Api, app: &mut App) {
    call(api, app, m::GEOMETRY_OPEN, json!({"target": CLUSTER}));
    let read = call(api, app, m::GEOMETRY_READ, Value::Null);
    let id = read["verts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["position"] == json!([4.0, 4.0, 0.0]))
        .unwrap()["id"]
        .clone();
    call(api, app, m::MESH_SELECT, json!({"ids": [id]}));
    call(api, app, m::MESH_TRANSFORM, json!({"translate": [0.0, 0.0, 1.0]}));
}

fn section_owner() -> Value {
    json!({"section": {"tag": "0xe1000004", "kind": "cluster", "index": 0}})
}

fn bytes(v: &Value) -> Vec<u8> {
    agent_proto::hot::decode_base64(v.as_str().unwrap()).unwrap()
}

fn idle(play: &Play) -> bool {
    play.edits.sent.is_none() && !play.edits.raw.busy()
}

/// A `mesh.transform` goes as one batch: the stream bytes as `raw` with
/// their `was`, and the cluster's bounds as `writes`. Once acknowledged,
/// nothing is pending and nothing more is sent.
#[test]
fn a_mesh_transform_is_one_batch_with_raw_and_bounds() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-move");
    play.apply_edits(&mut app, Apply::Send).unwrap();
    lift_corner(&mut api, &mut app);
    until(&mut play, &mut app, "the batch", |p, _| {
        raw.calls("edit.batch").len() == 1 && idle(p)
    });
    let batch = &raw.calls("edit.batch")[0];
    let entries = batch["raw"].as_array().unwrap();
    assert!(!entries.is_empty(), "{batch}");
    for e in entries {
        assert_eq!(e["owner"], section_owner());
        assert_eq!(bytes(&e["bytes"]).len(), bytes(&e["was"]).len());
        assert_ne!(e["bytes"], e["was"]);
    }
    let writes = batch["writes"].as_array().unwrap();
    assert!(!writes.is_empty(), "the cluster bounds go in the same batch");
    assert!(writes.iter().all(|w| w["was"].is_string() && w["value"] != w["was"]));
    assert!(batch.get("evict").is_none());
    assert!(raw.calls("edit.raw.append").is_empty());
    until(&mut play, &mut app, "nothing pending", |_, a| a.pairing.pending.is_empty());
    // An unrelated field diff must not run the mesh encoder again.
    let mut pending = Vec::new();
    assert!(play.raw_pending(&mut app, &mut pending).is_none());
    assert!(pending.is_empty());
    // A BSP switch can change residency with no geometry revision.
    let loaded = app.tags.live_datums.replace(Arc::new(HashSet::new()));
    assert!(play.raw_pending(&mut app, &mut pending).unwrap().is_empty());
    assert!(pending.iter().any(|row| row["doc"] == "geometry" && row["effect"] == "reload"));
    app.tags.live_datums = loaded;
    for _ in 0..5 {
        play.push_edits(&mut app);
        play.update(&mut app);
    }
    assert_eq!(raw.calls("edit.batch").len(), 1);
}

#[test]
fn undo_while_waiting_for_the_mesh_receipt_still_sends_the_restore() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-undo-in-flight");
    play.apply_edits(&mut app, Apply::Send).unwrap();
    lift_corner(&mut api, &mut app);
    play.push_edits(&mut app);
    assert!(play.edits.raw.busy());
    // Leave the first answer on the socket until the document has changed.
    let done = call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    assert_eq!(done["done"], true);
    until(&mut play, &mut app, "the restore after the edit", |p, a| {
        raw.calls("edit.batch").len() == 2 && idle(p) && a.pairing.pending.is_empty()
    });
    assert!(play.edits.raw.base.is_empty());
}

#[test]
fn a_partial_batch_cannot_settle_the_document() {
    let n = BATCH_RAW_BYTES + 1;
    let owner = Owner::Pixels { tag: 1, image: 0, lod: 0 };
    let run = Run { at: 0, now: vec![1; n], was: vec![0; n], file: vec![0; n] };
    let plan = Plan {
        raw: vec![(owner, run)],
        settles: Some(Settled { rev: 1, tag_layout: 0, loaded: None }),
        ..Default::default()
    };
    let (_, ack) = next_batch(plan);
    assert_eq!(ack.raw[0].2.len(), BATCH_RAW_BYTES);
    assert!(ack.settled.is_none());
}

const PAGE: Owner = Owner::Pixels { tag: 0xe100_0007, image: 0, lod: 0 };

/// Sends all that differs from `want`, a batch at a time, and gives how many
/// it took. Each has to fit the game's request line, and the last alone
/// settles the document.
fn send_all(base: &mut RawBaseline, want: &mut Want, file: &[u8], join: bool) -> usize {
    for n in 0.. {
        assert!(n < 100, "it never settles");
        let mut left = plan(base, &BTreeMap::new(), want);
        if left.is_empty() {
            return n;
        }
        if join {
            left.raw = join_pixels(left.raw, |owner, at| {
                let f = *file.get(at as usize)?;
                let now = want.raw.get(&(owner, at)).map_or(f, |b| b.0);
                Some((now, base.raw.get(&(owner, at)).map_or(f, |b| b.0), f))
            });
        }
        left.settles = Some(Settled { rev: 1, tag_layout: 0, loaded: None });
        let (mut params, ack) = next_batch(left);
        params["epoch"] = json!("0123456789abcdef");
        params["label"] = json!("editor geometry and pixels");
        assert!(params.to_string().len() + 512 < agent_proto::MAX_REQUEST_LINE);
        let settled = ack.settled.is_some();
        base.apply(ack);
        assert_eq!(settled, plan(base, &BTreeMap::new(), want).is_empty());
    }
    unreachable!()
}

/// A picture 256 by 256 painted all over in one colour: its alpha is as it
/// was, so every pixel is three bytes that changed and one that did not.
#[test]
fn a_whole_picture_painted_over_goes_in_one_line_and_is_undone_in_one() {
    let file: Vec<u8> = (0..256 * 256).flat_map(|i: u32| [(i % 200) as u8, 7, 9, 255]).collect();
    let mut want = Want::default();
    for (at, &f) in file.iter().enumerate().filter(|(at, _)| at % 4 != 3) {
        want.raw.insert((PAGE, at as u32), (201, f));
    }
    let mut base = RawBaseline::default();
    assert_eq!(send_all(&mut base, &mut want, &file, true), 1);
    assert_eq!(base.raw, want.raw, "only what was painted is held as changed");
    let mut undone = Want::default();
    assert_eq!(send_all(&mut base, &mut undone, &file, true), 1);
    assert!(base.is_empty(), "the game holds the file again");
}

/// Runs too far apart to go as one: the bytes are few, and what goes round
/// each of them is not.
#[test]
fn many_short_runs_go_in_as_many_lines_as_they_need() {
    let file = vec![0u8; 1 << 20];
    let mut want = Want::default();
    for at in (0..file.len() as u32).step_by(64) {
        want.raw.insert((PAGE, at), (1, 0));
    }
    let mut base = RawBaseline::default();
    let lines = send_all(&mut base, &mut want, &file, true);
    assert!((2..8).contains(&lines), "{lines}");
    assert_eq!(base.raw, want.raw);
    // Nothing is joined that is not known, and it all goes even so.
    let mut undone = Want::default();
    assert!(send_all(&mut base, &mut undone, &file, false) > 1);
    assert!(base.is_empty());
}

#[test]
fn runs_are_joined_only_over_bytes_that_may_go() {
    let run = |at: u32, n: usize| Run { at, now: vec![1; n], was: vec![0; n], file: vec![0; n] };
    let section = Owner::Section { tag: 1, kind: SectionKind::Cluster, index: 0 };
    let other = Owner::Pixels { tag: 0xe100_0007, image: 1, lod: 0 };
    let far = 11 + PIXEL_GAP + 1;
    let all = vec![
        (section, run(0, 3)),
        (section, run(4, 3)),
        (PAGE, run(0, 3)),
        (PAGE, run(4, 3)),
        (PAGE, run(9, 2)),
        (PAGE, run(far, 1)),
        (other, run(far + 2, 1)),
    ];
    let joined = join_pixels(all, |_, at| (at != 8).then_some((5, 5, 5)));
    let at: Vec<_> = joined.iter().map(|(o, r)| (*o, r.at, r.now.len())).collect();
    let expected = [
        (section, 0, 3),
        (section, 4, 3),
        (PAGE, 0, 7),
        (PAGE, 9, 2),
        (PAGE, far, 1),
        (other, far + 2, 1),
    ];
    assert_eq!(at, expected);
    assert_eq!(joined[2].1.now, [1, 1, 1, 5, 1, 1, 1]);
    assert_eq!(joined[2].1.was, [0, 0, 0, 5, 0, 0, 0]);
}

/// The writes that go with the last of the pixels wait for a line of their
/// own when there is no room for them.
#[test]
fn tag_writes_go_on_the_next_line_when_the_pixels_fill_one() {
    let mut want = Want::default();
    for at in (0..5800 * 64).step_by(64) {
        want.raw.insert((PAGE, at), (1, 0));
    }
    for at in (0..4000 * 8).step_by(8) {
        want.tags.insert(at, (1, 0));
    }
    let mut base = RawBaseline::default();
    let (first, _) = next_batch(plan(&base, &BTreeMap::new(), &mut want));
    assert_eq!(first["raw"].as_array().unwrap().len(), 5800);
    assert!(first["writes"].as_array().unwrap().is_empty());
    assert_eq!(send_all(&mut base, &mut want, &[], false), 2);
    assert_eq!((base.raw.len(), base.tags.len()), (5800, 4000));
}

#[test]
fn raw_diff_merges_new_changed_and_undone_bytes_and_skips_frozen_ranges() {
    let a = Owner::Pixels { tag: 1, image: 0, lod: 0 };
    let b = Owner::Pixels { tag: 2, image: 0, lod: 0 };
    let mut base = RawBaseline::default();
    base.raw.extend([
        ((a, 1), (11, 1)),
        ((a, 2), (12, 2)),
        ((a, 3), (13, 3)),
        ((a, 4), (14, 4)),
        ((b, 0), (15, 5)),
    ]);
    let mut want = Want::default();
    want.raw.extend([
        ((a, 0), (20, 0)),
        ((a, 1), (21, 1)),
        ((a, 3), (13, 3)),
        ((b, 1), (26, 6)),
    ]);
    want.frozen.ranges.push((a, 4..5));
    let diff = plan(&base, &BTreeMap::new(), &mut want);
    assert_eq!(diff.raw, vec![
        (a, Run { at: 0, now: vec![20, 21, 2], was: vec![0, 11, 12], file: vec![0, 1, 2] }),
        (b, Run { at: 0, now: vec![5, 26], was: vec![15, 6], file: vec![5, 6] }),
    ]);
    base.apply(next_batch(diff).1);
    assert!(plan(&base, &BTreeMap::new(), &mut want).is_empty());
    assert_eq!(base.raw[&(a, 4)], (14, 4));
    assert!(!base.raw.contains_key(&(a, 2)));
    assert!(!base.raw.contains_key(&(b, 0)));
}

/// Undo sends the bytes the game held before the edit: each raw entry and
/// field write of the second batch is the first one's `was`.
#[test]
fn undo_sends_the_old_bytes() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-undo");
    play.apply_edits(&mut app, Apply::Send).unwrap();
    lift_corner(&mut api, &mut app);
    until(&mut play, &mut app, "the edit", |p, _| {
        raw.calls("edit.batch").len() == 1 && idle(p)
    });
    let done = call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    assert_eq!(done["done"], true);
    until(&mut play, &mut app, "the undo", |p, _| {
        raw.calls("edit.batch").len() == 2 && idle(p)
    });
    let calls = raw.calls("edit.batch");
    let (edit, undo) = (&calls[0], &calls[1]);
    let entries = |b: &Value| -> Vec<(Value, u64, Vec<u8>, Vec<u8>)> {
        b["raw"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["owner"].clone(), e["offset"].as_u64().unwrap(), bytes(&e["bytes"]), bytes(&e["was"])))
            .collect()
    };
    let back: Vec<_> = entries(edit)
        .into_iter()
        .map(|(o, at, now, was)| (o, at, was, now))
        .collect();
    assert_eq!(entries(undo), back);
    let fields = |b: &Value| -> Vec<(Value, Value, Value)> {
        b["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["at"].clone(), w["value"].clone(), w["was"].clone()))
            .collect()
    };
    let back: Vec<_> = fields(edit).into_iter().map(|(at, v, w)| (at, w, v)).collect();
    assert_eq!(fields(undo), back);
    until(&mut play, &mut app, "nothing pending", |_, a| a.pairing.pending.is_empty());
    assert!(play.edits.raw.base.is_empty(), "the game holds the file again");
}

/// In View mode an edit is a Pending row, applies now, and nothing goes.
#[test]
fn view_mode_sends_nothing() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-view");
    lift_corner(&mut api, &mut app);
    until(&mut play, &mut app, "the pending row", |_, a| {
        a.pairing.pending.iter().any(|r| r["doc"] == "geometry")
    });
    for _ in 0..5 {
        play.push_edits(&mut app);
        play.update(&mut app);
    }
    assert!(raw.calls("edit.batch").is_empty());
    assert!(raw.calls("edit.raw.append").is_empty());
    let row = app
        .pairing
        .pending
        .iter()
        .find(|r| r["doc"] == "geometry")
        .unwrap()
        .clone();
    assert_eq!(row["path"], CLUSTER);
    assert_eq!(row["effect"], "now");
    assert_eq!(row["target"]["target"], CLUSTER);
}

/// A `was` the game does not hold refuses the batch whole: the edit stays
/// in Pending as a conflict and is not sent again until the user sends.
#[test]
fn a_mismatch_leaves_the_batch_pending() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-mismatch");
    raw.mismatch.store(true, Ordering::Relaxed);
    play.apply_edits(&mut app, Apply::Send).unwrap();
    lift_corner(&mut api, &mut app);
    until(&mut play, &mut app, "the refused batch", |p, a| {
        raw.calls("edit.batch").len() == 1
            && idle(p)
            && a.pairing.pending.iter().any(|r| r["doc"] == "geometry" && r["conflict"] == true)
    });
    assert!(play.edits.raw.base.is_empty(), "nothing was taken as written");
    for _ in 0..5 {
        play.push_edits(&mut app);
        play.update(&mut app);
    }
    assert_eq!(raw.calls("edit.batch").len(), 1, "held until the user sends");
    // Sending again retries the same bytes.
    raw.mismatch.store(false, Ordering::Relaxed);
    play.apply_edits(&mut app, Apply::Send).unwrap();
    until(&mut play, &mut app, "the retry", |p, a| {
        raw.calls("edit.batch").len() == 2 && idle(p) && a.pairing.pending.is_empty()
    });
    let calls = raw.calls("edit.batch");
    assert_eq!(calls[0]["raw"], calls[1]["raw"]);
}

/// A grown section goes as `edit.raw.append`, then one batch with the
/// pointer word it returned among the writes and `evict` naming the
/// section, in that order.
#[test]
fn a_grown_edit_sends_append_writes_evict_in_order() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-grown");
    play.apply_edits(&mut app, Apply::Send).unwrap();
    call(&mut api, &mut app, m::GEOMETRY_OPEN, json!({"target": CLUSTER}));
    call(
        &mut api,
        &mut app,
        m::MESH_APPLY,
        json!({"ops": [
            {"op": "mode", "mode": "face"},
            {"op": "select_all"},
            {"op": "extrude_faces", "offset": [0.0, 0.0, 1.0]}
        ]}),
    );
    let check = call(&mut api, &mut app, m::GEOMETRY_CHECK, Value::Null);
    assert_eq!(check["targets"][0]["class"], "grown_raw");
    until(&mut play, &mut app, "the append and the batch", |p, _| {
        raw.calls("edit.batch").len() == 1 && idle(p)
    });
    assert_eq!(raw.names(), ["edit.raw.append", "edit.batch"]);
    let append = &raw.calls("edit.raw.append")[0];
    assert!(!bytes(&append["bytes"]).is_empty());
    assert_eq!(append["align"], geometry_edit::RAW_ALIGN);
    let batch = &raw.calls("edit.batch")[0];
    let word = sync::hex(&POINTER.to_le_bytes());
    assert!(
        // The pointer goes whole, maybe in a run with the bytes after it.
        batch["writes"].as_array().unwrap().iter().any(|w| {
            w["value"].as_str().is_some_and(|v| v.starts_with(word.as_str()))
        }),
        "the block info points at the appended block: {batch}"
    );
    assert_eq!(batch["evict"], json!([section_owner()]));
    until(&mut play, &mut app, "nothing pending", |_, a| a.pairing.pending.is_empty());
    // Undo points the section back at its old block and evicts it again;
    // nothing is appended for it.
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    until(&mut play, &mut app, "the undo", |p, _| {
        raw.calls("edit.batch").len() == 2 && idle(p)
    });
    assert_eq!(raw.calls("edit.raw.append").len(), 1);
    let undo = &raw.calls("edit.batch")[1];
    assert_eq!(undo["evict"], json!([section_owner()]));
    assert!(
        undo["writes"].as_array().unwrap().iter().any(|w| {
            w["was"].as_str().is_some_and(|v| v.starts_with(word.as_str()))
        }),
        "the pointer word goes back from the appended block's: {undo}"
    );
}

/// A stroke sends its tiles: during the drag only mip 0's bytes of the
/// floor bitmap, as `pixels` entries with their `was`; the release sends
/// the rest, and nothing is pending after.
#[test]
fn a_stroke_sends_its_tiles() {
    let (_t, _game, raw, mut app, mut play, _api) = paired("raw-stroke");
    play.apply_edits(&mut app, Apply::Send).unwrap();
    let floor = fixture::id(7);
    app.dispatch(Action::Bitmap(BitmapAction::Select { tag: floor, image: 0 }));
    app.textures.brush.size = 1.0;
    app.textures.fg = [1, 2, 3, 255];
    let layer = bitmap_edit::LayerId::new(0, 0, 0);
    app.dispatch(Action::Bitmap(BitmapAction::StrokeBegin { tag: floor, layer }));
    app.dispatch(Action::Bitmap(BitmapAction::StrokeTo { x: 0.5, y: 0.5 }));
    until(&mut play, &mut app, "the stroke's tiles", |p, _| {
        raw.calls("edit.batch").len() == 1 && idle(p)
    });
    let owner = json!({"pixels": {"tag": format!("{:#010x}", floor.0), "image": 0, "lod": 0}});
    let first = &raw.calls("edit.batch")[0];
    let entries = first["raw"].as_array().unwrap();
    assert!(!entries.is_empty(), "{first}");
    for e in entries {
        assert_eq!(e["owner"], owner);
        // Mip 0 of a 4 by 4 A8R8G8B8 image is its first 64 bytes.
        let end = e["offset"].as_u64().unwrap() + bytes(&e["bytes"]).len() as u64;
        assert!(end <= 64, "only mip 0 goes during the stroke: {e}");
        assert_eq!(bytes(&e["was"]).len(), bytes(&e["bytes"]).len());
    }
    assert!(first["writes"].as_array().unwrap().is_empty());
    app.dispatch(Action::Bitmap(BitmapAction::StrokeEnd));
    until(&mut play, &mut app, "the rebuilt mips, or nothing more", |p, a| {
        idle(p) && a.pairing.pending.is_empty()
    });
    for b in raw.calls("edit.batch").iter().skip(1) {
        for e in b["raw"].as_array().unwrap() {
            assert_eq!(e["owner"], owner);
            assert!(e["offset"].as_u64().unwrap() >= 64, "mip 0 went already: {e}");
        }
    }
}

#[test]
fn uv_drag_sends_raw_and_undo_restores_the_layout() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-uv");
    play.apply_edits(&mut app, Apply::Send).unwrap();
    call(&mut api, &mut app, m::GEOMETRY_OPEN, json!({"target": CLUSTER}));
    call(&mut api, &mut app, m::MESH_SELECT, json!({"all":true}));
    let before = call(&mut api, &mut app, m::MESH_UV_GET, Value::Null);
    for _ in 0..2 {
        call(&mut api, &mut app, m::MESH_UV_TRANSFORM,
            json!({"matrix":[[1,0,0.25],[0,1,0]],"merge":42}));
    }
    until(&mut play, &mut app, "the UV batch", |p, _| raw.calls("edit.batch").len()==1 && idle(p));
    let batch = &raw.calls("edit.batch")[0];
    assert!(!batch["raw"].as_array().unwrap().is_empty());
    assert!(batch["raw"].as_array().unwrap().iter().all(|r| r["owner"]==section_owner()));
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc":"map"}));
    assert_eq!(call(&mut api,&mut app,m::MESH_UV_GET,Value::Null),before);
    until(&mut play, &mut app, "the UV undo", |p, _| raw.calls("edit.batch").len()==2 && idle(p));
}

/// With two structures sculpted, each grown portal block's Reload row
/// names the structure that grew it, not the first edited target.
#[test]
fn grown_portal_rows_name_their_own_bsp() {
    use geometry_edit::level_collision::GrownBlock;
    let block = |name, pair| GrownBlock {
        name,
        pair_space: None,
        pair,
        count: 1,
        bytes: vec![0; 4],
        align: 4,
    };
    let (first, second) = (TagId(0xe100_0004), TagId(0xe100_0104));
    let p = geometry_edit::Patches {
        grown: vec![block("portal vertices", 0x100), block("portal vertices", 0x200)],
        grown_tags: vec![first, second],
        ..geometry_edit::Patches::default()
    };
    let rows = grown_rows(&p);
    let got: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r["tag"].as_str().unwrap(), r["path"].as_str().unwrap()))
        .collect();
    assert_eq!(
        got,
        [
            ("0xe1000004", "grown:portal vertices:0x00000100"),
            ("0xe1000104", "grown:portal vertices:0x00000200"),
        ]
    );
    assert!(rows.iter().all(|r| r["effect"] == Effect::Reload.id()));
}

#[test]
fn bitmap_revert_restores_live_bytes() {
    let (_t, _game, raw, mut app, mut play, mut api) = paired("raw-bitmap-revert");
    play.apply_edits(&mut app, Apply::Send).unwrap();
    call(&mut api, &mut app, m::BITMAP_PAINT, json!({
        "bitmap": "floor", "points": [[0.5, 0.5]],
        "color": [1, 2, 3, 255], "size": 1, "hardness": 1
    }));
    until(&mut play, &mut app, "painted tiles", |p, _| {
        raw.calls("edit.batch").len() == 1 && idle(p)
    });
    app.dispatch(Action::Bitmap(BitmapAction::Revert(fixture::id(7))));
    until(&mut play, &mut app, "restored tiles", |p, _| {
        raw.calls("edit.batch").len() == 2 && idle(p)
    });
    let batches = raw.calls("edit.batch");
    let forward = batches[0]["raw"].as_array().unwrap();
    let restore = batches[1]["raw"].as_array().unwrap();
    assert!(!forward.is_empty());
    assert_eq!(forward.len(), restore.len());
    for (edit, undo) in forward.iter().zip(restore) {
        assert_eq!(edit["owner"], undo["owner"]);
        assert_eq!(edit["offset"], undo["offset"]);
        assert_eq!(edit["was"], undo["bytes"]);
        assert_eq!(edit["bytes"], undo["was"]);
    }
    assert!(play.edits.raw.base.is_empty());
}
