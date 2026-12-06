//! The same tag read from the Xbox disc and from Halo PC: Blood Gulch's
//! `mode` and `antr` against Danger Canyon's `mod2` and `antr`.
//!
//! `H1_ISO=disc/halo1.iso H1_CE_DIR=disc/h1pc cargo xtask test -p h1-assets -E 'test(pc_reads)' --run-ignored all`

use std::io::Cursor;

use crate::models::h1;

fn xbox_map(name: &str) -> h1_map::H1Map {
    let path = std::env::var_os("H1_ISO").expect("set H1_ISO");
    let file = std::io::BufReader::new(std::fs::File::open(path).expect("H1_ISO opens"));
    let mut iso = xiso::Xiso::open(file).expect("disc reads");
    let disc = h1_map::disc::Disc::open(&mut iso).expect("a Halo 1 disc");
    let entry = disc
        .maps
        .iter()
        .find(|e| h1_map::disc::map_stem(e) == name)
        .unwrap_or_else(|| panic!("{name} on the disc"))
        .clone();
    h1_map::H1Map::from_reader(Cursor::new(iso.read(&entry).expect("map reads"))).expect("map parses")
}

fn pc_map(name: &str) -> h1_map::H1Map {
    let dir = std::path::PathBuf::from(std::env::var("H1_CE_DIR").expect("set H1_CE_DIR"));
    h1_map::H1Map::open_ce(dir.join(format!("{name}.map")), &dir).expect("PC map opens")
}

/// Every vertex of the warthog and the cyborg reads with the same position,
/// nodes and (to one `i16` step) weights from both caches, and the nodes,
/// markers, regions, strips and every animation both graphs hold are
/// equal. Normals and texture coordinates are left out: the two caches
/// quantise them from different sources.
#[test]
#[ignore = "reads $H1_ISO and Halo PC maps ($H1_CE_DIR)"]
fn pc_reads_equal_the_xbox_reads_of_shared_tags() {
    let x = xbox_map("bloodgulch");
    let p = pc_map("dangercanyon");
    for name in [r"vehicles\warthog\warthog", r"characters\cyborg\cyborg"] {
        let tx = x.find(h1_map::Group::new(b"mode"), name).expect("Xbox mode");
        let tp = p.find(h1_map::Group::new(b"mod2"), name).expect("PC mod2");
        let mx = h1::Model::read(&x, tx.data_address).unwrap();
        let mp = h1::Model::read(&p, tp.data_address).unwrap();
        assert_eq!(mx.node_list_checksum, mp.node_list_checksum, "{name}");
        assert_eq!(mx.nodes, mp.nodes, "{name}");
        assert_eq!(mx.markers, mp.markers, "{name}");
        assert_eq!(mx.regions, mp.regions, "{name}");
        assert_eq!(mx.geometries.len(), mp.geometries.len(), "{name}");
        let mut checked = 0;
        for (gi, (gx, gp)) in mx.geometries.iter().zip(&mp.geometries).enumerate() {
            assert_eq!(gx.parts.len(), gp.parts.len(), "{name} geometry {gi}");
            for (pi, (a, b)) in gx.parts.iter().zip(&gp.parts).enumerate() {
                let at = format!("{name} geometry {gi} part {pi}");
                assert_eq!(a.strip, b.strip, "{at}");
                assert_eq!(a.vertices.len(), b.vertices.len(), "{at}");
                for (vi, (u, v)) in a.vertices.iter().zip(&b.vertices).enumerate() {
                    assert_eq!(u.position, v.position, "{at} vertex {vi}");
                    assert_eq!(u.nodes, v.nodes, "{at} vertex {vi}");
                    for k in 0..2 {
                        assert!(
                            (u.weights[k] - v.weights[k]).abs() <= 1.5 / 32767.0,
                            "{at} vertex {vi}: {:?} against {:?}",
                            u.weights,
                            v.weights
                        );
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked > 1000, "{name}: {checked} vertices");

        let gx = x.find(h1_map::Group::new(b"antr"), name).expect("Xbox antr");
        let gp = p.find(h1_map::Group::new(b"antr"), name).expect("PC antr");
        let ax = h1::Graph::read(&x, gx.data_address).unwrap();
        let ap = h1::Graph::read(&p, gp.data_address).unwrap();
        assert_eq!(ax.nodes, ap.nodes, "{name}");
        for a in &ax.animations {
            let b = ap
                .animations
                .iter()
                .find(|b| b.name == a.name)
                .unwrap_or_else(|| panic!("{name}: PC has no {}", a.name));
            // Halo PC changed the cyborg's two warthog passenger clips.
            if a.name.starts_with("W-passenger rifle") {
                continue;
            }
            assert_eq!(
                (a.node_list_checksum, a.animated, &a.frame_info, &a.frames),
                (b.node_list_checksum, b.animated, &b.frame_info, &b.frames),
                "{name}: {}",
                a.name
            );
        }
    }
}
