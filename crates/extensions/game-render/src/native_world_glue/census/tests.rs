//! Disc tests over the tutorial's structure (`--disc`).

use super::*;
use assets::{Region, ResourceFiles};
use map::ResourceFile;
use std::fs::File;
use std::io::BufReader;

/// Opens `name` from the disc in `$H2_DISC`, with the region table.
fn open(name: &str) -> (Map<BufReader<File>>, ResourceFiles) {
    let disc = std::path::PathBuf::from(std::env::var("H2_DISC").expect("H2_DISC"));
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc).unwrap())).unwrap();
    let part = iso.partition_offset();
    let at = |e: &xiso::Entry| part + u64::from(e.sector) * xiso::SECTOR;
    let mut files = ResourceFiles::new();
    let entry = iso.find(&format!("maps/{name}.map")).unwrap();
    files.set(ResourceFile::Local, Region { path: disc.clone(), base: at(&entry), length: entry.size.into() }).unwrap();
    for (sel, n) in [
        (ResourceFile::MainMenu, "mainmenu"),
        (ResourceFile::Shared, "shared"),
        (ResourceFile::SinglePlayerShared, "single_player_shared"),
    ] {
        if let Ok(e) = iso.find(&format!("maps/{n}.map")) {
            files.set(sel, Region { path: disc.clone(), base: at(&e), length: e.size.into() }).unwrap();
        }
    }
    let map = Map::from_region(BufReader::new(File::open(&disc).unwrap()), at(&entry), entry.size.into()).unwrap();
    (map, files)
}

/// 01a's window glass (`glass_basic`, `glass_interior`) is layer-15-only
/// structure geometry: its parts are kind 4 (the sorted transparents, never
/// the opaque draws), its layer-15 pass blends premultiplied
/// (`ONE`, `INVSRCALPHA`), writes no depth, tests `LessEqual`, and takes its
/// alpha from the pass's `v10`/`v11` defaults (0.35 and 0.5 for `glass_basic`,
/// 1 for `glass_interior`) times the pass's `c1.a` of 0.5.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn the_tutorials_window_glass_plans_into_the_blended_transparents() {
    use native_render::layers_load;
    let (mut map, files) = open("01a_tutorial");
    let mut raw = Raw(files);
    let loaded = load::load_world(&mut map, &mut raw, 0, None).unwrap();
    let mut files = raw.0;
    let name = |map: &Map<_>, m: u16| map.tag(loaded.shaders[usize::from(m)]).ok().and_then(|t| t.name.clone()).unwrap_or_default();
    let is_glass = |n: &str| n.ends_with("glass_basic") || n.ends_with("glass_interior");
    let scene: Vec<u32> = (0..256u32).map(|i| 0xff00_0000 | (i * 0x0001_0101)).collect();
    let mut decoder = StageDecoder::new([Some(scene.clone()), Some(scene.clone()), Some(scene), None]);
    let mut images = StageImages::new();
    let view = layers_load::load(&mut map, &mut files, &loaded.shaders, &loaded.world, &HashMap::new(), &mut images, &mut decoder);

    let glass_parts: Vec<_> = loaded.world.transparents.iter().filter(|t| is_glass(&name(&map, t.material))).collect();
    assert!(glass_parts.len() >= 30, "the BSP's glass parts are transparents: {}", glass_parts.len());
    assert!(
        loaded.world.draws.iter().all(|d| !is_glass(&name(&map, d.material))),
        "no glass part is an opaque draw"
    );
    for (&layer, data) in view.layers.iter().filter(|(l, _)| **l != 15) {
        assert!(glass_parts.iter().all(|t| !data.programs.contains_key(&t.material)), "glass has no layer-{layer} pass");
    }

    let layer_15 = &view.layers[&15];
    for t in &glass_parts {
        let n = name(&map, t.material);
        let programs = layer_15.programs.get(&t.material).unwrap_or_else(|| panic!("{n} has no layer-15 program"));
        assert!(layer_15.parts.iter().any(|(k, _)| *k == (t.owner, t.part)), "{n} {:?} part {} is planned", t.owner, t.part);
        let [p] = programs.as_slice() else { panic!("{n}: one pass") };
        let one = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        assert_eq!(p.state.blend, Some(wgpu::BlendState { color: one, alpha: one }), "{n}");
        assert!(!p.state.depth_write, "{n} writes no depth");
        assert_eq!(p.state.depth_compare, wgpu::CompareFunction::LessEqual, "{n}");
        assert_eq!(p.state.alpha_test, None, "{n}");
        let (d10, d11) = (p.program.vertex.defaults[10][3], p.program.vertex.defaults[11][3]);
        if n.ends_with("glass_basic") {
            assert_eq!((d10, d11), (0.35, 0.5), "{n}");
        } else {
            assert_eq!((d10, d11), (1.0, 1.0), "{n}");
        }
        assert!((p.program.pixel.c1[0][3] - 0.5).abs() < 0.01, "{n}: c1.a");
    }
}


