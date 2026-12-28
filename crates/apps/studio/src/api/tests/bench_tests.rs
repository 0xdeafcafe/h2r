//! The test, read-only: J1's hops as socket calls (docs/apps/studio/frame.md,
//! "The test") over an invented tree of two maps and the invented map open
//! as one of them, with a stubbed game stream and a stubbed cutscene. A
//! placement's tag is the weapon `objects\test\blaster`; two placements
//! of the weapons list are made of it.

use std::path::Path;

use agent_proto::live::{Object, Player};
use hs::cinematic::{Event, Timeline, Track};
use live_mirror::Sample;
use ::tags::repo::store::Manifest;
use ::tags::repo::{TagKey, TagRepo};
use map::FourCC;

use super::*;
use crate::app::cinematics::Row;
use crate::app::graph::tests::tag;
use crate::app::places;

const BLASTER: &str = "tag:weap:objects\\test\\blaster";
const PIXELS: &str = "tag:bitm:objects\\test\\pixels";
const PLACE: &str = "place:example/weapons/0";
const CINE: &str = "cine:example/c_intro";

fn key(g: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*g), path)
}

/// `example` holds the blaster, its pixels and the level's scenario;
/// `other` holds the blaster and the pixels.
pub(super) fn tree(root: &Path) {
    let mut repo = TagRepo::create(root).unwrap();
    let pixels = key(b"bitm", "objects\\test\\pixels");
    let blaster = key(b"weap", "objects\\test\\blaster");
    let scenario = key(b"scnr", "levels\\test\\fixture");
    repo.put(&tag(b"bitm", "objects\\test\\pixels", 1, &[], Some(1))).unwrap();
    repo.put(&tag(b"weap", "objects\\test\\blaster", 1, &[&pixels], None)).unwrap();
    repo.put(&tag(b"scnr", "levels\\test\\fixture", 1, &[&blaster], None)).unwrap();
    for (name, tags, scn) in [
        (
            "example",
            vec![(blaster.clone(), None), (pixels.clone(), None), (scenario.clone(), None)],
            Some(scenario.clone()),
        ),
        ("other", vec![(blaster.clone(), None), (pixels.clone(), None)], None),
    ] {
        repo.put_manifest(
            &Manifest { map: name.into(), name: name.into(), scenario: scn, tags, ..Default::default() },
            b"header",
        )
        .unwrap();
    }
}

fn event(tick: u32, track: Track, call: &str, args: &[&str]) -> Event {
    Event {
        tick,
        track,
        call: call.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        ticks: None,
        span: (0, 1),
        after_open: false,
    }
}

/// The invented map open as `example`, the tree's Index built and a
/// cutscene `c_intro` whose recording call names the placements' object
/// name.
pub(super) fn ready(t: &Temp) -> (App, Api) {
    let mut app = app(t);
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    app.show_level_for_test("example");
    app.sync_cinematics();
    app.cinematics.rows = Some(Ok(vec![Row {
        name: "c_intro".into(),
        kind: "startup".into(),
        timeline: Timeline {
            events: vec![
                event(0, Track::Camera, "camera_set", &["cam_a", "30"]),
                event(30, Track::Recording, "recording_play", &["nm", "rec_a"]),
            ],
            ticks: 60,
            open: 0,
        },
        flags: Vec::new(),
    }]));
    (app, Api::new())
}

/// A game on the level with one blaster, made from the first placement,
/// held by a player.
fn stream(app: &mut App) -> u32 {
    let place = places::find(app, "example/weapons/0").unwrap().unwrap();
    let id = 0x0001_0007;
    app.pairing.shown = Some(Sample {
        tick: 120,
        epoch: 1,
        stale: false,
        objects: vec![Object {
            id,
            tag: Some(fixture::id(2).0),
            kind: place.object_type as u8,
            placement: Some(0),
            position: [1.0, 2.0, 3.0],
            velocity: [3.0, 4.0, 0.0],
            body: 1.0,
            shield: 0.5,
            ..Default::default()
        }],
        players: vec![Player { index: 0, name: "Chief".into(), held: Some(id), ..Default::default() }],
        cameras: Vec::new(),
    });
    id
}

