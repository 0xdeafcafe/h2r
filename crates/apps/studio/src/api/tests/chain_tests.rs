//! `chain.get`, `chain.open`, `chain.back`, `chain.forward`, `chain.close` and `node.peek`
//! over the graph's invented tree of three maps (`app::graph::tests`).

use super::*;
use crate::app::graph::tests::{Temp as GraphTemp, tree};

fn ready(t: &GraphTemp) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    (app, Api::new())
}

const RIFLE: &str = "tag:weap:objects\\weapons\\rifle";
const PIXELS: &str = "tag:bitm:objects\\pixels";

#[test]
fn the_chain_starts_at_here_and_grows_one_hop_at_a_time() {
    let t = GraphTemp::new("chain-grow");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(v["links"], json!([]));
    assert_eq!((v["cursor"].clone(), v["bench"].clone()), (Value::Null, Value::Null));
    assert_eq!(v["here"]["map"], Value::Null);
    assert_eq!(v["global"]["package_default"], "scratch");

    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE}));
    assert_eq!((v["hopped"].clone(), v["cursor"].clone()), (json!(true), json!(0)));
    assert_eq!(v["link"]["chip"]["mark"], "T");
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "tab": "bytes", "selection": "image/0", "follow": true}));

    let v = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(v["links"].as_array().unwrap().len(), 2);
    assert_eq!(v["cursor"], 1);
    assert_eq!(v["bench"]["address"], PIXELS);
    assert_eq!(v["bench"]["tab"], "bytes");
    assert_eq!(v["bench"]["chip"]["text"], "[B] pixels > Pixels  3 maps  disc  changed by: none");
    assert_eq!(v["bench"]["edit_strip"]["of"], 3);
    assert_eq!((v["can_back"].clone(), v["can_forward"].clone()), (json!(true), json!(false)));

    // The same address again updates the bench and adds no link.
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "tab": "data", "follow": true}));
    assert_eq!((v["hopped"].clone(), v["cursor"].clone()), (json!(false), json!(1)));

    // Refusals: not in the tree, no such lens, a lens a tag-less node lacks.
    assert_eq!(
        api.call(&mut app, m::CHAIN_OPEN, json!({"address": "map:nowhere"})).unwrap_err().code,
        code::REFUSED
    );
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "tab": "x"}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_OPEN, json!({"address": "map:alpha", "tab": "bytes"}))),
        code::INVALID_PARAMS
    );
}

/// A hop to each kind of address a bench opens for: a HUD and a screen of a
/// package (nothing of the tree holds them, so they are taken as they are),
/// a package, a level's own lens, and a tag's.
#[test]
fn chain_open_takes_each_kind_of_address_with_its_type_and_lens() {
    let t = GraphTemp::new("chain-kinds");
    let (mut app, mut api) = ready(&t);
    for (address, lens, mark, destination) in [
        ("hud:my-hud/trooper", "primary", "U", "HUD"),
        ("screen:my-hud/lobby", "primary", "U", "Screen"),
        ("pkg:my-hud", "primary", "K", "Packages"),
        ("map:alpha", "light", "L", "World"),
        (PIXELS, "changes", "B", "Pixels"),
        (RIFLE, "data", "T", "Tag data"),
    ] {
        let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": address, "tab": lens}));
        assert_eq!(v["link"]["chip"]["mark"], mark, "{address}");
        assert_eq!(v["link"]["chip"]["destination"], destination, "{address}");
        let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
        assert_eq!((g["bench"]["address"].clone(), g["bench"]["tab"].clone()), (json!(address), json!(lens)));
    }
    // A lens of another type is refused, naming the type's own.
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_OPEN, json!({"address": "hud:my-hud/trooper", "tab": "mouth"}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "tab": "rig"}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn back_restores_the_link_as_it_was_left_and_forward_returns() {
    let t = GraphTemp::new("chain-back");
    let (mut app, mut api) = ready(&t);
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE, "tab": "data", "selection": "magazine"}));
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "follow": true}));

    let v = call(&mut api, &mut app, m::CHAIN_BACK, json!({}));
    assert_eq!(v["cursor"], 0);
    assert_eq!(v["bench"]["address"], RIFLE);
    assert_eq!((v["bench"]["tab"].clone(), v["bench"]["selection"].clone()), (json!("data"), json!("magazine")));
    // Nothing closed.
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(g["links"].as_array().unwrap().len(), 2);
    assert_eq!(g["can_forward"], true);

    // Back to Here, by index; then there is nothing behind.
    let v = call(&mut api, &mut app, m::CHAIN_BACK, json!({"to": -1}));
    assert_eq!((v["cursor"].clone(), v["bench"].clone()), (Value::Null, Value::Null));
    assert_eq!(api.call(&mut app, m::CHAIN_BACK, json!({})).unwrap_err().code, code::REFUSED);

    let v = call(&mut api, &mut app, m::CHAIN_FORWARD, json!({}));
    assert_eq!(v["cursor"], 0);
    call(&mut api, &mut app, m::CHAIN_FORWARD, json!({}));
    assert_eq!(api.call(&mut app, m::CHAIN_FORWARD, json!({})).unwrap_err().code, code::REFUSED);

    // A hop from a link behind the end drops what lay past it.
    call(&mut api, &mut app, m::CHAIN_BACK, json!({"to": 0}));
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": "map:gamma", "follow": true}));
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    let addresses: Vec<&str> = g["links"].as_array().unwrap().iter().map(|l| l["address"].as_str().unwrap()).collect();
    assert_eq!(addresses, [RIFLE, "map:gamma"]);
}

