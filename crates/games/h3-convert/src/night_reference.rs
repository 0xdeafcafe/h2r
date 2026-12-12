//! The night reference's Halo 3 numbers, read off the owner's disc
//! (docs/engine/native-render/notes/2026-12-12-halo-night-reference.md).
//! Ignored: nothing of the disc is in the repository.
//!
//! `H3_ISO=<iso> cargo xtask test -p h3-convert --ignored -E 'test(night_reference)' --nocapture`

use h3_map::FourCc;

use crate::atmosphere::Setting;

fn lum(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Every map's `skya` atmosphere settings: the overriding sun's colour and
/// intensity, and the fog's thickness.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn night_reference_h3() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let maps = h3_map::disc::list_maps(open().unwrap()).unwrap();
    let skya = FourCc::new("skya").unwrap();
    for (file, _) in maps {
        let name = file.trim_end_matches(".map").to_owned();
        let Ok(mut set) = h3_map::disc::open_set(open, &name) else { continue };
        for id in set.main.tags_of_group(skya) {
            let Ok(tag) = set.main.read_typed(id) else { continue };
            for (k, s) in tag.root.block("atmosphere_settings").unwrap_or(&[]).iter().map(Setting::read).enumerate() {
                println!(
                    "H3 {name} skya[{k}] flags {} pitch {:.1} heading {:.1} colour {:.3} {:.3} {:.3} (L {:.3}) intensity {:.3} max_fog {:.3} sea_level {:.2}",
                    s.flags,
                    s.pitch,
                    s.heading,
                    s.color[0],
                    s.color[1],
                    s.color[2],
                    lum(s.color),
                    s.intensity,
                    s.max_fog_thickness,
                    s.sea_level
                );
            }
        }
    }
}
