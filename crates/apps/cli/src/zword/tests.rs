//! Check that the JSON is reproducible and includes a known point and
//! the guest layouts in its versioned schema.

use std::path::PathBuf;

use cli_common::repo_root;
use serde_json::Value;

use super::export::{self, VERSION};
use super::scan;

fn repo() -> PathBuf {
    repo_root()
}

#[test]
fn the_static_export_is_deterministic() {
    let a = export::to_json(&export::collect_static(&repo()));
    let b = export::to_json(&export::collect_static(&repo()));
    assert_eq!(a, b);
}

#[test]
fn a_register_point_has_its_row() {
    let k = export::collect_static(&repo());
    let row = k.points.iter().find(|p| p.name == "VECTOR_LENGTH_3D").expect("VECTOR_LENGTH_3D");
    assert_eq!(row.addr, 0x0002_4590);
    assert_eq!(row.kind, "function");
    assert!(row.sig_read && row.hot);
    assert_eq!(row.args.len(), 1);
    assert_eq!((row.args[0].name.as_str(), row.args[0].loc.as_str()), ("vector", "eax"));
    assert_eq!(row.doc, "docs/games/h1/objects/objects.md");
}

#[test]
fn a_stack_point_names_its_stack_slots_and_the_bytes_it_pops() {
    let k = export::collect_static(&repo());
    let row = k.points.iter().find(|p| p.name == "DAMAGE_DATA_INIT").expect("DAMAGE_DATA_INIT");
    assert_eq!(row.addr, 0x000d_6660);
    let args: Vec<_> = row.args.iter().map(|a| (a.name.as_str(), a.loc.as_str())).collect();
    assert_eq!(args, [("packet", "edx"), ("effect", "stack 0")]);
    assert_eq!(row.pop, 4);
}

#[test]
fn the_json_has_the_expected_schema() {
    let k = export::collect_static(&repo());
    let v: Value = serde_json::from_str(&export::to_json(&k)).expect("valid JSON");
    assert_eq!(v["version"], VERSION);
    for key in ["notes", "functions", "points", "owners", "libraries", "labels", "structs", "tags", "docs"] {
        assert!(v[key].is_array(), "{key} is a list");
    }
    for p in v["points"].as_array().unwrap() {
        assert!(p["addr"].is_u64() && p["name"].is_string() && p["kind"].is_string(), "{p}");
        assert!(matches!(p["kind"].as_str(), Some("function" | "site")), "{p}");
        assert!(p["args"].is_array() && p["aliases"].is_array() && p["doc"].is_string(), "{p}");
    }
    // A global by name and address.
    let g = k.labels.iter().find(|l| l.name == "GAME_GLOBALS").expect("GAME_GLOBALS");
    assert_eq!((g.addr, g.kind), (0x004e_6948, "global"));
    // A scenery tag's layout from the definitions: size and a named enum field.
    let scen = k.tags.iter().find(|t| t.name == "tag_scen").expect("tag_scen");
    assert_eq!(scen.size, 0x104);
    let extension = scen.fields.iter().find(|f| f.name == "extension_signature").expect("extension_signature");
    assert_eq!(extension.offset, 0xc4, "the extension begins at the retail boundary");
    let f = scen.fields.iter().find(|f| f.name == "pathfinding_policy").expect("pathfinding_policy");
    assert_eq!((f.offset, f.ty.as_str(), f.size), (0xbc, "u16", 2));
    // Every struct a block or an embedded field names is defined.
    for t in &k.tags {
        for f in &t.fields {
            if let Some(of) = &f.of {
                assert!(k.tags.iter().any(|c| &c.name == of), "{}: {of} is defined", t.name);
            }
        }
    }
    // The guest layouts, from `record!` and `layout!`.
    assert!(!k.structs.is_empty());
    let sized: Vec<_> = k.structs.iter().filter(|s| s.size == 0).map(|s| (&s.name, &s.source)).collect();
    assert!(sized.is_empty(), "structs with no size: {sized:?}");
    // A record of bytes names its size before its options, and one declared
    // with no fields yet (sim-ai's skeleton records) is that size, opaque.
    let named = |n: &str| k.structs.iter().find(|s| s.name == n).unwrap_or_else(|| panic!("{n}"));
    assert_eq!((named("Clump").size, named("Clump").fields.len()), (0x50, 19));
    assert_eq!((named("DialogueGlobals").size, named("DialogueGlobals").fields.len()), (0xfb8, 0));
    // Opaque records occur in several crates. Check the declaration itself
    // so a scanner regression cannot silently discard all of its fields.
    for row in k.structs.iter().filter(|s| s.fields.is_empty()) {
        let (file, line) = row.source.rsplit_once(':').unwrap();
        let source = std::fs::read_to_string(repo().join(file)).unwrap();
        let text = scan::blank_comments(&source);
        let declaration = text.lines().skip(line.parse::<usize>().unwrap() - 1).collect::<Vec<_>>().join("\n");
        let (_, body) = declaration.split_once("struct ").unwrap();
        let (header, fields) = body.split_once('{').unwrap();
        assert_eq!(header.split_once(':').unwrap().0.trim(), row.name, "{}", row.source);
        assert!(fields.trim_start().starts_with('}'), "lost all fields at {}", row.source);
    }
}

