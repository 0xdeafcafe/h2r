//! `node.resolve`, `node.links` and `node.reach` over the graph's invented
//! tree of three maps (`app::graph::tests`).

use super::*;
use crate::app::graph::tests::{Temp as GraphTemp, raw, tree};

fn ready(t: &GraphTemp) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    (app, Api::new())
}

/// A tag in three maps (two read one content, one another) is one row of
/// the Library by its path, "3 maps" with two variants and how many maps
/// share each; the graph answers the same.
#[test]
fn the_library_and_the_graph_list_a_tag_once_with_its_variants() {
    let t = GraphTemp::new("api-library-variants");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::LIBRARY_LIST, json!({"text": "pixels"}));
    assert_eq!(v["total"], 1);
    let row = &v["rows"][0];
    assert_eq!(row["address"], "tag:bitm:objects\\pixels");
    assert_eq!((row["maps"].clone(), row["variants"].clone()), (json!(3), json!(2)));
    assert_eq!(row["in_maps"], "3 maps, 2 variants");
    let shared: Vec<(String, u64)> = row["copies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["label"].as_str().unwrap().to_owned(), c["count"].as_u64().unwrap()))
        .collect();
    assert_eq!(shared, [("A".to_owned(), 2), ("B".to_owned(), 1)]);
    assert_eq!(row["copies"][0]["maps"], json!(["alpha", "gamma"]));
    let v = call(&mut api, &mut app, m::NODE_REACH, json!({"address": "tag:bitm:objects\\pixels"}));
    assert_eq!(v["count"], 3);
    assert_eq!(v["variants"][0]["count"], 2);
    assert_eq!(v["variants"][1]["maps"], json!(["beta"]));
}

