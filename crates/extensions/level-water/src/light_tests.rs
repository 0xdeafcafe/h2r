use level_packs::water_authored::{Placed, surface_of};
use level_packs::water_pack::{Look, Pack};

use super::*;
use crate::h2::{page_code, plain_look};

const DARK: LightmapKey = LightmapKey { page: 0, palette: None };
const BRIGHT: LightmapKey = LightmapKey { page: 1, palette: None };
const LOST: LightmapKey = LightmapKey { page: 2, palette: None };

fn page(key: LightmapKey) -> Option<Image> {
    match key {
        DARK => Some(Image::solid([32, 32, 32, 255])),
        BRIGHT => Some(Image::solid([128, 128, 128, 255])),
        _ => None,
    }
}

/// How bright the ground those pages light is drawn: twice the page, taken
/// from the screen's values to light.
fn drawn(value: f32) -> f32 {
    (2.0 * value / 255.0) * (2.0 * value / 255.0)
}

/// Level floors, each from one corner to another at a height, facing up.
fn floors(of: &[([f32; 2], [f32; 2], f32, Option<LightmapKey>)]) -> Baked {
    let (mut vertices, mut indices, mut parts) = (Vec::new(), Vec::new(), Vec::new());
    for &(lo, hi, z, key) in of {
        let first = vertices.len() as u32;
        for [x, y] in [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]] {
            vertices.push(WorldVertex { position: [x, y, z], normal: [0.0, 0.0, 1.0], lightmap_uv: [0.5; 2], ..WorldVertex::default() });
        }
        parts.push((key, indices.len() as u32, 6));
        indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    Baked::of(&vertices, &indices, parts, &page)
}

fn square(half: f32, z: f32) -> [Point; 4] {
    [[-half, -half, z], [half, -half, z], [half, half, z], [-half, half, z]]
}

