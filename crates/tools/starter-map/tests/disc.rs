//! A mesh file becomes a map package, comes back out, and goes in again
//! over the same package, on the owner's disc. Opt-in: `H2_DISC` names the
//! ISO. The package is written to a temporary directory, deleted
//! afterwards. `H2_STRUCTURE_OUT` names a folder that keeps the run's log
//! and the GLB files (the room, the level exported, the level exported
//! after the second import); keep it outside the repository.
//!
//! ```sh
//! H2_DISC=disc/halo2.iso cargo xtask test -p starter-map --disc -E 'test(a_mesh_becomes_a_map_and_comes_back)'
//! ```

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

/// A line of the run's story: on stderr, and in `log.txt` of
/// `H2_STRUCTURE_OUT`.
macro_rules! say {
    ($($t:tt)*) => {
        say(format!($($t)*))
    };
}

fn say(line: String) {
    use std::io::Write;
    eprintln!("{line}");
    if let Some(dir) = std::env::var_os("H2_STRUCTURE_OUT")
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::path::Path::new(&dir).join("log.txt"))
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Keeps `bytes` as `name` in `H2_STRUCTURE_OUT`, when that is set.
/// One line of where the time went: `level timing: total 1.23 s: read 0.01, ...`.
fn timing_line(what: &str, rows: &[content_kit::stage::timing::Timing]) -> String {
    let total = rows.iter().find(|r| r.stage == "total").map_or(0.0, |r| r.seconds);
    let parts: Vec<String> = rows
        .iter()
        .filter(|r| r.stage != "total")
        .map(|r| format!("{} {:.2}", r.stage, r.seconds))
        .collect();
    format!("{what} timing: total {total:.2} s: {}", parts.join(", "))
}

fn keep(name: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("H2_STRUCTURE_OUT") {
        let _ = std::fs::write(std::path::Path::new(&dir).join(name), bytes);
    }
}

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use starter_map::{
    Census, Kind, Mesh, Request, Template, build_with, load_mesh, load_placed, package_map, place_structures, place_structures_if, restructure,
    write, write_again,
};
use structure_import::Mesh as SceneMesh;
use structure_import::level::ExportOptions;
use structure_import::{Material, Options, Picture, Scene, Triangle, Up, glb, gltf, level};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Every map on the disc: (stem, offset, size).
fn disc_maps() -> Res<Vec<(String, u64, u64)>> {
    let disc = std::env::var_os("H2_DISC").ok_or("set H2_DISC")?;
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc)?))?;
    let mut out = Vec::new();
    for e in iso.entries()? {
        let file = e.path.rsplit(['/', '\\']).next().unwrap_or("");
        if let Some(stem) = file.strip_suffix(".map")
            && !e.is_dir
        {
            let base = iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
            out.push((stem.to_owned(), base, u64::from(e.size)));
        }
    }
    Ok(out)
}

/// The bytes of the disc map `stem`: its region of the ISO.
fn read_map(maps: &[(String, u64, u64)], stem: &str) -> Result<Vec<u8>, String> {
    let (_, base, size) = maps
        .iter()
        .find(|(s, _, _)| s == stem)
        .ok_or_else(|| format!("no {stem}.map on the disc"))?;
    let disc = std::env::var_os("H2_DISC").ok_or("set H2_DISC")?;
    let mut f = File::open(disc).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(*base)).map_err(|e| e.to_string())?;
    let mut bytes = vec![0u8; *size as usize];
    f.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// One quad `p` (in order round its edge) with its own four vertices,
/// wound so it faces `normal`, and the texture rectangle `uv`
/// (u0, v0, u1, v1) over it.
fn quad(m: &mut SceneMesh, p: [[f32; 3]; 4], normal: [f32; 3], uv: [f32; 4], material: u32) {
    let first = m.positions.len() as u32;
    let coords = [[uv[0], uv[1]], [uv[2], uv[1]], [uv[2], uv[3]], [uv[0], uv[3]]];
    for (pos, c) in p.iter().zip(coords) {
        m.positions.push(*pos);
        m.normals.push(normal);
        m.uvs.push(c);
    }
    let face = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let order: [[u32; 3]; 2] = if dot(face, normal) >= 0.0 {
        [[0, 1, 2], [0, 2, 3]]
    } else {
        [[0, 2, 1], [0, 3, 2]]
    };
    for t in order {
        m.triangles.push(Triangle {
            vertices: [first + t[0], first + t[1], first + t[2]],
            material: Some(material),
        });
    }
}

/// A rectangle `origin + s * i + t * j` over `i, j` in `0..1`, split into
/// `n` by `n` quads, each facing `normal`.
fn grid(
    m: &mut SceneMesh,
    origin: [f32; 3],
    s: [f32; 3],
    t: [f32; 3],
    n: u32,
    normal: [f32; 3],
    material: u32,
) {
    let at = |i: f32, j: f32| {
        [
            origin[0] + s[0] * i + t[0] * j,
            origin[1] + s[1] * i + t[1] * j,
            origin[2] + s[2] * i + t[2] * j,
        ]
    };
    let step = 1.0 / n as f32;
    for i in 0..n {
        for j in 0..n {
            let (i0, j0) = (i as f32 * step, j as f32 * step);
            let (i1, j1) = (i0 + step, j0 + step);
            let p = [at(i0, j0), at(i1, j0), at(i1, j1), at(i0, j1)];
            quad(m, p, normal, [i0, j0, i1, j1], material);
        }
    }
}

fn checker() -> Picture {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let on = (x / 8 + y / 8) % 2 == 0;
            rgba.extend_from_slice(if on { &[200, 200, 200, 255] } else { &[60, 90, 140, 255] });
        }
    }
    Picture { name: "floor".into(), width: 64, height: 64, rgba }
}

fn plain() -> Picture {
    let rgba = [150, 130, 110, 255].repeat(100 * 60);
    Picture { name: "wall".into(), width: 100, height: 60, rgba }
}

fn material(name: &str, picture: Option<Picture>) -> Material {
    Material { name: name.into(), colour: [1.0; 4], picture, two_sided: false, cut_out: false }
}

fn empty_mesh(name: &str) -> SceneMesh {
    SceneMesh {
        name: name.into(),
        object: None,
        positions: vec![],
        normals: vec![],
        uvs: vec![],
        triangles: vec![],
    }
}

