//! The render model layout on invented models; the disc tier converts
//! Guardian's objects through the import (`h3_store_import_tests`).

use super::*;
use crate::geometry::{Mesh, Part, Vertex};

fn vertex(position: [f32; 3]) -> Vertex {
    Vertex { position, normal: [0.0, 0.0, 1.0], ..Vertex::default() }
}

/// A mesh of `n` triangles in the z = 0 plane, each with three vertices of
/// its own (`shared`: all on the same three).
fn mesh(n: usize, shared: bool) -> ModelMesh {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for k in 0..n {
        if shared && k > 0 {
            triangles.push([0, 1, 2]);
            continue;
        }
        let at = vertices.len() as u32;
        let x = k as f32;
        vertices.extend([vertex([x, 0.0, 0.0]), vertex([x + 1.0, 0.0, 0.0]), vertex([x, 1.0, 0.0])]);
        triangles.push([at, at + 1, at + 2]);
    }
    ModelMesh { mesh: Mesh { vertices, parts: vec![Part { material: 0, kind: 0, triangles }], left_out: Vec::new(), colours: Vec::new(), water: Vec::new() }, node: 0 }
}

fn material(group: &str) -> Material {
    Material {
        key: TagKey::new(FourCC(*b"shad"), "halo3\\levels\\test\\shaders\\test"),
        group: FourCc::new(group).unwrap(),
    }
}

fn model(meshes: Vec<ModelMesh>) -> RenderModel {
    RenderModel {
        path: "objects\\test\\test".into(),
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
            permutations: vec![
                Permutation { name: "base".into(), mesh: 0, count: meshes.len() as i16 },
                Permutation { name: "none".into(), mesh: -1, count: 0 },
            ],
        }],
        markers: Vec::new(),
        materials: vec![material("rmsh")],
        meshes,
        losses: Vec::new(),
    }
}

fn section_sizes(h1: &h1m::Model, g: usize) -> (usize, usize) {
    let parts = &h1.geometries[g].parts;
    (parts.iter().map(|p| p.vertices.len()).sum(), parts.iter().map(|p| p.strip.len()).sum())
}

#[test]
fn a_mostly_clockwise_model_is_turned() {
    // Two triangles clockwise about +z, one counter-clockwise: turned, all.
    let mut m = mesh(3, false);
    m.mesh.parts[0].triangles[0].swap(1, 2);
    m.mesh.parts[0].triangles[1].swap(1, 2);
    let mut meshes = vec![m];
    assert!(wind(&mut meshes));
    let t = &meshes[0].mesh.parts[0].triangles;
    assert_eq!(t[0], [0, 1, 2]);
    assert_eq!(t[2], [6, 8, 7], "the minority is turned too");
    // Counter-clockwise already: left alone.
    let mut meshes = vec![mesh(3, false)];
    assert!(!wind(&mut meshes));
    assert_eq!(meshes[0].mesh.parts[0].triangles[0], [0, 1, 2]);
}

#[test]
fn a_permutation_past_one_section_continues_in_an_extra_region() {
    // 22,000 triangles of their own vertices: 66,000 vertices, past 65,535.
    let m = model(vec![mesh(22_000, false)]);
    let h1 = to_halo1(&m, false).unwrap();
    assert_eq!(h1.geometries.len(), 2);
    for g in 0..2 {
        let (v, _) = section_sizes(&h1, g);
        assert!(v <= SECTION_LIMIT, "section {g}: {v} vertices");
    }
    assert_eq!(section_sizes(&h1, 0).0 + section_sizes(&h1, 1).0, 66_000);
    let names: Vec<&str> = h1.regions.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["default", "default~1"]);
    assert_eq!(h1.regions[0].permutations[0].lods, [0; 5]);
    assert_eq!(h1.regions[1].permutations[0].lods, [1; 5]);
    assert_eq!(h1.regions[0].permutations[1].lods, [-1; 5], "a permutation with no mesh draws nothing");
}

#[test]
fn a_meshs_own_bone_numbers_become_the_models() {
    let mut m = mesh(1, false).mesh;
    for v in &mut m.vertices {
        v.skin = Some(geometry::Skin { nodes: [0, 2, 9, 0], weights: [0.5, 0.5, 0.0, 0.0] });
    }
    name_nodes(&mut m, &[40, 41, 133]).unwrap();
    assert!(m.vertices.iter().all(|v| v.skin.unwrap().nodes == [40, 133, 9, 0]), "one of no weight is left");
    assert!(name_nodes(&mut m, &[40]).is_err());
}

