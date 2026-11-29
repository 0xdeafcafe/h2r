//! The scene load over built maps: no game data.

use super::*;
use scenario_edit::fixture;
use std::io::Cursor;
use std::sync::Arc;

pub(crate) type Src = Cursor<Arc<[u8]>>;

pub(crate) fn sources(bytes: Vec<u8>) -> Sources<Src> {
    let length = bytes.len() as u64;
    Sources {
        map: Part { name: "test.map".into(), reader: Cursor::new(Arc::from(bytes)), base: 0, length },
        shared: None,
        single_player_shared: None,
    }
}

/// The textured fixture's floor: one cluster, two triangles in one opaque
/// draw, its base map's colour and its lightmap page through the palette.
#[test]
fn the_textured_floor_loads_with_its_base_map_and_lightmap_page() {
    let scene = load(sources(fixture::fixture_with_textured_bsp())).unwrap();
    assert_eq!(scene.stats.problems, Vec::<String>::new());
    assert_eq!((scene.stats.bsps, scene.stats.sections, scene.stats.failed_sections), (1, 1, 0));
    assert_eq!((scene.vertices.len(), scene.indices.len(), scene.stats.triangles), (4, 6, 2));
    assert_eq!(scene.draws.len(), 1);
    let d = scene.draws[0];
    assert!(!d.transparent);
    assert_eq!((d.first, d.count), (0, 6));
    assert!(d.base_map > UNLIT && d.lightmap > UNLIT, "{d:?}");
    let base = &scene.textures[d.base_map as usize];
    assert_eq!((base.width, base.height), (4, 4));
    assert_eq!(base.levels[0], fixture::TEX_BASE_RGBA.repeat(16));
    let page = &scene.textures[d.lightmap as usize];
    let c = fixture::TEX_PAGE_COLOR;
    let grey = [(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8];
    assert_eq!(page.levels[0], grey.repeat(16));
    assert_eq!((scene.stats.base_maps, scene.stats.lightmap_pages), (1, 1));
    let f = fixture::TEX_FLOOR;
    assert_eq!(scene.bounds, ([0.0, 0.0, 0.0], [f, f, 0.0]));
    let half = |v: &Vertex| v.lightmap_uv.iter().all(|c| (c - 0.5).abs() < 1e-3);
    assert!(scene.vertices.iter().all(half), "{:?}", scene.vertices);
}

/// A map whose scenario names no BSP has nothing to draw.
#[test]
fn a_scenario_without_a_bsp_is_an_error() {
    let err = load(sources(fixture::fixture())).unwrap_err();
    assert!(err.contains("no structure BSP"), "{err}");
}

#[test]
fn a_map_that_does_not_open_is_an_error() {
    let err = load(sources(b"not a map".to_vec())).unwrap_err();
    assert!(err.starts_with("test.map did not open"), "{err}");
}

fn level(level: u32, size: u32, value: u8) -> assets::Level {
    assets::Level { face: 0, level, width: size, height: size, depth: 1, rgba: vec![value; (size * size * 4) as usize] }
}

/// The chain is kept largest first, each level half the last; levels over
/// the limit are dropped from the top, and a level out of step ends it.
#[test]
fn texture_chains_halve_and_respect_the_limit() {
    let t = Texture::from_levels(vec![level(1, 2, 2), level(0, 4, 1), level(2, 1, 3)], 8).unwrap();
    assert_eq!((t.width, t.height, t.levels.len()), (4, 4, 3));
    assert_eq!(t.levels[2], vec![3; 4]);
    let capped = Texture::from_levels(vec![level(0, 4, 1), level(1, 2, 2), level(2, 1, 3)], 2).unwrap();
    assert_eq!((capped.width, capped.levels.len()), (2, 2));
    let broken = Texture::from_levels(vec![level(0, 4, 1), level(1, 3, 2)], 8).unwrap();
    assert_eq!(broken.levels.len(), 1);
    assert!(Texture::from_levels(vec![level(0, 4, 1)], 2).is_none(), "nothing fits");
    let mut cube = level(0, 4, 1);
    cube.face = 1;
    assert!(Texture::from_levels(vec![cube], 8).is_none(), "no first face");
}

/// A P8 page's index goes through its palette (A8R8G8B8 to RGBA).
#[test]
fn a_page_goes_through_its_palette() {
    let mut palette = [0u32; 256];
    palette[7] = 0x80ff_0001;
    let t = Texture { width: 1, height: 1, levels: vec![vec![7, 7, 7, 255]] }.through_palette(&palette);
    assert_eq!(t.levels[0], vec![0xff, 0, 1, 0x80]);
}

#[test]
fn a_placement_moves_by_its_rows() {
    let p = Placement { basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], position: [10.0, 0.0, 1.0] };
    assert_eq!(p.point([1.0, 2.0, 3.0]), [8.0, 1.0, 4.0]);
    assert_eq!(Placement::IDENTITY.point([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
}

#[test]
fn base_map_names() {
    assert!(is_base_map_name("levels\\test\\bitmaps\\floor"));
    for other in ["shaders\\default_bitmaps\\bitmaps\\gray_50_percent", "x\\wall_bump", "x\\detail_maps\\grit", "x\\metal_cc"] {
        assert!(!is_base_map_name(other), "{other}");
    }
}