/// A room 30 m by 30 m by 8 m seen from inside (Y up, metres) and a 4 m
/// cube on its floor.
fn room() -> Scene {
    let (floor, wall, metal) = (0, 1, 2);
    let (w, h) = (30.0, 8.0);
    let (lo, hi) = (-w / 2.0, w / 2.0);
    let mut room = empty_mesh("room");
    // Inward-facing: floor up, ceiling down, each wall towards the middle.
    grid(&mut room, [lo, 0.0, lo], [w, 0.0, 0.0], [0.0, 0.0, w], 4, [0.0, 1.0, 0.0], floor);
    quad(
        &mut room,
        [[lo, h, lo], [hi, h, lo], [hi, h, hi], [lo, h, hi]],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0, 1.0],
        wall,
    );
    grid(&mut room, [lo, 0.0, lo], [w, 0.0, 0.0], [0.0, h, 0.0], 4, [0.0, 0.0, 1.0], wall);
    grid(&mut room, [lo, 0.0, hi], [w, 0.0, 0.0], [0.0, h, 0.0], 4, [0.0, 0.0, -1.0], wall);
    grid(&mut room, [lo, 0.0, lo], [0.0, 0.0, w], [0.0, h, 0.0], 4, [1.0, 0.0, 0.0], wall);
    grid(&mut room, [hi, 0.0, lo], [0.0, 0.0, w], [0.0, h, 0.0], 4, [-1.0, 0.0, 0.0], wall);

    // The cube, outward-facing, standing on the floor.
    let mut cube = empty_mesh("crate");
    let (a, b) = (-2.0, 2.0);
    let faces = [
        ([[a, 0.0, a], [b, 0.0, a], [b, 4.0, a], [a, 4.0, a]], [0.0, 0.0, -1.0]),
        ([[a, 0.0, b], [b, 0.0, b], [b, 4.0, b], [a, 4.0, b]], [0.0, 0.0, 1.0]),
        ([[a, 0.0, a], [a, 0.0, b], [a, 4.0, b], [a, 4.0, a]], [-1.0, 0.0, 0.0]),
        ([[b, 0.0, a], [b, 0.0, b], [b, 4.0, b], [b, 4.0, a]], [1.0, 0.0, 0.0]),
        ([[a, 4.0, a], [b, 4.0, a], [b, 4.0, b], [a, 4.0, b]], [0.0, 1.0, 0.0]),
        ([[a, 0.0, a], [b, 0.0, a], [b, 0.0, b], [a, 0.0, b]], [0.0, -1.0, 0.0]),
    ];
    for (p, n) in faces {
        quad(&mut cube, p, n, [0.0, 0.0, 1.0, 1.0], metal);
    }
    Scene {
        up: Up::Y,
        metres: Some(1.0),
        materials: vec![
            material("floor", Some(checker())),
            material("wall", Some(plain())),
            material("crate_metal", None),
        ],
        meshes: vec![room, cube],
        notes: vec![],
    }
}

/// A mesh built in code becomes a map on the disc's base and a package,
/// the map's structure reads back as a scene, and that scene is a GLB.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_mesh_becomes_a_map_and_comes_back() -> Res<()> {
    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);

    // 1. The scene.
    let scene = room();
    scene.check()?;
    say!("scene: {} triangles, {} materials", scene.triangles(), scene.materials.len());
    assert!(scene.triangles() >= 150, "a few hundred triangles");
    let mesh = Mesh::new(scene, Options::default(), "import-room.glb");
    keep("room.glb", &glb::write(&mesh.scene)?);

    // 2. The build.
    let built = build_with(
        &Template::named("empty")?,
        &Request::new("Import Room", Kind::Multiplayer)?,
        &disc,
        Some(&mesh),
    )?;
    let imported = built.report.imported.clone().ok_or("the report has no imported structure")?;
    let rows = built.report.timings.clone();
    say!("{}", timing_line("level", &rows));
    say!("imported: {}", serde_json::to_string_pretty(&imported)?);
    assert_eq!(imported.problems.len(), 1, "problems: {:?}", imported.problems);
    assert!(imported.problems[0].contains("crate_metal"), "{}", imported.problems[0]);
    assert!(imported.collision_surfaces > 0);
    assert!(imported.drawn_vertices <= 65_535, "{} drawn vertices", imported.drawn_vertices);
    let kinds: Vec<&str> = imported.materials.iter().map(|m| m.kind.as_str()).collect();
    assert_eq!(kinds, ["picture", "picture", "dev"], "{:?}", imported.materials);

    // 3. The package.
    let data = tempfile::tempdir()?;
    let written = write(&built, data.path(), false)?;
    let sources = written.dir.join("sources").join(&written.name);
    say!("package: {}", written.dir.display());
    assert!(sources.join("structure.glb").is_file());
    assert!(sources.join("structure.yaml").is_file());
    let kept = load_mesh(&written.dir, &written.name)?.ok_or("the package keeps no mesh")?;
    say!("kept mesh: {} triangles", kept.scene.triangles());
    assert_eq!(kept.scene.triangles(), mesh.scene.triangles());

    // 4. The map's structure back out, as Studio's `structure.export` reads
    // it. The built session holds the bytes the package derives from.
    let source = built.session.source().cloned().ok_or("the built map is not open")?;
    let mut map = source.open()?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)?;
    let mut files = scenario_edit::scene::resource_files(&source);
    let out = level::export(&mut map, &mut raw, &mut files, 0, &ExportOptions::default())?;
    let back = &out.scene;
    say!(
        "exported: {} triangles ({} drawn of the import's {}, {} collision, {} portals), {} materials, bsp {}, notes {:?}",
        back.triangles(),
        out.drawn_triangles,
        imported.drawn_triangles,
        out.collision_triangles,
        out.portals,
        back.materials.len(),
        out.bsp,
        out.notes
    );
    // No material is two-sided, so every drawn triangle comes back once.
    assert_eq!(out.drawn_triangles, imported.drawn_triangles);
    let sizes: Vec<(u32, u32)> = back
        .materials
        .iter()
        .filter_map(|m| m.picture.as_ref().map(|p| (p.width, p.height)))
        .collect();
    say!("pictures: {sizes:?}");
    assert!(sizes.len() >= 2, "{} pictures", sizes.len());
    assert!(sizes.iter().all(|(w, h)| w.is_power_of_two() && h.is_power_of_two()));

    let glb = glb::write(back)?;
    keep("exported.glb", &glb);
    let again = gltf::read(&glb, None)?;
    say!("glb: {} bytes, {} triangles", glb.len(), again.triangles());
    assert_eq!(again.triangles(), back.triangles());

    // 5. The exported scene goes back in as the package's structure, as a
    // level edited in Blender does, and the scenario's placements stay.
    let before = Census::read(built.session.scenario().ok_or("the built map has no scenario")?)?;
    say!(
        "before: {} spawns, {} flags, {} items",
        before.spawns.len(),
        before.flags.len(),
        before.items.len()
    );
    let edited = Mesh::new(again, Options::default(), "import-room-back.glb");
    let rewritten = restructure(data.path(), &written.name, &edited, &disc)?;
    assert_eq!(rewritten.dir, written.dir);
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(rewritten.dir.join("report.json"))?)?;
    say!("restructured: {}", serde_json::to_string_pretty(&report["imported"])?);
    // The last import's shaders go with the old structure: none is matched.
    let kinds: Vec<&str> = report["imported"]["materials"]
        .as_array()
        .ok_or("the report has no imported materials")?
        .iter()
        .filter_map(|m| m["kind"].as_str())
        .collect();
    assert!(!kinds.contains(&"shader"), "{kinds:?}");
    assert!(kinds.iter().filter(|k| **k == "picture").count() >= 2, "{kinds:?}");

    let bytes = package_map(data.path(), &written.name)?;
    let source = scenario_edit::MapSource {
        path: format!("{}.map", written.name).into(),
        region: None,
        store: None,
        bytes: Some(std::sync::Arc::from(bytes)),
        shared: None,
    };
    let mut s = scenario_edit::Session::new();
    s.build_scenes = false;
    s.open_derived(source.clone(), &written.name, None, "")?;
    let after = Census::read(s.scenario().ok_or("the rebuilt map has no scenario")?)?;
    assert_eq!(after, before, "the placements stay");

    let mut map = source.open()?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)?;
    let mut files = scenario_edit::scene::resource_files(&source);
    let twice = level::export(&mut map, &mut raw, &mut files, 0, &ExportOptions::default())?;
    keep("exported-again.glb", &glb::write(&twice.scene)?);
    say!(
        "exported again: {} triangles ({} drawn, {} collision, {} portals), {} materials, notes {:?}",
        twice.scene.triangles(),
        twice.drawn_triangles,
        twice.collision_triangles,
        twice.portals,
        twice.scene.materials.len(),
        twice.notes
    );
    assert_eq!(twice.drawn_triangles, out.drawn_triangles);
    Ok(())
}

