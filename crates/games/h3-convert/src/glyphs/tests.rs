//! The Halo 3 side of the glyphs on an invented model; the drawing's own
//! tests are `weapon_glyph::draw`'s, and the disc tier is
//! `tests/glyphs_disc.rs`.
use super::*;
use crate::geometry::{Mesh, Part, Vertex};
use crate::model::{Marker, MarkerGroup, Material, ModelMesh, Node, Permutation, Region};
use map::FourCC;
use tags::repo::TagKey;

/// A gun along +x with up along z: a long body, a stock and a grip, as
/// boxes with flat outward normals, one part each.
fn gun_mesh(length: f32, height: f32) -> Mesh {
    let boxes = [
        ([0.0, -0.01, 0.0], [length, 0.01, height * 0.45]),
        ([0.0, -0.012, -height * 0.5], [length * 0.2, 0.012, 0.0]),
        ([length * 0.35, -0.012, -height * 0.4], [length * 0.45, 0.012, 0.0]),
    ];
    let (mut vertices, mut parts) = (Vec::new(), Vec::new());
    for (lo, hi) in boxes {
        let mut triangles = Vec::new();
        for axis in 0..3 {
            for (side, sign) in [(lo[axis], -1.0f32), (hi[axis], 1.0)] {
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let corner = |i: bool, j: bool| {
                    let mut p = [0.0; 3];
                    p[axis] = side;
                    p[a] = if i { hi[a] } else { lo[a] };
                    p[b] = if j { hi[b] } else { lo[b] };
                    p
                };
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                let at = vertices.len() as u32;
                for p in [corner(false, false), corner(true, false), corner(true, true), corner(false, true)] {
                    vertices.push(Vertex { position: p, normal, ..Vertex::default() });
                }
                triangles.push([at, at + 1, at + 2]);
                triangles.push([at, at + 2, at + 3]);
            }
        }
        parts.push(Part { material: 0, kind: 0, triangles });
    }
    Mesh { vertices, parts, ..Mesh::default() }
}

fn marker(translation: [f32; 3]) -> Marker {
    Marker { region: -1, permutation: -1, node: 0, translation, rotation: [0.0, 0.0, 0.0, 1.0] }
}

/// A render model of that gun with Halo 3's marker names (underscored).
fn model(markers: &[(&str, [f32; 3])]) -> RenderModel {
    RenderModel {
        path: "objects\\weapons\\rifle\\invented\\invented".into(),
        nodes: vec![Node {
            name: "root".into(),
            parent: -1,
            first_child: -1,
            next_sibling: -1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            distance_from_parent: 0.0,
        }],
        regions: vec![Region {
            name: "default".into(),
            permutations: vec![Permutation { name: "base".into(), mesh: 0, count: 1 }],
        }],
        markers: markers.iter().map(|(n, t)| MarkerGroup { name: (*n).into(), markers: vec![marker(*t)] }).collect(),
        materials: vec![Material { key: TagKey::new(FourCC(*b"shad"), "halo3\\x"), group: FourCc::new("rmsh").unwrap() }],
        meshes: vec![ModelMesh { mesh: gun_mesh(0.3, 0.1), node: 0 }],
        losses: Vec::new(),
    }
}

#[test]
fn a_halo_3_model_with_its_markers_draws_a_retail_shaped_glyph_barrel_right() {
    let m = model(&[("primary_trigger", [0.3, 0.0, 0.02]), ("left_hand", [0.12, 0.0, -0.01]), ("right_hand", [0.02, 0.0, -0.03])]);
    let wp = weapon_of("battle rifle", &m).unwrap();
    // The markers are found by their underscored names, in model space.
    assert_eq!(wp.muzzle(), Some([0.3, 0.0, 0.02]));
    assert!(wp.grip().is_some());
    let (g, log) = weapon_glyph::draw::glyph(&wp).unwrap();
    assert!(g.is_retail_shaped(), "{}x{}", g.width, g.height);
    assert!(log.starts_with("battle rifle: muzzle"), "{log}");
    // The barrel is to the right: the muzzle end of the body (x = length)
    // has ink in its last column, while a thick stock end sits left; the
    // long body fills the glyph's width, the stock only its first fifth.
    let (w, h) = (usize::from(g.width), usize::from(g.height));
    let column = |x: usize| (0..h).filter(|&y| g.at(x, y) > 0).count();
    assert!(column(0) > column(w - 1), "the stock end ({}) should be left of the barrel's ({})", column(0), column(w - 1));
}