/// 01a's armour room window: the exterior panel `panel_mech_ext_window`
/// (cluster 23 parts 2 and 3) lies outside the glass and faces away from
/// the room. Its layer-3 pass sets no `CULLMODE`, so it draws with the
/// layer setup's cull (`0x0001bbf0`: `CULLMODE` and `FRONTFACE` clockwise,
/// [`layer_3_cull`]), which drops every triangle wound clockwise on the
/// screen: from the spawn camera only the far side face of the parts stays,
/// and the window shows the stars and the station.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn the_tutorials_exterior_window_panel_is_culled_from_the_armour_room() {
    let (mut map, files) = open("01a_tutorial");
    let mut raw = Raw(files);
    let loaded = load::load_world(&mut map, &mut raw, 0, None).unwrap();
    let w = &loaded.world;
    let name = |map: &Map<_>, m: u16| map.tag(loaded.shaders[usize::from(m)]).ok().and_then(|t| t.name.clone()).unwrap_or_default();
    let panel = |part: u32| w.draws.iter().find(|d| d.owner == Owner::Cluster(23) && d.part == part).unwrap();
    for part in [2, 3] {
        assert!(name(&map, panel(part).material).ends_with("panel_mech_ext_window"), "cluster 23 part {part}");
    }

    // The pass leaves `CULLMODE` to the device.
    let mut lib = tags_material::ShaderLibrary::read(&mut map).unwrap();
    let material = lib.material(loaded.shaders[usize::from(panel(3).material)], None).unwrap();
    let pass = native_render::look::layer3_pass(&material).unwrap();
    assert!(pass.inherits_cull, "the panel's layer-3 pass sets no CULLMODE");
    assert_eq!(layer_3_cull(), (Some(wgpu::Face::Front), wgpu::FrontFace::Cw));

    // The spawn camera (render.pick's origin) looking out of the window.
    let eye = [29.52f32, -49.88, 3.68];
    // `FrontFace::Cw` with a front-face cull keeps the triangles wound
    // counter-clockwise on the screen: in the right-handed world, those
    // whose (b - a) x (c - a) points at the eye.
    let kept = |d: &native_render::world::WorldDraw| -> Vec<u32> {
        let range = d.first_index as usize..(d.first_index + d.index_count) as usize;
        w.indices[range].chunks_exact(3).enumerate().filter_map(|(n, t)| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| w.vertices[i as usize].position);
            let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
            let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let facing = normal[0] * (eye[0] - a[0]) + normal[1] * (eye[1] - a[1]) + normal[2] * (eye[2] - a[2]);
            (facing > 0.0).then_some(n as u32)
        }).collect()
    };
    // The triangle `render.pick` found through the glass (part 3, triangle 37) is culled.
    assert!(!kept(panel(3)).contains(&37), "the picked triangle is a back face");
    // What stays of the two parts lies in the plane y -55.3, the far side
    // of the panel's housing, off the window.
    for part in [2, 3] {
        let d = panel(part);
        for n in kept(d) {
            let at = d.first_index as usize + 3 * n as usize;
            let y = w.indices[at..at + 3].iter().map(|&i| w.vertices[i as usize].position[1]).fold(f32::MAX, f32::min);
            assert!(y < -55.0, "part {part} triangle {n} kept at y {y}");
        }
    }
    // The room's own walls (cluster 49) are what the camera looks at: mostly kept.
    let room: Vec<_> = w.draws.iter().filter(|d| d.owner == Owner::Cluster(49)).collect();
    let (kept_room, all_room) = room.iter().fold((0, 0), |(k, a), d| (k + kept(d).len(), a + d.index_count as usize / 3));
    assert!(kept_room * 2 > all_room, "the room faces the camera: {kept_room} of {all_room}");
}

/// 01a's structure refuses nothing offline: the BSP half of
/// `h2 render-census 01a_tutorial` has its one BSP's opaque parts all
/// native but the two whose material has no layer-3 pass (retail draws
/// none either), no failed section and no fog refusal. A part missing from
/// the Armory in a run is then a run-time refusal (a palette, a stage
/// image, the frame's admission), not the load's.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn the_tutorials_bsp_census_refuses_nothing() {
    let (mut map, _) = open("01a_tutorial");
    assert_eq!(bsp_count(&mut map), 1);
    let (mut map, files) = open("01a_tutorial");
    let c = bsp(&mut map, files, 0).unwrap();
    let refused: Vec<_> = c.refused.iter().map(|r| {
        let tag = r.shader.and_then(|id| map.tag(id).ok().and_then(|t| t.name.clone())).unwrap_or_default();
        format!("{} {} {}: {}", r.class, r.owner, tag, r.reason)
    }).collect();
    assert!(refused.is_empty(), "{refused:#?}");
    assert_eq!(c.failed_sections, 0);
    assert_eq!((c.native_parts, c.parts), (1957, 1959), "native of all opaque parts");
}

/// Dynamic's indoor clusters read as indoor: each cluster's sky view is
/// measured from the drawn geometry (`level_world::sky_view`), since a
/// retail BSP gives nearly every cluster a sky selector. Midship is a ship's
/// interior; Coagulation's canyons are open and its bases shut. Writes each
/// cluster's openness and its lights to `dyn-clusters.txt` in the temp dir.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn dynamic_clusters_measure_indoors_from_geometry() {
    use native_render::level_world::{clusters, sky_view};
    let mut mean = std::collections::HashMap::new();
    let mut report = String::new();
    for name in ["midship", "coagulation", "03a_oldmombasa"] {
        let (mut map, files) = open(name);
        let mut raw = Raw(files);
        let loaded = load::load_world(&mut map, &mut raw, 0, None).unwrap();
        let bsp = tags::structure::StructureRender::read(&mut map, loaded.bsp).unwrap();
        let started = std::time::Instant::now();
        let seen = sky_view::measure(&loaded.world, bsp.clusters.len());
        let took = started.elapsed();
        let (_, inputs) = clusters::read(&mut map, &loaded.world, name, loaded.bsp, 0, None, [1.0; 3]).unwrap();
        let measured: Vec<f32> = seen.iter().flatten().copied().collect();
        let m = measured.iter().sum::<f32>() / measured.len().max(1) as f32;
        report += &format!("{name}: {} clusters, {} measured, mean openness {m:.2}, {took:?}\n", seen.len(), measured.len());
        report += &format!("  day {:?}\n", inputs.day);
        if let Some(sky) = native_render::level_world::scenario_sky(&mut map, 0) {
            report += &format!(
                "  sky fallback {:?} word_44 {} gradients_a {:?} gradients_b {:?} tints {:?} lights {:?}\n",
                sky.fallback_rgb, sky.word_44, sky.gradients_a, sky.gradients_b, sky.tints,
                sky.lights.iter().map(|l| (l.yaw, l.pitch, l.params.clone())).collect::<Vec<_>>()
            );
        }
        for (i, (c, s)) in inputs.clusters.iter().zip(&seen).enumerate() {
            let lights: Vec<String> = c.lights.iter().map(|l| format!("#{} {:.2?} r{:.1} {}", l.id, l.colour, l.range, if l.bake_only { "baked" } else { "live" })).collect();
            report += &format!("  cluster {i}: open {:.2} (seen {s:.2?}) lights {}\n", c.openness, lights.join("; "));
        }
        let open = inputs.clusters.iter().filter(|c| c.openness >= 0.8).count();
        mean.insert(name, (m, open));
    }
    // The report, for tuning: in the temp dir as `dyn-clusters.txt`.
    let _ = std::fs::write(std::env::temp_dir().join("dyn-clusters.txt"), &report);
    assert!(mean["midship"].0 < 0.15 && mean["midship"].1 == 0, "Midship's interior is shut: {:?}", mean["midship"]);
    assert!(mean["coagulation"].1 >= 15, "Coagulation's canyons are open: {:?}", mean["coagulation"]);
}