/// A mesh with the disc's mark marks the map built with it, new or in place of
/// a structure, and every build after; a mesh of the player's own does not.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_mesh_taken_from_the_disc_marks_its_map() -> Res<()> {
    use content::disc_mark;

    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);
    let data = tempfile::tempdir()?;
    let at = data.path().join("room.glb");
    let glb = glb::write(&room())?;
    std::fs::write(&at, &glb)?;
    let own = Mesh::read(&at, Options::default())?;
    std::fs::write(&at, disc_mark::seal_glb(&glb).ok_or("not a glb")?)?;
    let taken = Mesh::read(&at, Options::default())?;

    let request = Request::new("Taken", Kind::Multiplayer)?;
    let built = build_with(&Template::named("empty")?, &request, &disc, Some(&taken))?;
    let written = write(&built, data.path(), false)?;
    let marked = || -> Res<bool> { Ok(disc_mark::holds(&package_map(data.path(), &written.name)?)) };
    assert!(marked()?, "a new map");
    restructure(data.path(), &written.name, &own, &disc)?;
    assert!(!marked()?, "nothing of the disc's geometry is in it any more");
    restructure(data.path(), &written.name, &taken, &disc)?;
    assert!(marked()?, "in place of its structure");
    starter_map::build_again(data.path(), &written.name, &disc)?;
    assert!(marked()?, "built again from what the package keeps");
    Ok(())
}

/// A structure of a pack, made up here, stands in a map of brushes: the map
/// is marked, keeps its scenario and says which and where; taken away, the
/// map is as it was and unmarked.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_structure_stands_in_a_map_and_leaves_it() -> Res<()> {
    use content::disc_mark;
    use structure_pack::pack::{FOLDER, INDEX, file_of};
    use structure_pack::{Index, Packed, Placements, Stand};

    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);
    let data = tempfile::tempdir()?;
    let request = Request::new("Placed", Kind::Multiplayer)?;
    let built = build_with(&Template::named("courtyard")?, &request, &disc, None)?;
    let written = write(&built, data.path(), false)?;
    let plain = package_map(data.path(), &written.name)?;
    let census = |bytes: Vec<u8>| -> Res<Census> {
        let source = scenario_edit::MapSource {
            path: "placed.map".into(),
            region: None,
            store: None,
            bytes: Some(std::sync::Arc::from(bytes)),
            shared: None,
        };
        let mut s = scenario_edit::Session::new();
        s.build_scenes = false;
        s.open_derived(source, "placed", None, "")?;
        Ok(Census::read(s.scenario().ok_or("no scenario")?)?)
    };
    let before = census(plain.clone())?;
    assert!(!disc_mark::holds(&plain));

    // A pack of one box, two units across and three high.
    let mut packed = Packed::decode(&invented_box()?)?;
    packed.summary.recipe.key = "box".into();
    let mut index = Index::default();
    index.renew(vec![packed.row()]);
    let dir = data.path().join(FOLDER);
    std::fs::create_dir_all(dir.join("structures"))?;
    std::fs::write(dir.join(INDEX), disc_mark::seal(&index.encode()))?;
    std::fs::write(dir.join(file_of("box")), disc_mark::seal(&packed.encode()))?;

    let mut placed = Placements::default();
    let id = placed.add(&packed.summary.recipe, Stand { at: [0.0, 0.0, 0.02], turn: 30.0 });
    place_structures(data.path(), &written.name, &placed, &disc)?;
    let with = package_map(data.path(), &written.name)?;
    assert!(disc_mark::holds(&with), "the built map is marked");
    assert!(disc_mark::holds(&std::fs::read(written.dir.join("placed.map"))?));
    assert_eq!(census(with)?, before);
    assert_eq!(load_placed(&written.dir, &written.name)?, placed);
    let report: serde_json::Value = serde_json::from_slice(&std::fs::read(written.dir.join("report.json"))?)?;
    say!("placed: {}", serde_json::to_string_pretty(&report["imported"])?);
    assert_eq!(report["placed_structures"]["triangles"], 12);

    // The same map built again keeps them, another in its place does not.
    write_again(&built, data.path(), &disc)?;
    assert_eq!(load_placed(&written.dir, &written.name)?, placed);
    assert!(disc_mark::holds(&package_map(data.path(), &written.name)?));

    let again = placed.clone();
    placed.remove(id);
    // Told not to, a build leaves the package as it was.
    let was = package_map(data.path(), &written.name)?;
    let stopped = place_structures_if(data.path(), &written.name, &placed, &disc, &|| false);
    assert!(matches!(stopped, Err(starter_map::Error::Stopped)));
    assert_eq!(package_map(data.path(), &written.name)?, was);
    assert_eq!(load_placed(&written.dir, &written.name)?, again);
    place_structures(data.path(), &written.name, &placed, &disc)?;
    let without = package_map(data.path(), &written.name)?;
    assert!(!disc_mark::holds(&without), "nothing of the disc is in it any more");
    assert_eq!(census(without)?, before);
    assert!(load_placed(&written.dir, &written.name)?.placed.is_empty());

    place_structures(data.path(), &written.name, &again, &disc)?;
    write(&built, data.path(), true)?;
    assert!(!disc_mark::holds(&package_map(data.path(), &written.name)?));
    assert!(load_placed(&written.dir, &written.name)?.placed.is_empty());
    Ok(())
}

/// A box as a file of the pack, cut from an invented level.
fn invented_box() -> Res<Vec<u8>> {
    use building_kit::{Corner, Face, Library, Material, Part, Settings, Structure, Style};
    use structure_pack::{Level, Packed, Proposal, Solid, Words, take};

    let faces: [([[f32; 3]; 4], [f32; 3]); 6] = [
        ([[0., 0., 0.], [2., 0., 0.], [2., 0., 3.], [0., 0., 3.]], [0., -1., 0.]),
        ([[2., 2., 0.], [0., 2., 0.], [0., 2., 3.], [2., 2., 3.]], [0., 1., 0.]),
        ([[0., 2., 0.], [0., 0., 0.], [0., 0., 3.], [0., 2., 3.]], [-1., 0., 0.]),
        ([[2., 0., 0.], [2., 2., 0.], [2., 2., 3.], [2., 0., 3.]], [1., 0., 0.]),
        ([[0., 0., 3.], [2., 0., 3.], [2., 2., 3.], [0., 2., 3.]], [0., 0., 1.]),
        ([[0., 2., 0.], [2., 2., 0.], [2., 0., 0.], [0., 0., 0.]], [0., 0., -1.]),
    ];
    let mut level = Level {
        structure: Structure {
            level: "invented".into(),
            materials: vec![Material::new("stone_wall", false)],
            ..Structure::default()
        },
        ..Level::default()
    };
    level.collision.materials = vec!["stone_wall".into()];
    for (p, normal) in faces {
        for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
            let corners = t.map(|position| Corner { position, normal, uv: [position[0] + position[1], position[2]] });
            level.structure.faces.push(Face { corners, material: 0, part: Part::Room(0) });
        }
        level.collision.solids.push(Solid { ring: p.to_vec(), material: Some(0), flags: 0, placement: None });
    }
    let recipes = "format = 1\n\n[[level]]\nname = \"invented\"\ntitle = \"Invented\"\nstyle = \"human\"\n\n\
        [[structure]]\nkey = \"box\"\nname = \"Box\"\nlevel = \"invented\"\nstyle = \"human\"\nkind = \"tower\"\n\
        state = \"named\"\nground = 0\nfront = 0\n\
        cut = [{ prism = [[-1, -1], [3, -1], [3, 3], [-1, 3]], from = -1, to = 4 }]\n";
    let recipes = structure_pack::Recipes::parse(recipes)?;
    let (recipe, words) = (recipes.structures[0].clone(), Words::default());
    let style = Style::new("invented", "Invented", &["invented"], &[]);
    let library = Library::read(&style, &[], &Settings::default())?;
    let taken = take(&level, &recipe, &words);
    let mut proposal = Proposal::new(recipe, taken);
    proposal.close(&level, &words, &library);
    Ok(Packed::new(&level, &proposal, "Invented", &|_| None).encode())
}

