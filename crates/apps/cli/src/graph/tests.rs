//! The graph's tests: the queries over a small hand-built model, the SQL the
//! build writes, and the `sqlite3 -json` reader. None needs an image or the
//! `sqlite3` tool.

use std::collections::BTreeSet;

use super::analysis;
use super::grade;
use super::islands;
use super::brief;
use super::model::{Acc, Edge, Func, Indirect, Metrics, Model, OwnerRow, Region, Side, parse_rows};
use super::query::{self, SideFilter};

#[test]
fn graph_write_preserves_an_existing_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("graph.db");
    let sibling = db.with_extension("db.tmp");
    std::fs::write(&sibling, b"input").unwrap();
    assert!(Model::default().write(&db).is_err());
    assert_eq!(std::fs::read(sibling).unwrap(), b"input");
    assert!(!db.exists());
}

fn func(addr: u32, name: &str, side: Side) -> Func {
    Func { addr, end: addr + 0x20, bytes: 0x20, section: ".text".into(), source: "Call".into(), name: name.into(), side, library: false }
}

fn edge(from: u32, to: u32, kind: &str) -> Edge {
    Edge { from, to, kind: kind.into(), site: from, n: 1 }
}

fn acc(func: u32, base: u32, off: i32, ptr: bool, read: bool, write: bool) -> Acc {
    Acc { func, base, off, ptr, size: 4, read, write, indexed: false, site: func, n: 1 }
}

use super::query::TICK;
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
    for t in ["meta", "functions", "calls", "indirect_calls", "accesses", "regions", "owners", "analysis"] {
        assert!(sql.contains(&format!("CREATE TABLE {t}(")), "{t}");
    }
    assert!(sql.contains("INSERT INTO functions VALUES(8192,8224,32,'.text','Call','obj_update','lifted',0);"));
    assert!(sql.contains("'it''s quoted'"));
    assert!(sql.contains("INSERT INTO calls VALUES(1277920,8192,'call',1277920,1);"));
    assert!(sql.trim_end().ends_with("COMMIT;"));
    // Same model, same script.
    assert_eq!(sql, m.to_sql());
}

/// `mov eax, [0x485890]; mov ecx, [eax+0x10]; mov [0x500000], ecx; ret`.
fn through_a_global() -> ir::IrFunction {
    use ir::{BinOp, Control, Expr, Gpr, Segment, Slice, Stmt, Value, Width};
    let t = |id| ir::Temp { id, width: Width::W32 };
    let flat = |offset| ir::Addr { seg: Segment::Flat, offset };
    let body = ir::IrInsn {
        pc: 0x1000,
        len: 16,
        atomic: None,
        stmts: vec![
            Stmt::Load { dst: t(0), addr: flat(Value::u32(0x0048_5890)) },
            Stmt::Assign { dst: t(1), expr: Expr::Binary { op: BinOp::Add, a: t(0).into(), b: Value::u32(0x10) } },
            Stmt::Load { dst: t(2), addr: flat(t(1).into()) },
            Stmt::Store { addr: flat(Value::u32(0x0050_0000)), value: t(2).into() },
        ],
        control: Control::Next,
    };
    let ret = ir::IrInsn {
        pc: 0x1010,
        len: 1,
        atomic: None,
        stmts: vec![Stmt::ReadReg { dst: t(3), reg: Gpr::Esp, slice: Slice::Full }, Stmt::Load { dst: t(4), addr: flat(t(3).into()) }],
        control: Control::Return { target: t(4).into(), cleanup: 0 },
    };
    ir::IrFunction {
        entry: 0x1000,
        blocks: std::collections::BTreeMap::from([(0x1000, ir::IrBlock { start: 0x1000, insns: vec![body, ret] })]),
        interior_entries: vec![],
        errors: vec![],
    }
}

#[test]
fn every_site_gets_a_location_row_and_a_guest_callee_its_live_in() {
    let functions = std::collections::BTreeMap::from([(0x1000, through_a_global())]);
    let a = locate::analyse(&functions, &locate::NoImage, &std::collections::BTreeMap::new());
    let (rows, live) = super::build::location_rows(&a, &BTreeSet::from([0x1000, 0x2000]));
    let got: Vec<(u32, &str, &str, &str, &str)> = rows.iter().map(|l| (l.site, l.op.as_str(), l.verdict.as_str(), l.class.as_str(), l.reason.as_str())).collect();
    assert_eq!(
        got,
        vec![
            (0x1000, "load", "resolved", "absolute", ""),
            (0x1000, "load", "residue", "", "pointer_in_global"),
            (0x1000, "store", "resolved", "absolute", ""),
            (0x1010, "load", "resolved", "frame", ""),
            (0x1010, "return", "resolved", "frame", ""),
        ]
    );
    // A callee the analysis has no result for gets no row.
    assert_eq!(live.iter().map(|l| l.addr).collect::<Vec<_>>(), vec![0x1000]);
    assert_eq!(live[0].regs, "");
    let mut m = model();
    m.locations = rows;
    m.live_in = live;
    let sql = m.to_sql();
    for t in ["locations", "live_in"] {
        assert!(sql.contains(&format!("CREATE TABLE {t}(")), "{t}");
    }
    assert!(sql.contains("INSERT INTO locations VALUES(4096,4096,'store',4,'resolved','absolute','','abs+0x500000');"), "{sql}");
    assert!(sql.contains("INSERT INTO live_in VALUES(4096,'','','',0);"));
}

