//! A shard's text depends on its own functions and what they call, not on
//! the rest of the plan (docs/recompiler/emit/build-cache.md, "Stable shards").
//! Direct calls name the callee's entry index by a symbol the registry
//! defines, so adding, removing or rewriting a function renumbers the
//! registry and rewrites only the shards that hold a changed function.

use crate::common;

use iced_x86::code_asm::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

const SHARD_0: u32 = 0x0040_0800;
const SHARD_1: u32 = 0x0040_1000;
const SHARD_2: u32 = 0x0040_2000;
const SHARD_3: u32 = 0x0040_3000;

/// A function that calls `callee` then returns; `extra` more instructions
/// change its body.
fn caller(base: u32, callee: u32, extra: u32) -> ir::IrFunction {
    common::function(base, |a| {
        for _ in 0..extra {
            a.inc(eax)?;
        }
        a.call(callee as u64)?;
        a.ret()
    })
}

fn leaf(base: u32) -> ir::IrFunction {
    common::function(base, |a| a.ret())
}

/// Emit `funcs` into a fresh directory; the files' content hashes.
fn emit_files(name: &str, funcs: Vec<ir::IrFunction>) -> BTreeMap<String, u64> {
    let dir: PathBuf = std::env::temp_dir().join(format!("h2-shard-stability-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let owners = emit::plan(funcs);
    let report = emit::write_module_with(&owners, &dir, emit::Codegen::accesses(true)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    report.files
}

/// The shard files whose hash differs between two emits, or that exist in
/// only one.
fn changed(a: &BTreeMap<String, u64>, b: &BTreeMap<String, u64>) -> Vec<String> {
    let mut names: Vec<&String> = a.keys().chain(b.keys()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter(|n| a.get(*n) != b.get(*n))
        .filter(|n| n.starts_with("shard_") || n.starts_with("fn_"))
        .cloned()
        .collect()
}

fn base() -> Vec<ir::IrFunction> {
    vec![caller(SHARD_1, SHARD_3, 0), caller(SHARD_2, SHARD_3, 0), leaf(SHARD_3)]
}

#[test]
fn a_function_added_before_every_other_rewrites_only_its_shard() {
    let before = emit_files("add-before", base());
    let mut funcs = base();
    funcs.push(leaf(SHARD_0));
    let after = emit_files("add-after", funcs);
    // Every entry index shifted, and the registry says so.
    assert_ne!(before["h2gen_registry.c"], after["h2gen_registry.c"]);
    assert_eq!(changed(&before, &after), vec!["shard_00400.c".to_owned()]);
}

#[test]
fn a_function_removed_rewrites_only_its_shard() {
    let before = emit_files("remove-before", base());
    let after = emit_files("remove-after", vec![caller(SHARD_1, SHARD_3, 0), leaf(SHARD_3)]);
    assert_ne!(before["h2gen_registry.c"], after["h2gen_registry.c"]);
    assert_eq!(changed(&before, &after), vec!["shard_00402.c".to_owned()]);
}

#[test]
fn a_function_rewritten_rewrites_only_its_shard() {
    let before = emit_files("rewrite-before", base());
    let after = emit_files(
        "rewrite-after",
        vec![caller(SHARD_1, SHARD_3, 0), caller(SHARD_2, SHARD_3, 2), leaf(SHARD_3)],
    );
    assert_eq!(changed(&before, &after), vec!["shard_00402.c".to_owned()]);
}

#[test]
fn shards_name_the_callee_index_by_symbol() {
    let dir = std::env::temp_dir().join(format!("h2-shard-stability-{}-text", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let owners = emit::plan(base());
    emit::write_module_with(&owners, &dir, emit::Codegen::accesses(true)).unwrap();
    let shard = std::fs::read_to_string(dir.join("shard_00401.c")).unwrap();
    let registry = std::fs::read_to_string(dir.join("h2gen_registry.c")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(shard.contains("h2gen_ix_00403000"), "{shard}");
    assert!(registry.contains("const uint16_t h2gen_ix_00403000 = "), "{registry}");
}
