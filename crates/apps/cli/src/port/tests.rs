//! The rewrite tool's tests: each rule on small inline Rust, and the
//! registration rows from a hand-built graph model. None needs an image, a
//! database or the repository's `ports/` folder.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use guest_layout::points::Loc;

use super::layout::parse_views;
use super::rewrite::{Ctx, FieldDef, Names, PointInfo, Row, plumb};
use super::{ClusterSpec, leaf, parse_clusters, parse_names, plumb_files, ported, registration};
use crate::graph::model::{Edge, Func, Metrics, Model, Side};

const UNIT_NEW: u32 = 0x000c_4410;
const STEP_FACING: u32 = 0x000e_5d50;
const OPAQUE: u32 = 0x000f_0000;

fn point(name: &str, addr: u32, args: Option<Vec<(&str, Loc)>>) -> PointInfo {
    PointInfo { name: name.into(), addr, args: args.map(|a| a.into_iter().map(|(n, l)| (n.to_owned(), l)).collect()) }
}

fn points() -> Vec<PointInfo> {
    vec![
        point("UNIT_NEW", UNIT_NEW, Some(vec![("unit", Loc::Ecx), ("flags", Loc::Stack(0))])),
        point("STEP_FACING", STEP_FACING, Some(vec![("unit", Loc::Ecx), ("a", Loc::Stack(0)), ("b", Loc::Stack(1))])),
        point("OPAQUE_FN", OPAQUE, None),
    ]
}

fn field(konst: &str, name: &str, offset: u32, size: u32) -> FieldDef {
    FieldDef { konst: konst.into(), name: name.into(), offset, size }
}

fn views() -> BTreeMap<String, Vec<FieldDef>> {
    BTreeMap::from([
        ("Unit".to_owned(), vec![field("FLAGS", "flags", 0x134, 4), field("FACING", "facing", 0x3dc, 4)]),
        ("Object".to_owned(), vec![field("TINY", "tiny", 0x3c, 2)]),
    ])
}

fn names() -> Names {
    Names {
        functions: BTreeMap::from([(0x0012_3450, "LOCAL_HELPER".to_owned())]),
        views: BTreeMap::from([("f.unit".to_owned(), "Unit".to_owned()), ("f.obj".to_owned(), "Object".to_owned())]),
    }
}

/// Runs the tool with `STEP_FACING` and `OPAQUE` ported.
fn run(src: &str) -> (String, Vec<Row>) {
    let pts = points();
    let at = |a: u32| pts.iter().find(|p| p.addr == a).cloned();
    let named = |n: &str| pts.iter().find(|p| p.name == n).cloned();
    let ported = BTreeMap::from([(STEP_FACING, Some("step_facing".to_owned())), (OPAQUE, Some("opaque_fn".to_owned())), (0x0012_0000, None)]);
    let (v, n) = (views(), names());
    let cx = Ctx { point_at: &at, point_named: &named, ported: &ported, views: &v, names: &n };
    plumb("port/a.rs", src, &cx).unwrap()
}

fn left(rows: &[Row], rule: u8) -> Vec<String> {
    rows.iter().filter(|r| r.rule == rule && !r.rewritten).map(|r| format!("{}:{}", r.line, r.note)).collect()
}

fn rewritten(rows: &[Row], rule: u8) -> usize {
    rows.iter().filter(|r| r.rule == rule && r.rewritten).count()
}

/// A second run over the output changes nothing.
fn assert_fixed(out: &str) {
    let (again, rows) = run(out);
    assert_eq!(again, out, "not a fixed point");
    assert!(rows.iter().all(|r| !r.rewritten), "rewrote again: {rows:?}");
}