#[test]
fn the_sqlite_json_reader_takes_rows_and_no_rows() {
    assert!(parse_rows(b"").unwrap().is_empty());
    assert!(parse_rows(b"\n").unwrap().is_empty());
    let rows = parse_rows(br#"[{"addr":4096,"name":"x"},{"addr":8192,"name":"y"}]"#).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(parse_rows(b"{}").is_err());
}

// ---------------------------------------------------------------------------
// Structure: dead, clusters, core, cut.
// ---------------------------------------------------------------------------

/// Two triangles of calls, X (0x1000..) and Y (0x2000..), joined by one call
/// from X's last function to Y's first. The X functions are named `biped_*`.
fn two_groups() -> Model {
    let mut m = Model::default();
    let x = [0x1000, 0x1100, 0x1200];
    let y = [0x2000, 0x2100, 0x2200];
    for (a, n) in x.iter().zip(["biped_update", "biped_think", "biped_post"]) {
        m.funcs.insert(*a, func(*a, n, Side::Lifted));
    }
    for a in y {
        m.funcs.insert(a, func(a, "", Side::Lifted));
    }
    for g in [x, y] {
        m.edges.push(edge(g[0], g[1], "call"));
        m.edges.push(edge(g[1], g[2], "call"));
        m.edges.push(edge(g[2], g[0], "call"));
    }
    m.edges.push(edge(0x1200, 0x2000, "call"));
    m
}

#[test]
fn the_edge_kinds_the_code_does_not_make_are_not_direct() {
    for k in ["declared", "address_taken", "indirect", "ref", "vtable"] {
        assert!(!edge(A, B, k).is_direct(), "{k}");
    }
    let mut m = model();
    m.edges.push(edge(B, C, "declared"));
    // A Rust port's declared callee is on a path, but not a direct one.
    assert!(query::path(&m, TICK, C, true).json["path"].is_null());
    let p = query::path(&m, B, C, false);
    assert_eq!(p.json["path"][0]["kind_to_next"], "declared");
}

#[test]
fn dead_is_what_no_root_reaches() {
    let mut m = model();
    let e = 0x6000;
    m.funcs.insert(e, func(e, "", Side::Lifted));
    m.edges.push(edge(D, e, "call"));
    // D is called by nobody; E only by D. C is a ref target, so a root.
    let r = analysis::dead(&m, &[], 10);
    let dead: BTreeSet<u64> = r.json["dead"].as_array().unwrap().iter().map(|v| v["addr"].as_u64().unwrap()).collect();
    assert_eq!(dead, BTreeSet::from([u64::from(D), u64::from(e)]));
    assert_eq!(r.json["dead_bytes"], 0x40);
    assert_eq!(r.json["by_side"]["lifted"]["functions"], 2);
    // Name D a root and nothing is dead.
    assert_eq!(analysis::dead(&m, &[D], 10).json["dead_functions"], 0);
    // A function found as an address in data is a root.
    m.funcs.get_mut(&e).unwrap().source = "DataPointer".into();
    assert_eq!(analysis::dead(&m, &[], 10).json["dead_functions"], 1);
}

#[test]
fn louvain_splits_two_cliques_joined_by_one_edge() {
    let mut edges = Vec::new();
    for g in [0usize, 4] {
        for i in 0..4 {
            for j in i + 1..4 {
                edges.push((g + i, g + j, 1.0));
            }
        }
    }
    edges.push((3, 4, 1.0));
    let c = analysis::louvain(8, &edges);
    assert!(c[..4].iter().all(|&x| x == c[0]));
    assert!(c[4..].iter().all(|&x| x == c[4]));
    assert_ne!(c[0], c[4]);
    assert!(analysis::modularity(8, &edges, &c) > 0.4);
    // No edges: every node alone. Same input, same answer.
    assert_eq!(analysis::louvain(3, &[]), vec![0, 1, 2]);
    assert_eq!(analysis::louvain(8, &edges), c);
}

#[test]
fn clusters_follow_the_calls_and_a_shared_region_ties_them_weakly() {
    let m = two_groups();
    let ids = analysis::cluster_ids(&m);
    assert_eq!(ids[&0x1000], ids[&0x1100]);
    assert_eq!(ids[&0x1100], ids[&0x1200]);
    assert_eq!(ids[&0x2000], ids[&0x2200]);
    assert_ne!(ids[&0x1000], ids[&0x2000]);
    // Equal sizes: the lower address is cluster 1.
    assert_eq!((ids[&0x1000], ids[&0x2000]), (1, 2));
    // A region both groups read does not merge them: it is weaker than a call.
    let mut shared = two_groups();
    shared.regions.push(Region { name: "SHARED".into(), addr: STORE, size: 0, kind: "global".into(), doc: String::new() });
    for f in [0x1000, 0x2000] {
        shared.accesses.push(acc(f, STORE, 0, false, true, false));
    }
    let ids = analysis::cluster_ids(&shared);
    assert_ne!(ids[&0x1000], ids[&0x2000]);
    // Functions with no calls between them that share a region are one cluster.
    let mut loose = Model::default();
    for a in [0x1000, 0x2000, 0x3000] {
        loose.funcs.insert(a, func(a, "", Side::Lifted));
        loose.accesses.push(acc(a, STORE, 0, false, true, true));
    }
    let ids = analysis::cluster_ids(&loose);
    assert_eq!(ids[&0x1000], ids[&0x2000]);
    assert_eq!(ids[&0x2000], ids[&0x3000]);
}

fn with_clusters(mut m: Model) -> Model {
    for (a, id) in analysis::cluster_ids(&m) {
        m.analysis.entry(a).or_default().cluster = id;
    }
    m
}

#[test]
fn the_cluster_report_names_sizes_sides_and_regions() {
    let mut m = two_groups();
    m.regions.push(Region { name: "BIPED_TABLE".into(), addr: STORE, size: 0, kind: "global".into(), doc: String::new() });
    m.accesses.push(acc(0x1000, STORE, 0, false, true, false));
    m.accesses.push(acc(0x1100, STORE, 0, false, true, false));
    m.funcs.get_mut(&0x1100).unwrap().side = Side::Rust;
    let m = with_clusters(m);
    let r = analysis::clusters_report(&m, 2, 10);
    let c = &r.json["clusters"][0];
    assert_eq!((c["id"].as_u64(), c["size"].as_u64(), c["lifted"].as_u64(), c["rust"].as_u64()), (Some(1), Some(3), Some(2), Some(1)));
    assert!(c["name"].as_str().unwrap().contains("biped"));
    assert_eq!(c["regions"][0]["region"], "BIPED_TABLE");
    assert_eq!(c["regions"][0]["functions"], 2);
    assert_eq!(r.json["clusters"].as_array().unwrap().len(), 2);
    // A group with no names and no regions is unnamed.
    assert_eq!(r.json["clusters"][1]["name"], "unnamed");
    // Nothing stored: the report says so.
    assert!(analysis::clusters_report(&two_groups(), 2, 10).text.contains("no clusters stored"));
}

#[test]
fn kcore_numbers_a_triangle_with_a_pendant() {
    let nbr = vec![BTreeSet::from([1, 2, 3]), BTreeSet::from([0, 2]), BTreeSet::from([0, 1]), BTreeSet::from([0])];
    assert_eq!(analysis::kcore(&nbr), vec![2, 2, 2, 1]);
    assert_eq!(analysis::kcore(&[BTreeSet::new()]), vec![0]);
}

#[test]
fn betweenness_counts_the_paths_through_a_node() {
    // 0 -> 1 -> 2 and 0 -> 3 -> 2, then 2 -> 4. The two shortest paths 0->2 and
    // 0->4 split between 1 and 3; 2 carries 0->4, 1->4 and 3->4.
    let fwd = vec![vec![1, 3], vec![2], vec![4], vec![2], vec![]];
    let b = analysis::betweenness(&fwd, 100);
    assert!((b[1] - 1.0).abs() < 1e-9 && (b[3] - 1.0).abs() < 1e-9, "{b:?}");
    assert!((b[2] - 3.0).abs() < 1e-9, "{b:?}");
    assert!(b[0].abs() < 1e-9 && b[4].abs() < 1e-9);
    // A chain: the middle two carry two paths each; sampling every other source scales back up.
    let chain = vec![vec![1], vec![2], vec![3], vec![]];
    let full = analysis::betweenness(&chain, 4);
    assert!((full[1] - 2.0).abs() < 1e-9);
    assert!(analysis::betweenness(&chain, 2)[1] > 0.0);
    assert!(analysis::betweenness(&[], 5).is_empty());
}

#[test]
fn core_metrics_cover_every_function() {
    let m = two_groups();
    let c = analysis::core_metrics(&m, 100);
    assert_eq!(c.len(), 6);
    assert_eq!(c[&0x1000].0, 2); // in a triangle
    assert!(c[&0x1200].1 > 0 && c[&0x2000].1 > 0); // the bridge's ends carry paths
}

#[test]
fn clusters_rank_by_tick_reach_times_centrality() {
    let mut m = model();
    for (a, cluster, between) in [(TICK, 1, 0), (A, 1, 4000), (B, 2, 0), (C, 2, 0), (D, 3, 0)] {
        m.analysis.insert(a, Metrics { cluster, kcore: 1, between });
    }
    let ranked = analysis::rank_clusters(&m, TICK);
    // Cluster 1: the tick and A, both reached, A central. Cluster 2 is reached
    // but not central; cluster 3 is not reached.
    assert_eq!(ranked[0].id, 1);
    assert_eq!(ranked[0].reach, 2);
    assert!((ranked[0].score - 2.0).abs() < 1e-9);
    assert!(ranked.iter().all(|r| r.id == 1 || r.score == 0.0));
    let r = analysis::core_report(&m, TICK, 5);
    assert_eq!(r.json["clusters"][0]["id"], 1);
    assert_eq!(r.json["functions"][0]["addr"], A);
    assert_eq!(r.json["functions"][0]["betweenness"], 4.0);
    assert!(m.to_sql().contains(&format!("INSERT INTO analysis VALUES({A},1,1,4000);")));
}

#[test]
fn cut_lists_the_edges_crossing_a_cluster_and_the_boundary() {
    let m = with_clusters(two_groups());
    let set = analysis::parse_cut_set(&m, "1").unwrap();
    assert_eq!(set, BTreeSet::from([0x1000, 0x1100, 0x1200]));
    assert_eq!(analysis::parse_cut_set(&m, "c2").unwrap(), BTreeSet::from([0x2000, 0x2100, 0x2200]));
    assert_eq!(analysis::parse_cut_set(&m, "1,c2").unwrap().len(), 6);
    assert!(analysis::parse_cut_set(&m, "9").is_err());
    // Not an id: an address still goes the way `boundary` takes it.
    assert_eq!(analysis::parse_cut_set(&m, "0x2000").unwrap(), BTreeSet::from([0x2000]));
    let r = analysis::cut(&m, &set);
    assert_eq!(r.json["edges_out"].as_array().unwrap().len(), 1);
    assert_eq!(r.json["edges_out"][0]["from"], 0x1200);
    assert_eq!(r.json["edges_out"][0]["to"], 0x2000);
    assert_eq!(r.json["edges_out"][0]["kinds"], serde_json::json!(["call"]));
    assert!(r.json["edges_in"].as_array().unwrap().is_empty());
    assert_eq!(r.json["calls_out"][0]["callee"]["addr"], 0x2000);
    // The other side of the same cut sees the edge coming in.
    let rev = analysis::cut(&m, &analysis::parse_cut_set(&m, "2").unwrap());
    assert_eq!(rev.json["edges_in"][0]["from"], 0x1200);
    // @owned goes through the same parser as `boundary`.
    assert_eq!(analysis::parse_cut_set(&model(), "@owned").unwrap(), BTreeSet::from([B]));
}

#[test]
fn library_code_is_in_no_cluster_and_no_core() {
    let mut m = two_groups();
    // A CRT helper every function calls: it must not tie the groups together or rank.
    let h = 0x3000;
    m.funcs.insert(h, func(h, "_ftol", Side::Lifted));
    m.funcs.get_mut(&h).unwrap().library = true;
    for a in [0x1000, 0x1100, 0x1200, 0x2000, 0x2100, 0x2200] {
        m.edges.push(edge(a, h, "call"));
    }
    let ids = analysis::cluster_ids(&m);
    assert!(!ids.contains_key(&h));
    assert_ne!(ids[&0x1000], ids[&0x2000]);
    assert!(!analysis::core_metrics(&m, 100).contains_key(&h));
}

#[test]
fn a_cluster_over_the_size_limit_is_split() {
    // Two triangles joined by one edge: a low resolution may make them one
    // community, and the limit of 4 splits it.
    let m = two_groups();
    let ids = analysis::cluster_ids_with(&m, analysis::ClusterOptions { resolution: 0.5, max_size: 4 });
    assert_ne!(ids[&0x1000], ids[&0x2000]);
    assert_eq!(ids[&0x1000], ids[&0x1100]);
}

#[test]
fn table_fan_out_weighs_less_than_a_call() {
    // 0x1000 calls 0x1010 and holds a table of 100 functions: the call stays
    // the tie, the table does not pull the hundred in.
    let mut m = Model::default();
    for i in 0..102u32 {
        let a = 0x1000 + 0x10 * i;
        m.funcs.insert(a, func(a, "", Side::Lifted));
    }
    m.edges.push(edge(0x1000, 0x1010, "call"));
    for i in 2..102u32 {
        m.edges.push(edge(0x1000, 0x1000 + 0x10 * i, "address_taken"));
    }
    let (_, _, e) = analysis::cluster_graph(&m);
    let call = e.iter().find(|x| (x.0, x.1) == (0, 1)).unwrap().2;
    let table = e.iter().find(|x| (x.0, x.1) == (0, 2)).unwrap().2;
    assert!(call >= 10.0 * table, "{call} {table}");
}

// ---------------------------------------------------------------------------
// grade
// ---------------------------------------------------------------------------

const L_TICK: u32 = 0x7000; // library, called twice by A and once by B
const L_HOST: u32 = 0x7100; // library, called by A, a host answer
const L_ROOT: u32 = 0x7200; // library, called by an entry point only
const L_DEAD: u32 = 0x7300; // library, called by D only
const L_RENDER: u32 = 0x7400; // library, called by a render cluster
const L_CHAIN: u32 = 0x7500; // library, called only by another library function
const ENTRY: u32 = 0x6000;
const R1: u32 = 0x6100;
const R2: u32 = 0x6200;

fn graded() -> Model {
    let mut m = model();
    for (a, n) in [(L_TICK, "XapiThing"), (L_HOST, "RtlFill"), (L_ROOT, "memcpy"), (L_DEAD, "strlen"), (L_RENDER, "D3DDevice_Draw"), (L_CHAIN, "inner")] {
        m.funcs.insert(a, Func { library: true, ..func(a, n, Side::Lifted) });
    }
    m.funcs.insert(ENTRY, Func { source: "Entry".into(), ..func(ENTRY, "", Side::Lifted) });
    m.funcs.insert(R1, func(R1, "render_scene", Side::Lifted));
    m.funcs.insert(R2, func(R2, "render_post", Side::Lifted));
    m.edges.extend([
        Edge { n: 2, ..edge(A, L_TICK, "call") },
        edge(B, L_TICK, "call"),
        edge(A, L_HOST, "call"),
        edge(ENTRY, L_ROOT, "call"),
        edge(D, L_DEAD, "call"),
        edge(R1, L_RENDER, "call"),
        edge(R1, R2, "call"),
        edge(L_TICK, L_CHAIN, "call"),
    ]);
    m.owners.push(OwnerRow { addr: L_HOST, side: "host".into(), point: String::new(), feature: String::new(), label: String::new(), kind: "host_answer".into(), source: String::new() });
    m
}

fn grade_of(rows: &[grade::Row], a: u32) -> char {
    rows.iter().find(|r| r.addr == a).unwrap().grade
}

#[test]
fn library_functions_grade_by_reach_and_host_replacement() {
    let mut m = graded();
    // A cluster the names mark as render, holding R1 and R2.
    for a in [R1, R2] {
        m.analysis.insert(a, Metrics { cluster: 1, kcore: 3, between: 0 });
    }
    let rows = grade::rows(&m);
    assert_eq!(rows.len(), 6, "only library functions are graded");
    assert_eq!(grade_of(&rows, L_TICK), 'A');
    assert_eq!(grade_of(&rows, L_CHAIN), 'A');
    assert_eq!(grade_of(&rows, L_HOST), 'B');
    assert_eq!(grade_of(&rows, L_RENDER), 'A');
    assert_eq!(grade_of(&rows, L_ROOT), 'C');
    assert_eq!(grade_of(&rows, L_DEAD), 'D');
    let t = rows.iter().find(|r| r.addr == L_TICK).unwrap();
    assert_eq!((t.calls, t.callers, t.reach, t.host, t.bytes), (3, 2, "tick", false, 0x20));
    let r = rows.iter().find(|r| r.addr == L_RENDER).unwrap();
    assert_eq!((r.reach, r.kcore), ("render", 3));
    // A before B before C before D; by calls within a grade.
    assert!(rows.windows(2).all(|w| w[0].grade <= w[1].grade));
    assert_eq!(rows[0].addr, L_TICK);
}

#[test]
fn without_clusters_render_reach_is_empty_and_the_report_says_so() {
    let m = graded();
    let rows = grade::rows(&m);
    // R1 is called by nobody, so with no render cluster its library callee is dead.
    assert_eq!(grade_of(&rows, L_RENDER), 'D');
    let r = grade::grade(&m, 3);
    assert!(r.text.contains("no clusters stored"));
    assert_eq!(r.json["grades"]["A"]["functions"], 2);
    assert_eq!(r.json["grades"]["B"]["functions"], 1);
    assert_eq!(r.json["grades"]["D"]["functions"], 2);
    assert_eq!(r.json["functions"].as_array().unwrap().len(), 6);
    // The text lists the summary first, then at most `limit` rows.
    assert!(r.text.find("A: 2").unwrap() < r.text.find("function\n").unwrap());
    assert_eq!(r.text.lines().filter(|l| l.contains(" [lifted]")).count(), 3);
}

// ---------------------------------------------------------------------------
// brief
// ---------------------------------------------------------------------------

/// [`model`] with A and C in cluster 2 and nothing else placed.
fn briefed() -> Model {
    let mut m = model();
    for a in [A, C] {
        m.analysis.insert(a, Metrics { cluster: 2, kcore: 1, between: 0 });
    }
    m
}

#[test]
fn a_brief_scopes_a_cluster_by_id_or_by_a_member_else_one_function() {
    let m = briefed();
    let by_id = brief::scope(&m, "c2").unwrap();
    assert_eq!(by_id.members, BTreeSet::from([A, C]));
    assert_eq!(by_id.cluster, Some(2));
    assert_eq!(brief::scope(&m, "2").unwrap().members, by_id.members);
    let by_member = brief::scope(&m, "0x2004").unwrap();
    assert_eq!(by_member.members, by_id.members);
    assert!(by_member.title.contains("obj_update"), "{}", by_member.title);
    // B has no stored cluster: the brief is B alone.
    let alone = brief::scope(&m, "obj_think").unwrap();
    assert_eq!((alone.cluster, alone.members), (None, BTreeSet::from([B])));
    assert!(brief::scope(&m, "c9").is_err());
}

#[test]
fn a_brief_marks_each_far_side_of_the_cut_rust_or_lifted() {
    let m = briefed();
    let r = brief::brief(&m, &brief::scope(&m, "c2").unwrap(), None, 100);
    let ins = r.json["calls_in"].as_array().unwrap();
    let far = |from: u32| ins.iter().find(|v| v["from"] == from).map(|v| v["far_side"].as_str().unwrap().to_owned());
    assert_eq!(far(B).as_deref(), Some("already Rust"));
    assert_eq!(far(TICK).as_deref(), Some("lifted"));
    assert_eq!(far(D).as_deref(), Some("lifted"));
    // A -> C stays inside the cluster.
    assert!(r.json["calls_out"].as_array().unwrap().is_empty());
    assert!(r.text.contains("| 0x00003000 obj_think [rust] | 0x00002000 obj_update [lifted] | call | already Rust |"), "{}", r.text);
    // B's brief: its call out reaches lifted A, and its port is listed.
    let rb = brief::brief(&m, &brief::scope(&m, "obj_think").unwrap(), None, 100);
    assert_eq!(rb.json["calls_out"][0]["to"], A);
    assert_eq!(rb.json["calls_out"][0]["far_side"], "lifted");
    assert_eq!(rb.json["rust"][0]["point"], "OBJ_THINK");
    assert_eq!(rb.json["rust"][0]["source"], "crates/x.rs:1");
    assert_eq!(rb.json["indirect_calls"][0]["via"], "vtable");
    // The cluster has no Rust member.
    assert!(r.json["rust"].as_array().unwrap().is_empty());
}

#[test]
fn a_brief_names_the_globals_and_who_else_writes_them() {
    let m = briefed();
    let r = brief::brief(&m, &brief::scope(&m, "c2").unwrap(), None, 100);
    let g = r.json["globals"].as_array().unwrap();
    let find = |ptr: bool, addr: u32| g.iter().find(|v| v["pointer_target"] == ptr && v["addr"] == addr).unwrap();
    let store = find(false, STORE);
    assert_eq!(store["name"], "OBJECT_STORE");
    assert_eq!(store["readers"], serde_json::json!([A]));
    let through = find(true, STORE);
    assert_eq!(through["offsets"], serde_json::json!([0x10]));
    assert_eq!(through["writers"], serde_json::json!([A]));
    assert_eq!(through["outside_writers"], serde_json::json!([B]));
    let flag = find(false, FLAG);
    assert_eq!((flag["name"].as_str(), flag["kind"].as_str()), (Some("FLAG"), Some("const")));
    assert_eq!(flag["outside_writers"], serde_json::json!([D]));
    assert!(r.text.contains("| [OBJECT_STORE] |"), "{}", r.text);
    // No image: the disassembly is left out by name.
    assert!(r.text.contains("## Disassembly\n\nLeft out"));
}

#[test]
fn a_brief_disassembles_each_member_and_names_what_it_reaches() {
    let m = briefed();
    // A: call C; mov eax, [FLAG]; push &B; ret. C has no bytes.
    let mut code_a = vec![0xe8, 0xfb, 0x1f, 0x00, 0x00, 0xa1, 0x00, 0x91, 0x00, 0x00, 0x68, 0x00, 0x30, 0x00, 0x00, 0xc3];
    code_a.resize(0x20, 0xcc);
    let read = |va: u32, len: usize| (va == A).then(|| code_a[..len.min(code_a.len())].to_vec());
    let r = brief::brief(&m, &brief::scope(&m, "c2").unwrap(), Some(&read), 4);
    let lines: Vec<&str> = r.json["disassembly"][0]["lines"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].starts_with("0x00002000  e8fb1f0000") && lines[0].ends_with("; 0x00004000 [lifted] (inside)"), "{}", lines[0]);
    assert!(lines[1].ends_with("; FLAG"), "{}", lines[1]);
    assert!(lines[2].ends_with("; &0x00003000 obj_think [rust]"), "{}", lines[2]);
    assert!(lines[3].contains("ret") && !lines[3].contains(';'), "{}", lines[3]);
    assert!(r.text.contains("Cut at 4 instructions"));
    assert!(r.json["disassembly"][1]["lines"].is_null());
    assert!(r.text.contains("### 0x00004000\n\nNo bytes in the image."));
}

