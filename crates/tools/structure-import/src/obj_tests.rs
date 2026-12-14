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

#[test]
fn lines_points_and_curves_are_one_note() {
    let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nl 1 2\np 3\ncstype bspline\ndeg 3\ncurv 0 1 1 2 3\nparm u 0 1\nend\nf 1 2 3\n";
    let scene = read(obj.as_bytes(), None).unwrap();
    assert_eq!(scene.triangles(), 1);
    assert_eq!(scene.notes, ["7 line, point or curve statements left out"]);
}

#[test]
fn a_file_of_nothing_but_curves_is_refused() {
    let err = read(b"v 0 0 0\nv 1 0 0\nl 1 2\n", None).unwrap_err();
    assert!(matches!(err, Error::NoTriangles { left_out: 1, .. }), "{err:?}");
    assert_eq!(
        err.to_string(),
        "the file holds no triangles: 1 statements were left out (curves, points or empties)"
    );
}

#[test]
fn a_face_of_fewer_than_three_corners_is_counted() {
    let scene = read(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2\nf 1\nf 1 2 3\n", None).unwrap();
    assert_eq!(scene.triangles(), 1);
    assert_eq!(scene.notes, ["2 faces with fewer than 3 corners left out"]);
}

#[test]
fn a_concave_face_is_triangulated_without_overlap() {
    // An L whose first corner is the one a fan from it would fold over.
    let obj = "v 2 1 0\nv 1 1 0\nv 1 2 0\nv 0 2 0\nv 0 0 0\nv 2 0 0\nf 1 2 3 4 5 6\n";
    let scene = read(obj.as_bytes(), None).unwrap();
    let mesh = &scene.meshes[0];
    assert_eq!(mesh.triangles.len(), 4);
    let area = |t: &Triangle| {
        let [a, b, c] = t.vertices.map(|v| mesh.positions[v as usize]);
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
    };
    assert!(mesh.triangles.iter().all(|t| area(t) > 0.0));
    let total: f32 = mesh.triangles.iter().map(area).sum();
    assert!((total - 3.0).abs() < 1e-5, "{total}");
}

#[test]
fn odd_indices_and_numbers_are_errors_not_panics() {
    assert!(read(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf -4 -3 -2\n", None).is_err());
    assert!(read(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 0 1 2\n", None).is_err());
    assert!(read(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1/9 2 3\n", None).is_err());
    assert!(read(b"v NaN 0 0\n", None).is_err());
    assert!(read(b"v 1 2\n", None).is_err());
    assert!(read(b"f 99999999999999999999 1 2\n", None).is_err());
}