fn group<'a>(v: &'a Value, edge: &str) -> &'a Value {
    v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["edge"] == edge)
        .unwrap_or_else(|| panic!("no {edge} group in {v}"))
}

fn first(v: &Value, edge: &str) -> String {
    group(v, edge)["items"][0]["address"].as_str().unwrap().to_owned()
}

#[test]
fn a_placement_is_a_node_with_a_tag_live_objects_and_cutscenes() {
    let t = Temp::new("bench-place");
    let (mut app, mut api) = ready(&t);
    stream(&mut app);

    let v = call(&mut api, &mut app, m::NODE_RESOLVE, json!({"address": PLACE}));
    assert_eq!((v["exists"].as_bool(), v["kind"].as_str()), (Some(true), Some("place")));
    let v = call(&mut api, &mut app, m::NODE_RESOLVE, json!({"address": "place:example/weapons/9"}));
    assert_eq!(v["exists"], false);
    let v = call(&mut api, &mut app, m::NODE_RESOLVE, json!({"address": "place:elsewhere/weapons/0"}));
    assert_eq!(v["exists"], false);

    let v = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": PLACE}));
    assert_eq!(v["chip"]["text"], "[P] weapons #0 > World  this level  level  changed by: none");
    assert_eq!(first(&v, "is a"), BLASTER);
    // The chip of the tag carries its reach in the tree.
    assert_eq!(group(&v, "is a")["items"][0]["reach"]["maps"], 2);
    assert_eq!(group(&v, "live")["count"], 1);
    assert_eq!(first(&v, "live"), format!("game:object/{}", places::hid(0x0001_0007)));
    assert_eq!(first(&v, "seen in"), CINE);
}

#[test]
fn a_tag_column_has_uses_used_by_maps_placements_and_live_objects() {
    let t = Temp::new("bench-column");
    let (mut app, mut api) = ready(&t);
    stream(&mut app);
    let v = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": BLASTER}));
    assert_eq!(first(&v, "uses"), PIXELS);
    assert_eq!(group(&v, "used by")["type"], "scnr");
    let maps = group(&v, "in maps");
    assert_eq!(maps["count"], 2);
    assert_eq!(maps["items"][0]["address"], "map:example");
    // The two weapon placements are made of it; one live object is.
    let placed = group(&v, "placed as");
    assert_eq!(placed["count"], 2);
    assert_eq!(placed["items"][0]["address"], PLACE);
    assert_eq!(group(&v, "live")["count"], 1);

    // A level lists its tags; a node not there is not an error.
    let v = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": "map:other"}));
    // A group is one edge to one type of tag: the blaster and the pixels
    // are two groups of one each.
    let holds: Vec<&Value> = v["groups"].as_array().unwrap().iter().filter(|g| g["edge"] == "holds").collect();
    assert_eq!(holds.iter().map(|g| g["count"].as_u64().unwrap()).sum::<u64>(), 2, "{v}");
    let v = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": "tag:weap:nowhere"}));
    assert_eq!((v["exists"].clone(), v["groups"].clone()), (json!(false), json!([])));
}

