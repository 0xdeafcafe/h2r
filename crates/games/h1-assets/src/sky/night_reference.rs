//! The night reference's numbers, read off the owner's discs
//! (docs/engine/native-render/notes/2026-12-12-halo-night-reference.md).
//! Ignored: nothing of the discs is in the repository.
//!
//! `H1_ISO=<iso> H2_ISO=<iso> cargo xtask test -p h1sky --ignored -E 'test(night_reference)' --nocapture`

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use map::Map;

use crate::sky::{atmosphere, h1, h2};

fn iso(var: &str, name: &str) -> std::path::PathBuf {
    std::env::var_os(var).map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../../disc").join(name),
        Into::into,
    )
}

fn lum(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn rgb(c: [f32; 3]) -> String {
    format!("{:.3} {:.3} {:.3} (L {:.3})", c[0], c[1], c[2], lum(c))
}

/// Halo 1: every sky's ambient, fog runs and lights, per map.
#[test]
#[ignore = "needs the Halo 1 disc ($H1_ISO)"]
fn night_reference_h1() {
    let path = iso("H1_ISO", "halo1.iso");
    let mut x = xiso::Xiso::open(BufReader::new(File::open(&path).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut x).unwrap();
    for e in &disc.maps {
        let name = h1_map::disc::map_stem(e).to_owned();
        let base = x.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
        let mut f = BufReader::new(File::open(&path).unwrap());
        f.seek(SeekFrom::Start(base)).unwrap();
        let Ok(map) = h1_map::H1Map::from_reader(f.take(u64::from(e.size))) else { continue };
        for t in map.tags().iter().filter(|t| t.group == h1_map::Group::new(b"sky ")) {
            let Ok(sky) = h1::Sky::from_map(&map, t) else { continue };
            println!("H1 {name} {}", t.name);
            println!(
                "  ambient1 {} fraction {:.3}; ambient2 {}",
                rgb(sky.ambient_first_rgb()),
                sky.ambient_first_fraction(),
                rgb(sky.ambient_second_rgb())
            );
            for (k, fog) in sky.fogs().iter().enumerate() {
                if let Some(f) = fog {
                    println!(
                        "  fog{} {} density {:.3} start {} opaque {}",
                        ["A", "B"][k],
                        rgb(f.color),
                        f.max_density,
                        f.start_distance,
                        f.opaque_distance
                    );
                }
            }
            for l in &sky.lights {
                println!(
                    "  light col {} power {:.3} yaw {:.1} pitch {:.1}",
                    rgb(l.color),
                    l.power,
                    l.direction[0].to_degrees(),
                    l.direction[1].to_degrees()
                );
            }
        }
    }
}

/// Halo 2: every sky's fallback, fog blocks and lights, and every cluster
/// atmosphere's first fog, per map.
#[test]
#[ignore = "needs the Halo 2 disc ($H2_ISO)"]
fn night_reference_h2() {
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let path = iso("H2_ISO", "halo2.iso");
    let mut x = xiso::Xiso::open(BufReader::new(File::open(&path).unwrap())).unwrap();
    let mut maps: Vec<_> = x
        .entries()
        .unwrap()
        .into_iter()
        .filter(|e| !e.is_dir && e.path.to_ascii_lowercase().starts_with("/maps/"))
        .collect();
    maps.sort_by_key(|e| e.path.clone());
    for e in maps {
        let name = e.path.rsplit('/').next().unwrap().to_string();
        let base = x.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
        let Ok(mut m) =
            Map::from_region(BufReader::new(File::open(&path).unwrap()), base, e.size.into())
        else {
            continue;
        };
        let skies: Vec<_> =
            m.tags().iter().filter(|t| t.group == map::FourCC(*b"sky ")).map(|t| t.id).collect();
        for id in skies {
            let Ok(sky) = h2::Sky::read_from_map(&mut m, id) else { continue };
            println!("H2 {name} sky {id}");
            println!("  fallback {}", rgb(sky.fallback_rgb));
            for (k, g) in sky.gradients_a.iter().chain(&sky.gradients_b).enumerate() {
                println!("  fog[{k}] {} fraction {:.3} tail {:?}", rgb(g.color), g.fraction, g.tail);
            }
            for t in &sky.tints {
                println!("  tint {} scalar {:.3}", rgb(t.color), t.scalar);
            }
            for l in &sky.lights {
                if let Some(p) = &l.params {
                    println!(
                        "  light col {} power {:.3} yaw {:.1} pitch {:.1}",
                        rgb(p.color),
                        p.power,
                        l.yaw.to_degrees(),
                        l.pitch.to_degrees()
                    );
                }
            }
        }
        let Some(sc) = m.scenario().cloned() else { continue };
        let Ok(b) = m.read_tag_bytes(sc.id) else { continue };
        let at = sc.location.unwrap().address;
        let field = atmosphere::SCENARIO_FIELD as usize;
        let n = word(&b, field) as usize;
        let start = word(&b, field + 4).wrapping_sub(at) as usize;
        for k in 0..n {
            let el = &b[start + k * atmosphere::LEN..start + (k + 1) * atmosphere::LEN];
            if let Some(f) = atmosphere::fog(el) {
                println!(
                    "H2 {name} atmosphere[{k}] {} density {:.3} start {} opaque {}",
                    rgb(f.color),
                    f.max_density,
                    f.start_distance,
                    f.opaque_distance
                );
            }
        }
    }
}