fn near_to(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn water_has_the_light_of_the_ground_it_lies_on() {
    let baked = floors(&[([-20.0, -20.0], [20.0, 20.0], 0.0, Some(DARK))]);
    let map = LightMap::over(&[&baked], &square(6.0, 1.0)).unwrap();
    for p in [[0.0, 0.0], [-6.0, 6.0], [3.3, -1.7]] {
        assert!(map.at(p).iter().all(|&v| near_to(v, drawn(32.0))), "{:?} at {p:?}", map.at(p));
    }
    assert!(drawn(32.0) < 0.064, "and a sixteenth of what white is");
}

#[test]
fn each_side_of_water_has_the_light_beside_it() {
    let baked = floors(&[([-16.0, -16.0], [0.0, 16.0], 0.0, Some(DARK)), ([0.0, -16.0], [16.0, 16.0], 0.0, Some(BRIGHT))]);
    let map = LightMap::over(&[&baked], &square(4.0, 1.0)).unwrap();
    let row: Vec<f32> = [-4.0, 0.0, 4.0].map(|x| map.at([x, 0.0])[0]).to_vec();
    assert!(row[0] < 0.12 && row[2] > 0.94, "{row:?}");
    assert!((0.4..0.68).contains(&row[1]), "soft between them: {row:?}");
}

#[test]
fn a_cave_is_not_lit_by_the_hill_on_top_of_it() {
    let hill = ([-5.0, -5.0], [5.0, 5.0], 4.0, Some(BRIGHT));
    let under = floors(&[([-5.0, -5.0], [5.0, 5.0], 0.0, Some(DARK)), hill]);
    let light = LightMap::over(&[&under], &square(1.0, 1.0)).unwrap().at([0.0, 0.0])[0];
    assert!(light < 0.1, "{light}");
    let alone = LightMap::over(&[&floors(&[hill])], &square(1.0, 1.0)).unwrap().at([0.0, 0.0])[0];
    assert!(near_to(alone, drawn(128.0)), "all there is, is better than none: {alone}");
}

#[test]
fn a_face_with_no_page_has_no_light_to_give() {
    let floor = |key| ([-5.0, -5.0], [5.0, 5.0], 0.0, key);
    assert!(floors(&[floor(None), floor(Some(LOST))]).is_empty());
    assert!(LightMap::over(&[&Baked::default()], &square(1.0, 0.0)).is_none());
}

#[test]
fn ground_far_off_is_looked_for_when_there_is_none_near() {
    let baked = floors(&[([500.0, 0.0], [510.0, 10.0], 0.0, Some(DARK))]);
    let map = LightMap::over(&[&baked], &square(2.0, 0.0)).unwrap();
    assert!(near_to(map.at([0.0, 0.0])[0], drawn(32.0)));
}

fn built(waters: &[(Look, [f32; 4])]) -> Built {
    let mut pack = Pack::default();
    for (n, (look, rect)) in waters.iter().enumerate() {
        pack.looks.push(look.clone());
        let placed = Placed { id: format!("w{n}"), look: String::new(), height: 1.0, rect: *rect };
        pack.surfaces.push(Surface { page: page_code(Some(BRIGHT)), ..surface_of(&placed, n as u16) });
    }
    Built { pack, textures: Default::default(), parts: Default::default(), dropped: 0, lights: Vec::new(), sea: None }
}

fn halo3() -> Look {
    let mut look = plain_look();
    look.name = "halo3".into();
    look.maps[map::DISPLACEMENT].layout = Layout::Array;
    look
}

#[test]
fn the_water_somebody_laid_is_lit_and_the_level_s_own_is_as_it_was() {
    let baked = floors(&[([-20.0, -20.0], [40.0, 20.0], 0.0, Some(DARK))]);
    // Two of Halo 3's that touch, one apart, and one of the level's own.
    let mut lit = built(&[
        (halo3(), [0.0, 0.0, 4.0, 4.0]),
        (halo3(), [4.0, 0.0, 8.0, 4.0]),
        (halo3(), [20.0, 0.0, 24.0, 4.0]),
        (plain_look(), [0.0, 8.0, 4.0, 12.0]),
    ]);
    let own = lit.pack.surfaces[3].clone();
    lay(&mut lit, &baked, false);
    let pages: Vec<i32> = lit.pack.surfaces.iter().map(|s| s.page).collect();
    assert_eq!(pages[0], pages[1], "one body, one map: no seam");
    assert_ne!(pages[0], pages[2]);
    assert_eq!((pages[0].min(pages[2]), lit.lights.len()), (-3, 2));
    assert!(lit.pack.surfaces[3] == own);
    for s in &lit.pack.surfaces[..3] {
        let map = named(&lit, s.page).unwrap();
        for v in &s.vertices {
            assert_eq!(v.lightmap, map.uv([v.position[0], v.position[1]]));
            assert!(near_to(map.at([v.position[0], v.position[1]])[0], drawn(32.0)));
        }
    }
    assert!(named(&lit, -1).is_none() && named(&lit, 0).is_none() && named(&lit, -4).is_none());
}

#[test]
fn a_level_with_no_baked_light_leaves_its_water_as_it_was() {
    let mut dry = built(&[(halo3(), [0.0, 0.0, 4.0, 4.0])]);
    let before = dry.pack.surfaces.clone();
    lay(&mut dry, &Baked::default(), false);
    assert!(dry.pack.surfaces == before && dry.lights.is_empty());
}

#[test]
fn a_sheet_is_lit_once() {
    let mut sheet = halo3();
    sheet.name = "sheet:sea".into();
    let of = built(&[(sheet, [0.0, 0.0, 4.0, 4.0])]);
    assert!(is_wanted(&of, false));
    assert!(!is_wanted(&of, true), "its colour has the sky's light in it");
}

#[test]
fn a_half_float_holds_the_light() {
    assert_eq!([0.0, 0.25, 1.0, 1.5, 4.0].map(half), [0x0000, 0x3400, 0x3c00, 0x3e00, 0x4400]);
    assert_eq!(half(5.960_464_5e-8), 1, "the least there is");
    assert_eq!(half(1e9), half(65_000.0));
}
