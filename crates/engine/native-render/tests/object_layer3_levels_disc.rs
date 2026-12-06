//! Layer 3 of an object material per shader level on the retail disc
//! (`H2_DISC`; run with `cargo xtask test -p native-render --disc -E
//! 'test(object_layer3_levels)'`). An item draws the level its `+0x15`
//! names (`0x0001bf50`, `0x00041040`), and a level's layer-3 pass can be
//! another pass: on `06a_sentinelwalls` the dervish (template
//! `tex_bump_env_clamped`) draws `lightmap_env` at level 0 with depth
//! function EQUAL over layer 1's depth, and `lightmap_tex_env_clamped`
//! writing its own depth, with no layer-1 pass, at every later level. The
//! Elite (`tex_bump_env_illum_two_change_color`) draws over layer 1's depth
//! at levels 0 and 1 and writes its own from level 2.
#![cfg(feature = "gpu")]

use std::io::{BufReader, Cursor};

use native_render::object_program::{object_layer3_at, object_layer3_levels, object_pass_state};
use tags::material::ShaderLibrary;

/// One shader's layer-3 states per level: (level, implementation, depth
/// write, depth function).
type Levels = Vec<(usize, usize, bool, wgpu::CompareFunction)>;

fn shaders_named(want: &str) -> Vec<(String, String, Levels)> {
    let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.rsplit(['/', '\\']).next() == Some("06a_sentinelwalls.map"))
        .expect("06a_sentinelwalls.map on the disc");
    let mut m = map::Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
    let mut lib = ShaderLibrary::read(&mut m).unwrap();
    let shaders: Vec<_> = m
        .tags()
        .iter()
        .filter(|t| t.group.0 == *b"shad" && t.name.as_deref().is_some_and(|n| n.contains(want)))
        .map(|t| (t.id, t.name.clone().unwrap()))
        .collect();
    let mut out = Vec::new();
    for (id, name) in shaders {
        let Ok(material) = lib.material(id, None) else { continue };
        let template = m.tag(material.template).ok().and_then(|t| t.name.clone()).unwrap_or_default();
        let mut levels = Levels::new();
        for level in object_layer3_levels(&material) {
            let Ok(pass) = object_layer3_at(&material, level) else { continue };
            for imp in &pass.implementations {
                if let Ok(state) = object_pass_state(imp) {
                    levels.push((level, imp.index, state.depth_write, state.depth_compare));
                }
            }
        }
        out.push((name, template, levels));
    }
    out
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn object_layer3_levels_of_the_dervish_draw_their_own_pass() {
    let dervish = shaders_named("dervish");
    assert!(!dervish.is_empty(), "the dervish's shaders are in the map");
    let mut seen = 0;
    for (name, template, levels) in &dervish {
        eprintln!("{name} [{template}]: {levels:?}");
        if !template.ends_with("tex_bump_env_clamped") {
            continue;
        }
        seen += 1;
        let first = levels.iter().filter(|l| l.0 == 0);
        for &(_, n, write, func) in first {
            assert_eq!((write, func), (false, wgpu::CompareFunction::Equal), "{name} level 0 implementation {n} draws over layer 1's depth");
        }
        let later: Vec<_> = levels.iter().filter(|l| l.0 > 0).collect();
        assert!(!later.is_empty(), "{name} has a layer 3 past level 0");
        for &&(level, n, write, func) in &later {
            assert!(write, "{name} level {level} implementation {n} writes its own depth");
            assert_ne!(func, wgpu::CompareFunction::Equal, "{name} level {level} implementation {n} is not EQUAL");
        }
    }
    assert!(seen > 0, "a tex_bump_env_clamped dervish shader");
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn object_layer3_levels_of_the_elite_keep_their_own_states() {
    let elite = shaders_named("\\elite\\");
    let mut seen = 0;
    for (name, template, levels) in &elite {
        if !template.ends_with("tex_bump_env_illum_two_change_color") {
            continue;
        }
        seen += 1;
        assert!(levels.iter().any(|l| l.0 >= 2), "{name} has levels past 1");
        for &(level, n, write, func) in levels {
            // Levels 0 and 1 draw over layer 1's depth; 2 and 3 write
            // their own.
            let want = if level < 2 { (false, wgpu::CompareFunction::Equal) } else { (true, wgpu::CompareFunction::LessEqual) };
            assert_eq!((write, func), want, "{name} level {level} implementation {n}");
        }
    }
    assert!(seen > 0, "an Elite shader of the change-color template");
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn object_layer3_levels_of_the_dervish_have_their_vertex_programs_read() {
    use native_render::object_program_gpu::object_vertex_shaders;
    let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.rsplit(['/', '\\']).next() == Some("06a_sentinelwalls.map"))
        .expect("06a_sentinelwalls.map on the disc");
    let mut m = map::Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
    let mut lib = ShaderLibrary::read(&mut m).unwrap();
    let ids: Vec<_> = m
        .tags()
        .iter()
        .filter(|t| t.group.0 == *b"shad" && t.name.as_deref().is_some_and(|n| n.ends_with("dervish_cloth")))
        .map(|t| t.id)
        .collect();
    assert!(!ids.is_empty());
    for id in ids {
        let material = lib.material(id, None).unwrap();
        let read: std::collections::HashSet<_> = object_vertex_shaders(&material).collect();
        let later = material
            .layers
            .iter()
            .filter(|l| l.layer == 3 && l.lod > 0)
            .flat_map(|l| &l.passes)
            .flat_map(|p| &p.implementations)
            .filter_map(|i| i.vertex_shader)
            .collect::<Vec<_>>();
        assert!(!later.is_empty(), "the dervish's cloth has layer 3 past level 0");
        assert!(later.iter().all(|vs| read.contains(vs)), "every level's layer-3 vertex program is read");
    }
}