#[test]
fn disasm_lines_print_as_h2_disasm_does() {
    let lines = brief::disasm_lines(&[0xc3], 0x1000, 10, &|_: &iced_x86::Instruction| None);
    assert_eq!(lines, vec![format!("0x00001000  {:<20} ret", "c3")]);
}

// ---------------------------------------------------------------------------
// islands
// ---------------------------------------------------------------------------

const ENTRY_I: u32 = 0x1000;
const P: u32 = 0x1100;
const Q: u32 = 0x1200;
const R: u32 = 0x1300;
const S: u32 = 0x1400;
const OUT: u32 = 0x6000;
const RS: u32 = 0x7000;
const G_OUT: u32 = 0x9200; // written inside, read outside
const G_IN: u32 = 0x9300; // read inside, written outside
const G_RO: u32 = 0x9400; // read on both sides
const G_PRIV: u32 = 0x9500; // written and read only inside

/// tick -> ENTRY_I, tick -> OUT; ENTRY_I -> P, Q; P, Q -> R (a diamond);
/// R -> S; S -> RS (Rust). ENTRY_I dominates ENTRY_I, P, Q, R, S and RS.
fn island_model() -> Model {
    let mut m = Model::default();
    for (a, s) in [
        (TICK, Side::Lifted),
        (ENTRY_I, Side::Lifted),
        (P, Side::Lifted),
        (Q, Side::Lifted),
        (R, Side::Lifted),
        (S, Side::Lifted),
        (OUT, Side::Lifted),
        (RS, Side::Rust),
    ] {
        m.funcs.insert(a, func(a, "", s));
    }
    m.edges = vec![
        edge(TICK, ENTRY_I, "call"),
        edge(TICK, OUT, "call"),
        edge(ENTRY_I, P, "call"),
        edge(ENTRY_I, Q, "tail"),
        edge(P, R, "call"),
        edge(Q, R, "branch"),
        edge(R, S, "call"),
        edge(S, RS, "call"),
    ];
    m.accesses = vec![
        acc(P, G_OUT, 0, false, false, true),
        acc(OUT, G_OUT, 0, false, true, false),
        acc(S, G_IN, 0, false, true, false),
        acc(OUT, G_IN, 0, false, false, true),
        acc(P, G_RO, 0, false, true, false),
        acc(OUT, G_RO, 0, false, true, false),
        acc(Q, G_PRIV, 0, false, false, true),
        acc(R, G_PRIV, 0, false, true, false),
    ];
    m
}