#[test]
fn j1_one_object_to_everything_about_it_and_back() {
    let t = Temp::new("bench-j1");
    let (mut app, mut api) = ready(&t);
    let id = stream(&mut app);
    let here = call(&mut api, &mut app, m::CHAIN_GET, json!({}))["here"].clone();

    // 1. Click the placement in World: Place lens; Links: is a, live, seen in.
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PLACE}));
    assert_eq!(v["link"]["chip"]["mark"], "P");
    assert_eq!(v["link"]["scope"]["kind"], "level");
    let column = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": PLACE}));
    let (tag_hop, live_hop, cine_hop) =
        (first(&column, "is a"), first(&column, "live"), first(&column, "seen in"));

    // 2. Enter on its tag: one hop, the level's scope kept.
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": tag_hop, "follow": true}));
    assert_eq!((v["hopped"].clone(), v["link"]["scope"]["kind"].clone()), (json!(true), json!("level")));
    let column = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": tag_hop}));

    // 3. Through its uses to the bitmap.
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": first(&column, "uses"), "follow": true}));
    assert_eq!(v["link"]["address"], PIXELS);
    assert_eq!(v["link"]["chip"]["destination"], "Pixels");

    // 4. Back to the tag, and on to the placement again by its column; the
    // walked branch stays for forward.
    let v = call(&mut api, &mut app, m::CHAIN_BACK, json!({}));
    assert_eq!(v["bench"]["address"], BLASTER);
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(g["links"].as_array().unwrap().len(), 3);
    assert_eq!(g["can_forward"], true);

    // 5. Click the placement in the chain, then its cutscene: Timeline, the
    // placement's call lit.
    let v = call(&mut api, &mut app, m::CHAIN_BACK, json!({"to": 0}));
    assert_eq!(v["bench"]["address"], PLACE);
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": cine_hop, "follow": true}));
    assert_eq!(v["link"]["chip"]["destination"], "Timeline");
    let tl = call(&mut api, &mut app, m::BENCH_TIMELINE, json!({"address": CINE, "place": PLACE}));
    assert_eq!((tl["exists"].clone(), tl["ticks"].clone()), (json!(true), json!(60)));
    assert_eq!(tl["lit"], json!([1]));
    let tracks: Vec<&str> = tl["tracks"].as_array().unwrap().iter().map(|t| t["track"].as_str().unwrap()).collect();
    assert_eq!(tracks, ["camera", "recording"]);
    assert_eq!(tl["tracks"][1]["events"][0]["lit"], true);
    assert_eq!(tl["tracks"][0]["events"][0]["lit"], false);
    assert_eq!(tl["camera_points"], json!(["cam_a"]));
    // The recording's unit name is shared by a scenery placement of the map.
    assert!(tl["places"].as_array().unwrap().iter().any(|p| p["address"] == PLACE));

    // 6. Back to the placement, the Live lens: position, velocity, health,
    // who holds it.
    call(&mut api, &mut app, m::CHAIN_BACK, json!({}));
    let lens = call(&mut api, &mut app, m::BENCH_LIVE, json!({"address": PLACE}));
    assert_eq!((lens["paired"].clone(), lens["count"].clone()), (json!(true), json!(1)));
    let o = &lens["objects"][0];
    assert_eq!(o["address"], live_hop);
    assert_eq!(o["position"], json!([1.0, 2.0, 3.0]));
    assert_eq!(o["speed"], 5.0);
    assert_eq!(o["health"], json!({"body": 1.0, "shield": 0.5}));
    assert_eq!(o["held_by"][0]["name"], "Chief");
    assert_eq!(o["tag"], BLASTER);
    // The stream carries no AI state: the lens says so, and does not guess.
    assert_eq!((o["ai"].clone(), o["missing"].clone()), (Value::Null, json!(["ai"])));

    // The live object is a node too: it is its tag's, its placement's.
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": live_hop, "follow": true}));
    assert_eq!(v["link"]["chip"]["mark"], "G");
    let c = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": live_hop}));
    assert_eq!((first(&c, "is a"), first(&c, "placed as")), (BLASTER.to_owned(), PLACE.to_owned()));
    let _ = id;

    // 7. Click Here in the chain: nothing closed, the same level shows.
    let v = call(&mut api, &mut app, m::CHAIN_BACK, json!({"to": -1}));
    assert_eq!(v["cursor"], Value::Null);
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(g["here"], here);
    // A hop from the placement dropped the cutscene ahead of it; the chain
    // keeps the placement and the live object.
    assert_eq!(g["links"].as_array().unwrap().len(), 2);
}