#[test]
fn headings_that_cite_an_address_are_listed_with_it() {
    let k = export::collect_static(&repo());
    assert!(!k.docs.is_empty());
    for d in &k.docs {
        assert!(d.path.starts_with("docs/") && d.path.ends_with(".md"), "{}", d.path);
        assert!(d.heading.contains('`') && d.line > 0, "{d:?}");
        assert!(d.addrs.iter().all(|a| scan::IMAGE_VA.contains(a)), "{d:?}");
    }
}

#[test]
fn record_and_layout_declarations_are_read() {
    let text = r#"
        const BASE: u32 = 0x40;
        mod layout { pub const ALLOCATOR: u32 = 0xc; }
        guest_layout::record! {
            /// A thing (docs/x.md).
            pub struct Thing: 0x10 {
                /// Its count.
                count @ 0x0: u16,
                position @ 0x4: guest_layout::view::Vec3,
                tail @ layout::ALLOCATOR: u8,
            }
        }
        layout! {
            pub struct Other: 0x8 {
                COUNT count @ 0x0: u32,
                NAME name @ 0x4: [u8; 4],
            }
        }
        // record! { pub struct Commented: 0x4 { a @ 0x0: u32, } }
    "#;
    let s = scan::structs_in("crates/x.rs", text);
    let names: Vec<_> = s.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Thing", "Other"]);
    let thing = &s[0];
    assert_eq!(thing.size, 0x10);
    let f: Vec<_> = thing.fields.iter().map(|f| (f.name.as_str(), f.offset, f.ty.as_str(), f.count, f.size)).collect();
    assert_eq!(f, [("count", 0, "u16", 1, 2), ("position", 4, "f32", 3, 12), ("tail", 0xc, "u8", 1, 1)]);
    let other = &s[1];
    let f: Vec<_> = other.fields.iter().map(|f| (f.name.as_str(), f.offset, f.ty.as_str(), f.count)).collect();
    assert_eq!(f, [("count", 0, "u32", 1), ("name", 4, "u8", 4)]);
}

#[test]
fn the_plan_names_the_rust_owner_with_a_repo_path_and_line() {
    let facts = boot::registration::plan_facts();
    let tick = facts
        .hooks
        .iter()
        .find(|h| h.kind.starts_with("tick_") && h.source.is_some())
        .expect("a tick row with a source");
    let source = tick.source.as_deref().unwrap();
    let (path, line) = source.rsplit_once(':').expect("file:line");
    assert!(path.starts_with("crates/") && path.ends_with(".rs"), "{source}");
    assert!(line.parse::<u32>().is_ok_and(|n| n > 0), "{source}");
    // A replaced function carries the mark, and every hook its feature.
    assert!(facts.hooks.iter().any(|h| h.replaces_guest));
    assert!(facts.hooks.iter().all(|h| !h.feature.is_empty() && !h.profiles.is_empty()));
    let mut k = export::collect_static(&repo());
    export::add_plan(&mut k, &facts, &boot::registration::host_answers());
    assert!(k.owners.iter().any(|o| o.replaced));
    assert!(k.owners.iter().any(|o| o.kind == "host_answer"));
    assert!(k.owners.len() > 100);
}

#[test]
fn with_an_image_every_function_has_an_end_and_a_prune_state() {
    let path = std::env::var_os("H2_XBE").map(PathBuf::from).unwrap_or_else(|| repo().join("disc/default.xbe"));
    if !path.is_file() {
        eprintln!("SKIPPED with_an_image_every_function_has_an_end_and_a_prune_state: no disc/default.xbe");
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let facts = boot::registration::plan_facts();
    let mut k = export::collect_static(&repo());
    export::add_image(&mut k, &x, &a, &facts.replaced);
    assert_eq!(k.functions.len(), a.functions.len());
    assert!(k.functions.iter().all(|f| f.end >= f.start && matches!(f.prune, "kept" | "dropped")));
    assert!(k.functions.iter().any(|f| f.prune == "dropped"));
    assert!(k.labels.iter().all(|l| matches!(l.region, "code" | "data" | "")));
}