fn dominated(d: &islands::Doms, e: u32) -> BTreeSet<u32> {
    d.dominated(e).unwrap().into_iter().collect()
}

#[test]
fn a_region_is_what_its_entry_dominates() {
    let m = island_model();
    let d = islands::Doms::new(&m);
    assert_eq!(dominated(&d, ENTRY_I), BTreeSet::from([ENTRY_I, P, Q, R, S, RS]));
    // The diamond's join is dominated by the entry, not by either arm.
    assert_eq!(d.idom(R), Some(ENTRY_I));
    assert_eq!(dominated(&d, P), BTreeSet::from([P]));
    assert_eq!(d.idom(ENTRY_I), Some(TICK));
    assert_eq!(d.idom(TICK), None);
    // A second way in from outside takes the join (and what it leads to) out.
    let mut m2 = island_model();
    m2.edges.push(edge(OUT, R, "call"));
    let d2 = islands::Doms::new(&m2);
    assert_eq!(d2.idom(R), Some(TICK));
    assert_eq!(dominated(&d2, ENTRY_I), BTreeSet::from([ENTRY_I, P, Q]));
}

#[test]
fn held_addresses_make_roots_and_declared_edges_need_a_rust_caller() {
    // A held address to R makes it a root: only the virtual root dominates it.
    let mut m = island_model();
    m.edges.push(edge(OUT, R, "ref"));
    let d = islands::Doms::new(&m);
    assert_eq!(d.idom(R), None);
    assert_eq!(dominated(&d, ENTRY_I), BTreeSet::from([ENTRY_I, P, Q]));
    // `declared` counts only from Rust: from lifted OUT it adds nothing.
    let mut m = island_model();
    m.edges.push(edge(OUT, R, "declared"));
    assert_eq!(islands::Doms::new(&m).idom(R), Some(ENTRY_I));
    m.funcs.insert(0x7100, func(0x7100, "", Side::Rust));
    m.edges.push(edge(TICK, 0x7100, "call"));
    m.edges.push(edge(0x7100, R, "declared"));
    assert_eq!(islands::Doms::new(&m).idom(R), Some(TICK));
    // A function nothing reaches has no region.
    let mut m = island_model();
    m.funcs.insert(0x8000, func(0x8000, "", Side::Lifted));
    assert!(islands::Doms::new(&m).dominated(0x8000).is_none());
}

