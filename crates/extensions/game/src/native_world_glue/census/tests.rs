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
    let loaded = load::load_world(&mut map, &mut raw, 0).unwrap();
    let mut files = raw.0;
    let name = |map: &Map<_>, m: u16| map.tag(loaded.shaders[usize::from(m)]).ok().and_then(|t| t.name.clone()).unwrap_or_default();
    let is_glass = |n: &str| n.ends_with("glass_basic") || n.ends_with("glass_interior");
    let scene: Vec<u32> = (0..256u32).map(|i| 0xff00_0000 | i * 0x0001_0101).collect();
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