/// A face of 90 bones, its triangles in no order of them.
#[test]
fn a_section_follows_no_more_bones_than_a_draw_has_room_for() {
    let mut m = mesh(900, false);
    m.node = -1;
    for (i, v) in m.mesh.vertices.iter_mut().enumerate() {
        v.skin = Some(geometry::Skin { nodes: [(i / 3 % 90) as u8, 89, 0, 0], weights: [0.5, 0.5, 0.0, 0.0] });
    }
    let h1 = to_halo1(&model(vec![m]), false).unwrap();
    for g in &h1.geometries {
        let bones: BTreeSet<i16> = g.parts.iter().flat_map(|p| &p.vertices).flat_map(|v| v.nodes).filter(|&n| n >= 0).collect();
        assert!(bones.len() <= SECTION_BONES, "{}", bones.len());
    }
    assert_eq!(h1.geometries.len(), 3, "the triangles of a bone stay together");
    assert_eq!((0..3).map(|g| section_sizes(&h1, g).0).sum::<usize>(), 2_700);
    let names: Vec<&str> = h1.regions.iter().map(|r| continued(&r.name)).collect();
    assert_eq!(names, ["default"; 3]);
    assert!(h1.regions.iter().all(|r| r.permutations.len() == 2), "the same permutations in each");
}

#[test]
fn a_strip_section_counts_its_strip_indices() {
    // 11,000 triangles on three vertices: 33,000 list indices fit one
    // section; as strips, 6n - 2 = 65,998 do not.
    let m = model(vec![mesh(11_000, true)]);
    assert_eq!(to_halo1(&m, false).unwrap().geometries.len(), 1);
    assert_eq!(to_halo1(&m, true).unwrap().geometries.len(), 2);
    assert_eq!((part_indices(1, true), part_indices(2, true), part_indices(5, false)), (4, 10, 15));
}

#[test]
fn a_part_naming_a_material_the_model_lacks_is_an_error() {
    let mut m = model(vec![mesh(1, false)]);
    m.meshes[0].mesh.parts[0].material = 1;
    let e = to_halo1(&m, false).unwrap_err().to_string();
    assert!(e.contains("material 1 of 1"), "{e}");
}

/// A part with no material (-1), as the invisible blockers' meshes have
/// in a model of no materials, draws nothing in Halo 3 and is left out;
/// another negative index is still an error.
#[test]
fn a_part_with_no_material_is_left_out() {
    let mut m = model(vec![mesh(2, false)]);
    m.meshes[0].mesh.parts[0].material = -1;
    m.materials.clear();
    let h1 = to_halo1(&m, false).unwrap();
    assert_eq!(h1.geometries.len(), 1);
    assert!(h1.geometries[0].parts.is_empty());
    assert!(h1.shaders.is_empty());
    m.meshes[0].mesh.parts[0].material = -2;
    assert!(to_halo1(&m, false).is_err());
}

#[test]
fn halogram_decal_and_water_methods_draw_transparent() {
    for g in ["rmhg", "rmd ", "rmw "] {
        assert!(transparent(FourCc::new(g).unwrap()), "{g}");
    }
    // Foliage is alpha tested, not blended: Halo 3 draws it opaque.
    for g in ["rmsh", "rmtr", "rmfl"] {
        assert!(!transparent(FourCc::new(g).unwrap()), "{g}");
    }
    let mut m = model(vec![mesh(1, false)]);
    m.materials = vec![material("rmhg"), material("rmsh")];
    let h1 = to_halo1(&m, false).unwrap();
    assert_eq!(h1.shaders[0].group, h1_map::Group::new(b"sotr"));
    assert_eq!(h1.shaders[1].group, h1_map::Group::new(b"soso"));
}

#[test]
fn a_material_with_no_render_method_is_the_placeholder_and_not_an_error() {
    let m = unnamed_material("halo3\\");
    assert_eq!(m.key, TagKey::new(FourCC(*b"shad"), r"halo3\shaders\invalid"));
    assert_eq!(m.group, FourCc::new("rmsh").unwrap());
}

