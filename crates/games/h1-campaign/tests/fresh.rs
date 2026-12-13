//! The retail base scenario's fields and elements, and Halo 1's starting
//! profiles, which a level's scenario is written from. From the owner's
//! discs (`$H1_ISO`, `$H2_DISC`); nothing is written to disk, counts go to
//! stdout.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::fs::File;
use std::io::{BufReader, Cursor};

use map::{FourCC, Map};

type M = Map<Cursor<Vec<u8>>>;

fn disc(var: &str, name: &str) -> String {
    std::env::var(var)
        .unwrap_or_else(|_| format!("{}/../../../disc/{name}", env!("CARGO_MANIFEST_DIR")))
}

fn h2_iso() -> xiso::Xiso<BufReader<File>> {
    xiso::Xiso::open(BufReader::new(
        File::open(disc("H2_DISC", "halo2.iso")).unwrap(),
    ))
    .unwrap()
}

fn h2_map(name: &str) -> M {
    let mut iso = h2_iso();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.ends_with(&format!("/{name}.map")))
        .unwrap();
    Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap()
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// What the base's scenario root holds that the conversion does not
/// replace: every non-empty block field, tag reference and non-zero word.
#[test]
#[ignore = "reads disc/halo2.iso"]
fn survey_base_scenario_fields() {
    let mut base = h2_map("05a_deltaapproach");
    let t = base.scenario().unwrap().clone();
    let bytes = base.read_tag_bytes(t.id).unwrap();
    let schema = tags::schema::Schema::builtin();
    let root = &schema.groups[&FourCC(*b"scnr")];
    let replaced = h1_campaign::scenario::replaced_fields();
    for (&o, f) in &root.fields {
        let o = o as usize;
        let mark = if replaced.contains(&(o as u32)) {
            "replaced"
        } else {
            "KEPT"
        };
        match f {
            tags::schema::Field::Block(c) => {
                let n = word(&bytes, o);
                if n > 0 {
                    println!("{o:#x} block x{n} (elem {:#x}) {mark}", c.size);
                }
            }
            tags::schema::Field::TagRef => {
                let d = word(&bytes, o + 4);
                if d != u32::MAX {
                    let name = base.tag(map::TagId(d)).ok().and_then(|t| t.name.clone());
                    println!("{o:#x} tagref {d:#x} {name:?} {mark}");
                }
            }
            _ => {}
        }
    }
    for k in (0..0x3e0).step_by(4) {
        let inside = root.fields.iter().any(|(&o, f)| {
            let n = match f {
                tags::schema::Field::Block(_) | tags::schema::Field::TagRef => 8,
                _ => 4,
            };
            (o as usize..o as usize + n).contains(&k)
        });
        let w = word(&bytes, k);
        if !inside && w != 0 {
            println!("{k:#x} word {w:#x}");
        }
    }
}

/// The base's elements the fresh scenario writes defaults for, as bytes,
/// and which groups the simulation table (`+0x3d8`) lists.
#[test]
#[ignore = "reads disc/halo2.iso"]
fn survey_base_scenario_elements() {
    for name in ["05a_deltaapproach", "03a_oldmombasa", "coagulation"] {
        let mut base = h2_map(name);
        let t = base.scenario().unwrap().clone();
        let addr = t.location.unwrap().address;
        let bytes = base.read_tag_bytes(t.id).unwrap();
        println!("{name}: salts {:x?}", &bytes[0x298..0x2c8]);
        for (at, size) in [
            (0x210usize, 0x44usize),
            (0x100, 0x34),
            (0xf8, 0x44),
            (0x218, 0x18),
            (0x398, 0x18),
            (0x318, 0x60),
        ] {
            let n = word(&bytes, at) as usize;
            let p = word(&bytes, at + 4).wrapping_sub(addr) as usize;
            for k in 0..n.min(3) {
                let e = bytes.get(p + k * size..p + (k + 1) * size);
                println!("{name} {at:#x}[{k}] {e:02x?}");
            }
        }
        let n = word(&bytes, 0x3d8) as usize;
        let p = word(&bytes, 0x3dc).wrapping_sub(addr) as usize;
        let mut groups = std::collections::BTreeMap::<String, usize>::new();
        if let Some(list) = bytes.get(p..p + n * 4) {
            for w in list.chunks(4) {
                let d = u32::from_le_bytes(w.try_into().unwrap());
                let g = base
                    .tag(map::TagId(d))
                    .map(|t| t.group.to_string())
                    .unwrap_or("?".into());
                *groups.entry(g).or_default() += 1;
            }
        }
        println!("{name} simulation table x{n}: {groups:?}");
    }
}

fn h1_level(name: &str) -> h1_map::H1Map {
    let mut iso = xiso::Xiso::open(BufReader::new(
        File::open(disc("H1_ISO", "halo1.iso")).unwrap(),
    ))
    .unwrap();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = d.map(name).unwrap().clone();
    h1_map::H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(d.bump_palette.clone().ok())
}

/// Every level's starting profiles read with Halo 1's layout: each weapon
/// reference names a `weap` or none, counts are sane.
#[test]
#[ignore = "reads disc/halo1.iso"]
fn h1_starting_profiles_read() {
    for level in h1_map::disc::CAMPAIGN_LEVELS {
        let h1 = h1_level(level);
        let ps = h1_campaign::profiles::read(&h1).unwrap();
        assert!(!ps.is_empty(), "{level}: no starting profile");
        for p in &ps {
            for (w, loaded, total) in &p.weapons {
                if let Some(w) = w {
                    let t = h1.tag(*w).unwrap();
                    assert_eq!(&t.group.0.to_be_bytes(), b"weap", "{level}: {}", t.name);
                }
                assert!((0..=2000).contains(loaded) && (0..=2000).contains(total));
            }
            assert!(p.frags <= 8 && p.plasmas <= 8, "{level} {p:?}");
            println!(
                "{level} {:?}: health {} shield {} {:?} frags {} plasmas {}",
                p.name,
                p.health,
                p.shield,
                p.weapons
                    .iter()
                    .map(|(w, l, t)| (w.map(|w| h1.tag(w).unwrap().name.clone()), l, t))
                    .collect::<Vec<_>>(),
                p.frags,
                p.plasmas
            );
        }
    }
}