/// A placement in a shut room is lit as the room: Old Mombasa's broken
/// wall piece (`Instance(381)`) and leaning pillar (`Instance(387)`) in the
/// room the lab's first view looks into take clusters 31 and 32, not open
/// sky. A placement in the open stays outdoors.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn a_placement_takes_the_cluster_it_stands_on() {
    use native_render::world::Owner;
    let (mut map, files) = open("03a_oldmombasa");
    let mut raw = Raw(files);
    let loaded = load::load_world(&mut map, &mut raw, 0, None).unwrap();
    let started = std::time::Instant::now();
    let placed = native_render::program::placement_clusters(&loaded.world);
    let took = started.elapsed();
    let mut owners: Vec<Owner> = loaded.world.draws.iter().map(|d| d.owner).filter(|o| matches!(o, Owner::Instance(_))).collect();
    owners.sort();
    owners.dedup();
    for i in [381, 387] {
        let c = placed.get(&Owner::Instance(i));
        assert!(matches!(c, Some(31 | 32)), "Instance({i}) is lit as its room: {c:?}");
    }
    let open = owners.len() - placed.len();
    assert!(!placed.is_empty() && open > 0, "some placements are under cover and some in the open: {} and {open} of {}", placed.len(), owners.len());
    assert!(took.as_secs_f32() < 2.0, "{} placements in {took:?}", owners.len());
}

/// Dynamic's probe volume (dynamic-cluster-light.md, "Probe volume") on
/// Coagulation: each shut cluster gets its own fine grid, the bake (off the
/// load) lands in under ten seconds, and base cluster 0 (else the shut
/// cluster with the most volume) has probes at both ends and is lit more at
/// the end its nearest open neighbour's doorway is on than at its back, from
/// the environment bouncing in. Writes the means to `dyn-gi.txt` in the temp
/// dir.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn coagulations_base_is_brighter_at_the_doorway_than_at_the_back() {
    use native_render::cluster_light::ClusterSet;
    use native_render::level_world::{clusters, gi_volume};
    let (mut map, files) = open("coagulation");
    let mut raw = Raw(files);
    let loaded = load::load_world(&mut map, &mut raw, 0, None).unwrap();
    let mut files = raw.0;
    let (_, inputs) = clusters::read(&mut map, &loaded.world, "coagulation", loaded.bsp, 0, None, [1.0; 3]).unwrap();
    let set = ClusterSet::new(&inputs.clusters);
    let (lights, interiors) = (set.lights(), set.interiors(gi_volume::INTERIOR_OPENNESS));
    let sun = native_render::sky_visibility::STAND_IN_SUN;
    let started = std::time::Instant::now();
    let volume = gi_volume::for_level(&mut map, &mut files, &loaded.world, &loaded.shaders, interiors.clone(), lights.clone(), sun, false)
        .expect("Coagulation has interior clusters and structure triangles");
    let total = started.elapsed();
    // Timed only in an optimised build: a test build runs the tracer
    // unoptimised, many times slower than the game.
    assert!(cfg!(debug_assertions) || volume.seconds < 10.0, "the bake took {:.2} s ({} probes in {} grids)", volume.seconds, volume.layout.total, volume.layout.boxes.len());

    // The same volume off the load: the load waits for no bake.
    let off_load = std::time::Instant::now();
    let background = gi_volume::for_level(&mut map, &mut files, &loaded.world, &loaded.shaders, interiors, lights, sun, true)
        .expect("the same volume, off the load");
    let returned = off_load.elapsed();
    assert!(!background.ready());
    while !background.ready() {
        background.poll(sun);
        assert!(off_load.elapsed().as_secs() < 300, "the bake lands");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let landed = off_load.elapsed();
    assert!(cfg!(debug_assertions) || landed.as_secs_f32() < 10.0 + returned.as_secs_f32(), "the off-load bake took {landed:?}");
    assert_eq!(background.probes(), volume.probes(), "the same probes as the load's own bake");

    // The base: cluster 0 where it is shut, else the shut cluster with the
    // most volume; and the open cluster nearest it.
    let cs = &inputs.clusters;
    let size = |b: [f32; 6]| (b[1] - b[0]) * (b[3] - b[2]) * (b[5] - b[4]);
    let shut = |i: usize| cs[i].openness < gi_volume::INTERIOR_OPENNESS && cs[i].bounds.is_some();
    let base = if shut(0) {
        (0, cs[0].bounds.unwrap())
    } else {
        (0..cs.len())
            .filter(|&i| shut(i))
            .map(|i| (i, cs[i].bounds.unwrap()))
            .max_by(|a, b| size(a.1).total_cmp(&size(b.1)))
            .expect("a shut cluster")
    };
    let centre = |b: [f32; 6]| [(b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0];
    let (cb, bb) = (centre(base.1), base.1);
    let gap = |o: [f32; 6]| (0..3).map(|k| (bb[2 * k] - o[2 * k + 1]).max(o[2 * k] - bb[2 * k + 1]).max(0.0).powi(2)).sum::<f32>();
    let door = (0..cs.len())
        .filter(|&i| cs[i].openness >= gi_volume::INTERIOR_OPENNESS)
        .filter_map(|i| cs[i].bounds)
        .min_by(|a, b| gap(*a).total_cmp(&gap(*b)))
        .expect("an open cluster");
    let co = centre(door);
    let (dx, dy) = (co[0] - cb[0], co[1] - cb[1]);
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (dx, dy) = (dx / len, dy / len);
    let reach = ((bb[1] - bb[0]) * dx.abs() + (bb[3] - bb[2]) * dy.abs()) / 2.0;

    // The base's own probes inside its bounds near the floor, by how far
    // towards the doorway they lie.
    let (grid, probes) = volume.cluster_probes(base.0 as u32).expect("the base has a grid");
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let (mut at_door, mut at_back) = (Vec::new(), Vec::new());
    for (i, probe) in probes.iter().enumerate().filter(|(_, p)| p.valid) {
        let p = grid.position(i);
        let inside = p[0] >= bb[0] && p[0] <= bb[1] && p[1] >= bb[2] && p[1] <= bb[3] && p[2] >= bb[4] && p[2] <= bb[4] + 3.0;
        if !inside {
            continue;
        }
        let t = ((p[0] - cb[0]) * dx + (p[1] - cb[1]) * dy) / reach.max(1e-3);
        let e = volume.irradiance(base.0 as u32, p, [0.0, 0.0, 1.0], [0.5, 0.6, 0.9], [3.0, 2.8, 2.4], 1.0, 1.0).map_or(0.0, luma);
        let _ = probe;
        if t > 0.33 {
            at_door.push(e);
        } else if t < -0.33 {
            at_back.push(e);
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    let (d, b) = (mean(&at_door), mean(&at_back));
    let _ = std::fs::write(
        std::env::temp_dir().join("dyn-gi.txt"),
        format!(
            "{} grids, {} probes, atlas {:?}, spacing {:.2}\nlooks and bake {total:?}, bake {:.2} s, {} inside solid or untraced; off the load: returned {returned:?}, landed {landed:?}\nbase cluster {} {:?}, doorway side {d:.3} ({} probes), back {b:.3} ({} probes)\nworld: {} vertices, {} triangles, {} clusters\n",
            volume.layout.boxes.len(), volume.layout.total, volume.layout.atlas, volume.layout.boxes.first().map_or(0.0, |b| b.grid.spacing),
            volume.seconds, volume.inside, base.0, bb, at_door.len(), at_back.len(),
            loaded.world.vertices.len(), loaded.world.indices.len() / 3, cs.len(),
        ),
    );
    assert!(!at_door.is_empty() && !at_back.is_empty(), "probes at both ends of the base: {} and {}", at_door.len(), at_back.len());
    assert!(d > b, "the doorway end ({d:.3}) is brighter than the back ({b:.3})");
}

/// The newest assembled image of store level `level` in the data root
/// (`$H2_DATA`, else the default `~/Library/Application Support/h2recomp/data`),
/// written out whole to a temp file: `<data>/store/images/<id>.{img,extents,entry}`
/// over the store's raw files (`<data>/tags/raw`).
fn store_level_file(level: &str) -> std::path::PathBuf {
    use tags::repo::skeleton::{Extents, Skeleton};
    let data = std::env::var_os("H2_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("Library/Application Support/h2recomp/data")
    });
    let images = data.join("store/images");
    let want = format!("\"level\":\"{level}\"");
    let entry = std::fs::read_dir(&images)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "entry"))
        .filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains(&want)))
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .unwrap_or_else(|| panic!("no image of {level} in {}", images.display()));
    let id = entry.file_stem().unwrap().to_string_lossy().into_owned();
    let skel = Skeleton::decode(&std::fs::read(images.join(format!("{id}.img"))).unwrap()).unwrap();
    let ext = Extents::parse(&std::fs::read_to_string(images.join(format!("{id}.extents"))).unwrap()).unwrap();
    let mut f = tags::repo::StoreFile::from_parts(&id, skel, ext, data.join("tags/raw")).unwrap();
    let path = std::env::temp_dir().join(format!("census-{level}-{}.map", std::process::id()));
    std::io::copy(&mut f, &mut File::create(&path).unwrap()).unwrap();
    eprintln!("{level}: image {id}");
    path
}