/// A level of the disc goes out as a GLB and comes back as a new map's
/// structure: a level sent to Blender and returned as it left.
/// `H2_STRUCTURE_LEVEL` names the map's file stem (default: the base map of
/// the `empty` template).
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_disc_level_goes_out_and_comes_back() -> Res<()> {
    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);
    let template = Template::named("empty")?;
    let level = std::env::var("H2_STRUCTURE_LEVEL")
        .unwrap_or_else(|_| template.common(Kind::Multiplayer).base.to_owned());
    let (_, base, size) = maps
        .iter()
        .find(|(s, _, _)| *s == level)
        .ok_or_else(|| format!("no {level}.map on the disc"))?;
    let iso = std::path::PathBuf::from(std::env::var_os("H2_DISC").ok_or("set H2_DISC")?);

    // 1. Out: the level's first structure as a scene and a GLB.
    let mut source = scenario_edit::MapSource::region(iso.clone(), Some((*base, *size)));
    source.shared = Some(iso);
    let mut map = source.open()?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)?;
    let mut files = scenario_edit::scene::resource_files(&source);
    let exporting = std::time::Instant::now();
    let out = level::export(&mut map, &mut raw, &mut files, 0, &ExportOptions::default())?;
    let exported = exporting.elapsed().as_secs_f32();
    say!("level export timing: total {exported:.2} s");
    let pictured = out.scene.materials.iter().filter(|m| m.picture.is_some()).count();
    say!(
        "level out: {} meshes, {} triangles ({} drawn, {} collision, {} portals), {} materials ({} with a picture), {} notes",
        out.scene.meshes.len(),
        out.scene.triangles(),
        out.drawn_triangles,
        out.collision_triangles,
        out.portals,
        out.scene.materials.len(),
        pictured,
        out.notes.len()
    );
    let ids = scenario_edit::geometry::scenario_bsps(&mut map)?;
    let id = *ids.first().ok_or("the level has no structure")?;
    let address = map.tag(id)?.location.ok_or("the structure has no payload")?.address;
    let surfaces = scenario_edit::collision_view::structure_collision(&map.read_tag_bytes(id)?, address)?
        .map_or(0, |b| b.surfaces.len());
    // The level's own clusters (the `sbsp +0x9c` block).
    let own_clusters = read_graph(&source)?.lists.len();
    say!(
        "level collision: {surfaces} surfaces of its own, {} of placed instances; {} portals, {own_clusters} clusters",
        out.instance_collision_surfaces,
        out.portals
    );
    for n in &out.notes {
        say!("  note: {n}");
    }
    assert!(out.scene.triangles() > 1000, "{} triangles", out.scene.triangles());
    assert!(pictured * 2 >= out.scene.materials.len(), "{pictured} pictures");
    let glb = glb::write(&out.scene)?;
    keep("level.glb", &glb);
    let reading = std::time::Instant::now();
    let scene = gltf::read(&glb, None)?;
    let read = reading.elapsed().as_secs_f32();
    say!("level glb: {} bytes, {} triangles", glb.len(), scene.triangles());
    assert_eq!(scene.triangles(), out.scene.triangles());

    // 2. Back in: a new map over the same base, so each material finds the
    // shader it was named for.
    let mesh = Mesh::new(scene, Options::default(), "level.glb");
    let built = build_with(
        &template,
        &Request::new("Level Back", Kind::Multiplayer)?,
        &disc,
        Some(&mesh),
    )?;
    let imported = built.report.imported.clone().ok_or("the report has no imported structure")?;
    let mut rows = built.report.timings.clone();
    content_kit::stage::timing::with_read(&mut rows, read);
    say!("{}", timing_line("level", &rows));
    let count = |kind: &str| imported.materials.iter().filter(|m| m.kind == kind).count();
    say!(
        "level in: {} drawn triangles, {} drawn vertices, {} collision surfaces; materials: {} shader, {} picture, {} dev, {} special",
        imported.drawn_triangles,
        imported.drawn_vertices,
        imported.collision_surfaces,
        count("shader"),
        count("picture"),
        count("dev"),
        count("special")
    );
    say!(
        "level in: {} collision surfaces, {} clusters ({} pockets found, {} clusters folded), {} portals ({} faces, {} idle, {} auto), {} faces cut, {} unplaced",
        imported.collision_surfaces,
        imported.clusters,
        imported.pockets,
        imported.clusters_folded,
        imported.portals,
        imported.portal_faces,
        imported.idle_portals,
        imported.auto_portals,
        imported.faces_cut,
        imported.faces_unplaced
    );
    // Why the idle portals join nothing: counts only.
    let leaks: Vec<_> = imported.idle_leaks.iter().filter(|n| !n.solid).collect();
    // By the widest way round, as a gap's width (twice area over perimeter).
    let narrowest = |lo: f32, hi: f32| leaks.iter().filter(|n| 2.0 * n.widest >= lo && 2.0 * n.widest < hi).count();
    let short = leaks.iter().filter(|n| n.links <= 3).count();
    say!(
        "level in: idle portals: {} in solid; leaking round by a gap under 0.05 wide: {}, 0.05 to 0.5: {}, over 0.5: {}; by at most 3 links: {}, more: {}",
        imported.idle_leaks.len() - leaks.len(),
        narrowest(f32::NEG_INFINITY, 0.05),
        narrowest(0.05, 0.5),
        narrowest(0.5, f32::INFINITY),
        short,
        leaks.len() - short
    );
    for p in &imported.problems {
        say!("  problem: {p}");
    }
    for n in &imported.notes {
        say!("  note: {n}");
    }
    // Each exported portal is a fan; neighbours on one plane come back as
    // convex pieces, not triangle by triangle.
    say!("level portals: {} faces in of {} portals exported", imported.portal_faces, out.portals);
    assert!(
        imported.portal_faces <= 2 * out.portals,
        "{} portal faces in of {} exported",
        imported.portal_faces,
        out.portals
    );
    assert_eq!(imported.collision_meshes, 1, "{:?}", imported.notes);
    // The rooms come back from the drawn meshes' names: one a cluster
    // section exported (`level::export` leaves out a cluster with no
    // geometry, so this can be under `own_clusters`).
    let exported_clusters = out.scene.meshes.iter().filter(|m| m.name.starts_with("cluster_")).count();
    say!(
        "level in: {} rooms by name of {exported_clusters} cluster meshes exported ({own_clusters} clusters of its own); faces of other meshes: {} by leaf, {} by nearest; leaves: {} through open space, {} by nearest",
        imported.rooms_named,
        imported.faces_by_leaf,
        imported.faces_by_nearest,
        imported.leaves_spread,
        imported.leaves_nearest
    );
    assert_eq!(imported.rooms_named, exported_clusters, "{:?}", imported.notes);
    assert_eq!(imported.clusters, exported_clusters, "{:?}", imported.problems);
    // Only the base's own level finds its shaders in the base.
    if level == template.common(Kind::Multiplayer).base {
        assert!(count("shader") * 2 >= imported.materials.len(), "{:?}", imported.materials);
    }

    // 3. The new map's structure reads back with the same triangles.
    let source = built.session.source().cloned().ok_or("the built map is not open")?;
    let mut map = source.open()?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)?;
    let mut files = scenario_edit::scene::resource_files(&source);
    let exporting = std::time::Instant::now();
    let back = level::export(&mut map, &mut raw, &mut files, 0, &ExportOptions::default())?;
    say!("level back export timing: total {:.2} s", exporting.elapsed().as_secs_f32());
    say!(
        "level back out: {} triangles ({} drawn, {} collision, {} portals), {} materials",
        back.scene.triangles(),
        back.drawn_triangles,
        back.collision_triangles,
        back.portals,
        back.scene.materials.len()
    );
    keep("level-back.glb", &glb::write(&back.scene)?);
    // A triangle with no area is dropped on the way in and counted.
    assert!(
        back.drawn_triangles + imported.degenerate >= out.drawn_triangles,
        "{} drawn triangles back of {} ({} with no area dropped)",
        back.drawn_triangles,
        out.drawn_triangles,
        imported.degenerate
    );
    Ok(())
}