#[test]
fn rule_1_calls_a_member_through_its_port_in_sig_order() {
    let src = "async fn f(h: &mut H, u: u32, a: u32, b: u32) {\n    h.call(\"..\", GuestCall::new(0xe5d50).args(vec![a, b]).ecx(u)).await;\n}\n";
    let (out, rows) = run(src);
    assert_eq!(out, "async fn f(h: &mut H, u: u32, a: u32, b: u32) {\n    step_facing(h, u, a, b).await;\n}\n");
    assert_eq!(rewritten(&rows, 1), 1);
    assert_fixed(&out);
}

#[test]
fn rule_1_names_what_does_not_fit_the_sig_and_keeps_the_call() {
    // ecx not set.
    let (out, rows) = run("async fn f(h: &mut H, a: u32, b: u32) {\n    h.call(\"x\", GuestCall::new(0xe5d50).args(vec![a, b])).await;\n}\n");
    assert_eq!(left(&rows, 1), vec!["2:Sig has ecx, call sets none".to_owned()]);
    // rule 2 still gives the call its one form
    assert!(out.contains("GuestCall::new(points::STEP_FACING.base)") && out.contains("h.call(\"STEP_FACING\""));
    // a register the Sig lacks, and a stack argument short
    let (_, rows) = run("async fn f(h: &mut H, u: u32) {\n    h.call(\"x\", GuestCall::new(0xe5d50).ecx(u).edx(u).args(vec![1, 2])).await;\n}\n");
    assert_eq!(left(&rows, 1), vec!["2:call sets edx, Sig lacks it".to_owned()]);
    let (_, rows) = run("async fn f(h: &mut H, u: u32) {\n    h.call(\"x\", GuestCall::new(0xe5d50).ecx(u).args(vec![1])).await;\n}\n");
    assert_eq!(left(&rows, 1), vec!["2:Sig has stack arg 1, call passes 1".to_owned()]);
}

#[test]
fn rule_1_leaves_a_member_without_point_or_signature() {
    let (out, rows) = run("async fn f(h: &mut H) {\n    h.call(\"x\", GuestCall::new(0x120000)).await;\n}\n");
    assert_eq!(left(&rows, 1), vec!["2:no point at 0x120000".to_owned()]);
    assert!(out.contains("GuestCall::new(0x120000)"));
    let (_, rows) = run("async fn f(h: &mut H) {\n    h.call(\"x\", GuestCall::new(0xf0000)).await;\n}\n");
    assert_eq!(left(&rows, 1), vec!["2:point OPAQUE_FN has no read signature".to_owned()]);
}

#[test]
fn rule_2_names_a_guest_call_by_its_point() {
    let src = "async fn f(h: &mut H, u: u32) {\n    h.call(\"anything\", GuestCall::new(0x000c4410).ecx(u).args(vec![1])).await;\n}\n";
    let (out, rows) = run(src);
    assert_eq!(
        out,
        "async fn f(h: &mut H, u: u32) {\n    h.call(\"UNIT_NEW\", GuestCall::new(points::UNIT_NEW.base).ecx(u).args(vec![1])).await;\n}\n"
    );
    assert_eq!(rewritten(&rows, 2), 2);
    assert!(left(&rows, 2).is_empty());
    assert_fixed(&out);
}

#[test]
fn rule_2_resolves_a_local_constant_and_deletes_it_when_unused() {
    let src = "mod addr {\n    /// The constructor.\n    pub const F_C4410: u32 = 0x000c4410;\n    pub const F_KEEP: u32 = 0x1;\n}\nasync fn f(h: &mut H, u: u32) {\n    h.call(\"x\", GuestCall::new(addr::F_C4410).ecx(u).args(vec![1])).await;\n    let _ = addr::F_KEEP;\n}\n";
    let (out, rows) = run(src);
    assert!(out.contains("GuestCall::new(points::UNIT_NEW.base)"));
    assert!(!out.contains("F_C4410"), "{out}");
    assert!(!out.contains("The constructor"), "{out}");
    assert!(out.contains("F_KEEP"));
    assert!(rows.iter().any(|r| r.rewritten && r.note == "removed unused constant F_C4410"));
    assert_fixed(&out);
}

