//! A made-up level's open sea in each style. It stands at 0 round an island
//! with a hall in it.

use std::collections::{HashMap, HashSet};

use level_packs::water_authored::{Doc, ORIGINAL, sea_id};
use native_render::world::{Aabb, Owner, TransparentDraw, World, WorldDraw};

use super::*;
use crate::{Pictures, h2, split, surfaces};

type Point = [f32; 3];

const CHECKSUM: u32 = 0xaf;

fn ocean() -> Open {
    Open { look: "scenarios\\shaders\\ocean".into(), height: 0.0, far: 256.0, fog: None }
}

fn quad(ground: &mut Ground, p: [Point; 4], facing: Point) {
    ground.face([p[0], p[1], p[2]], facing);
    ground.face([p[0], p[2], p[3]], facing);
}

fn level(ground: &mut Ground, half: f32, z: f32) {
    quad(ground, [[-half, -half, z], [half, -half, z], [half, half, z], [-half, half, z]], [0.0, 0.0, 1.0]);
}

/// The four walls of a square, which face `out`.
fn walls(ground: &mut Ground, half: f32, out: f32) {
    for (a, b, facing) in [
        ([-half, -half], [half, -half], [0.0, -out, 0.0]),
        ([-half, half], [half, half], [0.0, out, 0.0]),
        ([-half, -half], [-half, half], [-out, 0.0, 0.0]),
        ([half, -half], [half, half], [out, 0.0, 0.0]),
    ] {
        quad(ground, [[a[0], a[1], -5.0], [b[0], b[1], -5.0], [b[0], b[1], 3.0], [a[0], a[1], 3.0]], facing);
    }
}

/// A bed 5 down, and on it a hall whose walls are a unit thick.
fn ground() -> Ground {
    let mut ground = Ground::default();
    level(&mut ground, 60.0, -5.0);
    walls(&mut ground, 20.0, 1.0);
    walls(&mut ground, 19.0, -1.0);
    ground
}

/// The sea in `style`, and what is listed of it.
fn laid(style: &str) -> (Pack, surfaces::BuiltIn) {
    let mut doc = Doc::default();
    doc.styles.insert(sea_id(CHECKSUM), style.into());
    let mut pack = Pack { structure_checksum: CHECKSUM, ..Pack::default() };
    let (done, mut rows, _) =
        surfaces::apply_from(&mut pack, &doc, &h2::plain_look, Some(&ground()), Some(&ocean()), &mut Pictures::none());
    assert!(done.skipped.is_empty(), "{style}: {:?}", done.skipped);
    assert_eq!(rows.len(), 1, "one sea, listed once");
    (pack, rows.remove(0))
}

fn look<'a>(pack: &'a Pack, surface: &Surface) -> &'a Look {
    &pack.looks[usize::from(surface.look)]
}

#[test]
fn in_no_style_the_sea_is_listed_and_the_game_draws_it() {
    let (pack, row) = laid(ORIGINAL);
    assert_eq!((row.id.as_str(), row.style.as_str(), row.is_sea_replaced()), ("bsp:000000af:sea", ORIGINAL, false));
    assert_eq!(row.look, ocean().look);
    assert!(pack.surfaces.is_empty() && pack.looks.is_empty() && pack.underwater.is_empty());
}

#[test]
fn each_style_lays_it_over_the_level_and_past_it() {
    for style in ["halo1", "halo2", "halo3", "freshwater"] {
        let (pack, row) = laid(style);
        assert_eq!((row.style.as_str(), row.is_sea_replaced()), (style, true));
        let [near, far] = &pack.surfaces[..] else { panic!("{style}: {} surfaces", pack.surfaces.len()) };
        assert!(is_sea(look(&pack, near)) && !is_far(look(&pack, near)), "{style}");
        assert!(is_far(look(&pack, far)), "{style}");
        assert!(pack.surfaces.iter().flat_map(|s| &s.vertices).all(|v| v.position[2] == 0.0));
    }
}