#[test]
fn the_live_lens_reads_a_tag_a_level_and_says_when_there_is_no_game() {
    let t = Temp::new("bench-live");
    let (mut app, mut api) = ready(&t);

    // No game paired: not an error, and it says why.
    let v = call(&mut api, &mut app, m::BENCH_LIVE, json!({"address": PLACE}));
    assert_eq!((v["paired"].clone(), v["count"].clone()), (json!(false), json!(0)));
    assert!(v["note"].as_str().unwrap().contains("no game is paired"));

    stream(&mut app);
    let v = call(&mut api, &mut app, m::BENCH_LIVE, json!({"address": BLASTER}));
    assert_eq!(v["count"], 1);
    assert_eq!((v["tick"].clone(), v["stale"].clone()), (json!(120), json!(false)));
    let v = call(&mut api, &mut app, m::BENCH_LIVE, json!({"address": "map:example"}));
    assert_eq!(v["count"], 1);
    assert_eq!(v["summary"]["players"], 1);
    // A placement the stream has no object for.
    let v = call(&mut api, &mut app, m::BENCH_LIVE, json!({"address": "place:example/weapons/1"}));
    assert_eq!(v["count"], 0);

    // A game on another level: its objects are not this level's.
    app.pairing.published = Some(json!({"state": "connected", "map": "other"}));
    let v = call(&mut api, &mut app, m::BENCH_LIVE, json!({"address": PLACE}));
    assert_eq!((v["on_other_level"].clone(), v["count"].clone()), (json!(true), json!(0)));

    // A node the stream cannot answer for names the method to add.
    app.pairing.published = None;
    let v = call(&mut api, &mut app, m::BENCH_LIVE, json!({"address": PIXELS}));
    assert_eq!(v["supported"], false);
    assert!(v["needs"].as_str().unwrap().contains("agent"));
}

#[test]
fn the_library_lists_every_tag_with_reach_and_origin() {
    let t = Temp::new("bench-library");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({}));
    assert_eq!((v["total"].clone(), v["all"].clone(), v["maps"].clone()), (json!(3), json!(3), json!(2)));
    let rows = v["rows"].as_array().unwrap();
    let blaster = rows.iter().find(|r| r["address"] == BLASTER).unwrap();
    assert_eq!(blaster["in_maps"], "2 maps");
    assert_eq!(blaster["origin"], "disc");
    assert_eq!(blaster["opens_in"], "Tag data");
    assert_eq!(blaster["changed_by"], json!([]));
    // The open level holds it and it is placeable: place, not bring.
    assert_eq!(blaster["here"], true);
    assert!(blaster["actions"].as_array().unwrap().contains(&json!("place")));
    // The scenario is only in `example`.
    let scn = rows.iter().find(|r| r["group"] == "scnr").unwrap();
    assert_eq!(scn["in_maps"], "1 map");

    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"type": "B"}));
    assert_eq!(v["total"], 1);
    assert_eq!(v["rows"][0]["address"], PIXELS);
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"type": "weap", "text": "BLAS"}));
    assert_eq!(v["total"], 1);
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"map": "other"}));
    assert_eq!(v["total"], 2);
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"origin": "map pack"}));
    assert_eq!(v["total"], 0);
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"changed": "any"}));
    assert_eq!(v["total"], 0);
    // A page.
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"limit": 1, "offset": 1}));
    assert_eq!((v["total"].clone(), v["rows"].as_array().unwrap().len()), (json!(3), 1));
    assert_eq!(
        code_of(api.call(&mut app, m::LIBRARY_LIST, json!({"origin": "elsewhere"}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn a_library_row_the_level_lacks_offers_bring() {
    let t = Temp::new("bench-bring");
    let (mut app, mut api) = ready(&t);
    app.show_level_for_test("other");
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"type": "scnr"}));
    assert_eq!(v["rows"][0]["here"], false);
    assert!(v["rows"][0]["actions"].as_array().unwrap().contains(&json!("bring")));
}

#[test]
fn a_cutscene_not_there_is_not_an_error_and_a_bad_address_is() {
    let t = Temp::new("bench-timeline");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::BENCH_TIMELINE, json!({"address": "cine:example/nope"}));
    assert_eq!(v["exists"], false);
    assert_eq!(
        code_of(api.call(&mut app, m::BENCH_TIMELINE, json!({"address": PLACE}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::BENCH_TIMELINE, json!({"address": CINE, "place": "map:example"}))),
        code::INVALID_PARAMS
    );
    // A cutscene is a node: it can be hopped to and it names its placements.
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": CINE}));
    assert_eq!(v["link"]["chip"]["mark"], "C");
    let c = call(&mut api, &mut app, m::NODE_COLUMN, json!({"address": CINE}));
    assert!(group(&c, "names")["items"].as_array().unwrap().iter().any(|p| p["address"] == PLACE));
    assert_eq!(
        api.call(&mut app, m::CHAIN_OPEN, json!({"address": "cine:example/nope"})).unwrap_err().code,
        code::REFUSED
    );
}

#[test]
fn the_tags_side_is_empty_a_folders_gallery_or_the_tag_in_front() {
    let t = Temp::new("tags-side");
    let (mut app, mut api) = ready(&t);
    app.frame.chain.restore(None);
    // Nothing selected, and no level opened through Studio yet.
    let v = call(&mut api, &mut app, m::TAGS_SIDE, json!({}));
    assert_eq!((v["view"].clone(), v["folder"].clone(), v["tag"].clone()), (json!("empty"), json!(null), json!(null)));
    assert_eq!(v["continue"]["level"], json!(null));
    assert_eq!(v["continue"]["recent"], json!([]));
    assert_eq!(v["gallery"], json!(null));
    // A folder: its tags as cards, none asked for yet (the window asks).
    let v = call(&mut api, &mut app, m::TAGS_SIDE, json!({"folder": "objects/test"}));
    assert_eq!((v["view"].clone(), v["folder"].clone()), (json!("folder"), json!("objects\\test")));
    assert_eq!(v["gallery"]["count"], 2);
    let cards = v["gallery"]["cards"].as_array().unwrap();
    let card = |address: &str| cards.iter().find(|c| c["address"] == address).unwrap().clone();
    assert_eq!((card(BLASTER)["kind"].clone(), card(BLASTER)["picture"].clone()), (json!("model"), json!("unasked")));
    assert_eq!((card(PIXELS)["kind"].clone(), card(PIXELS)["name"].clone()), (json!("bitmap"), json!("pixels")));
    // A tag in front of the chain: its own preview, unchanged.
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": BLASTER}));
    let v = call(&mut api, &mut app, m::TAGS_SIDE, json!({}));
    assert_eq!((v["view"].clone(), v["tag"].clone(), v["gallery"].clone()), (json!("tag"), json!(BLASTER), json!(null)));
    // A folder clicked with a tag in front wins until another tag is.
    let v = call(&mut api, &mut app, m::TAGS_SIDE, json!({"folder": "levels"}));
    assert_eq!((v["view"].clone(), v["gallery"]["count"].clone()), (json!("folder"), json!(1)));
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS}));
    assert_eq!(call(&mut api, &mut app, m::TAGS_SIDE, json!({}))["view"], "tag");
    // Clear drops a folder.
    call(&mut api, &mut app, m::TAGS_SIDE, json!({"folder": "objects"}));
    let v = call(&mut api, &mut app, m::TAGS_SIDE, json!({"clear": true}));
    assert_eq!(v["view"], "tag");
    app.frame.chain.restore(None);
    assert_eq!(call(&mut api, &mut app, m::TAGS_SIDE, json!({}))["view"], "empty");
}