#[test]
fn islands_count_what_the_region_shares_with_the_rest() {
    let m = island_model();
    let d = islands::Doms::new(&m);
    let r = islands::regions(&m, &d);
    let i = r.iter().find(|i| i.entry == ENTRY_I).unwrap();
    assert_eq!((i.functions, i.bytes), (5, 5 * 0x20)); // the Rust RS is not counted
    assert_eq!((i.callers, i.is_root, i.tick), (1, false, true));
    assert_eq!(i.globals, 4);
    // G_OUT (written in, read out) and G_IN (read in, written out) are shared;
    // G_RO and G_PRIV are not.
    assert_eq!(i.wshared, 2);
    assert_eq!(i.calls_rust, 1);
    // OUT alone is too small.
    assert!(r.iter().all(|i| i.entry != OUT));
    // Maximal only: the tick's region holds ENTRY_I's, so only the tick shows.
    let report = islands::islands(&m, 10);
    assert_eq!(report.json["islands"].as_array().unwrap().len(), 1);
    assert_eq!(report.json["islands"][0]["entry"], TICK);
    assert_eq!(report.json["islands"][0]["root"], true);
    let island = &report.json["islands"][0];
    let members = island["members"].as_array().unwrap();
    assert_eq!(members.len() as u64, island["functions"].as_u64().unwrap());
    assert!(members.iter().any(|a| a == ENTRY_I));
    assert!(!members.iter().any(|a| a == RS));
}

