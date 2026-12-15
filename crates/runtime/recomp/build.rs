//! Source hashes (FNV-1a over file names and contents), so cached results
//! are dropped whenever what produced them can have changed:
//!
//! - `UNREAD_SOURCE_HASH`: the analyze crate and the fallback, for
//!   the cached unread-target set (fallback.rs).
//! - `ANALYSIS_SOURCE_HASH`: xbe, analyze, the `Cargo.lock` entries of the
//!   packages xbe and analyze reach, and the rustc version, for the cached
//!   analysis (lib.rs, `analysis_cache`).
//! - `GENERATOR_SOURCE_HASH`: everything that turns an XBE into the native
//!   module (xbe, analyze, ir, lift, the IR passes, emit and its C, x87, the
//!   runtime ABI header and the boot bridge C), for the dylib's build stamp
//!   (lib.rs).
//! - `FAST_TIER_SOURCE_HASH`: the same plus crates/recompiler/clif,
//!   crates/recompiler/lowering (the recipes clif translates),
//!   crates/recompiler/simd (its SSE helper's semantics) and the
//!   `Cargo.lock` entries of the packages clif reaches (the Cranelift
//!   version) and `map::arena` (guest RAM, which lowering bakes in), for
//!   the Cranelift fast tier's stamp (tier.rs).
//! - `CLIF_CODEGEN_SOURCE_HASH`: what lowers a planned owner to a fast-tier
//!   shard object (ir, emit, x87, clif, lowering, simd, `map::arena`, the `Cargo.lock` entries clif
//!   reaches and the rustc version), for the shard object cache's keys
//!   (tier.rs, `clif::cache`).
//!
//! `Cargo.lock` is never hashed whole: a dependency change elsewhere in the
//! workspace must not drop caches, saves or films. `lock_closure.rs` hashes
//! the name, version, source and checksum of the packages reachable from
//! the named roots, in sorted order (tests: tests/lock_closure.rs).

#[path = "lock_closure.rs"]
mod lock_closure;

use std::path::{Path, PathBuf};

fn walk(dir: &Path, exts: &[&str], files: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, exts, files);
        } else if p.extension().is_some_and(|x| exts.iter().any(|e| x == *e)) {
            files.push(p);
        }
    }
}

/// Hash every file with one of `exts` under `dirs`, plus `extra` files.
fn hash(dirs: &[&str], exts: &[&str], extra: &[&str]) -> u64 {
    let mut files = Vec::new();
    for d in dirs {
        println!("cargo:rerun-if-changed={d}");
        walk(Path::new(d), exts, &mut files);
    }
    files.extend(extra.iter().map(PathBuf::from));
    files.sort();
    files.dedup();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        for &b in f.to_string_lossy().as_bytes().iter().chain(&std::fs::read(f).unwrap_or_default()) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

/// The compiler's version line: a new rustc may compile the analyzer
/// differently, so it is part of the analysis cache's key.
fn rustc_version() -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    std::process::Command::new(rustc)
        .arg("-vV")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn main() {
    // What discovery's result depends on: the image parser and the
    // analyzer, the lockfile entries they reach and the compiler.
    let lock = "../../../Cargo.lock";
    println!("cargo:rerun-if-changed={lock}");
    let mut analysis = hash(&["../../formats/xbe/src", "../../recompiler/analyze/src"], &["rs"], &[]);
    analysis = lock_closure::fold_closure(analysis, lock, &["xbe", "analyze"]);
    analysis = lock_closure::fnv_extend(analysis, rustc_version().as_bytes());
    println!("cargo:rustc-env=ANALYSIS_SOURCE_HASH={analysis:016x}");
    let unread = hash(&["../../recompiler/analyze/src"], &["rs"], &["src/fallback.rs"]);
    println!("cargo:rustc-env=UNREAD_SOURCE_HASH={unread:016x}");
    // The retail entry gate changes lifted owner boundaries on both tiers.
    // The registered entries themselves are in the stamps at run time
    // (render_entries::entries_hash).
    let entry_sources = ["src/render_entries.rs"];
    // Guest RAM (`map::arena::GROWTH`): lowering bakes it into the fast
    // tier's memory recipe (`lowering::fastmem::RAM_SIZE`). The C tier's
    // stamp takes it through `-DH2_RAM_SIZE` (`emit::compile::ram_size_flag`).
    let arena = "../../formats/map/src/arena.rs";
    let fast_extra = [entry_sources[0], arena];
    let generator = hash(
        &["../../formats/xbe/src", "../../recompiler/analyze/src", "../../recompiler/ir/src", "../../recompiler/lift/src", "../../recompiler/opt/src", "../../recompiler/emit/src", "../../recompiler/emit/c", "../../recompiler/x87/src", "../../runtime/runtime/include", "c"],
        &["rs", "c", "h"],
        &entry_sources,
    );
    println!("cargo:rustc-env=GENERATOR_SOURCE_HASH={generator:016x}");
    // The fast tier's module (tier.rs): the generator's sources plus
    // crates/recompiler/clif, the SSE semantics its helper runs
    // (crates/recompiler/simd) and the lockfile entries clif reaches (the
    // Cranelift version).
    let fast = hash(
        &["../../formats/xbe/src", "../../recompiler/analyze/src", "../../recompiler/ir/src", "../../recompiler/lift/src", "../../recompiler/opt/src", "../../recompiler/emit/src", "../../recompiler/emit/c", "../../recompiler/x87/src", "../../runtime/runtime/include", "c", "../../recompiler/clif/src", "../../recompiler/lowering/src", "../../recompiler/simd/src"],
        &["rs", "c", "h"],
        &fast_extra,
    );
    let fast = lock_closure::fold_closure(fast, lock, &["clif"]);
    println!("cargo:rustc-env=FAST_TIER_SOURCE_HASH={fast:016x}");
    // What turns a planned owner into a fast-tier shard object, for the
    // shard object cache's keys (tier.rs, clif::cache): the code that
    // lowers IR (clif, the lowering recipes it translates, ir and the emit
    // items it names, x87, simd), the
    // Cranelift version and the compiler. Not xbe, analyze, lift or opt:
    // their output is the owners, which each key hashes in full.
    let mut codegen = hash(
        &["../../recompiler/ir/src", "../../recompiler/emit/src", "../../recompiler/x87/src", "../../recompiler/clif/src", "../../recompiler/lowering/src", "../../recompiler/simd/src"],
        &["rs"],
        &[arena],
    );
    codegen = lock_closure::fold_closure(codegen, lock, &["clif"]);
    codegen = lock_closure::fnv_extend(codegen, rustc_version().as_bytes());
    println!("cargo:rustc-env=CLIF_CODEGEN_SOURCE_HASH={codegen:016x}");
}