/// Converted Hang 'Em High's emitters under Dynamic's probe volume: the
/// blue strip lamp (`hangemhigh blue light`, a Halo 1 `sotr` with radiosity
/// power 100) and the glowing floor panels (`metal panels generator`, a
/// self-illuminated `senv`; a store converted before that rule gets the
/// converter's look here). Which clusters the strips sit in and their
/// openness (a grid only under `INTERIOR_OPENNESS`), the strips' traced
/// triangles and look, the emissive irradiance one unit in front of a
/// strip, the page against the emissive by distance to a strip, and at
/// night (`sun.time` 0) the floor's irradiance with the emitters and with
/// them zeroed, and the emissive grid's roughness and blotches with the
/// panels on and off ([`emissive_grid_stats`]). Needs the converted level in the store (`h2 import
/// halo1`, then a boot that assembles it) and the Halo 2 disc for the
/// shared maps. Writes the numbers to `dyn-h1-lamp.txt` in the temp dir.
#[test]
#[ignore = "needs the disc (H2_DISC) and converted hangemhigh in the store"]
fn hangemhighs_blue_lamp_lights_its_probes() {
    use native_render::cluster_light::ClusterSet;
    use native_render::level_world::{clusters, gi_volume, materials};
    let path = store_level_file("hangemhigh");
    let disc = std::path::PathBuf::from(std::env::var("H2_DISC").expect("H2_DISC"));
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc).unwrap())).unwrap();
    let part = iso.partition_offset();
    let mut files = ResourceFiles::new();
    let len = std::fs::metadata(&path).unwrap().len();
    files.set(ResourceFile::Local, Region { path: path.clone(), base: 0, length: len }).unwrap();
    for (sel, n) in [(ResourceFile::MainMenu, "mainmenu"), (ResourceFile::Shared, "shared"), (ResourceFile::SinglePlayerShared, "single_player_shared")] {
        if let Ok(e) = iso.find(&format!("maps/{n}.map")) {
            let base = part + u64::from(e.sector) * xiso::SECTOR;
            files.set(sel, Region { path: disc.clone(), base, length: e.size.into() }).unwrap();
        }
    }
    let mut map = Map::from_reader(BufReader::new(File::open(&path).unwrap())).unwrap();
    let mut raw = Raw(files);
    let loaded = load::load_world(&mut map, &mut raw, 0, None).unwrap();
    let mut files = raw.0;
    let (_, inputs) = clusters::read(&mut map, &loaded.world, "hangemhigh", loaded.bsp, 0, None, [1.0; 3]).unwrap();
    let set = ClusterSet::new(&inputs.clusters);
    let looks = materials::looks(&mut map, &mut files, &loaded.shaders);
    let name = |map: &Map<_>, id: TagId| map.tag(id).ok().and_then(|t| t.name.clone()).unwrap_or_default();
    let lamp: Vec<u16> = (0..loaded.shaders.len())
        .filter(|&m| name(&map, loaded.shaders[m]).ends_with("hangemhigh blue light"))
        .map(|m| m as u16)
        .collect();
    let mut out = String::new();
    use std::fmt::Write as _;
    for &m in &lamp {
        let params = materials::shader_params(&mut map, loaded.shaders[usize::from(m)]).ok().flatten();
        writeln!(out, "material {m} {}: look {:?}; params {params:?}", name(&map, loaded.shaders[usize::from(m)]), looks[usize::from(m)]).unwrap();
    }
    assert!(!lamp.is_empty(), "the lamp's shader is a BSP material");
    let mut looks = looks;
    // Hang 'Em High's glowing floor panels: a `senv` drawing its own
    // self-illumination map (h1-shaders.md, "Radiosity emitters"). A store
    // converted before that rule has no emission on it; give the look the
    // converter's (the disc's plasma on colour, one drawn unit on the
    // page's scale, times the mask's mean) so the numbers show the rule.
    let panel: Vec<u16> = (0..loaded.shaders.len())
        .filter(|&m| name(&map, loaded.shaders[m]).ends_with("metal panels generator"))
        .map(|m| m as u16)
        .collect();
    for &m in &panel {
        let look = &mut looks[usize::from(m)];
        let stored = look.emission.iter().any(|&e| e > 0.0);
        if !stored {
            // h1_convert::shad::lit_brightness of the glow mask (the last map).
            let mask = native_render::load::shader_bitmaps(&mut map, loaded.shaders[usize::from(m)]).ok().and_then(|(_, b)| b.last().copied());
            let glow = mask.and_then(|id| native_render::load::decode_first(&mut map, &mut files, id)).map_or(0.0, |img| {
                let lit: Vec<u8> = img.rgba.chunks_exact(4).map(|t| t[0].max(t[1]).max(t[2])).filter(|&c| c >= 51).collect();
                lit.iter().map(|&c| f32::from(c) / 255.0).sum::<f32>() / lit.len().max(1) as f32
            });
            let colour = [0.776f32, 1.0, 0.973];
            look.emission = colour.map(|c| c * glow * 0.5);
            look.bake_power = glow * 0.5;
        }
        writeln!(out, "material {m} {}: look {:?} ({})", name(&map, loaded.shaders[usize::from(m)]), looks[usize::from(m)], if stored { "stored" } else { "the converter's rule, the store predates it" }).unwrap();
        let (_, bitmaps) = native_render::load::shader_bitmaps(&mut map, loaded.shaders[usize::from(m)]).unwrap();
        for id in bitmaps {
            let Some(img) = native_render::load::decode_first(&mut map, &mut files, id) else { continue };
            let texels: Vec<&[u8]> = img.rgba.chunks_exact(4).collect();
            let lit: Vec<&&[u8]> = texels.iter().filter(|t| t[..3].iter().any(|&c| c >= 51)).collect();
            let mean = |s: &[&[u8]], k: usize| s.iter().map(|t| f32::from(t[k]) / 255.0).sum::<f32>() / s.len().max(1) as f32;
            let lit_mean: [f32; 4] = std::array::from_fn(|k| lit.iter().map(|t| f32::from(t[k]) / 255.0).sum::<f32>() / lit.len().max(1) as f32);
            writeln!(out, "  bitmap {} {}x{}: mean rgba {:.3} {:.3} {:.3} {:.3}; {:.1}% texels lit (a channel >= 0.2), their mean {lit_mean:.3?}", name(&map, id), img.width, img.height, mean(&texels, 0), mean(&texels, 1), mean(&texels, 2), mean(&texels, 3), 100.0 * lit.len() as f32 / texels.len().max(1) as f32).unwrap();
        }
    }
    let strips: Vec<_> = loaded.world.transparents.iter().filter(|t| lamp.contains(&t.material)).collect();
    let opaque = loaded.world.draws.iter().filter(|d| lamp.contains(&d.material)).count();
    for (m, l) in looks.iter().enumerate() {
        let tris = loaded.world.draws.iter().filter(|d| usize::from(d.material) == m).map(|d| d.index_count / 3).sum::<u32>();
        writeln!(out, "  material {m}: {} ({tris} opaque triangles), emission {:.3?}", name(&map, loaded.shaders[m]), l.emission).unwrap();
    }
    writeln!(out, "{} transparent parts, {opaque} opaque draws of it", strips.len()).unwrap();
    let traced = gi_volume::glowing_transparents(&loaded.world, &looks);
    let lamp_tris: Vec<_> = traced.iter().filter(|(_, m)| lamp.contains(&(*m as u16))).collect();
    writeln!(out, "{} traced lamp triangles ({} glowing transparent triangles in all)", lamp_tris.len(), traced.len()).unwrap();
    let cs = &inputs.clusters;
    let mut owners: Vec<u32> = strips.iter().filter_map(|t| match t.owner { Owner::Cluster(c) => Some(c), _ => None }).collect();
    owners.sort_unstable();
    owners.dedup();
    for &c in &owners {
        let k = &cs[c as usize];
        writeln!(out, "strip cluster {c}: openness {:.3}, grid {}", k.openness, k.openness < gi_volume::INTERIOR_OPENNESS).unwrap();
    }
    let interiors = set.interiors(gi_volume::INTERIOR_OPENNESS);
    writeln!(out, "{} of {} clusters get a grid", interiors.len(), cs.len()).unwrap();
    let sun = native_render::sky_visibility::STAND_IN_SUN;
    let volume = gi_volume::GiVolume::build(&loaded.world, interiors, looks.clone(), set.lights(), sun);
    // One unit in front of each strip's first triangle, facing it, and
    // the same spot a unit lower facing up (the floor beside a wall lamp).
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let w = &loaded.world;
    let (mut front, mut floor, mut most, mut none, mut probed) = (0.0f32, 0.0f32, 0.0f32, 0usize, 0usize);
    for s in &strips {
        let Owner::Cluster(cluster) = s.owner else { continue };
        let Some(idx) = w.indices.get(s.first_index as usize..s.first_index as usize + 3) else { continue };
        let v: Vec<_> = idx.iter().map(|&i| w.vertices[i as usize]).collect();
        let c: [f32; 3] = std::array::from_fn(|k| (v[0].position[k] + v[1].position[k] + v[2].position[k]) / 3.0);
        let n: [f32; 3] = std::array::from_fn(|k| v[0].normal[k] + v[1].normal[k] + v[2].normal[k]);
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        let n = n.map(|x| x / l);
        let p: [f32; 3] = std::array::from_fn(|k| c[k] + n[k]);
        let at = |p: [f32; 3], n: [f32; 3], gain: f32| volume.as_ref().and_then(|v| v.irradiance(cluster, p, n, [0.0; 3], [0.0; 3], 0.0, gain));
        let toward = n.map(|x| -x);
        let low = [p[0], p[1], p[2] - 1.0];
        match (at(p, toward, 1.0), at(p, toward, 0.0), at(low, [0.0, 0.0, 1.0], 1.0), at(low, [0.0, 0.0, 1.0], 0.0)) {
            (Some(a), Some(b), Some(c2), Some(d)) => {
                probed += 1;
                front += luma(a) - luma(b);
                floor += luma(c2) - luma(d);
                most = most.max(luma(a) - luma(b));
            }
            _ => none += 1,
        }
    }
    let k = probed.max(1) as f32;
    writeln!(out, "emissive irradiance (luma, page units) 1 unit in front of a strip: mean {:.4}, max {most:.4}; floor below: mean {:.4}; over {probed} strips, {none} strips with no grid", front / k, floor / k).unwrap();
    // What the converted page already holds near the strips: the page's
    // texel under each lit vertex, by its distance to the nearest strip
    // triangle's centre.
    let centres: Vec<[f32; 3]> = lamp_tris
        .iter()
        .map(|(t, _)| std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.0))
        .collect();
    let bins = page_against_emissive(&mut map, &mut files, &loaded, volume.as_ref(), &centres);
    // The compact patches Dynamic lights as glow lights.
    let tris: Vec<_> = lamp_tris.iter().map(|(t, _)| t).collect();
    let tri_regions = render_bridge::native_lights::glow::regions(
        &tris.iter().map(|t| render_bridge::native_lights::glow::GlowTriangle { shader: 0, node: 0, corners: **t }).collect::<Vec<_>>(),
        &[frame_scene::NodeMatrix::IDENTITY],
    );
    let radii: Vec<String> = tri_regions.iter().map(|r| format!("{:.2}/{:.3}", r.radius, r.area)).collect();
    writeln!(out, "lamp regions (radius/area): {}", radii.join(" ")).unwrap();
    let patches = crate::native_glow_lights::structure::patches(&mut map, &mut files, loaded.bsp, &loaded.world, &loaded.shaders);
    let mut glows = Vec::new();
    patches.gather(&owners.iter().map(|&c| c as u16).collect::<Vec<_>>(), 2.0, &mut glows);
    writeln!(out, "{} glow lights from the BSP's patches: {:?}", glows.len(), glows.iter().map(|g| (g.origin, g.radius, g.colour)).collect::<Vec<_>>()).unwrap();
    for b in &bins {
        writeln!(out, "within {} of a strip: {b}", b.edge).unwrap();
    }
    // Night (`render.param sun.time 0`, midnight): the moon in the sun's
    // place, the night's sky. At a floor point a unit from a strip, on a
    // glowing panel and at a floor point a unit from one: the probes'
    // irradiance with the emitters and with them zeroed, the emissive
    // alone (the least Dynamic's page-mixed stage keeps there) and the page.
    let night = native_render::day_cycle::night_light(0.0, &native_render::day_cycle::world());
    let day = &inputs.day;
    let sky = night.mix(day.hemisphere[0], night.sky_hemi[0]);
    let moon: [f32; 3] = std::array::from_fn(|k| day.light[k] * night.moon[k]);
    writeln!(out, "night at sun.time 0: share {:.2}, sky {sky:.3?}, moon {moon:.3?}", night.night).unwrap();
    let up = |t: &[[f32; 3]; 3]| {
        let (a, b) = ([0, 1, 2].map(|k| t[1][k] - t[0][k]), [0, 1, 2].map(|k| t[2][k] - t[0][k]));
        let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        (l > 1e-6 && c[2] / l > 0.9, 0.5 * l)
    };
    let centre = |t: &[[f32; 3]; 3]| -> [f32; 3] { std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.0) };
    let tri_of = |s: &[u32]| [0, 1, 2].map(|k| w.vertices[s[k] as usize].position);
    // Up-facing opaque triangles: (material, cluster, corners).
    let mut floor_tris = Vec::new();
    for d in &w.draws {
        let Owner::Cluster(c) = d.owner else { continue };
        for s in w.indices[d.first_index as usize..(d.first_index + d.index_count) as usize].chunks_exact(3) {
            let t = tri_of(s);
            if up(&t).0 {
                floor_tris.push((d.material, c, t));
            }
        }
    }
    let panel_tris: Vec<_> = floor_tris.iter().filter(|(m, _, _)| panel.contains(m)).collect();
    let all_panel = w.draws.iter().filter(|d| panel.contains(&d.material)).map(|d| d.index_count / 3).sum::<u32>();
    writeln!(out, "{} panel triangles, {} facing up, {:.2} units² up", all_panel, panel_tris.len(), panel_tris.iter().map(|(_, _, t)| up(t).1).sum::<f32>()).unwrap();
    let dist = |p: [f32; 3], to: &[[f32; 3]]| to.iter().map(|c| (0..3).map(|k| (c[k] - p[k]).powi(2)).sum::<f32>()).fold(f32::INFINITY, f32::min).sqrt();
    let panel_centres: Vec<[f32; 3]> = panel_tris.iter().map(|(_, _, t)| centre(t)).collect();
    // Floor points by what lights them: the night irradiance's luma with
    // the emitters and zeroed, the emissive alone and how many points it
    // misses (no probe term: a wall between).
    let floor_band = |what: &str, pick: &dyn Fn(u16, [f32; 3]) -> bool, out: &mut String| {
        let (mut n, mut with, mut without, mut em, mut dark) = (0usize, 0.0f32, 0.0f32, [0.0f32; 3], 0usize);
        for (m, c, t) in &floor_tris {
            let p = centre(t);
            if !pick(*m, p) {
                continue;
            }
            let at = |sky: [f32; 3], sun: [f32; 3], b: f32, gain: f32| volume.as_ref().and_then(|v| v.irradiance(*c, p, [0.0, 0.0, 1.0], sky, sun, b, gain));
            let (Some(a), Some(b), Some(e)) = (at(sky, moon, 1.0, 1.0), at(sky, moon, 1.0, 0.0), at([0.0; 3], [0.0; 3], 0.0, 1.0)) else { continue };
            n += 1;
            with += luma(a);
            without += luma(b);
            for k in 0..3 {
                em[k] += e[k];
            }
            dark += usize::from(luma(e) < 1e-3);
        }
        let k = n.max(1) as f32;
        writeln!(out, "{what}: {n} points, night luma {:.4} with emitters, {:.4} zeroed; emissive alone {:.3?}; {dark} points it misses", with / k, without / k, em.map(|x| x / k)).unwrap();
    };
    floor_band("floor 0.75 to 1.25 from a strip", &|m, p| !panel.contains(&m) && (0.75..1.25).contains(&dist(p, &centres)), &mut out);
    floor_band("on a glowing panel", &|m, _| panel.contains(&m), &mut out);
    floor_band("floor 0.5 to 1.5 from a panel, 3 from a strip", &|m, p| !panel.contains(&m) && (0.5..1.5).contains(&dist(p, &panel_centres)) && dist(p, &centres) > 3.0, &mut out);
    floor_band("floor 4 from either", &|m, p| !panel.contains(&m) && dist(p, &panel_centres) > 4.0 && dist(p, &centres) > 4.0, &mut out);
    // The panels' own share: the same bake with their emission zeroed.
    let mut dark_panels = looks.clone();
    for &m in &panel {
        dark_panels[usize::from(m)].emission = [0.0; 3];
    }
    let without_panels = gi_volume::GiVolume::build(&loaded.world, set.interiors(gi_volume::INTERIOR_OPENNESS), dark_panels, set.lights(), sun);
    let emitters: Vec<[f32; 3]> = centres.iter().chain(&panel_centres).copied().collect();
    if let Some(v) = &volume {
        writeln!(out, "emissive grid, panels on: {}", emissive_grid_stats(v, 0, &emitters)).unwrap();
    }
    if let Some(v) = &without_panels {
        writeln!(out, "emissive grid, panels off: {}", emissive_grid_stats(v, 0, &emitters)).unwrap();
    }
    // A glowing floor panel lights what stands over it, not the floor
    // beside it (no surface in its plane faces it): half a unit over each,
    // facing down, and a unit over, facing sideways.
    for (what, lift, facing) in [("half a unit over a panel, facing down", 0.5f32, [0.0f32, 0.0, -1.0]), ("a unit over a panel, facing sideways", 1.0, [1.0, 0.0, 0.0])] {
        let (mut n, mut a, mut b) = (0usize, 0.0f32, 0.0f32);
        for (m, c, t) in &floor_tris {
            if !panel.contains(m) {
                continue;
            }
            let q = centre(t);
            let p = [q[0], q[1], q[2] + lift];
            let em = |v: &Option<gi_volume::GiVolume>| v.as_ref().and_then(|v| v.irradiance(*c, p, facing, [0.0; 3], [0.0; 3], 0.0, 1.0)).map_or(0.0, luma);
            n += 1;
            a += em(&volume);
            b += em(&without_panels);
        }
        let k = n.max(1) as f32;
        writeln!(out, "{what}: {n} points, emissive luma {:.4} with the panels, {:.4} without", a / k, b / k).unwrap();
    }
    eprint!("{out}");
    let _ = std::fs::write(std::env::temp_dir().join("dyn-h1-lamp.txt"), &out);
    let _ = std::fs::remove_file(&path);
}

