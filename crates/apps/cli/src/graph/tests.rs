//! The graph's tests: the queries over a small hand-built model, the SQL the
//! build writes, and the `sqlite3 -json` reader. None needs an image or the
//! `sqlite3` tool.

use std::collections::BTreeSet;

use super::model::{Acc, Edge, Func, Indirect, Model, OwnerRow, Region, Side, parse_rows};
use super::query::{self, SideFilter};

fn func(addr: u32, name: &str, side: Side) -> Func {
    Func { addr, end: addr + 0x20, bytes: 0x20, section: ".text".into(), source: "Call".into(), name: name.into(), side }
}

fn edge(from: u32, to: u32, kind: &str) -> Edge {
    Edge { from, to, kind: kind.into(), site: from, n: 1 }
}

fn acc(func: u32, base: u32, off: i32, ptr: bool, read: bool, write: bool) -> Acc {
    Acc { func, base, off, ptr, size: 4, read, write, indexed: false, site: func, n: 1 }
}

const TICK: u32 = 0x1000;
const A: u32 = 0x2000; // lifted, called by the tick and by B
const B: u32 = 0x3000; // rust, calls A
const C: u32 = 0x4000; // lifted, reached from A through a held address
const D: u32 = 0x5000; // lifted, unreachable from the tick
const STORE: u32 = 0x9000;
const FLAG: u32 = 0x9100;

/// tick -> A, tick -> B, B -> A, A -(ref)-> C, D -> A.
fn model() -> Model {
    let mut m = Model::default();
    for (a, n, s) in [
        (TICK, "game_tick", Side::Lifted),
        (A, "obj_update", Side::Lifted),
        (B, "obj_think", Side::Rust),
        (C, "", Side::Lifted),
        (D, "dead", Side::Lifted),
    ] {
        m.funcs.insert(a, func(a, n, s));
    }
    m.edges = vec![edge(TICK, A, "call"), edge(TICK, B, "call"), edge(B, A, "call"), edge(A, C, "ref"), edge(D, A, "tail")];
    m.regions = vec![
        Region { name: "OBJECT_STORE".into(), addr: STORE, size: 0, kind: "global".into(), doc: String::new() },
        Region { name: "doc heading".into(), addr: STORE, size: 0, kind: "doc".into(), doc: String::new() },
        Region { name: "FLAG".into(), addr: FLAG, size: 0x10, kind: "const".into(), doc: String::new() },
    ];
    m.accesses = vec![
        acc(A, STORE, 0, false, true, false),   // A reads [STORE]
        acc(A, STORE, 0x10, true, true, true),  // A reads and writes [[STORE]+0x10]
        acc(B, STORE, 0x10, true, false, true), // B writes [[STORE]+0x10]
        acc(C, FLAG, 4, false, true, false),    // C reads FLAG+4
        acc(D, FLAG, 0, false, false, true),
    ];
    m.indirect = vec![Indirect { from: B, site: B, via: "vtable".into(), global: STORE, off: 0xc }];
    m.owners = vec![OwnerRow {
        addr: B,
        side: "rust".into(),
        point: "OBJ_THINK".into(),
        feature: "game".into(),
        label: String::new(),
        kind: "replaces_guest_at".into(),
        source: "crates/x.rs:1".into(),
    }];
    m
}

fn addrs(v: &serde_json::Value, key: &str) -> BTreeSet<u64> {
    v[key].as_array().unwrap().iter().map(|v| v["addr"].as_u64().unwrap()).collect()
}

#[test]
fn callees_walk_by_depth_and_name_the_edge_kind() {
    let m = model();
    let r = query::neighbours(&m, TICK, true, 1, false);
    assert_eq!(addrs(&r.json, "callees"), BTreeSet::from([u64::from(A), u64::from(B)]));
    let deep = query::neighbours(&m, TICK, true, 2, false);
    assert!(deep.json["callees"].as_array().unwrap().iter().any(|v| v["addr"] == C && v["kind"] == "ref" && v["depth"] == 2));
    // --direct leaves the held address out.
    let direct = query::neighbours(&m, TICK, true, 2, true);
    assert!(!addrs(&direct.json, "callees").contains(&u64::from(C)));
}

#[test]
fn callers_walk_backwards() {
    let m = model();
    let r = query::neighbours(&m, A, false, 1, false);
    assert_eq!(addrs(&r.json, "callers"), BTreeSet::from([u64::from(TICK), u64::from(B), u64::from(D)]));
}

#[test]
fn a_path_is_the_shortest_and_none_is_null() {
    let m = model();
    let r = query::path(&m, TICK, C, false);
    let p: Vec<u64> = r.json["path"].as_array().unwrap().iter().map(|v| v["addr"].as_u64().unwrap()).collect();
    assert_eq!(p, [u64::from(TICK), u64::from(A), u64::from(C)]);
    assert_eq!(r.json["path"][0]["kind_to_next"], "call");
    assert!(query::path(&m, C, TICK, false).json["path"].is_null());
}

#[test]
fn reach_splits_the_closure_by_side_and_counts_crossings() {
    let m = model();
    let r = query::reach(&m, TICK, false, 10);
    assert_eq!(r.json["total"], 4); // tick, A, B, C; not D
    assert_eq!(r.json["sides"]["rust"]["functions"], 1);
    assert_eq!(r.json["sides"]["lifted"]["functions"], 3);
    assert_eq!(r.json["lifted_to_rust_edges"], 1); // tick -> B
    assert_eq!(r.json["rust_to_lifted_edges"], 1); // B -> A
}

