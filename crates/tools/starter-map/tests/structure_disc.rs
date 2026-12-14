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
fn keep(name: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("H2_STRUCTURE_OUT") {
        let _ = std::fs::write(std::path::Path::new(&dir).join(name), bytes);
    }
}

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use starter_map::{
    Census, Kind, Mesh, Request, Template, build_with, load_mesh, package_map, restructure, write,
};
use structure_import::Mesh as SceneMesh;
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
    Material { name: name.into(), colour: [1.0; 4], picture, two_sided: false }
}

fn empty_mesh(name: &str) -> SceneMesh {
    SceneMesh {
        name: name.into(),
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
    let mesh = Mesh { scene, options: Options::default(), origin: "import-room.glb".into() };
    keep("room.glb", &glb::write(&mesh.scene)?);

    // 2. The build.
    let built = build_with(
        &Template::named("empty")?,
        &Request::new("Import Room", Kind::Multiplayer)?,
        &disc,
        Some(&mesh),
    )?;
    let imported = built.report.imported.clone().ok_or("the report has no imported structure")?;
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
    let out = level::export(&mut map, &mut raw, &mut files, 0)?;
    let back = &out.scene;
    say!(
        "exported: {} triangles (drawn {}), {} materials, bsp {}, notes {:?}",
        back.triangles(),
        imported.drawn_triangles,
        back.materials.len(),
        out.bsp,
        out.notes
    );
    // No material is two-sided, so every drawn triangle comes back once.
    assert_eq!(back.triangles(), imported.drawn_triangles);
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
    let edited = Mesh { scene: again, options: Options::default(), origin: "import-room-back.glb".into() };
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
    let twice = level::export(&mut map, &mut raw, &mut files, 0)?;
    keep("exported-again.glb", &glb::write(&twice.scene)?);
    say!(
        "exported again: {} triangles, {} materials, notes {:?}",
        twice.scene.triangles(),
        twice.scene.materials.len(),
        twice.notes
    );
    assert_eq!(twice.scene.triangles(), back.triangles());
    Ok(())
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
    let out = level::export(&mut map, &mut raw, &mut files, 0)?;
    let pictured = out.scene.materials.iter().filter(|m| m.picture.is_some()).count();
    say!(
        "level out: {} meshes, {} triangles, {} materials ({} with a picture), {} notes",
        out.scene.meshes.len(),
        out.scene.triangles(),
        out.scene.materials.len(),
        pictured,
        out.notes.len()
    );
    for n in &out.notes {
        say!("  note: {n}");
    }
    assert!(out.scene.triangles() > 1000, "{} triangles", out.scene.triangles());
    assert!(pictured * 2 >= out.scene.materials.len(), "{pictured} pictures");
    let glb = glb::write(&out.scene)?;
    keep("level.glb", &glb);
    let scene = gltf::read(&glb, None)?;
    say!("level glb: {} bytes, {} triangles", glb.len(), scene.triangles());
    assert_eq!(scene.triangles(), out.scene.triangles());

    // 2. Back in: a new map over the same base, so each material finds the
    // shader it was named for.
    let mesh = Mesh { scene, options: Options::default(), origin: "level.glb".into() };
    let built = build_with(
        &template,
        &Request::new("Level Back", Kind::Multiplayer)?,
        &disc,
        Some(&mesh),
    )?;
    let imported = built.report.imported.clone().ok_or("the report has no imported structure")?;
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
    for p in &imported.problems {
        say!("  problem: {p}");
    }
    for n in &imported.notes {
        say!("  note: {n}");
    }
    assert!(count("shader") * 2 >= imported.materials.len(), "{:?}", imported.materials);

    // 3. The new map's structure reads back with the same triangles.
    let source = built.session.source().cloned().ok_or("the built map is not open")?;
    let mut map = source.open()?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)?;
    let mut files = scenario_edit::scene::resource_files(&source);
    let back = level::export(&mut map, &mut raw, &mut files, 0)?;
    say!("level back out: {} triangles, {} materials", back.scene.triangles(), back.scene.materials.len());
    keep("level-back.glb", &glb::write(&back.scene)?);
    assert_eq!(back.scene.triangles(), imported.drawn_triangles);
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
