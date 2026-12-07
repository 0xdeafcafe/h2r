//! Halo 1's wave and map tables, as `h1_sim::functions` builds them
//! (`0x00174350`), against Halo 2's stored ones (`0x00468d48` waves,
//! `0x0046bd48` maps) (docs/games/h1/objects/notes/2026-12-07-h1-function-evaluator.md).
//! Ignored, disc-only (`H2_DISC`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_wave_tables_disc)'`
//!
//! The converter writes Halo 1's waves 2, 4, 6, 8 and 10 as Halo 2
//! periodic blobs (`h1_objects::functions::HALO2_WAVES`) and carries the
//! rest for Halo 1's evaluator; this is the evidence for the split.

use std::fs::File;
use std::io::BufReader;

fn disc(var: &str, name: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| format!("{}/../../../disc/{name}", env!("CARGO_MANIFEST_DIR")))
}

fn h2_xbe() -> Vec<u8> {
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(disc("H2_DISC", "halo2.iso")).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.trim_start_matches(['/', '\\']).eq_ignore_ascii_case("default.xbe"))
        .unwrap();
    iso.read(&e).unwrap()
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn h1_wave_tables_disc() {
    let bytes = h2_xbe();
    let x = xbe::Xbe::parse(&bytes).unwrap();
    let waves = x.bytes_at(0x0046_8d48, 12 * 1024).unwrap();
    let maps = x.bytes_at(0x0046_bd48, 6 * 1024).unwrap();
    let t = h1_sim::functions::tables();
    let differ = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    for k in 2..12 {
        let n = differ(&t.waves[k], &waves[k * 1024..(k + 1) * 1024]);
        println!("wave {k}: {n} bytes differ");
        match k {
            // Close: Halo 2 periodic blobs read Halo 2's.
            2 | 4 | 6 | 8 | 10 => assert!(n < 64, "wave {k}: {n} bytes differ"),
            // Carried.
            _ => assert!(n >= 64, "wave {k}: only {n} bytes differ; Halo 2's table could carry it"),
        }
    }
    for k in 0..5 {
        let n = differ(&t.maps[k], &maps[k * 1024..(k + 1) * 1024]);
        println!("map {k}: {n} bytes differ");
        assert_eq!(n, 0, "map {k}");
    }
}