#[test]
fn a_model_facing_the_other_way_is_turned_by_its_markers() {
    // The same gun, mirrored through x: markers say the muzzle is at -x.
    let mut m = model(&[("primary_trigger", [-0.3, 0.0, 0.02]), ("left_hand", [-0.12, 0.0, -0.01])]);
    for mesh in &mut m.meshes {
        for v in &mut mesh.mesh.vertices {
            v.position[0] = -v.position[0];
            v.normal[0] = -v.normal[0];
        }
    }
    let wp = weapon_of("mirrored", &m).unwrap();
    let view = weapon_glyph::draw::orient(&wp).unwrap();
    assert_eq!(view.u, [-1.0, 0.0, 0.0]);
    assert!(weapon_glyph::draw::glyph(&wp).unwrap().0.is_retail_shaped());
}

#[test]
fn a_model_with_no_markers_is_named_not_guessed() {
    let e = weapon_of("needler", &model(&[])).and_then(|wp| weapon_glyph::draw::glyph(&wp).map(|_| ()).map_err(|e| invalid(e.to_string()))).unwrap_err();
    assert!(e.to_string().contains("no marker says which way the barrel points"), "{e}");
    assert!(e.to_string().starts_with("needler:"), "{e}");
}

#[test]
fn the_grenades_fill_their_slots_and_a_set_is_complete_only_with_every_weapon() {
    let set = with_grenades(Set::new());
    for (slot, s) in SLOTS.iter().enumerate() {
        assert_eq!(set.get(slot).is_some(), s.grenade.is_some(), "{}", s.label);
        if let Some(g) = set.get(slot) {
            assert!(g.is_retail_shaped(), "{}", s.label);
        }
    }
    assert!(!is_complete(&set));
    let mut full = set;
    for (slot, s) in SLOTS.iter().enumerate() {
        if s.grenade.is_none() {
            full.put(slot, weapon_glyph::Grenade::Frag.glyph());
        }
    }
    assert!(is_complete(&full));
}

// ---- the disc -------------------------------------------------------------------

/// Draw every weapon the first maps hold, from their real models and markers.
///
/// ```sh
/// H3_ISO=disc/halo3.iso [H3_GLYPH_OUT=/tmp/h3-glyphs] cargo xtask test -p h3-convert --disc -E 'test(disc_every_halo_3_weapon_draws_a_glyph)'
/// ```
///
/// Prints each weapon's marker names and how it drew (or why not); the
/// weapons Guardian holds (assault rifle, SMG, battle rifle, magnum, ...) must
/// draw retail-shaped, and with `H3_GLYPH_OUT` a contact sheet
/// `h3-weapon-glyphs.png` (white on black, three times the size, one row per
/// slot) is written for a look. What the owner checks: every row is a
/// recognisable weapon, barrel to the right, nothing upside down.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_halo_3_weapon_draws_a_glyph() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut glyphs = Set::new();
    let mut failed = std::collections::BTreeMap::new();
    for stem in ["guardian", "riverworld", "cyberdyne", "zanzibar", "deadlock", "chill", "construct", "snowbound", "isolation"] {
        let Ok(mut set) = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem) else {
            eprintln!("{stem}: does not open");
            continue;
        };
        for d in add_to(&mut glyphs, &mut set, "halo3\\") {
            let label = SLOTS[d.slot].label;
            match d.result {
                Ok(line) => {
                    failed.remove(&d.slot);
                    eprintln!("{stem}: {line}");
                }
                Err(e) => {
                    eprintln!("{stem}: {label}: {e}");
                    failed.insert(d.slot, e.to_string());
                }
            }
        }
    }
    let glyphs = with_grenades(glyphs);
    for (slot, s) in SLOTS.iter().enumerate() {
        match glyphs.get(slot) {
            Some(g) => assert!(g.is_retail_shaped(), "{}: {}x{}", s.label, g.width, g.height),
            None => eprintln!("NO GLYPH {}: {}", s.label, failed.get(&slot).map_or("no map held it", String::as_str)),
        }
    }
    for leaf in ["assault rifle", "battle rifle", "magnum", "smg", "frag grenade"] {
        let slot = SLOTS.iter().position(|s| s.label == leaf).unwrap();
        assert!(glyphs.get(slot).is_some(), "{leaf} has no glyph");
    }
    if let Ok(dir) = std::env::var("H3_GLYPH_OUT") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).unwrap();
        let (cell_w, cell_h, k) = (100usize, 23usize, 3usize);
        let (w, h) = (cell_w * k + 8, SLOTS.len() * (cell_h * k + 4));
        let mut px = vec![0u8; w * h];
        for (slot, _) in SLOTS.iter().enumerate() {
            let Some(g) = glyphs.get(slot) else { continue };
            for y in 0..usize::from(g.height) * k {
                for x in 0..usize::from(g.width) * k {
                    px[(slot * (cell_h * k + 4) + y) * w + x + 4] = g.at(x / k, y / k) * 17;
                }
            }
        }
        let file = std::fs::File::create(dir.join("h3-weapon-glyphs.png")).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&px).unwrap();
        eprintln!("wrote {}", dir.join("h3-weapon-glyphs.png").display());
    }
}
