//! The imported structure: the shader a material names, and the mesh a
//! package keeps. No disc.

use content_kit::stage::map::Base;
use map::{CacheType, FourCC};
use structure_import::{Mesh as SceneMesh, Options, Scene, Triangle, Up};
use tags::repo::TagKey;

use crate::build::{self, Mesh};

fn base(keys: &[(&[u8; 4], &str)]) -> Base {
    Base {
        map: "lockout".into(),
        cache_type: CacheType::Multiplayer,
        scenario: TagKey::new(FourCC(*b"scnr"), "scenarios\\lockout"),
        globals: TagKey::new(FourCC(*b"matg"), "globals\\globals"),
        keys: keys
            .iter()
            .map(|(g, p)| TagKey::new(FourCC(**g), (*p).to_owned()))
            .collect(),
        strings: Vec::new(),
        header: Vec::new(),
        low_detail: None,
        index_word_14: 0,
        datums: Default::default(),
    }
}

#[test]
fn a_material_finds_its_shader_by_path_or_by_unique_leaf() {
    let b = base(&[
        (b"shad", "levels\\shared\\shaders\\concrete"),
        (b"shad", "levels\\a\\shaders\\metal"),
        (b"shad", "levels\\b\\shaders\\metal"),
        (b"bitm", "levels\\shared\\bitmaps\\grass"),
        (b"shad", "levels\\shared\\shaders\\Grass"),
    ]);
    let concrete = TagKey::new(FourCC(*b"shad"), "levels\\shared\\shaders\\concrete".to_owned());
    // The whole path, in either slash and any case.
    assert_eq!(
        build::shader_of(&b, "levels\\shared\\shaders\\concrete"),
        Some(concrete.clone())
    );
    assert_eq!(
        build::shader_of(&b, "levels/shared/shaders/concrete"),
        Some(concrete.clone())
    );
    assert_eq!(build::shader_of(&b, "levels/shared/shaders/CONCRETE"), Some(concrete.clone()));
    // A leaf only one shader has.
    assert_eq!(build::shader_of(&b, "concrete"), Some(concrete));
    // A leaf two shaders have.
    assert_eq!(build::shader_of(&b, "metal"), None);
    // Another group's tag is not a shader; the shader of that leaf is.
    assert_eq!(
        build::shader_of(&b, "grass").map(|k| k.path),
        Some("levels\\shared\\shaders\\Grass".to_owned())
    );
    assert_eq!(build::shader_of(&b, "rock"), None);
}