/// A level's collision census: how its surfaces are flagged, how many have
/// no material, and per collision material row whether its shader is
/// null, its global material and the surfaces that use it (the figures the
/// import's name symbols are checked against). `H2_STRUCTURE_LEVEL` names
/// the map's file stem (default as the test above).
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_disc_levels_collision_census() -> Res<()> {
    use std::collections::BTreeMap;

    /// `sbsp +0x0c`: the collision material block, `0x14` bytes an element.
    const MATERIALS_FIELD: usize = 0x0c;
    const MATERIAL_SIZE: usize = 0x14;

    let maps = disc_maps()?;
    let template = Template::named("empty")?;
    let level = std::env::var("H2_STRUCTURE_LEVEL")
        .unwrap_or_else(|_| template.common(Kind::Multiplayer).base.to_owned());
    let (_, base, size) = maps
        .iter()
        .find(|(s, _, _)| *s == level)
        .ok_or_else(|| format!("no {level}.map on the disc"))?;
    let iso = std::path::PathBuf::from(std::env::var_os("H2_DISC").ok_or("set H2_DISC")?);
    let mut source = scenario_edit::MapSource::region(iso.clone(), Some((*base, *size)));
    source.shared = Some(iso);
    let mut map = source.open()?;

    let ids = scenario_edit::geometry::scenario_bsps(&mut map)?;
    let id = *ids.first().ok_or("the level has no structure")?;
    let address = map.tag(id)?.location.ok_or("the structure has no payload")?.address;
    let bytes = map.read_tag_bytes(id)?;
    let bsp = scenario_edit::collision_view::structure_collision(&bytes, address)?
        .ok_or("the structure has no collision")?;
    assert!(!bsp.surfaces.is_empty(), "no surfaces");

    let mut flags: BTreeMap<u8, usize> = BTreeMap::new();
    let mut per_row: BTreeMap<u16, usize> = BTreeMap::new();
    for s in &bsp.surfaces {
        *flags.entry(s.flags).or_default() += 1;
        *per_row.entry(s.material).or_default() += 1;
    }
    say!("census of {level}: {} collision surfaces", bsp.surfaces.len());
    for (f, n) in &flags {
        say!("  flags {f:#04x}: {n} surfaces");
    }
    say!("  material 0xffff: {} surfaces", per_row.get(&0xffff).copied().unwrap_or(0));
    let mut none_flags: BTreeMap<u8, usize> = BTreeMap::new();
    for s in bsp.surfaces.iter().filter(|s| s.material == 0xffff) {
        *none_flags.entry(s.flags).or_default() += 1;
    }
    for (f, n) in &none_flags {
        say!("    material 0xffff, flags {f:#04x}: {n} surfaces");
    }

    let view = tags::geometry::TagView::new(&bytes, address);
    let rows = view.block(view.bytes(), MATERIALS_FIELD, MATERIAL_SIZE)?;
    say!("  {} collision material rows", rows.len());
    for (i, row) in rows.iter().enumerate() {
        let shader = u32::from_le_bytes(row[16..20].try_into()?);
        let global = i16::from_le_bytes(row[8..10].try_into()?);
        say!(
            "  row {i}: shader {}, global material {global}, {} surfaces",
            if shader == u32::MAX { "null" } else { "set" },
            per_row.get(&(i as u16)).copied().unwrap_or(0)
        );
    }
    Ok(())
}

// Rooms and portals reach the structure: the written clusters and portals
// read back, and the engine's portal flood over them.

use h1_convert::flood::{NODES, Portal, View, flood};

/// A structure's visibility as the flood reads it, and what locates a point
/// in a cluster.
struct Graph {
    portals: Vec<Portal>,
    /// Per cluster, its portals.
    lists: Vec<Vec<u16>>,
    /// Per collision leaf, its cluster.
    leaf_cluster: Vec<u16>,
    bsp: tags::collision::Bsp,
}

impl Graph {
    /// The cluster of the collision leaf holding `p`.
    fn cluster_at(&self, p: [f32; 3]) -> Res<usize> {
        let leaf = collision_build::query::locate(&self.bsp, p).ok_or("the point is in no leaf")?;
        let cluster = self.leaf_cluster.get(leaf).ok_or("a leaf has no cluster")?;
        Ok(usize::from(*cluster))
    }
}