#[test]
fn node_resolve_answers_each_kind_of_address() {
    let t = GraphTemp::new("api-resolve");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::NODE_RESOLVE, json!({"address": "map:beta"}));
    assert_eq!(v["exists"], true);
    assert_eq!(v["kind"], "map");
    assert_eq!(v["tags"], 3);
    assert_eq!(v["scenario"], "tag:scnr:scenarios\\beta");

    let v = call(
        &mut api,
        &mut app,
        m::NODE_RESOLVE,
        json!({"address": "tag:bitm:objects\\pixels"}),
    );
    assert_eq!(v["exists"], true);
    assert_eq!(v["reach"], 3);
    assert_eq!(v["variants"].as_array().unwrap().len(), 2);
    assert_eq!(v["variants"][0]["maps"], json!(["alpha", "gamma"]));

    // A map's copy, and a part of a tag (named, not looked up).
    let v = call(
        &mut api,
        &mut app,
        m::NODE_RESOLVE,
        json!({"address": "tag:weap:objects\\weapons\\rifle@gamma"}),
    );
    assert_eq!(
        (v["exists"].as_bool(), v["in_map"].as_bool()),
        (Some(false), Some(false))
    );
    let v = call(
        &mut api,
        &mut app,
        m::NODE_RESOLVE,
        json!({"address": "tag:bitm:objects\\pixels#image/0"}),
    );
    assert_eq!(v["kind"], "resource");
    assert_eq!(
        (v["exists"].as_bool(), v["part_checked"].as_bool()),
        (Some(true), Some(false))
    );

    let v = call(
        &mut api,
        &mut app,
        m::NODE_RESOLVE,
        json!({"address": format!("raw:{}", raw(1))}),
    );
    assert_eq!(
        (v["exists"].as_bool(), v["held_by"].as_u64()),
        (Some(true), Some(1))
    );

    // Well formed and not there; a kind not held yet; not an address.
    let v = call(&mut api, &mut app, m::NODE_RESOLVE, json!({"address": "map:nowhere"}));
    assert_eq!(v["exists"], false);
    let v = call(&mut api, &mut app, m::NODE_RESOLVE, json!({"address": "pkg:br-tuning"}));
    assert_eq!(
        (v["exists"].as_bool(), v["indexed"].as_bool()),
        (Some(false), Some(false))
    );
    assert_eq!(
        code_of(api.call(&mut app, m::NODE_RESOLVE, json!({"address": "lockout"}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn node_links_walk_uses_and_used_by() {
    let t = GraphTemp::new("api-links");
    let (mut app, mut api) = ready(&t);
    let v = call(
        &mut api,
        &mut app,
        m::NODE_LINKS,
        json!({"address": "tag:weap:objects\\weapons\\rifle"}),
    );
    assert_eq!(
        v["uses"]["uses"]["bitm"]["items"],
        json!(["tag:bitm:objects\\pixels"])
    );
    assert_eq!(v["uses"]["holds"]["raw"]["count"], 1);
    assert_eq!(v["used_by"]["uses"]["scnr"]["count"], 2);

    // One direction, one edge.
    let v = call(
        &mut api,
        &mut app,
        m::NODE_LINKS,
        json!({"address": "tag:bitm:objects\\pixels", "direction": "used_by", "edge": "uses"}),
    );
    assert!(v.get("uses").is_none());
    assert_eq!(v["used_by"]["uses"]["scnr"]["count"], 2);
    assert_eq!(v["used_by"]["uses"]["weap"]["count"], 1);

    // `limit` shortens the list, not the count.
    let v = call(
        &mut api,
        &mut app,
        m::NODE_LINKS,
        json!({"address": "map:alpha", "limit": 1}),
    );
    assert_eq!(v["used_by"]["in"]["bitm"]["count"], 1);
    assert_eq!(v["used_by"]["in"]["scnr"]["items"].as_array().unwrap().len(), 1);

    let e = api
        .call(&mut app, m::NODE_LINKS, json!({"address": "map:nowhere"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::NODE_LINKS,
            json!({"address": "map:alpha", "edge": "x"})
        )),
        code::INVALID_PARAMS
    );
}

#[test]
fn node_reach_names_the_maps_that_hold_a_tag() {
    let t = GraphTemp::new("api-reach");
    let (mut app, mut api) = ready(&t);
    let v = call(
        &mut api,
        &mut app,
        m::NODE_REACH,
        json!({"address": "tag:weap:objects\\weapons\\rifle"}),
    );
    assert_eq!(v["maps"], json!(["alpha", "beta"]));
    assert_eq!((v["count"].as_u64(), v["total"].as_u64()), (Some(2), Some(3)));
    let v = call(
        &mut api,
        &mut app,
        m::NODE_REACH,
        json!({"address": "tag:bitm:objects\\pixels"}),
    );
    assert_eq!(v["maps"], json!(["alpha", "beta", "gamma"]));
    assert_eq!(v["variants"].as_array().unwrap().len(), 2);
    let v = call(
        &mut api,
        &mut app,
        m::NODE_REACH,
        json!({"address": format!("raw:{}", raw(3))}),
    );
    assert_eq!(v["maps"], json!(["beta"]));
    let v = call(&mut api, &mut app, m::NODE_REACH, json!({"address": "map:nowhere"}));
    assert_eq!(
        (v["exists"].as_bool(), v["count"].as_u64()),
        (Some(false), Some(0))
    );
}

#[test]
fn node_methods_say_when_there_is_no_tree_and_status_carries_the_index() {
    let t = GraphTemp::new("api-none");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let e = api
        .call(&mut app, m::NODE_REACH, json!({"address": "map:alpha"}))
        .unwrap_err();
    assert_eq!(e.code, code::NOT_YET);
    assert_eq!(e.data.unwrap()["index"]["state"], "none");
    // With a tree, status starts the Index and reports it.
    tree(&app.tags_root());
    let s = call(&mut api, &mut app, m::WORKSPACE_STATUS, json!({}));
    assert!(
        matches!(s["index"]["state"].as_str(), Some("building" | "ready")),
        "{}",
        s["index"]
    );
    app.wait_index();
    let s = call(&mut api, &mut app, m::WORKSPACE_STATUS, json!({}));
    assert_eq!(s["index"]["state"], "ready", "{}", s["index"]);
    assert_eq!(s["index"]["maps"], 3);
}
