//! Taking hold of faces on the picture, over the two invented squares of
//! `laid_tests`.

use map::TagId;

use super::tests::piece;
use super::held::{GAP, Map, shelves};
use super::{Laid, Made, Sheet, Tile, others};

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() < 1e-3)
}

/// The corners of the mesh after `rows`, laid on the picture again.
fn laid_again(laid: &Laid, own: [f32; 2], rows: [[f32; 3]; 2]) -> [f32; 2] {
    let to = rows.map(|r| r[0] * own[0] + r[1] * own[1] + r[2]);
    [0, 1].map(|i| (to[i] * laid.tile.times[i] + laid.tile.from[i]) * laid.size[i] as f32)
}

#[test]
fn a_map_is_the_same_on_the_picture_and_in_the_corners() {
    let tile = Tile { times: [2.0, 0.5], from: [0.25, 1.0] };
    let laid = Laid::new(&piece(), 0, tile, [64, 32]);
    let held = laid.hold(&[0, 1]).unwrap();
    assert_eq!(held.parts.len(), 1);
    let map = Map::turn(held.middle(), 30.0);
    let rows = laid.of_corners(&map, &held.parts[0]);
    // The corner whose own place is 1, 0.
    let lies = |p: [f32; 2]| [0, 1].map(|i| (p[i] * tile.times[i] + tile.from[i]) * laid.size[i] as f32);
    let copy = [0, 1].map(|i| ((lies([0.5; 2])[i]) / laid.size[i] as f32).floor() * laid.size[i] as f32);
    let home = |p: [f32; 2]| [p[0] - copy[0], p[1] - copy[1]];
    assert!(near(home(laid_again(&laid, [1.0, 0.0], rows)), map.at(home(lies([1.0, 0.0])))));
    let size = Map::size([4.0, 6.0], [-1.0, 2.0]);
    assert!(near(size.at([4.0, 6.0]), [4.0, 6.0]) && near(size.at([5.0, 7.0]), [3.0, 8.0]));
}

#[test]
fn what_is_held_has_its_box_and_how_far_it_leans() {
    let mut piece = piece();
    for v in &mut piece.model.model.vertices[..4] {
        // A square of half the picture, on the copy before this one, that
        // leans by ten degrees.
        let (s, c) = 10f32.to_radians().sin_cos();
        let [x, y] = v.uv.map(|v| (v - 0.5) * 0.5);
        v.uv = [c * x - s * y - 0.5, s * x + c * y + 0.5];
    }
    let laid = Laid::new(&piece, 0, Tile::default(), [128, 128]);
    let held = laid.hold(&[0, 1]).unwrap();
    assert!(near(held.middle(), [64.0, 64.0]), "{:?}", held.ends);
    assert!((held.leans().unwrap() - 10.0).abs() < 0.01, "{:?}", held.leans());
    assert!(held.has_room());
    assert!(laid.hold(&[]).is_none() && laid.hold(&[2]).is_none(), "of another material");
}

#[test]
fn pieces_are_made_as_sharp_as_each_other() {
    let mut piece = piece();
    piece.model.model.draws[1].material = 0;
    // One square is four times as wide on the picture as the other.
    for (n, v) in piece.model.model.vertices.iter_mut().enumerate() {
        v.uv = if n < 4 { v.uv.map(|v| v * 0.8) } else { v.uv.map(|v| 0.8 + v * 0.2) };
    }
    let laid = Laid::new(&piece, 0, Tile::default(), [128, 128]);
    let wide = |to: &[(super::held::Held, Map)]| -> Vec<f32> { to.iter().map(|(h, map)| h.size()[0] * map.0[0][0]).collect() };
    let all = wide(&laid.evened(&[], 1.0).unwrap());
    assert!((all[0] - all[1]).abs() < 0.5, "{all:?}");
    let small = (0..4).find(|n| laid.survey().row(laid.piece_of(*n).unwrap()).unwrap().1.sharp < 1.0).unwrap();
    let one = wide(&laid.evened(&[small], 1.0).unwrap());
    let (least, most) = (one[0].min(one[1]), one[0].max(one[1]));
    assert!(most / least < 4.0 && most / least > 1.05, "one alone comes to the usual: {one:?}");
    // It is half as sharp as usual, so asked for that nothing is done.
    assert_eq!(laid.evened(&[small], 0.5).err().as_deref(), Some("It is 0.5× the usual already"));
    let quarter = wide(&laid.evened(&[small], 0.25).unwrap());
    let less = quarter[0].max(quarter[1]) / quarter[0].min(quarter[1]);
    assert!((less / (most / least) - 4.0).abs() < 0.2, "asked for a quarter of the usual, it is a quarter as wide: {quarter:?}");
    let packed = wide(&laid.packed().unwrap());
    assert!((packed[0] / packed[1] - 4.0).abs() < 0.05 || (packed[1] / packed[0] - 4.0).abs() < 0.05, "{packed:?}");
    assert!(Laid::new(&super::tests::piece(), 0, Tile::default(), [64, 32]).evened(&[], 1.0).is_err(), "one piece is as sharp as itself");
}