#[test]
fn the_materials_name_their_placeholder_shaders() {
    let m = model(vec![mesh(1, false)]);
    let h1 = to_halo1(&m, false).unwrap();
    let mut refs = h1_store::Refs::new();
    let shader = refs.id(&m.materials[0].key);
    let c = convert(&h1, &Extra::default(), "test", &[shader], false).unwrap();
    let child = c
        .root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == MODE_MATERIALS => Some((*count, child)),
            _ => None,
        })
        .expect("the materials block");
    assert_eq!(child.0, 1);
    assert!(child.1.fixups.iter().any(|f| matches!(f.kind, FixupKind::TagRef(id) if id == shader)));
}

// ---------------------------------------------------------------------------
// The owner's disc.

#[test]
fn partially_populated_slots_are_not_vacant() {
    use h3_map::resource::ResourceEntry;
    let empty = ResourceEntry {
        parent: H3Id(u32::MAX), salt: u16::MAX, type_index: 0xff, flags: 0, words: [0; 3], bits: 0,
        segment: -1, root: 0, fixups: (0, 0), definition_fixups: (0, 0),
    };
    assert!(ResourceEntry::is_vacant(&empty));
    assert!(!ResourceEntry::is_vacant(&ResourceEntry { parent: H3Id(0x1234), ..empty }));
    assert!(!ResourceEntry::is_vacant(&ResourceEntry { type_index: 1, ..empty }));
    assert!(!ResourceEntry::is_vacant(&ResourceEntry { segment: 0, ..empty }));
    assert!(!ResourceEntry::is_vacant(&ResourceEntry { fixups: (1, 8), ..empty }));
}