#[test]
fn close_drops_the_link_and_those_past_it() {
    let t = GraphTemp::new("chain-close");
    let (mut app, mut api) = ready(&t);
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE}));
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "follow": true}));
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": "map:gamma", "follow": true}));

    let v = call(&mut api, &mut app, m::CHAIN_CLOSE, json!({"index": 1}));
    assert_eq!((v["cursor"].clone(), v["links"].clone()), (json!(0), json!(1)));
    assert_eq!(v["bench"]["address"], RIFLE);
    assert_eq!(api.call(&mut app, m::CHAIN_FORWARD, json!({})).unwrap_err().code, code::REFUSED);

    // The last link closes to Here.
    let v = call(&mut api, &mut app, m::CHAIN_CLOSE, json!({"index": 0}));
    assert_eq!((v["cursor"].clone(), v["links"].clone(), v["bench"].clone()), (Value::Null, json!(0), Value::Null));
    assert_eq!(api.call(&mut app, m::CHAIN_CLOSE, json!({"index": 0})).unwrap_err().code, code::REFUSED);
}

#[test]
fn chain_close_removes_home_as_any_link() {
    let mut app = App::new();
    let mut api = Api::new();
    app.open_page("home").unwrap();
    let home = app.frame.chain.current().unwrap().clone();
    assert_eq!(home.address.to_string(), "home:Home");
    app.open_page("games").unwrap();
    app.frame.chain.hop(home);
    let last = app.frame.chain.links.len() - 1;
    call(&mut api, &mut app, m::CHAIN_CLOSE, json!({"index": last}));
    assert_eq!(app.frame.chain.links.len(), last);
    assert!(!app.home_front());
}

#[test]
fn node_peek_reads_without_moving_the_chain() {
    let t = GraphTemp::new("chain-peek");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::NODE_PEEK, json!({"address": PIXELS}));
    assert_eq!(v["type"], "BITMAP");
    assert_eq!(v["opens_in"], "Pixels");
    assert_eq!(v["in"], "3 maps, 2 variants");
    assert_eq!(v["here"], Value::Null);
    assert_eq!(v["edit_strip"]["level_scoped"], false);
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!((g["links"].clone(), g["cursor"].clone()), (json!([]), Value::Null));

    // With a level in Here a peek is level-scoped, unless asked otherwise.
    app.show_level_for_test("alpha");
    let v = call(&mut api, &mut app, m::NODE_PEEK, json!({"address": RIFLE}));
    assert_eq!(v["here"], json!({"map": "alpha", "holds": true}));
    assert_eq!(v["edit_strip"]["scope"], json!({"kind": "level", "map": "alpha"}));
    assert_eq!(v["edit_strip"]["maps"], "This level: alpha");
    let v = call(&mut api, &mut app, m::NODE_PEEK, json!({"address": RIFLE, "from": "repository"}));
    assert_eq!(v["edit_strip"]["scope"], json!({"kind": "everywhere"}));
    assert_eq!((v["edit_strip"]["applies"].clone(), v["edit_strip"]["of"].clone()), (json!(2), json!(2)));
    assert_eq!(
        code_of(api.call(&mut app, m::NODE_PEEK, json!({"address": RIFLE, "from": "x"}))),
        code::INVALID_PARAMS
    );
    // A hop from Here keeps the level's scope down the chain.
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE}));
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "follow": true}));
    assert_eq!(v["link"]["scope"], json!({"kind": "level", "map": "alpha"}));
}