#[test]
fn rule_2_keeps_a_constant_something_else_uses() {
    let src = "const F_C4410: u32 = 0x000c4410;\nasync fn f(h: &mut H, u: u32) {\n    h.call(\"x\", GuestCall::new(F_C4410).ecx(u).args(vec![1])).await;\n    log(F_C4410);\n}\n";
    let (out, _) = run(src);
    assert!(out.contains("const F_C4410"));
    assert!(out.contains("points::UNIT_NEW.base"));
}

#[test]
fn rule_2_uses_names_toml_and_adds_the_constant_to_the_addr_block() {
    let src = "mod addr {\n    pub const OTHER: u32 = 0x1;\n}\nasync fn f(h: &mut H) {\n    h.call(\"x\", GuestCall::new(0x123450)).await;\n}\n";
    let (out, rows) = run(src);
    assert!(out.contains("    pub const LOCAL_HELPER: u32 = 0x00123450;\n}"), "{out}");
    assert!(out.contains("h.call(\"LOCAL_HELPER\", GuestCall::new(addr::LOCAL_HELPER))"), "{out}");
    assert!(left(&rows, 2).is_empty());
    assert_fixed(&out);
    // no addr block: reported
    let (out, rows) = run("async fn f(h: &mut H) {\n    h.call(\"x\", GuestCall::new(0x123450)).await;\n}\n");
    assert!(out.contains("GuestCall::new(0x123450)"));
    assert_eq!(left(&rows, 2), vec!["2:no `addr` block to hold LOCAL_HELPER".to_owned()]);
}

#[test]
fn rule_2_reports_a_target_with_neither_point_nor_name() {
    let (out, rows) = run("async fn f(h: &mut H, t: u32) {\n    h.call(\"x\", GuestCall::new(0x999999)).await;\n    h.call(\"y\", GuestCall::new(t)).await;\n}\n");
    assert!(out.contains("GuestCall::new(0x999999)"));
    assert_eq!(
        left(&rows, 2),
        vec![
            "2:no point at 0x999999, and no name in names.toml".to_owned(),
            "3:call target is not a literal, a local constant or a point".to_owned()
        ]
    );
}

#[test]
fn rule_2_checks_registers_against_the_sig() {
    let (_, rows) = run("async fn f(h: &mut H, u: u32) {\n    h.call(\"x\", GuestCall::new(0xc4410).args(vec![1])).await;\n    h.call(\"x\", GuestCall::new(0xc4410).ecx(u).edx(u).args(vec![1])).await;\n    h.call(\"x\", GuestCall::new(0xc4410).ecx(u)).await;\n}\n");
    assert_eq!(
        left(&rows, 2),
        vec!["2:Sig has ecx, call sets none".to_owned(), "3:call sets edx, Sig lacks it".to_owned(), "4:Sig has stack arg 0, call passes 0".to_owned()]
    );
}

#[test]
fn rule_3_turns_offsets_into_view_fields() {
    let src = "fn f(h: &mut H, unit: u32, obj: u32) {\n    let a = h.read_u32(unit.wrapping_add(0x134));\n    let b = h.read_u32(unit + 0x3dc);\n    h.write_u16(obj.wrapping_add(0x3c), 7);\n}\n";
    let (out, rows) = run(src);
    assert_eq!(
        out,
        "fn f(h: &mut H, unit: u32, obj: u32) {\n    let a = h.read_u32(Unit::FLAGS.at(unit));\n    let b = h.read_u32(Unit::FACING.at(unit));\n    h.write_u16(Object::TINY.at(obj), 7);\n}\n"
    );
    assert_eq!(rewritten(&rows, 3), 3);
    assert_fixed(&out);
}

#[test]
fn rule_3_follows_a_local_bound_to_a_view() {
    let src = "fn g(h: &mut H, p: u32) {\n    let u = Unit::at(p);\n    h.read_u32(u.addr + 0x134);\n}\n";
    let (out, _) = run(src);
    assert!(out.contains("h.read_u32(Unit::FLAGS.at(u.addr));"), "{out}");
}