#[test]
fn indexed_geometry_checks_every_byte_and_reports_ambiguity() {
    use h3_map::resource::{ResourceData, Target};
    // One wrapped rigid vertex. Adjacent segment bytes are never available.
    let row = |name: &str, bytes: Vec<u8>| {
        let mut definition = vec![0; 88];
        for (at, value) in [(24, 1u32), (60, 1), (64, 0x0002_0018), (68, 24)] {
            definition[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        let data = ResourceData {
            definition, root: 0,
            fixups: [(28, Target::Definition(48)), (48, Target::Definition(60)), (80, Target::Primary(0))].into(),
            primary: Some((std::sync::Arc::new(bytes), 0)), secondary: None,
        };
        (name.to_owned(), data)
    };
    let mut notes = vec![];
    assert!(indexed_buffers("mesh", 109, &[], None, &mut notes).is_err());
    assert!(indexed_buffers("mesh", 109, &[row("short", vec![1; 23])], None, &mut notes).is_err());
    let mut changed = vec![1; 24];
    changed[23] = 2;
    let rows = [row("first", vec![1; 24]), row("second", changed)];
    assert_ne!(geometry::buffer_hash(&rows[0].1).unwrap(), geometry::buffer_hash(&rows[1].1).unwrap());
    let error = indexed_buffers("mesh", 109, &rows, None, &mut notes).unwrap_err().to_string();
    assert!(error.contains("first and second disagree"), "{error}");
    assert!(notes.is_empty());
    let rows = [row("first", vec![1; 24]), row("second", vec![1; 28])];
    assert_eq!(geometry::buffer_hash(&rows[0].1).unwrap(), geometry::buffer_hash(&rows[1].1).unwrap());
    let mut different_format = rows[0].1.clone();
    different_format.definition[65] ^= 1;
    assert_ne!(geometry::buffer_hash(&rows[0].1).unwrap(), geometry::buffer_hash(&different_format).unwrap());
    let mut local = rows[0].1.clone();
    local.primary = None;
    let mut wrong = local.clone();
    wrong.fixups.insert(80, Target::Primary(1));
    assert!(indexed_buffers("mesh", 109, &rows, Some(&wrong), &mut notes).is_err());
    wrong = local.clone();
    wrong.definition[68] ^= 1;
    assert!(indexed_buffers("mesh", 109, &rows, Some(&wrong), &mut notes).is_err());
    assert!(notes.is_empty());
    let buffers = indexed_buffers("mesh", 109, &rows, Some(&local), &mut notes).unwrap();
    assert_eq!(buffers.vertex[0].data, vec![1; 24]);
    assert!(notes[0].contains("first, second"));
    assert!(notes[0].contains("SHA-256"));
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_finale_stripped_geometry_matches_the_local_definition() {
    let Some(path) = crate::tests::iso_path() else { return };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let mut set = h3_map::disc::open_set(open, "120_halo").unwrap();
    let name = r"objects\gear\forerunner\power_core_for\power_core_for";
    let id = set.main.find_tag(name, FourCc::new("mode").unwrap()).unwrap();
    let zone = set.main.zone().unwrap();
    let entry = &zone.resources[2723];
    assert_eq!(entry.parent, id);
    assert!(entry.stripped_geometry(&zone, &set.main.play().unwrap()));
    assert!(read(&mut set, id, "halo3\\").is_err());
    set.resources = Some(std::sync::Arc::new(h3_map::disc::resource_index(open, |e| eprintln!("{e}")).unwrap()));
    let model = read(&mut set, id, "halo3\\").unwrap();
    assert_eq!(model.path, name);
    assert!(!model.meshes.is_empty());
    assert!(model.losses.iter().any(|s| s.contains("geometry resource 2723: exact disc buffers")));

    // Zero import checksums occur on both the populated and stripped copies.
    // There is still a definition, and the streams must agree by hash.
    let name = r"objects\powerups\pistol_ammo\pistol_ammo";
    let id = set.main.find_tag(name, FourCc::new("mode").unwrap()).unwrap();
    assert_eq!(set.main.read_typed(id).unwrap().root.int("import_info_checksum"), Some(0));
    let model = read(&mut set, id, "halo3\\").unwrap();
    assert_eq!(model.meshes.len(), 1);
    assert!(model.losses.iter().any(|s| s.contains("geometry resource 1195: exact disc buffers")));
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_chill_stripped_geometry_keeps_its_own_models() {
    let Some(path) = crate::tests::iso_path() else { return };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let mut set = h3_map::disc::open_set(open, "chill").unwrap();
    let mode = FourCc::new("mode").unwrap();
    let shade = set.main.find_tag(r"objects\vehicles\shade\shade", mode).unwrap();
    assert!(read(&mut set, shade, "halo3\\").is_err());
    set.resources = Some(std::sync::Arc::new(h3_map::disc::resource_index(open, |e| eprintln!("{e}")).unwrap()));
    let mut wrong = set.main.read_typed(shade).unwrap();
    let checksum = wrong.root.def.index("import_info_checksum").unwrap();
    wrong.root.values[checksum] = h3_map::Value::Int(1);
    let name = set.main.tag_name(shade).unwrap();
    assert!(set.resources.as_ref().unwrap().model_geometry(name, &wrong).unwrap().is_empty());
    for (name, slot, count) in [
        (r"objects\vehicles\shade\shade", 109, 10),
        (r"objects\vehicles\shade\garbage\door\door", 139, 1),
        (r"objects\vehicles\shade\garbage\gun\gun", 137, 1),
        (r"objects\vehicles\shade\garbage\ring\ring", 128, 1),
        (r"objects\levels\multi\snowbound\icicle_06_inch\icicle_06_inch", 105, 1),
    ] {
        let id = set.main.find_tag(name, mode).unwrap();
        let model = read(&mut set, id, "halo3\\").unwrap();
        assert_eq!(model.path, name);
        assert_eq!(model.meshes.len(), count);
        assert!(model.losses.iter().any(|s| s.contains(&format!("empty render geometry resource {slot}: exact disc buffers"))));
    }
}

/// Every render model of Guardian through [`read`]: the sky's vertex colour
/// is carried (no loss) and the halogram's ambient PRT is read, checked
/// against its vertex count and named; a model that fails names a mesh
/// kind this module does not read (skinned, decorator), never a side
/// stream.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_render_models_read_with_their_side_streams() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let modes = set.main.tags_of_group(FourCc::new("mode").unwrap());
    let (mut read_ok, mut failed) = (0, Vec::new());
    for id in modes {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        match read(&mut set, id, "halo3\\") {
            Ok(m) => {
                read_ok += 1;
                for l in &m.losses {
                    eprintln!("{name}: {l}");
                }
                if name.ends_with("sky\\sky") {
                    assert!(!m.losses.iter().any(|l| l.contains("per-vertex colour")), "{:?}", m.losses);
                    assert!(m.meshes.iter().any(|mm| !mm.mesh.colours.is_empty()), "the sky's colour");
                }
                if name.ends_with("guardian_halogram") {
                    assert!(m.losses.iter().any(|l| l.contains("ambient PRT")), "{:?}", m.losses);
                }
            }
            Err(e) => {
                eprintln!("{name}: {e}");
                failed.push((name, e.to_string()));
            }
        }
    }
    eprintln!("{read_ok} render models read, {} not", failed.len());
    assert!(failed.iter().all(|(_, e)| !e.contains("declaration")), "{failed:?}");
    for want in ["sky\\sky", "guardian_halogram"] {
        assert!(!failed.iter().any(|(n, _)| n.ends_with(want)), "{want}: {failed:?}");
    }
}

/// The assault rifle's models (third and first person) through [`read`]:
/// each material the native family covers is its stored `@none` shader
/// (docs/games/h3/materials.md, "Object materials"), not a placeholder.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_assault_rifle_s_materials_are_its_stored_halo_3_shaders() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let modes = set.main.tags_of_group(FourCc::new("mode").unwrap());
    let mut native = 0;
    for id in modes {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        if !name.contains("assault_rifle") {
            continue;
        }
        let m = read(&mut set, id, "halo3\\").unwrap();
        for x in &m.materials {
            if x.key.group == h3_tags::shader::GROUP {
                assert!(x.key.path.ends_with("@none"), "{name}: {}", x.key);
                native += 1;
            }
        }
    }
    assert!(native > 0, "no assault rifle material is a stored halo 3 shader");
}

/// Guardian's and Valhalla's skies (docs/games/h3/objects.md, "The sky"):
/// every mesh with a colour stream carries one colour per vertex into the
/// converted sections (stream type `0x2e`, alpha 255), every material is
/// a stored Halo 3 shader under an atmosphere: Valhalla's skydome under
/// setting 1 (`haze_skydome`), whose sun over the betas is about (1764,
/// 1336, 1311); Guardian's materials under the camera's, setting 0
/// (`forest_base`, `atmosphere::camera_setting`): sun towards about
/// (0.718, 0.415, 0.559), its colour over the betas about (1.27, 5.89, 4.38).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_skies_carry_their_vertex_colour_and_atmosphere() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    for map in ["guardian", "riverworld"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        let modes = set.main.tags_of_group(FourCc::new("mode").unwrap());
        let sky = modes
            .into_iter()
            .find(|&id| set.main.tag_name(id).is_some_and(|n| n.ends_with("sky\\sky")))
            .expect("the sky's render model");
        let m = read(&mut set, sky, "halo3\\").unwrap();
        let coloured: Vec<_> = m.meshes.iter().filter(|mm| !mm.mesh.colours.is_empty()).collect();
        assert!(!coloured.is_empty(), "{map}: no mesh with colour");
        for mm in &coloured {
            assert_eq!(mm.mesh.colours.len(), mm.mesh.vertices.len(), "{map}");
            assert!(mm.mesh.colours.iter().flatten().all(|c| (0.0..=1.0).contains(c)), "{map}");
        }
        let (h1, extra) = to_halo1_skinned(&m, true).unwrap();
        let carried: usize = extra.colours.iter().flatten().flatten().filter(|c| c[3] == 255).count();
        assert!(carried > 0, "{map}: no coloured vertex in the sections");
        assert_eq!(extra.colours.len(), h1.geometries.len(), "{map}: one list per section");
        let mut atmospheres = Vec::new();
        for x in &m.materials {
            assert_eq!(x.key.group, h3_tags::shader::GROUP, "{map}: {} is a placeholder", x.key);
            let (base, _) = crate::shader::Chart::split(&x.key.path).unwrap();
            let id = crate::shader::find(&set.main, base.strip_prefix("halo3\\").unwrap_or(base)).unwrap();
            let (a, lost) = crate::atmosphere::of(&mut set.main, id).unwrap();
            assert_eq!(lost, None, "{map}: {}", x.key);
            eprintln!("{map}: {} atmosphere {a:?}", x.key);
            atmospheres.push((x.key.path.clone(), a));
        }
        if map == "guardian" {
            for (p, a) in &atmospheres {
                let a = a.unwrap_or_else(|| panic!("guardian: {p} draws under no atmosphere"));
                for (x, y) in a[0].iter().zip([0.718, 0.415, 0.559]) {
                    assert!((x - y).abs() < 0.002, "{p}: {:?}", a[0]);
                }
                for (x, y) in a[1].iter().zip([1.272, 5.887, 4.378, 65535.0]) {
                    assert!((x - y).abs() < 0.01 * y, "{p}: {:?}", a[1]);
                }
            }
        } else {
            let (_, dome) = atmospheres.iter().find(|(p, _)| p.contains("skydome")).expect("the skydome");
            let dome = dome.expect("the skydome's atmosphere");
            for (x, y) in dome[1].iter().zip([1764.0, 1336.0, 1311.0, 65536.0]) {
                assert!((x - y).abs() < 0.01 * y, "{:?}", dome[1]);
            }
            assert!(atmospheres.iter().any(|(p, a)| p.contains("sun_ring") && a.is_none()), "sun_ring is not fogged");
        }
    }
}