#[test]
fn chain_get_answers_while_there_is_no_tree() {
    let t = GraphTemp::new("chain-notree");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(v["links"], json!([]));
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_OPEN, json!({"address": RIFLE}))),
        code::NOT_YET
    );
}

#[test]
fn a_tag_of_the_open_level_opens_before_the_disc_is_read() {
    use crate::app::{shell_tests::Temp, tag_tests};
    let t = Temp::new("chain-early");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, crate::api::sound::tests::mouth_map(), tag_tests::registry());
    assert!(app.index().is_err(), "there is no tree to read");
    let line = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"snd!").expect("the invented sound").name.clone();
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": format!("tag:snd!:{line}"), "tab": "mouth"}));
    assert_eq!((v["cursor"].clone(), v["link"]["tab"].clone()), (json!(0), json!("mouth")));
    // One it does not have waits.
    assert_eq!(code_of(api.call(&mut app, m::CHAIN_OPEN, json!({"address": RIFLE}))), code::NOT_YET);
}

#[test]
fn an_open_is_fresh_and_a_follow_dedupes_and_the_layout_says_who_set_it() {
    let t = GraphTemp::new("chain-fresh");
    let (mut app, mut api) = ready(&t);
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE}));
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "follow": true}));
    // A pick in a list starts the chain over at that link.
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE}));
    assert_eq!(v["cursor"], 0);
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(g["links"].as_array().unwrap().len(), 1);
    // A follow to an address behind the cursor goes back to it and adds nothing.
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS, "follow": true}));
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE, "follow": true}));
    assert_eq!((v["hopped"].clone(), v["cursor"].clone()), (json!(false), json!(0)));

    // The share follows the bench in front until the user sets one.
    assert_eq!(g["layout"]["here_by"], "kind");
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": PIXELS}));
    let l = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"here": 50}));
    assert_eq!((l["here"].clone(), l["here_by"].clone()), (json!(50), json!("user")));
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": RIFLE}));
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!((g["layout"]["here"].clone(), g["layout"]["here_by"].clone()), (json!(50), json!("kind")));
}

#[test]
fn the_layout_selects_the_same_level_tab_as_the_window() {
    use crate::app::frame::Drawer;
    use crate::app::level_tab::LevelTab;
    let temp = GraphTemp::new("level-tabs");
    for name in ["alpha.map", "beta.map"] {
        std::fs::write(temp.path(name), crate::app::tag_tests::map()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(temp.path("data"));
    app.dispatch(Action::OpenSource(temp.path("")));
    let mut api = crate::api::Api::new();
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_LAYOUT, json!({"level_tab":"outliner"}))),
        code::REFUSED,
    );
    app.dispatch(Action::SelectMap("alpha".into()));
    for tab in LevelTab::ALL {
        let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"level_tab": tab.id()}));
        assert_eq!(v["level_tab"].clone(), json!(tab.id()));
        assert_eq!(app.level_tab(), Some(tab));
    }
    // The labels the row shows name the tools too; the removed tag-type
    // tabs do not.
    assert_eq!(code_of(api.call(&mut app, m::CHAIN_LAYOUT, json!({"level_tab": "Scenario tags"}))), code::INVALID_PARAMS, "the scenario tags are what the Library lists");
    for gone in ["Scenario", "Bitmaps", "Models", "HUD", "Animations"] {
        assert_eq!(
            code_of(api.call(&mut app, m::CHAIN_LAYOUT, json!({"level_tab": gone}))),
            code::INVALID_PARAMS,
            "{gone}",
        );
    }
    // The Library is a pane: `library` opens, sizes and scopes it; `home` is gone.
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"library": {"open": true, "width": 300, "scope": "all"}}));
    assert_eq!((v["library"]["open"].clone(), v["library"]["width"].clone(), v["library"]["scope"].clone()), (json!(true), json!(300.0), json!("all")));
    assert_eq!(app.loaded_map(), Some("alpha"));
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"library": {"scope": "scenario", "open": false}}));
    assert_eq!((v["library"]["open"].clone(), v["library"]["scope"].clone()), (json!(false), json!("scenario")));
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"library": {"scope": "changed"}}));
    assert_eq!(v["library"]["scope"], "changed");
    for bad in [json!({"home": "tags"}), json!({"library": {"scope": "nope"}})] {
        assert_eq!(code_of(api.call(&mut app, m::CHAIN_LAYOUT, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    for bad in [json!(false), json!({"scope":"all","width":0}), json!({"open":1}), json!({"overlay":true})] {
        let request = json!({"library": bad, "drawer": "jobs"});
        assert_eq!(code_of(api.call(&mut app, m::CHAIN_LAYOUT, request)), code::INVALID_PARAMS);
        assert_eq!(call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({})), v);
    }
    for drawer in Drawer::ALL.map(Drawer::id) {
        app.show_home();
        assert_eq!(call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"drawer": drawer}))["drawer"], drawer);
        assert!(app.home_front(), "the drawer stays under Home");
    }
    // The conversions are on the Games page (imports.view), not in a drawer tab.
    for gone in ["library", "map-tags", "generate", "imports", "patches"] {
        assert_eq!(code_of(api.call(&mut app, m::CHAIN_LAYOUT, json!({"drawer": gone}))), code::INVALID_PARAMS, "{gone}");
    }
    call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"drawer": "", "level_tab": "cinematics"}));
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_LAYOUT, json!({"level_tab":"Weather"}))),
        code::INVALID_PARAMS,
    );
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_LAYOUT, json!({"level_tab":"outliner", "drawer":"typo"}))),
        code::INVALID_PARAMS,
    );
    assert_eq!(app.level_tab(), Some(LevelTab::Cinematics));
    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
    app.choose_level_tab(LevelTab::Geometry);
    app.dispatch(Action::SelectMap("alpha".into()));
    assert_eq!(app.level_tab(), Some(LevelTab::Cinematics));
}