#[test]
fn a_piece_gets_a_place_nothing_lies_on() {
    let mut piece = piece();
    piece.model.model.draws[1].material = 0;
    // Both lie on the left half of the picture, the second on its upper part.
    for (n, v) in piece.model.model.vertices.iter_mut().enumerate() {
        v.uv = [v.uv[0] * 0.5, if n < 4 { v.uv[1] } else { v.uv[1] * 0.5 }];
    }
    let laid = Laid::new(&piece, 0, Tile::default(), [256, 256]);
    let held = laid.hold(&[2, 3]).unwrap();
    assert!(laid.own_place(&held).is_none(), "half of it has no room for half and the gap round it");
    let small = Map::size([0.0; 2], [0.5; 2]);
    for v in &mut piece.model.model.vertices[4..8] {
        v.uv = small.at(v.uv);
    }
    let laid = Laid::new(&piece, 0, Tile::default(), [256, 256]);
    let held = laid.hold(&[2, 3]).unwrap();
    let to = laid.own_place(&held).unwrap().at(held.ends[0]);
    assert!(to[0] >= 128.0 + super::held::GAP && to[0] + held.size()[0] <= 256.0 - super::held::GAP, "{to:?}");
    assert_eq!(to.map(f32::fract), [0.0; 2]);
}

#[test]
fn packed_pieces_are_inside_and_those_that_share_still_do() {
    let mut piece = piece();
    piece.model.model.draws[1].material = 0;
    let laid = Laid::new(&piece, 0, Tile::default(), [64, 64]);
    let packed = laid.packed().unwrap();
    assert_eq!(packed.len(), 1, "both lie on one place");
    let (held, map) = &packed[0];
    assert_eq!(held.parts.len(), 2);
    assert!(held.corners.iter().flatten().all(|p| map.at(*p).iter().all(|v| (0.0..=64.0).contains(v))));
    let round = Laid::new(&piece, 0, Tile { times: [2.0; 2], from: [0.0; 2] }, [64, 64]);
    assert!(round.packed().is_err());
}

#[test]
fn pieces_are_laid_beside_what_other_materials_show() {
    let mut piece = piece();
    let mut lay = |ours: f32| {
        // The other material has the left half of the picture, and this one
        // some of that.
        for (n, v) in piece.model.model.vertices.iter_mut().enumerate() {
            let [x, y] = [n % 4 == 1 || n % 4 == 2, n % 4 < 2].map(|on| if on { 1.0 } else { 0.0 });
            v.uv = if n < 4 { [x * ours, y * ours] } else { [x * 0.5, y] };
        }
        let made = |bitmap| {
            let sheet = |bitmap| Sheet { name: "Base map".to_owned(), bitmap: TagId(bitmap), image: 0, tile: None };
            [(0, 5), (1, bitmap)].map(|(material, bitmap)| Made { material, shader: String::new(), sheets: vec![sheet(bitmap)] })
        };
        assert!(others(&piece, &made(6), 0).is_empty(), "it wears another picture");
        Laid::new(&piece, 0, Tile::default(), [256, 256]).with_others(others(&piece, &made(5), 0))
    };
    let packed = |laid: &Laid| {
        let all = laid.packed().unwrap();
        let [(held, map)] = &all[..] else { panic!("one piece") };
        (map.0[0][0], held.ends.map(|p| map.at(p)))
    };
    let laid = lay(0.4);
    assert!((laid.survey().free - 0.5).abs() < 0.01, "{}", laid.survey().free);
    let (scale, [lo, hi]) = packed(&laid);
    assert_eq!(scale, 1.0);
    assert!(lo[0] >= 128.0 + GAP && lo[1] >= GAP && hi[0] <= 256.0 - GAP, "{lo:?} {hi:?}");
    assert!(laid.own_place(&laid.hold(&[0, 1]).unwrap()).unwrap().at([0.0; 2])[0] >= 128.0 + GAP);
    let (_, [lo, _]) = packed(&laid.clone().with_others(Default::default()));
    assert_eq!(lo, [GAP; 2], "with the picture to itself");
    let (scale, [lo, hi]) = packed(&lay(0.8));
    assert!((0.5..0.6).contains(&scale), "{scale}");
    assert!(lo[0] >= 128.0 + GAP && hi[0] <= 256.0 - GAP, "{lo:?} {hi:?}");
    let all = lay(0.4).with_others((0..256 * 256).collect());
    assert!(all.packed().is_err_and(|why| why.contains("other faces of the model")));
}

#[test]
fn boxes_stand_on_shelves_and_shrink_only_when_they_must() {
    let (scale, at) = shelves(&[[10.0, 10.0], [20.0, 30.0], [10.0, 5.0]], [64.0, 64.0], 4.0).unwrap();
    assert_eq!((scale, at), (1.0, vec![[28.0, 4.0], [4.0, 4.0], [42.0, 4.0]]));
    let of = [[60.0, 60.0]; 4];
    let (scale, at) = shelves(&of, [64.0, 64.0], 4.0).unwrap();
    assert!(scale < 0.5 && scale > 0.35, "{scale}");
    for (n, a) in at.iter().enumerate() {
        for b in &at[n + 1..] {
            assert!((0..2).any(|i| (a[i] - b[i]).abs() >= 60.0 * scale + 3.9), "{at:?}");
        }
    }
    assert!(shelves(&[[1.0; 2]; 400], [8.0, 8.0], 4.0).is_none());
}