/// A closed box of 12 triangles, `side` metres across, Y up.
fn room(side: f32) -> Scene {
    let h = side / 2.0;
    let positions: Vec<[f32; 3]> = (0..8)
        .map(|i| {
            let s = |bit: u32| if i >> bit & 1 == 1 { h } else { -h };
            [s(0), s(1), s(2)]
        })
        .collect();
    // Two triangles a side, wound to face inward.
    let quads: [[u32; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let triangles = quads
        .iter()
        .flat_map(|q| {
            [
                Triangle { vertices: [q[0], q[1], q[2]], material: None },
                Triangle { vertices: [q[0], q[2], q[3]], material: None },
            ]
        })
        .collect();
    Scene {
        up: Up::Y,
        metres: Some(1.0),
        materials: Vec::new(),
        meshes: vec![SceneMesh {
            name: "room".into(),
            object: None,
            positions,
            normals: Vec::new(),
            uvs: Vec::new(),
            triangles,
        }],
        notes: Vec::new(),
    }
}

#[test]
fn a_package_without_a_record_has_no_mesh() {
    let dir = std::env::temp_dir().join(format!("starter-map-mesh-none-{}", std::process::id()));
    assert_eq!(build::load_mesh(&dir, "yard").unwrap(), None);
}

#[test]
fn the_mesh_a_package_keeps_loads_back() {
    let dir = std::env::temp_dir().join(format!("starter-map-mesh-{}", std::process::id()));
    let sources = dir.join("sources").join("yard");
    std::fs::create_dir_all(&sources).unwrap();
    let scene = room(20.0);
    assert_eq!(scene.triangles(), 12);
    let options = Options { scale: None, up: Some(Up::Y), max_picture: 512, ..Options::default() };
    let doc = structure_import::doc::Document::new("room.glb", &options);
    std::fs::write(sources.join(structure_import::doc::MESH), structure_import::glb::write(&scene).unwrap()).unwrap();
    std::fs::write(sources.join(structure_import::doc::FILE), doc.to_yaml().unwrap()).unwrap();
    let loaded = build::load_mesh(&dir, "yard").unwrap().expect("a mesh");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(loaded.scene.triangles(), 12);
    assert_eq!(loaded.options, options);
    assert_eq!(loaded.origin, "room.glb");
    let _: Mesh = loaded;
}

/// A mesh to restructure with, read from no file.
fn mesh() -> Mesh {
    Mesh::new(room(20.0), Options { scale: None, up: Some(Up::Y), max_picture: 512, ..Options::default() }, "room.glb")
}

fn no_disc(stem: &str) -> Result<Vec<u8>, String> {
    Err(format!("no {stem}"))
}

#[test]
fn restructuring_needs_a_package_with_its_report() {
    let root = std::env::temp_dir().join(format!("starter-map-restructure-{}", std::process::id()));
    let maps = content::store::maps_dir(&root);
    // No package of the name.
    let missing = build::restructure(&root, "yard", &mesh(), &no_disc);
    assert!(matches!(missing, Err(crate::Error::Package(_))), "{:?}", missing.err());

    // A derived package with no report.json.
    let bytes = b"a map".to_vec();
    let text = format!(
        "[package]\nformat = 1\nname = \"Yard\"\n[base]\nmap = \"yard\"\nderived = true\n\
         [[patch]]\nfile = \"yard.map\"\nsha256 = \"{}\"\n",
        tags::repo::hex(&tags::repo::sha256(&bytes))
    );
    let manifest = content::Manifest::from_toml(&text).unwrap();
    content::store::write_package(&maps, "yard", &manifest, &[("yard.map", bytes.as_slice())], false).unwrap();
    let unreported = build::restructure(&root, "yard", &mesh(), &no_disc);
    std::fs::remove_dir_all(&root).unwrap();
    match unreported {
        Err(crate::Error::Package(why)) => assert!(why.contains("report.json"), "{why}"),
        other => panic!("{:?}", other.err()),
    }
}

/// `room` as a GLB file no writer of ours makes: an extra chunk of an
/// unknown kind follows, which a reader skips.
fn room_file() -> Vec<u8> {
    let mut file = structure_import::glb::write(&room(20.0)).unwrap();
    file.extend(4u32.to_le_bytes());
    file.extend(0x5459_5845u32.to_le_bytes());
    file.extend(*b"kept");
    file
}

#[test]
fn a_glb_import_keeps_the_file_bytes_and_reads_back_equal() {
    let dir = std::env::temp_dir().join(format!("starter-map-mesh-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = room_file();
    std::fs::write(dir.join("room.glb"), &file).unwrap();
    let options = Options { scale: None, up: Some(Up::Y), max_picture: 512, ..Options::default() };
    let mesh = Mesh::read(&dir.join("room.glb"), options.clone()).unwrap();
    assert_eq!(mesh.kept.as_deref(), Some(file.as_slice()));
    assert_eq!(&*mesh.source().unwrap(), file.as_slice());
    assert_eq!(&*mesh.settled().unwrap().kept.unwrap(), file.as_slice());

    // The package keeps the same bytes, and they load back to the same scene.
    let sources = dir.join("sources").join("yard");
    std::fs::create_dir_all(&sources).unwrap();
    build::keep_mesh(&sources, &mesh, &mesh.source().unwrap(), &|e: std::io::Error| crate::Error::Package(e.to_string())).unwrap();
    let on_disc = std::fs::read(sources.join(structure_import::doc::MESH)).unwrap();
    let loaded = build::load_mesh(&dir, "yard").unwrap().expect("a mesh");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(on_disc, file);
    assert_eq!(loaded.scene, mesh.scene);
    assert_eq!(loaded.kept.as_deref(), Some(file.as_slice()));
    assert_eq!(loaded.options, options);
}

#[test]
fn a_mesh_taken_from_the_disc_stays_marked() {
    use content::disc_mark;
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("room.glb");
    let glb = structure_import::glb::write(&room(20.0)).unwrap();
    std::fs::write(&at, &glb).unwrap();
    let own = Mesh::read(&at, Options::default()).unwrap();
    assert!(!own.of_the_disc && !disc_mark::holds(&own.source().unwrap()));

    std::fs::write(&at, disc_mark::seal_glb(&glb).unwrap()).unwrap();
    let taken = Mesh::read(&at, Options::default()).unwrap();
    assert_eq!(taken.scene, own.scene, "the mark is no part of the mesh");
    assert!(taken.of_the_disc && disc_mark::holds(&taken.source().unwrap()));
    // Written again it has it still, as one that reads files beside it is.
    let again = Mesh { kept: None, ..taken.clone() }.source().unwrap();
    assert!(disc_mark::holds(&again));

    // An .obj says it in its first line.
    let obj = dir.path().join("room.obj");
    std::fs::write(&obj, disc_mark::seal_obj(b"v 0 0 0\nv 9 0 0\nv 0 9 0\nf 1 2 3\n")).unwrap();
    let from_obj = Mesh::read(&obj, Options::default()).unwrap();
    assert!(from_obj.of_the_disc && disc_mark::holds(&from_obj.source().unwrap()));

    // The package's own copy says it too, for the next build.
    let sources = dir.path().join("sources").join("yard");
    std::fs::create_dir_all(&sources).unwrap();
    let io = |e: std::io::Error| crate::Error::Package(e.to_string());
    build::keep_mesh(&sources, &taken, &taken.source().unwrap(), &io).unwrap();
    assert!(build::load_mesh(dir.path(), "yard").unwrap().unwrap().of_the_disc);
}

#[test]
fn a_scene_made_in_code_is_written_once_when_settled() {
    let made = mesh();
    assert_eq!(made.kept, None);
    let settled = made.settled().unwrap();
    let glb = structure_import::glb::write(&made.scene).unwrap();
    assert_eq!(settled.kept.as_deref(), Some(glb.as_slice()));
    let back = structure_import::gltf::read(&glb, None).unwrap();
    assert_eq!(back.triangles(), made.scene.triangles());
}
