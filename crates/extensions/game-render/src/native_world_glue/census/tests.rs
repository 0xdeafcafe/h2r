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