#[test]
fn a_brief_can_be_scoped_to_an_island() {
    let m = island_model();
    let s = brief::island_scope(&m, "0x1000").unwrap();
    assert_eq!(s.members, BTreeSet::from([ENTRY_I, P, Q, R, S, RS]));
    assert_eq!(s.cluster, None);
    assert!(s.title.starts_with("island 0x00001000"), "{}", s.title);
    let r = brief::brief(&m, &s, None, 100);
    assert_eq!(r.json["calls_in"][0]["from"], TICK);
    assert!(r.json["calls_out"].as_array().unwrap().is_empty());
    let globals = r.json["globals"].as_array().unwrap();
    let g = |a: u32| globals.iter().find(|v| v["addr"] == a).unwrap();
    assert_eq!(g(G_IN)["outside_writers"][0], OUT);
    // No root reaches it: no island.
    let mut m = island_model();
    m.funcs.insert(0x8000, func(0x8000, "", Side::Lifted));
    assert!(brief::island_scope(&m, "0x8000").is_err());
}

// ---------------------------------------------------------------------------
// the coverage ledger: `ran` and `unused`
// ---------------------------------------------------------------------------

use super::ran;
use boot::coverage_ledger::{Ledger, Session};

/// A ledger of `sessions` sessions that all counted `cover`; the first one
/// entered `entered`.
fn ledger(cover: (u32, u32), sessions: u64, entered: &[(u32, u64)]) -> Ledger {
    let mut l = Ledger::default();
    for i in 0..sessions {
        let mut s = Session::new(i + 1, vec![cover]);
        l.merge(&mut s, i + 1, if i == 0 { entered } else { &[] });
    }
    l
}