// ---- engine.live: the Engine pages ----------------------------------------

mod engine_live {
    use crate::play::engine::live::{Answer, Job, Query, Which};

    use super::*;

    fn ok(method: &'static str, v: Value) -> Answer {
        Answer { method, result: Ok(v) }
    }

    /// One `world.query` page of `objects`, `total` matching.
    fn page(total: u64, objects: Value) -> Answer {
        ok("world.query", json!({"at": {"tick": 900}, "total": total, "offset": 0, "more": false, "objects": objects}))
    }

    fn populated() -> Vec<Answer> {
        vec![
            ok("world.pools", json!({"actors": 12, "decals": 300, "particles": null, "capacity": {"decals": 1024, "particles": 2048}})),
            ok("host.memory", json!({"footprint_bytes": 2000, "peak_bytes": 3000, "soft": 4000, "hard": 0, "probes": {"agent.pending_requests": 1}})),
            page(2, json!([
                {"id": "weapon.e0000002", "kind": "weapon", "tag": "e1000007", "tag_name": "objects\\weapons\\rifle", "pos": [1.0, 2.0, 3.5]},
                {"id": "scenery.e0000001", "kind": "scenery", "tag": "00001234"},
            ])),
        ]
    }

    #[test]
    fn with_no_game_each_page_is_offline_and_a_bad_page_is_refused() {
        let t = Temp::new("engine-live-offline");
        let mut app = app(&t);
        let mut api = Api::new();
        for page in ["session", "rendering", "objects"] {
            let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": page}));
            assert_eq!((v["paired"].as_bool(), v["state"].as_str()), (Some(false), Some("offline")), "{page}: {v}");
        }
        assert!(app.pairing.engine_live.gate(Which::Objects).wanted, "a read shows the page");
        assert_eq!(code_of(api.call(&mut app, m::ENGINE_LIVE, json!({"page": "scenario"}))), code::INVALID_PARAMS);
        assert_eq!(code_of(api.call(&mut app, m::ENGINE_LIVE, json!({"page": "session", "filter": "weapon"}))), code::INVALID_PARAMS);
    }