#[test]
fn the_layout_shows_the_maps_tags_and_filters_them() {
    use scenario_edit::BlockKind;
    let temp = GraphTemp::new("sidebar-tags");
    for name in ["alpha.map", "beta.map"] {
        std::fs::write(temp.path(name), crate::app::tag_tests::map()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(temp.path("data"));
    app.dispatch(Action::OpenSource(temp.path("")));
    let mut api = crate::api::Api::new();
    // No level: the filters answer, with no groups.
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({}));
    assert_eq!((v["level_tab"].clone(), v["tags"]["groups"].clone()), (Value::Null, Value::Null));
    assert_eq!(
        code_of(api.call(&mut app, m::CHAIN_LAYOUT, json!({"tags": {"uses": "weap"}}))),
        code::REFUSED,
    );
    app.dispatch(Action::SelectMap("alpha".into()));

    // Every tag of the map, one group per type, the scenario's among them.
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"library": {"scope": "scenario", "open": true}}));
    let groups: Vec<_> = v["tags"]["groups"].as_array().unwrap().iter().map(|g| g["group"].as_str().unwrap().to_owned()).collect();
    assert_eq!(groups.len(), 4, "{groups:?}");
    assert!(["matg", "scnr", "weap", "itmc"].iter().all(|g| groups.iter().any(|x| x == g)));
    assert_eq!((v["tags"]["shown"].clone(), v["tags"]["total"].clone()), (json!(4), json!(4)));
    assert_eq!((v["library"]["scope"].clone(), v["library"]["open"].clone()), (json!("scenario"), json!(true)));

    // A type chip, then the path words.
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags": {"types": ["Weapon"]}}));
    assert_eq!(v["tags"]["types"], json!(["weapon"]));
    assert_eq!(v["tags"]["groups"], json!([{"group": "weap", "label": v["tags"]["groups"][0]["label"], "count": 1, "first": "objects\\test\\blaster"}]));
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags": {"types": [], "text": "test kit"}}));
    assert_eq!(v["tags"]["groups"][0]["group"], "itmc");
    assert_eq!(v["tags"]["shown"], 1);
    for bad in [json!({"tags": {"types": ["sprite"]}}), json!({"tags": {"types": "weapon"}}), json!({"tags": 3}), json!({"level_tab": "sidebar"})] {
        assert_eq!(code_of(api.call(&mut app, m::CHAIN_LAYOUT, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    assert_eq!(app.frame.map_tags.text, "test kit", "a refused call changes nothing");

    // Find uses lists the weapon's referrers and outlines its placements.
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags": {"text": "", "uses": "weap"}}));
    assert!(v["tags"]["uses"].as_str().is_some_and(|id| id.starts_with("0x")));
    assert!(app.highlighted.contains(&(BlockKind::Weapons, 0)) && app.highlighted.contains(&(BlockKind::Weapons, 1)));
    assert!(v["tags"]["groups"].as_array().unwrap().iter().all(|g| g["group"] != "weap"));
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags": {"uses": null}, "level_tab": "outliner"}));
    assert_eq!((v["tags"]["uses"].clone(), v["level_tab"].clone(), v["tags"]["shown"].clone()), (Value::Null, json!("outliner"), json!(4)));
    assert!(app.highlighted.is_empty());
    assert_eq!(call(&mut api, &mut app, m::CHAIN_GET, json!({}))["layout"]["level_tab"], "outliner");
}

#[test]
fn the_layout_sets_the_tags_home_map_filter_and_view_by() {
    let mut app = App::new();
    let mut api = crate::api::Api::new();
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({}));
    assert_eq!(
        (v["tags"]["maps"].clone(), v["tags"]["mode"].clone(), v["tags"]["group_by"].clone()),
        (json!([]), json!("only_in"), json!("folders")),
    );
    let v = call(
        &mut api,
        &mut app,
        m::CHAIN_LAYOUT,
        json!({"tags": {"maps": ["alpha", "beta"], "mode": "shared_by", "group_by": "type", "results": "tree"}}),
    );
    assert_eq!(
        (v["tags"]["maps"].clone(), v["tags"]["mode"].clone(), v["tags"]["group_by"].clone()),
        (json!(["alpha", "beta"]), json!("shared_by"), json!("type")),
    );
    assert_eq!(app.frame.tags_home, crate::app::frame::TagsHome { maps: vec!["alpha".into(), "beta".into()], shared: true, by_type: true, objects: false, search_tree: true, ..Default::default() });
    assert_eq!(v["tags"]["results"], "tree");
    // One field alone leaves the others.
    let v = call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"tags": {"group_by": "folders"}}));
    assert_eq!((v["tags"]["maps"].clone(), v["tags"]["mode"].clone(), v["tags"]["group_by"].clone()), (json!(["alpha", "beta"]), json!("shared_by"), json!("folders")));
    // A bad value refuses the whole request and changes nothing.
    for bad in [
        json!({"tags": {"group_by": "kind"}}),
        json!({"tags": {"mode": "both"}}),
        json!({"tags": {"maps": "alpha"}}),
        json!({"tags": {"maps": [3]}}),
        json!({"tags": {"maps": []}, "home": "other"}),
        json!({"tags": {"maps": ["gamma"], "mode": "only_in", "group_by": "bogus"}}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::CHAIN_LAYOUT, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    assert_eq!(app.frame.tags_home.maps, ["alpha", "beta"]);
    assert!(app.frame.tags_home.shared && !app.frame.tags_home.by_type);
}

/// While the Index is built a tag of the open level opens. One that needs
/// the Index is refused to a client that asks again itself, and held until
/// the Index is in for one that asked for progress; the calls after it are
/// answered meanwhile.
#[test]
fn an_open_waits_for_the_index_and_the_open_levels_tags_do_not() {
    let t = Temp::new("chain-index-waits");
    let mut app = app(&t);
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.hold_index_building();
    let mut api = Api::new();
    app.sync_tags();
    let own = app.tags.tags().first().expect("the level has tags").clone();
    let own = format!("tag:{}:{}", own.group, own.name);
    let v = call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": own}));
    assert_eq!(v["link"]["address"], json!(own));

    let sock = t.path("c.sock");
    let (_l, rx) = server::listen(&sock).unwrap();
    let client = |progress: bool, method: &'static str, params: Value| {
        let sock = sock.clone();
        std::thread::spawn(move || {
            let mut c = studio_proto::cli::connect(&sock).unwrap();
            if progress {
                c.on_progress(|_| {});
            }
            c.call(method, params).map_err(|e| e.to_string())
        })
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut until = |api: &mut Api, app: &mut App, done: &dyn Fn(&Api) -> bool, what: &str| {
        while !done(api) {
            api.pump(app, &rx);
            assert!(std::time::Instant::now() < end, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let plain = client(false, m::CHAIN_OPEN, json!({"address": RIFLE}));
    until(&mut api, &mut app, &|_| plain.is_finished(), "a plain client is answered at once");
    let refused = plain.join().unwrap().unwrap_err();
    assert!(refused.contains("the Index is building"), "{refused}");

    let held = client(true, m::CHAIN_OPEN, json!({"address": RIFLE}));
    until(&mut api, &mut app, &|api| api.put_by() == 1, "the open is held");
    let other = client(false, m::CHAIN_GET, json!({}));
    until(&mut api, &mut app, &|_| other.is_finished(), "another call goes on");
    assert_eq!(other.join().unwrap().unwrap()["bench"]["address"], json!(own));
    assert!(!held.is_finished());

    app.invalidate_index();
    app.start_index();
    app.wait_index();
    until(&mut api, &mut app, &|_| held.is_finished(), "the open is answered");
    assert_eq!(held.join().unwrap().unwrap()["link"]["address"], json!(RIFLE));
    assert_eq!(api.put_by(), 0);
}