/// The first structure of the map `source` opens, read for the flood.
fn read_graph(source: &scenario_edit::MapSource) -> Res<Graph> {
    // Offsets of the structure tag: `scene_extract::visibility::graph::layout`
    // (portals `+0x5c` of `0x24` bytes, clusters `+0x9c` of `0xb0` bytes, a
    // cluster's portal list `+0x8c`, a portal's vertex list `+0x1c`); the
    // leaf clusters, `sbsp +0x2c` of 8 bytes with an i16 cluster at `+0`
    // (`h1_convert::structure::Sound`).
    const PORTALS: usize = 0x5c;
    const PORTAL_SIZE: usize = 0x24;
    const CLUSTERS: usize = 0x9c;
    const CLUSTER_SIZE: usize = 0xb0;
    const CLUSTER_PORTALS: usize = 0x8c;
    const PORTAL_VERTICES: usize = 0x1c;
    const LEAF_CLUSTERS: usize = 0x2c;

    let u16_at = |b: &[u8], o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let f32_at = |b: &[u8], o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);

    let mut map = source.open()?;
    let ids = scenario_edit::geometry::scenario_bsps(&mut map)?;
    let id = *ids.first().ok_or("the map has no structure")?;
    let address = map.tag(id)?.location.ok_or("the structure has no payload")?.address;
    let bytes = map.read_tag_bytes(id)?;
    let bsp = scenario_edit::collision_view::structure_collision(&bytes, address)?
        .ok_or("the structure has no collision")?;
    let view = tags::geometry::TagView::new(&bytes, address);
    let root = view.bytes();

    let mut portals = Vec::new();
    for e in view.block(root, PORTALS, PORTAL_SIZE)? {
        let plane = u32::from_le_bytes([e[4], e[5], e[6], e[7]]) as usize;
        let plane = bsp.planes.get(plane).ok_or("a portal names a plane there isn't")?.0;
        let vertices = view
            .block(e, PORTAL_VERTICES, 12)?
            .iter()
            .map(|v| [f32_at(v, 0), f32_at(v, 4), f32_at(v, 8)])
            .collect();
        portals.push(Portal { clusters: [u16_at(e, 0), u16_at(e, 2)], plane, vertices });
    }
    let mut lists = Vec::new();
    for c in view.block(root, CLUSTERS, CLUSTER_SIZE)? {
        let list: Vec<u16> =
            view.block(c, CLUSTER_PORTALS, 2)?.iter().map(|p| u16_at(p, 0)).collect();
        assert!(list.iter().all(|&p| usize::from(p) < portals.len()), "a cluster lists a missing portal");
        lists.push(list);
    }
    let leaf_cluster: Vec<u16> =
        view.block(root, LEAF_CLUSTERS, 8)?.iter().map(|l| u16_at(l, 0)).collect();
    assert_eq!(leaf_cluster.len(), bsp.leaves.len(), "a cluster for each collision leaf");
    for p in &portals {
        assert!(p.clusters.iter().all(|&c| usize::from(c) < lists.len()), "a portal names a missing cluster");
    }
    Ok(Graph { portals, lists, leaf_cluster, bsp })
}

/// The built map's structure, read for the flood.
fn graph_of(built: &starter_map::Built) -> Res<(Graph, scenario_edit::MapSource)> {
    let source = built.session.source().cloned().ok_or("the built map is not open")?;
    Ok((read_graph(&source)?, source))
}

type Quad = ([[f32; 3]; 4], u32);

/// A rectangle on `axis = at` over `lo..hi` on the other two axes, facing
/// `+axis` when `up`.
fn rect(axis: usize, at: f32, up: bool, lo: [f32; 3], hi: [f32; 3]) -> [[f32; 3]; 4] {
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |a: f32, b: f32| {
        let mut p = [0.0; 3];
        p[axis] = at;
        p[u] = a;
        p[v] = b;
        p
    };
    let mut q = [corner(lo[u], lo[v]), corner(hi[u], lo[v]), corner(hi[u], hi[v]), corner(lo[u], hi[v])];
    if !up {
        q.reverse();
    }
    q
}

/// The unit normal of a quad's winding.
fn facing(p: [[f32; 3]; 4]) -> [f32; 3] {
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let len = dot(n, n).sqrt();
    n.map(|c| c / len)
}

/// A Z-up scene in world units (build with [`world_units`]) of `quads`.
fn quad_scene(materials: Vec<Material>, quads: &[Quad]) -> Scene {
    let mut mesh = empty_mesh("rooms");
    for (p, m) in quads {
        quad(&mut mesh, *p, facing(*p), [0.0, 0.0, 1.0, 1.0], *m);
    }
    Scene { up: Up::Z, metres: Some(1.0), materials, meshes: vec![mesh], notes: vec![] }
}

/// Options that take the scene's units as world units, Z up.
fn world_units() -> Options {
    Options { scale: Some(1.0), up: Some(Up::Z), ..Options::default() }
}

const ROOM: f32 = 4.0;
const WALL: f32 = 0.5;
const DOOR_Y: [f32; 2] = [1.5, 2.5];
const DOOR_TOP: f32 = 2.0;
/// Material indices of [`two_rooms_scene`].
const M_WALL: u32 = 0;
const M_PORTAL: u32 = 1;
const M_CARPET: u32 = 2;
const M_GROUND: u32 = 3;

/// Two closed rooms in a row (x in 0..4 and 4.5..8.5, y in 0..4, z in 0..3),
/// joined by a doorway through a wall half a unit thick, a `+portal` quad
/// filling the doorway and one drawn floor under both rooms.
fn two_rooms_scene() -> Scene {
    let room_x = |i: usize| {
        let x0 = i as f32 * (ROOM + WALL);
        [x0, x0 + ROOM]
    };
    let door_x = room_x(0)[1] + WALL / 2.0;
    let mut out: Vec<Quad> = Vec::new();
    let door_wall = |at: f32, up: bool, out: &mut Vec<Quad>| {
        out.push((rect(0, at, up, [0.0; 3], [0.0, DOOR_Y[0], 3.0]), M_WALL));
        out.push((rect(0, at, up, [0.0, DOOR_Y[1], 0.0], [0.0, ROOM, 3.0]), M_WALL));
        out.push((rect(0, at, up, [0.0, DOOR_Y[0], DOOR_TOP], [0.0, DOOR_Y[1], 3.0]), M_WALL));
    };
    for i in 0..2 {
        let [x0, x1] = room_x(i);
        out.push((rect(2, 0.0, true, [x0, 0.0, 0.0], [x1, ROOM, 0.0]), M_GROUND));
        out.push((rect(2, 3.0, false, [x0, 0.0, 0.0], [x1, ROOM, 0.0]), M_WALL));
        out.push((rect(1, 0.0, true, [x0, 0.0, 0.0], [x1, 0.0, 3.0]), M_WALL));
        out.push((rect(1, ROOM, false, [x0, 0.0, 0.0], [x1, 0.0, 3.0]), M_WALL));
        if i == 0 {
            out.push((rect(0, x0, true, [0.0; 3], [0.0, ROOM, 3.0]), M_WALL));
            door_wall(x1, false, &mut out);
            // The doorway's tunnel through the wall.
            let t = [x1, x1 + WALL];
            out.push((rect(2, 0.0, true, [t[0], DOOR_Y[0], 0.0], [t[1], DOOR_Y[1], 0.0]), M_GROUND));
            out.push((rect(2, DOOR_TOP, false, [t[0], DOOR_Y[0], 0.0], [t[1], DOOR_Y[1], 0.0]), M_WALL));
            out.push((rect(1, DOOR_Y[0], true, [t[0], 0.0, 0.0], [t[1], 0.0, DOOR_TOP]), M_WALL));
            out.push((rect(1, DOOR_Y[1], false, [t[0], 0.0, 0.0], [t[1], 0.0, DOOR_TOP]), M_WALL));
        } else {
            door_wall(x0, true, &mut out);
            out.push((rect(0, x1, false, [0.0; 3], [0.0, ROOM, 3.0]), M_WALL));
        }
    }
    out.push((rect(2, 0.0, true, [0.0; 3], [room_x(1)[1], ROOM, 0.0]), M_CARPET));
    out.push((rect(0, door_x, true, [0.0, DOOR_Y[0], 0.0], [0.0, DOOR_Y[1], DOOR_TOP]), M_PORTAL));
    let materials = vec![
        material("wall", Some(plain())),
        material("+portal", None),
        material("carpet!", Some(checker())),
        material("ground@", None),
    ];
    quad_scene(materials, &out)
}

/// A field of view of 70 degrees.
const FOV: f32 = 1.2217;