#[test]
fn touches_a_region_lists_readers_and_writers_through_the_pointer() {
    let m = model();
    let r = query::touches(&m, "OBJECT_STORE", 0).unwrap();
    let fns = r.json["touches"][0]["functions"].as_array().unwrap();
    let get = |a: u32| fns.iter().find(|v| v["addr"] == a).unwrap();
    assert_eq!((get(A)["read"].as_bool(), get(A)["write"].as_bool()), (Some(true), Some(true)));
    assert_eq!((get(B)["read"].as_bool(), get(B)["write"].as_bool()), (Some(false), Some(true)));
    assert_eq!(get(B)["ptr_offsets"], serde_json::json!([0x10]));
    assert_eq!(get(A)["abs"], serde_json::json!([i64::from(STORE)]));
    // By address, with a span covering FLAG's 16 bytes.
    let by_addr = query::touches(&m, &format!("{FLAG:#x}"), 0x10).unwrap();
    assert_eq!(by_addr.json["touches"][0]["functions"].as_array().unwrap().len(), 2);
    assert!(query::touches(&m, "NOPE", 0).is_err());
}

#[test]
fn boundary_lists_crossing_calls_and_shared_globals() {
    let m = model();
    let r = query::boundary(&m, &BTreeSet::from([B]));
    // B calls A (outside); the tick calls B (a way in).
    assert_eq!(r.json["calls_out"][0]["callee"]["addr"], A);
    assert_eq!(r.json["calls_in"][0]["entry"]["addr"], B);
    // [[STORE]+x]: B writes, A (outside) reads and writes: both write.
    let shared = r.json["shared_data"].as_array().unwrap();
    let s = shared.iter().find(|s| s["pointer_target"] == true).expect("the pointer region is shared");
    assert_eq!(s["both_write"], true);
    assert_eq!(r.json["indirect_calls"][0]["via"], "vtable");
    // FLAG is touched only outside: not shared.
    assert!(!shared.iter().any(|s| s["addr"] == FLAG));
}

#[test]
fn owned_is_the_functions_rust_replaces() {
    let m = model();
    assert_eq!(query::parse_set(&m, "@owned").unwrap(), BTreeSet::from([B]));
    assert_eq!(query::parse_set(&m, "game_tick, 0x2010").unwrap(), BTreeSet::from([TICK, A]));
    assert!(query::parse_set(&m, "").is_err());
}

#[test]
fn vital_ranks_by_tick_callers_and_leaves_out_what_the_tick_misses() {
    let m = model();
    let r = query::vital(&m, TICK, false, SideFilter::Only(Side::Lifted), 10);
    let ranked = r.json["ranked"].as_array().unwrap();
    // A has two tick callers (tick, B); C has one (A). D is not in the tick.
    assert_eq!(ranked[0]["addr"], A);
    assert_eq!(ranked[0]["tick_callers"], 2);
    assert_eq!(ranked[0]["tick_descendants"], 1);
    assert_eq!(ranked[1]["addr"], C);
    assert!(!ranked.iter().any(|v| v["addr"] == D));
    // Rust-side functions are ranked only when asked.
    let all = query::vital(&m, TICK, false, SideFilter::All, 10);
    assert!(all.json["ranked"].as_array().unwrap().iter().any(|v| v["addr"] == B));
}

#[test]
fn names_and_addresses_resolve_to_functions() {
    let m = model();
    assert_eq!(query::resolve(&m, "obj_update").unwrap(), A);
    assert_eq!(query::resolve(&m, "OBJ_UPDATE").unwrap(), A);
    assert_eq!(query::resolve(&m, "0x2000").unwrap(), A);
    assert_eq!(query::resolve(&m, "0x2010").unwrap(), A); // inside A
    assert!(query::resolve(&m, "0x2100").is_err());
    assert!(query::resolve(&m, "missing").is_err());
}

#[test]
fn a_region_at_an_address_prefers_a_global_and_covers_its_extent() {
    let m = model();
    assert_eq!(m.region_name(STORE), "OBJECT_STORE");
    assert_eq!(m.region_name(FLAG + 8), "FLAG");
    assert_eq!(m.region_name(0x1234), "0x00001234");
}

#[test]
fn the_sql_creates_every_table_and_escapes_text() {
    let mut m = model();
    m.regions[0].doc = "it's quoted".into();
    let sql = m.to_sql();
    for t in ["meta", "functions", "calls", "indirect_calls", "accesses", "regions", "owners"] {
        assert!(sql.contains(&format!("CREATE TABLE {t}(")), "{t}");
    }
    assert!(sql.contains("INSERT INTO functions VALUES(8192,8224,32,'.text','Call','obj_update','lifted');"));
    assert!(sql.contains("'it''s quoted'"));
    assert!(sql.contains("INSERT INTO calls VALUES(4096,8192,'call',4096,1);"));
    assert!(sql.trim_end().ends_with("COMMIT;"));
    // Same model, same script.
    assert_eq!(sql, m.to_sql());
}

#[test]
fn the_sqlite_json_reader_takes_rows_and_no_rows() {
    assert!(parse_rows(b"").unwrap().is_empty());
    assert!(parse_rows(b"\n").unwrap().is_empty());
    let rows = parse_rows(br#"[{"addr":4096,"name":"x"},{"addr":8192,"name":"y"}]"#).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(parse_rows(b"{}").is_err());
}