#[test]
fn rule_3_reports_what_it_cannot_name() {
    let src = "fn f(h: &mut H, unit: u32, p: u32) {\n    h.read_u8(unit.wrapping_add(0x3dc));\n    h.read_f32(p + 0x44);\n    h.read_u32(h.base().wrapping_add(8));\n    h.read_u32(unit + 0x138);\n}\n";
    let (out, rows) = run(src);
    assert_eq!(out, src);
    assert_eq!(
        left(&rows, 3),
        vec![
            "2:no field at Unit+0x3dc size 1".to_owned(),
            "3:raw access: `p` has no known view, at +0x44".to_owned(),
            "4:raw access: `h.base()` is not a local, at +0x8".to_owned(),
            "5:no field at Unit+0x138 size 4".to_owned(),
        ]
    );
}

#[test]
fn rewrites_nested_plumbing_and_keeps_the_rest_of_the_file_byte_for_byte() {
    let src = "// header  \n\nasync fn f(h: &mut H, unit: u32) {\n\tlet   x = 1;\n    h.call(\"x\", GuestCall::new(0xe5d50).ecx(unit).args(vec![h.read_u32(unit + 0x134), 2])).await;\n}\n";
    let (out, _) = run(src);
    assert_eq!(
        out,
        "// header  \n\nasync fn f(h: &mut H, unit: u32) {\n\tlet   x = 1;\n    step_facing(h, unit, h.read_u32(Unit::FLAGS.at(unit)), 2).await;\n}\n"
    );
    assert_fixed(&out);
}

#[test]
fn a_file_that_does_not_parse_is_an_error() {
    let pts = points();
    let at = |a: u32| pts.iter().find(|p| p.addr == a).cloned();
    let named = |_: &str| None;
    let (p, v, n) = (BTreeMap::new(), views(), names());
    let cx = Ctx { point_at: &at, point_named: &named, ported: &p, views: &v, names: &n };
    assert!(plumb("a.rs", "fn (", &cx).is_err());
}

#[test]
fn plumb_files_lists_only_the_files_that_change() {
    let pts = points();
    let at = |a: u32| pts.iter().find(|p| p.addr == a).cloned();
    let named = |n: &str| pts.iter().find(|p| p.name == n).cloned();
    let (p, v, n) = (BTreeMap::new(), views(), names());
    let cx = Ctx { point_at: &at, point_named: &named, ported: &p, views: &v, names: &n };
    let root = PathBuf::from("/r");
    let files = vec![
        (root.join("m/a.rs"), "fn a() {}\n".to_owned()),
        (root.join("m/b.rs"), "async fn b(h: &mut H) {\n    h.call(\"x\", GuestCall::new(0xc4410)).await;\n}\n".to_owned()),
    ];
    let out = plumb_files(&root, &files, &cx).unwrap();
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].0, root.join("m/b.rs"));
    assert!(out.rows.iter().all(|r| r.file == "m/b.rs"));
}

#[test]
fn layout_views_are_read_from_the_macro() {
    let src = "crate::layout! {\n    /// A unit.\n    pub struct Unit : 0x400 {\n        /// flags\n        FLAGS flags @ 0x134 : u32,\n        FACING facing @ 0x3_dc : f32,\n        HANDLE handle @ 0x40 : Handle<Obj, u8>,\n        TINY tiny @ 0x3c : u16,\n    }\n}\n";
    let v = parse_views(src).unwrap();
    assert_eq!(
        v["Unit"],
        vec![field("FLAGS", "flags", 0x134, 4), field("FACING", "facing", 0x3dc, 4), field("HANDLE", "handle", 0x40, 0), field("TINY", "tiny", 0x3c, 2)]
    );
}