fn sky_marker(name: &str, translation: [f32; 3], rotation: [f32; 4]) -> MarkerGroup {
    MarkerGroup {
        name: name.into(),
        markers: vec![Marker {
            region: -1,
            permutation: -1,
            node: 0,
            scale: 0.0,
            translation,
            rotation,
        }],
    }
}

#[test]
fn sky_child_aligns_both_bind_frames_and_keeps_the_strip_inputs() {
    let unit = [0., 0., 0., 1.];
    let mut parent = model(vec![mesh(1, false)]);
    let mut child = model(vec![mesh(1, false)]);
    parent.nodes[0].translation = [10., 0., 0.];
    parent
        .markers
        .push(sky_marker("socket", [0., 4., 0.], unit));
    child.regions[0].permutations.truncate(1);
    child.nodes[0].translation = [1., 0., 0.];
    // Rotate the connection half a turn about Z. Its origin in child
    // model space is [1, 2, 0]. The first vertex is the origin.
    child
        .markers
        .push(sky_marker("peg", [0., 2., 0.], [0., 0., 1., 0.]));
    let geometry = &mut child.meshes[0].mesh;
    geometry.vertices[0].tangent = [1., 0., 0.];
    geometry.vertices[0].binormal = [0., 1., 0.];
    geometry.vertices[0].texcoord = [0.3, 0.7];
    geometry.colours = vec![[0.5; 3]; 3];
    let original = parent.clone();
    attach_sky_child(&mut parent, child, "socket", "peg", "", 2.).unwrap();
    assert_eq!(parent.nodes, original.nodes);
    assert_eq!(parent.meshes[0], original.meshes[0]);
    assert_eq!(parent.regions[1].permutations[0].mesh, 1);
    assert_ne!(parent.regions[1].name, parent.regions[0].name);
    let geometry = &parent.meshes[1].mesh;
    assert_eq!(geometry.parts[0].material, 1);
    assert_eq!(geometry.colours, vec![[0.5; 3]; 3]);
    let v = geometry.vertices[0];
    assert_eq!(v.position, [12., 8., 0.]);
    assert_eq!(geometry.vertices[1].position, [10., 8., 0.]);
    assert_eq!(v.normal, [0., 0., 1.]);
    assert_eq!(v.tangent, [-1., 0., 0.]);
    assert_eq!(v.binormal, [0., -1., 0.]);
    assert_eq!(v.texcoord, [0.3, 0.7]);
    let (strips, side) = to_halo1_skinned(&parent, true).unwrap();
    assert_eq!(strips.geometries.len(), 2);
    assert_eq!(side.colours[1][0].len(), 3);
}

