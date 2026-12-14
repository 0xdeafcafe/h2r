use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A new empty folder under the temp dir.
fn temp_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "structure-import-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const OBJ: &str = "\
# a quad, then a triangle
mtllib scene.mtl
o floor
usemtl wall
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
vt 0 0
vt 1 0
vt 1 1
vt 0 1
vn 0 0 1
f 1/1/1 2/2/1 3/3/1 4/4/1
o roof
usemtl bare
f -4 -3 -2
";

#[test]
fn reads_quads_negative_indices_and_an_mtl() {
    let dir = temp_dir("obj");
    let pic = Picture {
        name: "tex".to_owned(),
        width: 2,
        height: 2,
        rgba: vec![255; 16],
    };
    std::fs::write(dir.join("tex.png"), picture::encode_png(&pic).unwrap()).unwrap();
    std::fs::write(
        dir.join("scene.mtl"),
        "newmtl wall\nKd 1 0 0.5\nd 0.5\nmap_Kd tex.png\nnewmtl other\nKd 0 0 0\n",
    )
    .unwrap();
    let scene = read(OBJ.as_bytes(), Some(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!((scene.up, scene.metres), (Up::Y, None));
    assert_eq!(scene.meshes.len(), 2);
    let floor = &scene.meshes[0];
    assert_eq!(floor.name, "floor");
    assert_eq!(floor.positions.len(), 4);
    assert_eq!(floor.triangles.len(), 2);
    assert_eq!(floor.triangles[0].vertices, [0, 1, 2]);
    assert_eq!(floor.triangles[1].vertices, [0, 2, 3]);
    assert_eq!(floor.uvs[0], [0.0, 1.0]);
    assert_eq!(floor.uvs[3], [0.0, 0.0]);
    assert_eq!(floor.normals, vec![[0.0, 0.0, 1.0]; 4]);

    let roof = &scene.meshes[1];
    assert_eq!(roof.name, "roof");
    assert_eq!(roof.positions, vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]);
    assert!(roof.uvs.is_empty() && roof.normals.is_empty());

    let names: Vec<&str> = scene.materials.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["wall", "other", "bare"]);
    assert_eq!(scene.materials[0].colour, [1.0, 0.0, 0.5, 0.5]);
    assert_eq!(scene.materials[0].picture.as_ref().unwrap().name, "tex");
    assert_eq!(floor.triangles[0].material, Some(0));
    assert_eq!(roof.triangles[0].material, Some(2));
    assert!(scene.notes.is_empty(), "{:?}", scene.notes);
}

#[test]
fn a_missing_mtl_is_a_note() {
    let dir = temp_dir("obj-missing");
    let scene = read(OBJ.as_bytes(), Some(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(scene.meshes.len(), 2);
    assert!(scene.notes.iter().any(|n| n.contains("scene.mtl")));
    assert_eq!(scene.materials.len(), 2);
}

#[test]
fn deduplicates_vertices_by_their_triple() {
    let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nf 1 2 3\nf 3 2 4\n";
    let scene = read(obj.as_bytes(), None).unwrap();
    assert_eq!(scene.meshes[0].positions.len(), 4);
    assert_eq!(scene.triangles(), 2);
}

#[test]
fn an_index_past_the_data_is_an_error() {
    assert!(read(b"v 0 0 0\nf 1 2 3\n", None).is_err());
}