#[test]
fn grade_gains_a_ran_column_only_with_a_ledger() {
    let m = graded();
    let plain = grade::grade(&m, 10);
    assert!(plain.json["functions"][0].get("ran").is_none());
    assert!(!plain.text.contains(" ran "));
    // Sessions counted everything below the render library's address; the
    // tick's library function was entered 7 times.
    let l = ledger((0, L_RENDER), 3, &[(L_TICK, 7)]);
    let r = grade::grade_with(&m, 10, Some(&l));
    assert!(r.text.contains(" ran "), "{}", r.text);
    let ran_of = |a: u32| r.json["functions"].as_array().unwrap().iter().find(|f| f["addr"] == a).unwrap()["ran"].clone();
    assert_eq!(ran_of(L_TICK), 7);
    assert_eq!(ran_of(L_DEAD), "never");
    assert!(ran_of(L_RENDER).is_null(), "no session counted it");
}

#[test]
fn islands_count_entries_into_the_whole_region() {
    let m = island_model();
    assert!(!islands::islands(&m, 10).text.contains("| ran |"));
    let l = ledger((0, 0x100000), 2, &[(P, 4), (Q, 1)]);
    let r = islands::islands_with(&m, 10, Some(&l));
    assert!(r.text.contains("| ran |"));
    assert_eq!(r.json["islands"][0]["ran"], 5);
    let l = ledger((0, 0x100000), 2, &[]);
    assert_eq!(islands::islands_with(&m, 10, Some(&l)).json["islands"][0]["ran"], "never");
    let l = ledger((0x90000, 0x91000), 2, &[]);
    assert!(islands::islands_with(&m, 10, Some(&l)).json["islands"][0]["ran"].is_null());
}