#[test]
fn clusters_and_names_parse() {
    let c = parse_clusters("[[cluster]]\nid = 12\nmodule = \"crates/x/src/biped\"\ntier = \"rust\"\n[[cluster]]\nid = \"c3\"\nmodule = \"crates/x/src/a.rs\"\n").unwrap();
    assert_eq!(
        c,
        vec![
            ClusterSpec { id: 12, module: "crates/x/src/biped".into(), rust: true },
            ClusterSpec { id: 3, module: "crates/x/src/a.rs".into(), rust: false },
        ]
    );
    assert!(parse_clusters("[[cluster]]\nid = 1\nmodule = \"m\"\ntier = \"fast\"\n").is_err());
    assert_eq!(leaf("crates/x/src/biped/"), "biped");
    assert_eq!(leaf("crates/x/src/a.rs"), "a");
    let n = parse_names("[functions]\n\"0x000c4410\" = \"HELPER\"\n[views]\n\"f.unit\" = \"Unit\"\n").unwrap();
    assert_eq!(n.functions[&0xc4410], "HELPER");
    assert_eq!(n.views["f.unit"], "Unit");
}

// A graph: lifted L calls member A (cluster 1) and member B (cluster 1); A calls B;
// member C has no point; R (cluster 2, rust) is a port callee.
const L: u32 = 0x1000;
const A: u32 = UNIT_NEW;
const B: u32 = STEP_FACING;
const C: u32 = 0x3000;
const R: u32 = 0x4000;

fn model() -> Model {
    let mut m = Model::default();
    for (a, s) in [(L, Side::Lifted), (A, Side::Lifted), (B, Side::Lifted), (C, Side::Lifted), (R, Side::Rust)] {
        m.funcs.insert(a, Func { addr: a, end: a + 0x20, bytes: 0x20, section: ".text".into(), source: "Call".into(), name: String::new(), side: s, library: false });
    }
    let e = |from, to| Edge { from, to, kind: "call".into(), site: from, n: 1 };
    m.edges = vec![e(L, A), e(L, C), e(A, B), e(R, B)];
    for (a, c) in [(A, 1), (B, 1), (C, 1), (R, 2), (L, 0)] {
        m.analysis.insert(a, Metrics { cluster: c, kcore: 1, between: 0 });
    }
    m
}

#[test]
fn registration_names_each_member_lifted_code_enters() {
    let m = model();
    let pts = points();
    let at = |a: u32| pts.iter().find(|p| p.addr == a).cloned();
    let members = BTreeSet::from([A, B, C]);
    let (text, rows) = registration(&m, 1, &members, "biped", &at);
    // L enters A and C; R is Rust, so it calls B through the port. B has no lifted caller.
    assert!(text.contains("reg.implement_async(&points::UNIT_NEW, \"UNIT_NEW\", |cx| Box::pin(biped::unit_new(cx)));"), "{text}");
    assert!(!text.contains("STEP_FACING"));
    assert_eq!(rows.len(), 1);
    assert!(rows[0].note.starts_with("no point at 0x3000"));
    // Deterministic: the same model gives the same text.
    assert_eq!(registration(&m, 1, &members, "biped", &at).0, text);
}

#[test]
fn ported_covers_the_cluster_and_rust_clusters_with_their_paths() {
    let m = model();
    let pts = points();
    let at = |a: u32| pts.iter().find(|p| p.addr == a).cloned();
    let specs = vec![
        ClusterSpec { id: 1, module: "crates/x/src/biped".into(), rust: false },
        ClusterSpec { id: 2, module: "crates/x/src/weapons".into(), rust: true },
    ];
    let p = ported(&m, 1, &specs, &at);
    assert_eq!(p[&A].as_deref(), Some("unit_new"));
    assert_eq!(p[&C], None);
    assert!(!p.contains_key(&L));
    // Cluster 2 is rust, so cluster 3's port reaches it as `weapons::..`.
    let p = ported(&m, 3, &specs, &at);
    assert!(!p.contains_key(&A));
    assert!(p.contains_key(&R));
}