/// Two rooms and a portal in a mesh become two clusters and a portal in the
/// structure, and the engine's flood crosses it only when looking at it.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn rooms_and_a_portal_reach_the_structure() -> Res<()> {
    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);

    let scene = two_rooms_scene();
    scene.check()?;
    let mesh = Mesh::new(scene, world_units(), "import-rooms.glb");
    let built = build_with(
        &Template::named("empty")?,
        &Request::new("Import Rooms", Kind::Multiplayer)?,
        &disc,
        Some(&mesh),
    )?;
    let r = built.report.imported.clone().ok_or("the report has no imported structure")?;
    say!(
        "report: {} clusters, {} portals ({} faces, {} idle, {} auto), {} faces cut, {} unplaced, {} drawn triangles",
        r.clusters,
        r.portals,
        r.portal_faces,
        r.idle_portals,
        r.auto_portals,
        r.faces_cut,
        r.faces_unplaced,
        r.drawn_triangles
    );
    assert_eq!((r.clusters, r.portals, r.idle_portals), (2, 1, 0), "{:?}", r.problems);
    assert!(r.faces_cut >= 1, "{} faces cut", r.faces_cut);

    // The same counts in the written structure.
    let (g, source) = graph_of(&built)?;
    say!("structure: {} clusters, {} portals, lists {:?}", g.lists.len(), g.portals.len(), g.lists);
    assert_eq!((g.lists.len(), g.portals.len()), (2, 1));
    let portal = &g.portals[0];
    let mut pair = portal.clusters;
    pair.sort_unstable();
    assert_eq!(pair, [0, 1]);
    assert!(g.lists.iter().all(|l| l == &[0]), "each room lists the portal: {:?}", g.lists);
    assert_eq!(portal.vertices.len(), 4);
    say!("portal plane {:?}, vertices {:?}", portal.plane, portal.vertices);
    assert!(portal.plane[0].abs() > 0.99, "a plane across x: {:?}", portal.plane);
    assert!((portal.plane[3] / portal.plane[0] - 4.25).abs() < 0.01, "the plane of the doorway");

    // The eye in the middle of the first room; its cluster is the side of
    // the portal plane it is on, and the leaf it is in agrees.
    let eye = [2.0, 2.0, 1.5];
    let side = portal.plane[0] * eye[0] + portal.plane[1] * eye[1] + portal.plane[2] * eye[2] - portal.plane[3];
    let start = usize::from(portal.clusters[usize::from(side >= 0.0)]);
    assert_eq!(g.cluster_at(eye)?, start, "the eye's leaf is in the cluster on its side");
    let other = 1 - start;
    let at = |yaw: f32| flood(&View::level(eye, yaw, FOV), &g.portals, &g.lists, start, NODES);

    let toward = at(0.0);
    say!("looking at the door: {:?}", toward);
    assert!(toward.clusters.iter().all(|&c| c), "both rooms reached");
    assert!(toward.nodes < NODES && toward.dropped == 0);
    let away = at(std::f32::consts::PI);
    say!("looking away: {:?}", away);
    assert!(away.clusters[start] && !away.clusters[other], "only the eye's room");
    assert!(away.nodes < NODES && away.dropped == 0);

    // The level exports with every drawn triangle.
    let mut map = source.open()?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)?;
    let mut files = scenario_edit::scene::resource_files(&source);
    let out = level::export(&mut map, &mut raw, &mut files, 0, &ExportOptions::default())?;
    say!(
        "exported: {} triangles ({} drawn of the import's {}, {} collision, {} portals), notes {:?}",
        out.scene.triangles(),
        out.drawn_triangles,
        r.drawn_triangles,
        out.collision_triangles,
        out.portals,
        out.notes
    );
    assert!(out.drawn_triangles >= r.drawn_triangles);
    assert_eq!(out.portals, 1);

    // The exported scene goes in again, through a GLB, and makes the same
    // two rooms and portal.
    let again = gltf::read(&glb::write(&out.scene)?, None)?;
    let mesh = Mesh::new(again, Options::default(), "rooms-back.glb");
    let rebuilt = build_with(
        &Template::named("empty")?,
        &Request::new("Rooms Back", Kind::Multiplayer)?,
        &disc,
        Some(&mesh),
    )?;
    let r2 = rebuilt.report.imported.clone().ok_or("the report has no imported structure")?;
    say!(
        "again: {} clusters, {} portals ({} faces, {} idle, {} auto), {} collision meshes, {} collision surfaces, problems {:?}",
        r2.clusters,
        r2.portals,
        r2.portal_faces,
        r2.idle_portals,
        r2.auto_portals,
        r2.collision_meshes,
        r2.collision_surfaces,
        r2.problems
    );
    assert_eq!(r2.collision_meshes, 1);
    assert_eq!((r2.clusters, r2.portals), (2, 1), "{:?}", r2.problems);
    let (g2, _) = graph_of(&rebuilt)?;
    assert_eq!((g2.lists.len(), g2.portals.len()), (2, 1));
    Ok(())
}

/// A mesh past the drawing caps is cut into rooms by portals the build adds,
/// and the flood from the middle reaches every room without running out of
/// nodes.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_big_mesh_is_cut_into_rooms() -> Res<()> {
    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);

    // 170 by 170 quads: 115,600 corners, past the 65,535 a part holds. The
    // drawn tiles sit over one colliding ground quad.
    let n = 170u32;
    let side = n as f32;
    let mut mesh = empty_mesh("grid");
    grid(&mut mesh, [0.0; 3], [side, 0.0, 0.0], [0.0, side, 0.0], n, [0.0, 0.0, 1.0], 0);
    let ground = [[0.0, 0.0, 0.0], [side, 0.0, 0.0], [side, side, 0.0], [0.0, side, 0.0]];
    quad(&mut mesh, ground, [0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0], 1);
    assert!(mesh.positions.len() > 65_535);
    let scene = Scene {
        up: Up::Z,
        metres: Some(1.0),
        materials: vec![material("tiles!", Some(checker())), material("ground@", None)],
        meshes: vec![mesh],
        notes: vec![],
    };
    scene.check()?;
    let mesh = Mesh::new(scene, world_units(), "import-grid.glb");
    let built = build_with(
        &Template::named("empty")?,
        &Request::new("Import Grid", Kind::Multiplayer)?,
        &disc,
        Some(&mesh),
    )?;
    let r = built.report.imported.clone().ok_or("the report has no imported structure")?;
    say!(
        "report: {} clusters, {} portals ({} auto), {} faces cut, {} unplaced, {} drawn vertices",
        r.clusters,
        r.portals,
        r.auto_portals,
        r.faces_cut,
        r.faces_unplaced,
        r.drawn_vertices
    );
    assert!(r.auto_portals > 0, "{:?}", r.notes);
    assert!(r.clusters > 1);

    let (g, _) = graph_of(&built)?;
    say!("structure: {} clusters, {} portals", g.lists.len(), g.portals.len());
    assert_eq!((g.lists.len(), g.portals.len()), (r.clusters, r.portals));

    let eye = [side / 2.0, side / 2.0, 1.5];
    let start = g.cluster_at(eye)?;
    say!("the eye is in cluster {start}");
    let mut seen = vec![false; g.lists.len()];
    for k in 0..8 {
        let yaw = k as f32 * std::f32::consts::FRAC_PI_4;
        let got = flood(&View::level(eye, yaw, FOV), &g.portals, &g.lists, start, NODES);
        let count = got.clusters.iter().filter(|&&c| c).count();
        say!("yaw {k}/8: {count} clusters, {} nodes, {} dropped", got.nodes, got.dropped);
        assert_eq!(got.dropped, 0, "yaw {k}: portals dropped");
        assert!(got.nodes < NODES, "yaw {k}: {} nodes", got.nodes);
        for (s, c) in seen.iter_mut().zip(&got.clusters) {
            *s |= *c;
        }
    }
    let missed: Vec<usize> = (0..seen.len()).filter(|&c| !seen[c]).collect();
    assert!(missed.is_empty(), "clusters no yaw reaches: {missed:?}");
    Ok(())
}