/// One distance band of [`page_against_emissive`]: the page's mean texel
/// and the probes' mean emissive irradiance (page units, `dynamic.gi`
/// gain 1) at the points in it, and how many points Dynamic's page-mixed stage
/// lifts to the emissive (luma above the page's).
struct Band {
    edge: f32,
    points: usize,
    page: [f64; 3],
    emissive: [f64; 3],
    lifted: usize,
}

impl std::fmt::Display for Band {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.points.max(1) as f64;
        let [p, e] = [self.page, self.emissive].map(|c| c.map(|x| x / n));
        write!(
            f,
            "{} points, page {:.3} {:.3} {:.3}, emissive {:.3} {:.3} {:.3}, {} lifted ({:.1}%)",
            self.points, p[0], p[1], p[2], e[0], e[1], e[2], self.lifted, 100.0 * self.lifted as f64 / n
        )
    }
}

/// The page under four interior points of every lit opaque triangle (a
/// chart's edge texels are its gutter) against the probe volume's emissive
/// irradiance there on the triangle's normal, banded by distance to the
/// nearest of `near` (one band for all when `near` is empty).
fn page_against_emissive(
    map: &mut Map<BufReader<File>>,
    files: &mut ResourceFiles,
    loaded: &load::LoadedWorld,
    volume: Option<&native_render::level_world::gi_volume::GiVolume>,
    near: &[[f32; 3]],
) -> Vec<Band> {
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let edges: &[f32] = if near.is_empty() { &[f32::INFINITY] } else { &[0.25, 0.5, 1.0, 2.0, 4.0, f32::INFINITY] };
    let mut bands: Vec<Band> = edges.iter().map(|&edge| Band { edge, points: 0, page: [0.0; 3], emissive: [0.0; 3], lifted: 0 }).collect();
    let bitmap = loaded.lightmap_bitmap.and_then(|id| match tags::DecodedTag::read(map, id).ok()?.data {
        tags::TagData::Bitmap(b) => Some(b),
        _ => None,
    });
    let w = &loaded.world;
    let mut pages = HashMap::new();
    for d in &w.draws {
        let (Some(key), Owner::Cluster(cluster)) = (d.lightmap, d.owner) else { continue };
        let page = pages.entry(key).or_insert_with(|| {
            let image = bitmap.as_ref()?.images.get(usize::from(key.page))?;
            let palette = native_render::load::page_palette(&loaded.palettes, key).ok()?;
            native_render::load::decode_lightmap(image, palette, files, false).ok()
        });
        let Some(page) = page.as_ref() else { continue };
        for t in w.indices[d.first_index as usize..(d.first_index + d.index_count) as usize].chunks_exact(3) {
            let v = [0, 1, 2].map(|k| &w.vertices[t[k] as usize]);
            for bary in [[1.0f32 / 3.0; 3], [0.6, 0.2, 0.2], [0.2, 0.6, 0.2], [0.2, 0.2, 0.6]] {
                let at = |f: &dyn Fn(usize) -> [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| (0..3).map(|j| bary[j] * f(j)[k]).sum()) };
                let pos = at(&|j| v[j].position);
                let n = at(&|j| v[j].normal);
                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
                let n = n.map(|x| x / l);
                let uv: [f32; 2] = std::array::from_fn(|k| (0..3).map(|j| bary[j] * v[j].lightmap_uv[k]).sum());
                let dist = near
                    .iter()
                    .map(|c| (0..3).map(|k| (c[k] - pos[k]).powi(2)).sum::<f32>())
                    .fold(f32::INFINITY, f32::min)
                    .sqrt();
                let x = ((uv[0] * page.width as f32) as u32).min(page.width - 1);
                let y = ((uv[1] * page.height as f32) as u32).min(page.height - 1);
                let texel: [f32; 3] = std::array::from_fn(|k| f32::from(page.rgba[((y * page.width + x) * 4) as usize + k]) / 255.0);
                let em = volume.and_then(|v| v.irradiance(cluster, pos, n, [0.0; 3], [0.0; 3], 0.0, 1.0)).unwrap_or([0.0; 3]);
                let b = &mut bands[edges.iter().position(|&e| dist < e).unwrap_or(edges.len() - 1)];
                b.points += 1;
                for k in 0..3 {
                    b.page[k] += f64::from(texel[k]);
                    b.emissive[k] += f64::from(em[k]);
                }
                b.lifted += usize::from(luma(em) > luma(texel));
            }
        }
    }
    bands
}

