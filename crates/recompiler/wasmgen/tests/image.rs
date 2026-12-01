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
         total {total:.1}s; validate {validate:.1}s; module {:.1} MB ({} bytes), {} entries, {} resumes, {} strings; {} stubbed",
        r.functions,
        r.lifted,
        r.owners,
        r.analyze_secs,
        r.lift_secs,
        r.plan_secs,
        r.lower_secs,
        out.bytes.len() as f64 / 1e6,
        out.bytes.len(),
        out.registry.entries.len(),
        out.registry.resumes.len(),
        out.strings.len() / 2,
        out.stubbed.len(),
    );
    let mb = |b: u64| b as f64 / 1e6;
    eprintln!(
        "analysis in {} discovery rounds; peak after analyse {:.0} MB, lift {:.0} MB, plan {:.0} MB, lower {:.0} MB",
        r.analyze_rounds,
        mb(r.analyze_peak_bytes),
        mb(r.lift_peak_bytes),
        mb(r.plan_peak_bytes),
        mb(r.lower_peak_bytes)
    );
    let s = out.sizes;
    eprintln!(
        "module: code {:.1} MB, registry {:.1} MB, strings {:.1} MB, other {:.1} MB; largest body {:.2} MB ({}); {:.0} code bytes per owner",
        mb(s.code as u64),
        mb(s.registry as u64),
        mb(s.strings as u64),
        mb(s.other as u64),
        mb(s.largest_body as u64),
        emit::c::symbol(s.largest_entry),
        s.code as f64 / r.owners.max(1) as f64
    );
    assert_eq!(s.code + s.registry + s.strings + s.other, out.bytes.len(), "the sections add up to the module");
    let t = out.sites;
    eprintln!(
        "sites: calls to an entry {}, to no entry {}, through a register or memory {}, not a site {}; \
         tail jumps to an entry {}, to no entry {}, through a register or memory {}; returns {}",
        t.call_entry,
        t.call_no_entry,
        t.call_dynamic,
        t.call_not_site,
        t.jump_entry,
        t.jump_no_entry,
        t.jump_dynamic,
        t.returns
    );
    for (w, n) in &why {
        eprintln!("  stubbed {n:6}: {w}");
    }
}