    #[test]
    fn a_populated_game_reads_as_its_memory_pools_and_objects_not_the_scenario() {
        let t = Temp::new("engine-live-populated");
        let mut app = app(&t);
        let mut api = Api::new();
        app.pairing.engine_live.answer_for_test(1, Job::Objects(Query::default()), populated());
        let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": "objects"}));
        assert_eq!((v["state"].as_str(), v["session"].as_u64()), (Some("ready"), Some(1)));
        assert_eq!(v["memory"]["bound"]["of"], "soft limit");
        assert_eq!(v["pools"]["rows"][1], json!({"name": "decals", "used": 300, "capacity": 1024}));
        let ids: Vec<&str> = v["table"]["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["weapon.e0000002", "scenery.e0000001"], "the game's objects in its order");
        assert_eq!(v["table"]["rows"][0]["definition"], "objects\\weapons\\rifle");
        assert_eq!((v["table"]["empty"].as_bool(), v["table"]["truncated"].as_bool()), (Some(false), Some(false)));

        // The controls: the filter goes to the game, the selection is kept by id.
        let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": "objects", "filter": "weapon rifle", "select": "weapon.e0000002", "hold": true}));
        assert_eq!(v["query"]["kinds"], json!(["weapon"]));
        assert_eq!(v["query"]["tag"], "rifle");
        assert_eq!(v["table"]["current"], false, "the shown page answers the old filter until the next read");
        assert_eq!((v["selected"]["id"].as_str(), v["selected"]["state"].as_str()), (Some("weapon.e0000002"), Some("waiting")));
        assert_eq!(v["hold"], true);
        let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": "objects", "select": null}));
        assert!(v["selected"].is_null());
        assert_eq!(code_of(api.call(&mut app, m::ENGINE_LIVE, json!({"page": "objects", "select": 7}))), code::INVALID_PARAMS);
    }

    #[test]
    fn an_empty_world_is_empty_not_failed_and_a_filter_that_keeps_none_says_so() {
        let t = Temp::new("engine-live-empty");
        let mut app = app(&t);
        let mut api = Api::new();
        app.pairing.engine_live.answer_for_test(1, Job::Objects(Query::default()), vec![page(0, json!([]))]);
        let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": "objects"}));
        assert_eq!(v["state"], "ready");
        assert_eq!((v["table"]["empty"].as_bool(), v["table"]["no_matches"].as_bool()), (Some(true), Some(false)));
        assert!(v["failures"].as_array().unwrap().is_empty() && v["error"].is_null());

        let filtered = Query { kinds: vec!["vehicle".into()], ..Query::default() };
        app.pairing.engine_live.answer_for_test(1, Job::Objects(filtered), vec![page(0, json!([]))]);
        let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": "objects"}));
        assert_eq!((v["table"]["empty"].as_bool(), v["table"]["no_matches"].as_bool()), (Some(false), Some(true)));
    }

    #[test]
    fn a_new_session_at_the_same_socket_starts_empty_and_drops_the_old_replies() {
        let t = Temp::new("engine-live-new-session");
        let mut app = app(&t);
        let mut api = Api::new();
        let live = &mut app.pairing.engine_live;
        live.answer_for_test(1, Job::Objects(Query::default()), populated());
        live.select(Some("weapon.e0000002".into()));
        let late = live.in_flight_for_test(1, Which::Objects);
        // The game restarts at the same socket: the resolver gives a new nonce.
        live.rekey(Some(2));
        live.accept(
            crate::play::engine::live::Done { nonce: 1, id: late, job: Job::Objects(Query::default()), answers: populated() },
            std::time::Instant::now(),
        );
        let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": "objects"}));
        assert_eq!((v["session"].as_u64(), v["state"].as_str()), (Some(2), Some("waiting")));
        assert!(v["table"].is_null() && v["memory"].is_null() && v["selected"].is_null(), "nothing of the old process: {v}");
    }

    #[test]
    fn the_session_page_is_the_games_process_and_level() {
        let t = Temp::new("engine-live-session");
        let mut app = app(&t);
        let mut api = Api::new();
        let answers = vec![
            ok("session.status", json!({"at": {"map": "ascension", "mode": "multiplayer", "phase": "gameplay", "tick": 4200, "ticks": 4300, "map_ticks": 900, "present": 4000, "paused": false}, "fps": 60.0})),
            ok("session.takeover_info", json!({"window": false, "pid": 4242})),
            ok("host.memory", json!({"footprint_bytes": 2000, "samples": [[90000, 2000]]})),
            Answer { method: "game.code", result: Err(crate::play::engine::live::Failed { code: Some(agent_proto::code::METHOD_NOT_FOUND), message: "game.code: no such method".into(), late: false }) },
        ];
        app.pairing.engine_live.answer_for_test(4, Job::Session, answers);
        let v = call(&mut api, &mut app, m::ENGINE_LIVE, json!({"page": "session"}));
        assert_eq!((v["view"]["map"].as_str(), v["view"]["pid"].as_u64(), v["view"]["windowed"].as_bool()), (Some("ascension"), Some(4242), Some(false)));
        assert_eq!((v["view"]["uptime_ms"].as_u64(), v["view"]["fps"].as_f64()), (Some(90000), Some(60.0)));
        assert_eq!(v["absent"], json!(["game.code"]), "a host without game.code is not a failure");
        assert!(v["failures"].as_array().unwrap().is_empty());
    }
}

#[test]
fn the_library_shows_objects_and_reads_the_parts_in_one_call() {
    let t = Temp::new("library-object");
    let (mut app, mut api) = ready(&t);
    let layout = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags":{"group_by":"objects"}}));
    assert_eq!(layout["tags"]["group_by"], "objects");
    let object = call(&mut api, &mut app, m::LIBRARY_OBJECT, json!({"name":"Blaster","scope":"all"}));
    assert_eq!(object["address"], BLASTER);
    assert_eq!(object["kind"], "Weapons");
    assert!(object["parts"].as_array().unwrap().iter().any(|p| {
        p["tags"].as_array().unwrap().iter().any(|t| t["address"] == PIXELS)
    }));
    assert_eq!(object, call(&mut api, &mut app, m::LIBRARY_OBJECT, json!({"address":BLASTER,"scope":"all"})));
    assert_eq!(app.frame.tags_home.show_object, None);
    let before = app.front_page();
    app.close_library();
    app.frame.tags_home.objects = false;
    assert_eq!(code_of(api.call(&mut app, m::LIBRARY_OBJECT, json!({"address":PIXELS,"show":true}))), code::INVALID_PARAMS);
    assert!(!app.frame.tags_home.objects && !app.frame.library.focus);
    let shown = call(&mut api, &mut app, m::LIBRARY_OBJECT, json!({"address":BLASTER,"scope":"all","show":true}));
    assert_eq!(shown, object);
    assert!(app.frame.tags_home.objects && app.frame.library.focus);
    assert_eq!(app.library_scope().id(), "all");
    assert_eq!(app.frame.tags_home.show_object.as_deref(), Some(BLASTER));
    assert_eq!(app.front_page(), before);
    assert!(app.frame.tags_home.recent_objects.is_empty(), "a reveal does not open a tag");
    call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags":{"group_by":"folders"}}));
    assert!(!app.frame.tags_home.objects);
    assert_eq!(app.frame.tags_home.show_object, None);
    let asked = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags":{"find":"blaster"}}));
    assert!(asked["tags"]["found"].is_null(), "the pane has not drawn since");
    assert_eq!(app.frame.library_find.as_deref(), Some("blaster"));
}