/// The map File > New map makes: ground of the levels' own grass and rock
/// under a sky, built, written and built again from what its package keeps.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_new_map_is_ground_under_a_sky() -> Res<()> {
    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);
    let dir = tempfile::tempdir()?;
    let req = Request::new("Field", Kind::Multiplayer)?;
    let template = Template::named(starter_map::FIRST)?;
    let built = build_with(&template, &req, &disc, None)?;
    say!("{}", timing_line("ground", &built.report.timings));
    for note in &built.report.notes {
        say!("{note}");
    }
    let imported = built.report.imported.as_ref().ok_or("the ground's report")?;
    assert!(imported.problems.is_empty(), "{:?}", imported.problems);
    assert!(built.report.notes.iter().any(|n| n.starts_with("ground: ")));
    let written = write(&built, dir.path(), false)?;
    let sources = written.dir.join("sources").join("field");
    assert!(starter_map::sky::read(&sources)?.is_some(), "the sky is the package's to change");
    let ground = starter_map::ground::read(&sources)?.ok_or("its ground")?;
    assert_eq!(starter_map::ground::read_built(&sources), Some(ground));
    // Its pictures are the disc's, so the map and the package's layer say so.
    // What the package keeps to build it from does not.
    let marked = |bytes: Vec<u8>| content::disc_mark::holds(&bytes);
    assert!(marked(starter_map::package_map(dir.path(), "field")?), "the built map is marked");
    assert!(marked(std::fs::read(written.dir.join("field.map"))?));
    for file in ["terrain.json", "terrain-built.json", "blockout.yaml", "sky.json"] {
        assert!(!marked(std::fs::read(sources.join(file))?), "{file} is the player's own");
    }

    // A game that is to show the ground as live patches is told which parts
    // it is drawn as, and what is solid without it.
    let parts = starter_map::ground::parts(starter_map::package_map(dir.path(), "field")?)?;
    assert!(!parts.is_empty(), "no part of the map is its ground");
    let rest = starter_map::solid_besides_ground(dir.path(), "field", None)?;
    assert!(rest.surfaces.len() < built.report.stage.collision_surfaces / 10, "{} surfaces are left", rest.surfaces.len());

    // Built again as it is saved, its scenario and all.
    let kept = starter_map::build_again(dir.path(), "field", &disc)?;
    assert_eq!(kept.name, "field");
    assert!(marked(starter_map::package_map(dir.path(), "field")?), "and marked again");

    // Built again from the package, it is the same map.
    let again = Template::named(starter_map::FIRST)?.of_package(&sources, Kind::Multiplayer)?;
    let again = build_with(&again, &req, &disc, None)?;
    assert_eq!(again.report.stage.triangles, built.report.stage.triangles);
    assert_eq!(again.report.stage.collision_surfaces, built.report.stage.collision_surfaces);
    write_again(&again, dir.path(), &disc)?;
    Ok(())
}

/// Cuts nothing: the map shared here has no structure in it.
struct NoCutter;

impl structure_pack::Cutter for NoCutter {
    fn levels(&self, _: &str) -> Result<Vec<String>, String> {
        Err("no building is in this map".into())
    }
    fn structures(&self, _: &std::path::Path, _: &[structure_pack::Recipe]) -> Result<(), String> {
        Err("no structure is in this map".into())
    }
    fn building(
        &self,
        _: &std::path::Path,
        _: &structure_pack::placed::Building,
        _: &str,
    ) -> Result<structure_pack::Packed, String> {
        Err("no building is in this map".into())
    }
}

/// A map with ground is shared as its recipe, which holds nothing of the
/// disc, and builds to the same bytes for another player, who has none of
/// the maker's folders.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn a_shared_map_is_the_same_for_whoever_builds_it() -> Res<()> {
    use content::map_recipe::MapRecipe;
    use scenario_edit::edit::Op;
    use scenario_edit::{BlockKind, Command, Session, SetField, Value};
    use starter_map::shared::{self, Tools};

    let maps = disc_maps()?;
    let disc = |stem: &str| read_map(&maps, stem);
    let line = |what: &str| say!("{what}");
    let tools = Tools { disc: &disc, cut: &NoCutter, say: &line };
    let maker = tempfile::tempdir()?;
    let req = Request::new("Field", Kind::Multiplayer)?;
    let built = build_with(&Template::named(starter_map::FIRST)?, &req, &disc, None)?;
    let written = write(&built, maker.path(), false)?;

    // Built again and with a start moved, as a map someone has worked on.
    starter_map::build_again(maker.path(), "field", &disc)?;
    let source = scenario_edit::MapSource {
        path: "field.map".into(),
        region: None,
        store: None,
        bytes: Some(package_map(maker.path(), "field")?.into()),
        shared: None,
    };
    let mut s = Session::new();
    s.build_scenes = false;
    s.set_data_root(maker.path());
    s.open_derived(source, "field", Some("field".into()), "")?;
    let start = SetField {
        block: BlockKind::StartingLocations,
        index: 0,
        field: "position",
        value: Value::Vec3([1.0, 2.0, 30.0]),
    };
    s.apply(Command { label: "Move".into(), ops: vec![Op::Set(start)], merge: None })?;
    s.rewrite_package()?;

    let sent = shared::share(maker.path(), "field", &tools)?;
    say!("shared: {} bytes of recipe, left out {:?}", sent.bytes, sent.left_out);
    assert!(sent.left_out.is_empty(), "{:?}", sent.left_out);
    assert!(shared::copy_of(maker.path(), "field").is_some_and(|c| c.current && c.dir == sent.dir));
    let recipe = std::fs::read(sent.dir.join("field.h2recipe"))?;
    assert!(!content::disc_mark::holds(&recipe), "the recipe is the player's own");
    assert!(recipe.len() < 1 << 20, "{} bytes: a picture or a face is in it", recipe.len());
    assert!(MapRecipe::decode(&recipe)?.level.is_some(), "the start that was moved");
    let map = std::fs::read(sent.dir.join("field.map"))?;
    assert!(content::disc_mark::holds(&map), "the built map still says what it is");
    let listed = content::Manifest::from_toml(&std::fs::read_to_string(sent.dir.join("manifest.toml"))?)?;
    assert!(!listed.package.studio_made(), "it is listed as it is for whoever gets it");

    let player = tempfile::tempdir()?;
    let theirs = shared::build(&recipe, player.path(), &tools)?;
    assert!(theirs == map, "{} and {} bytes, and not the same", theirs.len(), map.len());

    // Shared again with nothing changed, it is the same map.
    let again = shared::share(maker.path(), "field", &tools)?;
    assert_eq!((again.map_id, again.recipe), (sent.map_id, sent.recipe));
    assert!(written.dir.join("report.json").is_file(), "the working map is left alone");
    Ok(())
}