/// No step where the one ends and the other begins, and none at the rim.
#[test]
fn halo_3_s_sea_goes_on_past_the_level_and_fades_at_its_rim() {
    let (pack, _) = laid("halo3");
    let [near, far] = &pack.surfaces[..] else { panic!("two surfaces") };
    let key = |v: &Vertex| v.position.map(f32::to_bits);
    let held: HashMap<_, _> = near.vertices.iter().map(|v| (key(v), v)).collect();
    let both: Vec<_> = far.vertices.iter().filter_map(|v| Some((*held.get(&key(v))?, v))).collect();
    assert!(both.len() > 8, "they share their corners: {}", both.len());
    for (a, b) in both {
        assert_eq!((a.water[0], a.uv), (b.water[0], b.uv), "the same waves");
        assert_eq!(b.water[1], 1.0, "all of it shows");
    }
    let reach = |v: &&Vertex| v.position[0].abs().max(v.position[1].abs());
    let rim = far.vertices.iter().max_by(|a, b| reach(a).total_cmp(&reach(b))).expect("a rim");
    assert!(reach(&rim) >= ocean().far && rim.water[..2] == [0.0, 0.0], "{:?}", rim.water);
    let (over, past) = (look(&pack, near), look(&pack, far));
    assert_eq!((over.options.bank_alpha, past.options.bank_alpha, past.options.global_shape), (2, 1, 0));
    assert_eq!(over.params[q::WATER_MURKINESS], past.params[q::WATER_MURKINESS], "as clear");
}

#[test]
fn halo_3_s_sea_has_volumes_where_it_is_and_none_in_the_hall() {
    let (pack, _) = laid("halo3");
    let [sea] = &pack.underwater[..] else { panic!("one setting") };
    assert_eq!(sea.name, "sea");
    let is_wet = |p: Point| {
        let is_in = |plane: &[f32; 4]| (0..3).map(|k| plane[k] * p[k]).sum::<f32>() <= plane[3];
        sea.volumes.iter().any(|v| v.planes.iter().all(is_in))
    };
    for p in [[30.0, 0.0, -1.0], [-40.0, 40.0, -4.0], [500.0, 0.0, -1.0]] {
        assert!(is_wet(p), "{p:?}");
    }
    for p in [[0.0, 0.0, -1.0], [18.0, 18.0, -4.0], [30.0, 0.0, 1.0]] {
        assert!(!is_wet(p), "{p:?}");
    }
    assert!(sea.volumes.iter().all(|v| v.flow == [0.0; 3]), "still water");
    for style in ["halo1", "halo2", "freshwater"] {
        assert!(laid(style).0.underwater.is_empty(), "nothing floats in {style}");
    }
}

/// It is cut where it is laid, and another water is still cut beside it.
#[test]
fn what_is_cut_for_its_waves_leaves_the_sea_as_it_is() {
    let (mut doc, id) = Doc::default().add(None, [-10.0, -10.0, 10.0, 10.0], 2.0, "plain").unwrap();
    doc.styles.insert(format!("placed:{id}"), "halo3".into());
    doc.styles.insert(sea_id(CHECKSUM), "halo3".into());
    let mut pack = Pack { structure_checksum: CHECKSUM, ..Pack::default() };
    surfaces::apply_from(&mut pack, &doc, &h2::plain_look, Some(&ground()), Some(&ocean()), &mut Pictures::none());
    let before: Vec<usize> = pack.surfaces.iter().map(|s| s.triangles.len()).collect();
    split(&mut pack);
    let after: Vec<usize> = pack.surfaces.iter().map(|s| s.triangles.len()).collect();
    assert_eq!((before.len(), before[2]), (3, 2));
    assert_eq!(after[..2], before[..2]);
    assert!(after[2] > 2, "the pond is cut");
}

/// Of the parts of a level, the foam and the strips along the beach are the
/// sea's; its pools, its ground and what stands in it are not.
#[test]
fn the_parts_that_lie_on_the_sea_go_with_it() {
    let bounds = |lo: f32, hi: f32| Aabb { min: [0.0, 0.0, lo], max: [9.0, 9.0, hi] };
    let clear = |part: u32, (lo, hi): (f32, f32)| TransparentDraw {
        owner: Owner::Cluster(0),
        part,
        material: 0,
        lightmap: None,
        first_index: 0,
        index_count: 0,
        bounds: bounds(lo, hi),
        inputs: 0,
    };
    let whole = |part: u32, (lo, hi): (f32, f32)| WorldDraw {
        owner: Owner::Cluster(1),
        part,
        material: 0,
        lightmap: None,
        first_index: 0,
        index_count: 0,
        bounds: bounds(lo, hi),
        batch: 0,
        inputs: 0,
    };
    let world = World {
        // Foam, a pool at the sea's height, a curtain of haze.
        transparents: vec![clear(0, (-2.9, -2.9)), clear(1, (-3.0, -3.0)), clear(2, (-3.0, 40.0))],
        // A strip, a slab just over the water, the beach.
        draws: vec![whole(0, (-2.98, -2.98)), whole(1, (-2.9, -2.9)), whole(2, (-6.0, 2.0))],
        ..World::default()
    };
    let pools = HashSet::from([(Owner::Cluster(0), 1)]);
    let found = parts_of(&world, &pools, -3.0);
    assert_eq!(found, HashSet::from([(Owner::Cluster(0), 0), (Owner::Cluster(1), 0)]));
}
