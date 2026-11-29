//! Time the wasm tier over the user's retail XBE, as the browser runs it:
//! [`wasmgen::lift_xbe`] from the XBE's bytes (analyse, lift, plan, lower,
//! encode), then validate the module with wasmparser. Ignored by default;
//! reads `H2_XBE`, else `default.xbe` out of `H2_ISO` (default
//! `disc/halo2.iso`). Nothing derived from the disc is kept.
//!
//! ```sh
//! H2_ISO=/path/to/halo2.iso cargo xtask test -p wasmgen -- --ignored --nocapture image
//! ```
//!
//! Prints the module size, each stage's time and the owners the backend
//! stubs (`Options::lenient`), by reason. The numbers go in
//! docs/lifter/notes/ with the commit and machine.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The retail XBE's bytes: `H2_XBE`, or read from the disc image.
fn xbe_bytes() -> Option<Vec<u8>> {
    if let Some(p) = std::env::var_os("H2_XBE") {
        return std::fs::read(p).ok();
    }
    let iso = std::env::var_os("H2_ISO")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    let f = std::fs::File::open(&iso).ok()?;
    let mut x = xiso::Xiso::open(std::io::BufReader::new(f)).ok()?;
    let e = x.find("default.xbe").ok()?;
    x.read(&e).ok()
}

#[test]
#[ignore = "times the whole retail image; needs H2_XBE or H2_ISO"]
fn image_lifts_to_one_valid_module() {
    let Some(bytes) = xbe_bytes() else {
        eprintln!("SKIPPED image_lifts_to_one_valid_module: needs H2_XBE or H2_ISO");
        return;
    };
    let opts = wasmgen::LiftOptions {
        module: wasmgen::Options { lenient: true, ..Default::default() },
        ..Default::default()
    };
    let t = Instant::now();
    let (out, r) = wasmgen::lift_xbe(&bytes, &opts).unwrap_or_else(|e| panic!("{e}"));
    let total = t.elapsed().as_secs_f64();
    let t = Instant::now();
    wasmgen::validate(&out.bytes).unwrap_or_else(|e| panic!("invalid module: {e}"));
    let validate = t.elapsed().as_secs_f64();
    let mut why: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, w) in &out.stubbed {
        *why.entry(w.as_str()).or_default() += 1;
    }
    eprintln!(
        "wasm: {} functions, {} lifted, {} owners; analyse {:.1}s, lift {:.1}s, plan {:.1}s, lower+encode {:.1}s, \
         total {total:.1}s; validate {validate:.1}s; module {:.1} MB, {} entries, {} resumes, {} strings; {} stubbed",
        r.functions,
        r.lifted,
        r.owners,
        r.analyze_secs,
        r.lift_secs,
        r.plan_secs,
        r.lower_secs,
        out.bytes.len() as f64 / 1e6,
        out.registry.entries.len(),
        out.registry.resumes.len(),
        out.strings.len() / 2,
        out.stubbed.len(),
    );
    for (w, n) in &why {
        eprintln!("  stubbed {n:6}: {w}");
    }
}