/// Dynamic's page-mixed stage keeps the probes' emissive where it is above
/// the page (dynamic-cluster-light.md, "Emissive past the page"). On Halo 2
/// levels, whose bakes hold their glowing surfaces' light, that lifts few
/// points: the share each of `LEVELS` lifts, with the page and the emissive
/// means, to `dyn-emissive-h2.txt` in the temp dir.
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn halo2s_pages_already_hold_their_emissive_light() {
    use native_render::cluster_light::ClusterSet;
    use native_render::level_world::{clusters, gi_volume};
    use std::fmt::Write as _;
    const LEVELS: [&str; 2] = ["lockout", "midship"];
    let mut out = String::new();
    for level in LEVELS {
        let (mut map, files) = open(level);
        let mut raw = Raw(files);
        let loaded = load::load_world(&mut map, &mut raw, 0, None).unwrap();
        let mut files = raw.0;
        let (_, inputs) = clusters::read(&mut map, &loaded.world, level, loaded.bsp, 0, None, [1.0; 3]).unwrap();
        let set = ClusterSet::new(&inputs.clusters);
        let sun = native_render::sky_visibility::STAND_IN_SUN;
        let volume = gi_volume::for_level(&mut map, &mut files, &loaded.world, &loaded.shaders, set.interiors(gi_volume::INTERIOR_OPENNESS), set.lights(), sun, false);
        for b in page_against_emissive(&mut map, &mut files, &loaded, volume.as_ref(), &[]) {
            writeln!(out, "{level}: {b}").unwrap();
            assert!((b.lifted as f64) < 0.05 * b.points as f64, "{level}: {b}");
        }
    }
    eprint!("{out}");
    let _ = std::fs::write(std::env::temp_dir().join("dyn-emissive-h2.txt"), &out);
}