#[test]
fn an_absent_named_child_socket_uses_the_first_node_while_a_blank_uses_the_origin() {
    let mut parent = model(vec![mesh(1, false)]);
    parent.markers.push(sky_marker("socket", [5., 0., 0.], [0., 0., 0., 1.]));
    let mut child = model(vec![mesh(1, false)]);
    child.regions[0].permutations.truncate(1);
    // Inverse of the root's half-turn and translation maps X=0 to
    // X=2 and X=1 to X=1 in the connection frame.
    child.nodes[0].translation = [2., 0., 0.];
    child.nodes[0].rotation = [0., 0., 1., 0.];
    attach_sky_child(&mut parent, child.clone(), "socket", "absent", "", 1.).unwrap();
    attach_sky_child(&mut parent, child, "socket", "", "", 1.).unwrap();
    let points = |i: usize| [0, 1].map(|j| parent.meshes[i].mesh.vertices[j].position[0]);
    assert_eq!(points(1), [7., 6.]);
    assert_eq!(points(2), [5., 6.]);
}

#[test]
fn sky_child_failures_leave_the_parent_intact() {
    let mut parent = model(vec![mesh(1, false)]);
    parent
        .markers
        .push(sky_marker("socket", [5., 0., 0.], [0., 0., 0., 1.]));
    let mut child = model(vec![mesh(1, false), mesh(1, false)]);
    let original = parent.clone();
    let mut reject = |c: &RenderModel, socket: &str, plug: &str, var: &str, scale| {
        assert!(attach_sky_child(&mut parent, c.clone(), socket, plug, var, scale).is_err());
        assert_eq!(parent, original);
    };
    reject(&child, "socket", "", "", 1.); // two permutations
    child.regions[0].permutations.truncate(1);
    reject(&child, "missing", "", "", 1.);
    child.nodes[0].parent = 0;
    reject(&child, "socket", "missing", "", 1.);
    child.nodes[0].parent = -1;
    reject(&child, "socket", "", "unknown", 1.);
    reject(&child, "socket", "", "", f32::NAN);
    reject(&child, "socket", "", "", -1.);
    child.meshes[1].mesh.parts[0].triangles[0][1] = 3;
    reject(&child, "socket", "", "", 1.);
    child.meshes[1].mesh.parts[0].triangles[0][1] = 1;
    child.meshes[1].mesh.parts[0].material = -1;
    reject(&child, "socket", "", "", 1.);
    child.meshes[1].mesh.parts[0].material = 0;
    child.regions[0].permutations[0].count = i16::MAX;
    reject(&child, "socket", "", "", 1.);
    child.regions[0].permutations[0].count = 2;
    child
        .markers
        .push(sky_marker("peg", [0.; 3], [0., 0., 0., 1.]));
    child.nodes[0].parent = 0;
    reject(&child, "socket", "peg", "", 1.);
    child.nodes[0].parent = -1;
    child.markers[0].markers[0].scale = 2.;
    reject(&child, "socket", "peg", "", 1.);
    child.markers[0].markers[0].scale = 0.;
    child.markers.push(child.markers[0].clone());
    reject(&child, "socket", "peg", "", 1.);
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_workertown_portal_is_in_the_sky_ship_marker_frame() {
    let Some(path) = crate::tests::iso_path() else {
        return;
    };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "050_floodvoi",
    )
    .unwrap();
    let modes = set.main.tags_of_group(FourCc::new("mode").unwrap());
    let lookup = |name: &str| {
        modes
            .iter()
            .copied()
            .find(|&id| set.main.tag_name(id) == Some(name))
            .unwrap()
    };
    let sky_id = lookup(r"levels\solo\050_floodvoi\sky\sky_ship\sky_ship");
    let portal_id = lookup(r"objects\skies\portal\portal");
    let mut sky = read(&mut set, sky_id, "halo3\\").unwrap();
    let portal = read(&mut set, portal_id, "halo3\\").unwrap();
    let n = sky.meshes.len();
    let base = sky.materials.len();
    let regions = sky.regions.len();
    assert_eq!(portal.meshes.len(), 3);
    let core = portal.meshes[2].mesh.clone();
    assert_eq!(core.triangle_count(), 8);
    attach_sky_child(&mut sky, portal, "portal", "", "", 1.).unwrap();
    assert_eq!(sky.regions.len(), regions + 3);
    assert_eq!(sky.materials.len(), base + 3);
    let attached = &sky.meshes[n + 2].mesh;
    assert_eq!(attached.parts[0].material as usize, base + 1);
    assert!(
        sky.materials[base + 1]
            .key
            .path
            .ends_with(r"portal_core@none")
    );
    assert_eq!(attached.vertices.len(), core.vertices.len());
    for (a, b) in core.vertices.iter().zip(&attached.vertices) {
        let delta = sub(b.position, a.position);
        for (v, expected) in delta.into_iter().zip([990.0366, 2259.343, 3000.]) {
            assert!((v - expected).abs() < 0.01);
        }
        assert_eq!(b.texcoord, a.texcoord);
        assert!(b.position[2] > 1700.);
    }
    let (strips, _) = to_halo1_skinned(&sky, true).unwrap();
    assert_eq!(strips.regions.len(), regions + 3);
}