#[test]
fn unused_lists_lifted_functions_never_entered_over_enough_sessions_by_region() {
    let mut m = model();
    // A lifted function close to C joins C's region.
    m.funcs.insert(0x4100, func(0x4100, "near_c", Side::Lifted));
    // Three sessions counted 0..0x10000 (the tick is outside); A ran.
    let l = ledger((0, 0x10000), 3, &[(A, 9)]);
    let regions = ran::unused_regions(&m, &l, 3);
    let shape: Vec<(u32, usize, u32, u64)> = regions.iter().map(|u| (u.start, u.functions.len(), u.bytes, u.sessions)).collect();
    assert_eq!(shape, [(C, 2, 0x40, 3), (D, 1, 0x20, 3)], "A ran, B is Rust, the tick was not counted");
    assert!(ran::unused_regions(&m, &l, 4).is_empty(), "only three sessions counted them");
    assert_eq!(ran::unused_regions(&m, &l, 0).len(), 2, "zero means one");
    let report = ran::unused(&m, std::path::Path::new("/x/l.json"), &l, 3, 10);
    assert_eq!(report.json["functions"], 3);
    assert_eq!(report.json["regions"][0]["functions"], serde_json::json!([C, 0x4100]));
    assert!(report.text.contains("3 lifted functions"), "{}", report.text);
}
