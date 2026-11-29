//! The fast tier's shard object cache (`clif::cache`): a second build of
//! the same owners takes every shard from the cache and its module still
//! matches the IR interpreter; changing one owner recompiles its shard
//! alone; a different code generator identity reuses nothing. Needs only
//! the platform's linker.

#[path = "../../emit/tests/differential_harness/mod.rs"]
mod differential_harness;

use std::path::{Path, PathBuf};

use differential_harness::*;
use emit::host::{CpuAbi, Ctx, Generated};
use ir::IrFunction;

fn build(owners: &[emit::Owner], name: &str, cache: &clif::ObjCache) -> (clif::Report, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("clif-cache").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let dylib = dir.join(emit::compile::Arch::host().module_file_name());
    let (r, entries) = clif::build_dylib_with(owners, &dir, &dylib, 4, None, None, Some(cache)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.compiled + r.reused, r.shards, "{r:?}");
    assert_eq!(entries.len(), r.shards, "every shard is in the cache: {r:?}");
    assert!(entries.iter().all(|e| e.starts_with(&cache.dir)));
    (r, dylib)
}

/// Every fixture through `dylib` and the interpreter, from a few random
/// states: the same end, CPU and memory.
fn matches_the_interpreter(dylib: &Path, funcs: &[(&str, IrFunction)], owners: &[emit::Owner]) {
    // SAFETY: linked just now from this crate's objects for this host.
    let g = unsafe { Generated::load(dylib) }.unwrap();
    let imprecise = imprecise(owners);
    let mut failures = Vec::new();
    for (k, (name, f)) in funcs.iter().enumerate() {
        let mut rng = Rng(0x6361_6368_6564_0000 ^ (k as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        for s in 0..4 {
            let (mut cpu, mut mem) = random_state(&mut rng);
            let (mut abi, mut ctx) = (CpuAbi::from_interp(&cpu), Ctx::new(mem.clone()));
            ctx.tsc = cpu.tsc;
            let want = run_interp(f, &mut cpu, &mut mem);
            let got = run_c(&g, f.entry, &mut abi, &mut ctx);
            let kc = ir::interp::Cpu { tsc: ctx.tsc, ..abi.to_interp() };
            if got != want || comparable(kc, &want, &cpu, imprecise) != cpu || !ctx.mem.bytes.iter().eq(mem.bytes.iter()) {
                failures.push(format!("{name} state {s}: clif {got:x?}, interpreter {want:x?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_rebuild_reuses_every_unchanged_shard_and_runs_the_same() {
    let cache_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("clif-cache").join("objects");
    let _ = std::fs::remove_dir_all(&cache_dir);
    let cache = clif::ObjCache { dir: cache_dir.clone(), codegen: "test generator 1".into() };
    let fixtures = fixtures();
    let funcs: Vec<(&str, IrFunction)> =
        fixtures.iter().enumerate().map(|(i, (n, body))| (*n, function(CODE_BASE + 0x1000 * i as u32, *body))).collect();
    let owners = emit::plan(funcs.iter().map(|(_, f)| f.clone()).collect());
    assert!(owners.len() > 2);

    let (cold, _) = build(&owners, "cold", &cache);
    assert_eq!((cold.compiled, cold.reused), (cold.shards, 0), "{cold:?}");

    let (warm, dylib) = build(&owners, "warm", &cache);
    assert_eq!((warm.compiled, warm.reused), (0, warm.shards), "{warm:?}");
    matches_the_interpreter(&dylib, &funcs, &owners);

    // The first fixture's address now holds the second's code: its shard
    // alone is compiled again.
    let mut changed = funcs.clone();
    changed[0].1 = function(CODE_BASE, fixtures[1].1);
    let owners2 = emit::plan(changed.iter().map(|(_, f)| f.clone()).collect());
    let (one, dylib) = build(&owners2, "one-changed", &cache);
    assert_eq!((one.compiled, one.reused), (1, one.shards - 1), "{one:?}");
    matches_the_interpreter(&dylib, &changed, &owners2);

    // Another code generator shares nothing with the first.
    let other = clif::ObjCache { dir: cache_dir, codegen: "test generator 2".into() };
    let (fresh, _) = build(&owners, "other-generator", &other);
    assert_eq!((fresh.compiled, fresh.reused), (fresh.shards, 0), "{fresh:?}");
}

#[test]
fn keys_cover_the_generator_the_isa_the_stem_and_the_owners() {
    let funcs: Vec<IrFunction> =
        fixtures().iter().take(2).enumerate().map(|(i, (_, body))| function(CODE_BASE + 0x1000 * i as u32, *body)).collect();
    let owners = emit::plan(funcs);
    let (a, b) = (&owners[0], &owners[1]);
    let key = clif::cache::shard_key;
    let base = key("g", "isa", "shard_00400", &[a]);
    assert_eq!(base, key("g", "isa", "shard_00400", &[a]), "deterministic");
    assert_ne!(base, key("h", "isa", "shard_00400", &[a]));
    assert_ne!(base, key("g", "isa2", "shard_00400", &[a]));
    assert_ne!(base, key("g", "isa", "shard_00401", &[a]));
    assert_ne!(base, key("g", "isa", "shard_00400", &[b]));
    assert_ne!(base, key("g", "isa", "shard_00400", &[a, b]));
    let isa = clif::isa().unwrap();
    let id = clif::cache::isa_identity(&isa);
    assert!(id.contains("opt_level"), "{id}");
}