/// The emissive term of cluster `cluster`'s probes in `volume`: its luma
/// (the probe's mean radiance) in valid probes and in those inside solid,
/// how rough it is between neighbours (the mean difference from the six
/// axis neighbours' mean over the mean, among lit probes, luma above
/// 0.02), how many lit probes stand above three times their neighbours'
/// mean (a blotch), and the lit probes more than 4 units from every point
/// of `emitters`.
fn emissive_grid_stats(volume: &native_render::level_world::gi_volume::GiVolume, cluster: u32, emitters: &[[f32; 3]]) -> String {
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let Some((grid, probes)) = volume.cluster_probes(cluster) else { return "no grid".into() };
    let l: Vec<f32> = probes.iter().map(|p| luma(p.emissive.0[0].map(|c| c * 0.282_094_8))).collect();
    let (mut valid, mut inside, mut lv, mut li) = (0usize, 0usize, 0.0f32, 0.0f32);
    let (mut lit, mut rough, mut blotch, mut far, mut far_max, mut lit_sum) = (0usize, 0.0f32, 0usize, 0usize, 0.0f32, 0.0f32);
    let [dx, dy, dz] = grid.dims;
    for z in 0..dz {
        for y in 0..dy {
            for x in 0..dx {
                let i = grid.index(x, y, z);
                if !probes[i].valid {
                    inside += 1;
                    li += l[i];
                    continue;
                }
                valid += 1;
                lv += l[i];
                if l[i] <= 0.02 {
                    continue;
                }
                lit += 1;
                lit_sum += l[i];
                let mut nbr = Vec::new();
                for (ax, d) in [(0usize, -1i64), (0, 1), (1, -1), (1, 1), (2, -1), (2, 1)] {
                    let mut at = [x as i64, y as i64, z as i64];
                    at[ax] += d;
                    if at.iter().zip(grid.dims).any(|(&a, n)| a < 0 || a >= n as i64) {
                        continue;
                    }
                    let j = grid.index(at[0] as usize, at[1] as usize, at[2] as usize);
                    if probes[j].valid {
                        nbr.push(l[j]);
                    }
                }
                if !nbr.is_empty() {
                    let m = nbr.iter().sum::<f32>() / nbr.len() as f32;
                    rough += (l[i] - m).abs();
                    blotch += usize::from(l[i] > 3.0 * m);
                }
                let p = grid.position(i);
                let d = emitters.iter().map(|c| (0..3).map(|k| (c[k] - p[k]).powi(2)).sum::<f32>()).fold(f32::INFINITY, f32::min).sqrt();
                if d > 4.0 {
                    far += 1;
                    far_max = far_max.max(l[i]);
                }
            }
        }
    }
    format!(
        "{valid} valid probes, mean {:.4}; {inside} inside solid, mean {:.4}; {lit} lit, roughness {:.2}, {blotch} blotches; {far} lit over 4 from an emitter, the brightest {far_max:.3}",
        lv / valid.max(1) as f32,
        li / inside.max(1) as f32,
        rough / lit_sum.max(1e-6),
    )
}
