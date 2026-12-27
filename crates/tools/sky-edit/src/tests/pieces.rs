//! Pieces: how they are named, how they stand, and what is painted.

use super::keyed;
use crate::piece::{MAX_PIECES, axes, turn_of};
use crate::{Backdrop, Clouds, Cut, GameCut, Kind, Layer, Op, Piece, Sky, Stars, Sun};

fn cut(bit: Option<u16>) -> Cut {
    Cut::Game(GameCut {
        map: "coagulation".into(),
        model: r"scenarios\skies\somewhere\somewhere".into(),
        section: 0,
        part: 3,
        bit,
        shader: r"scenarios\skies\somewhere\shaders\far_hills".into(),
    })
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-3), "{a:?} is not {b:?}");
}

#[test]
fn a_piece_reads_back_and_says_what_it_is() {
    let hills = Layer::new("hills", Kind::Piece(Piece::new(cut(Some(1)), [900.0, 0.0, 40.0])));
    let text = serde_json::to_string(&hills).expect("json");
    assert_eq!(serde_json::from_str::<Layer>(&text).expect("read"), hills);
    assert_eq!(cut(Some(1)).to_string(), "far_hills of coagulation, bit 2");
    assert_eq!(cut(None).to_string(), "far_hills of coagulation");
    // What a file leaves out: upright, its own size, its own picture.
    let short = r#"{"from":{"own":{"mesh":"ship"}},"at":[1.0,2.0,3.0]}"#;
    let short: Piece = serde_json::from_str(short).expect("a short piece");
    assert_eq!(short, Piece::new(Cut::Own { mesh: "ship".into() }, [1.0, 2.0, 3.0]));
}

#[test]
fn a_piece_goes_by_its_numbers_and_by_the_turn_of_the_whole_sky() {
    let mut piece = Piece::new(cut(None), [100.0, 0.0, 20.0]);
    piece.turn[0] = keyed(&[(0.0, 0.0), (12.0, 90.0)]);
    piece.size = 2.0.into();
    piece.stretch = [1.0, 3.0, 1.0];
    let mut sky = Sky::default();
    let noon = sky.stands(&piece, 12.0);
    // Its own +x is west now, its +y south, and three times as far.
    near(noon.point([1.0, 0.0, 0.0]), [100.0, 2.0, 20.0]);
    near(noon.point([0.0, 1.0, 0.0]), [94.0, 0.0, 20.0]);
    near(noon.normal([0.0, 1.0, 0.0]), [-1.0, 0.0, 0.0]);
    near(sky.stands(&piece, 0.0).point([1.0, 0.0, 0.0]), [102.0, 0.0, 20.0]);
    sky.turn = 90.0;
    near(sky.stands(&piece, 0.0).point([1.0, 0.0, 0.0]), [0.0, 102.0, 20.0]);
}

#[test]
fn a_turn_is_read_back_from_its_axes() {
    for turn in [[0.0, 0.0, 0.0], [30.0, 0.0, 0.0], [-120.0, 40.0, 15.0], [10.0, -80.0, -170.0], [35.0, 90.0, 0.0]] {
        let again = axes(turn_of(axes(turn)));
        for (a, b) in axes(turn).into_iter().zip(again) {
            near(a, b);
        }
    }
}

#[test]
fn a_piece_without_a_name_or_a_size_is_refused() {
    let mut sky = Sky::default();
    let start = sky.clone();
    let mut put = |piece: Piece| {
        let refused = sky.apply(&Op::PutLayer { layer: Layer::new("p", Kind::Piece(piece)), at: None }).is_err();
        assert_eq!(sky, start);
        refused
    };
    let ship = |name: &str| Piece::new(Cut::Own { mesh: name.into() }, [10.0, 0.0, 0.0]);
    assert!(put(ship("  ")));
    assert!(put(Piece { stretch: [1.0, 0.0, 1.0], ..ship("ship") }));
    assert!(put(Piece { size: 0.0.into(), ..ship("ship") }));
    assert!(put(Piece { art: Some(String::new()), ..ship("ship") }));
    assert!(put(Piece::new(Cut::Own { mesh: "ship".into() }, [f32::NAN, 0.0, 0.0])));
    let many = (0..=MAX_PIECES).map(|i| Layer::new(format!("p{i}"), Kind::Piece(ship("ship")))).collect();
    let mut many = Sky { layers: many, ..Sky::default() };
    assert!(many.check().is_err());
    many.layers.pop();
    many.check().expect("as many as it holds");
}

#[test]
fn a_piece_is_called_what_its_shader_is_when_that_is_free() {
    let mut sky = Sky::default();
    assert_eq!(sky.free_id("coag_ring"), "coag_ring");
    assert_eq!(sky.free_id("clouds"), "clouds-1", "a layer is called that");
    assert_eq!(sky.free_id("sun"), "sun-1", "a part of the sky is");
    assert_eq!(sky.free_id("far off (2)"), "far-off--2-");
    assert_eq!(sky.free_id(" "), "piece");
    let long = "m".repeat(200);
    let id = sky.free_id(&long);
    let ship = Piece::new(Cut::Own { mesh: "ship".into() }, [10.0, 0.0, 0.0]);
    sky.apply(&Op::PutLayer { layer: Layer::new(id.clone(), Kind::Piece(ship)), at: None }).expect("a long name");
    assert_ne!(sky.free_id(&long), id);
}

#[test]
fn only_a_sky_with_paint_in_it_needs_a_dome() {
    let piece = |id: &str| Layer::new(id, Kind::Piece(Piece::new(cut(None), [10.0, 0.0, 0.0])));
    let mut sky = Sky {
        backdrop: Backdrop::Plain([0.0; 3].into()),
        sun: Sun { size: 0.0.into(), glow: 0.0.into(), ..Sun::default() },
        layers: vec![piece("dome"), piece("hills")],
        ..Sky::default()
    };
    assert!(!sky.is_painted(12.0));
    assert!(sky.behind_all_the_same().is_empty());
    sky.layers.push(Layer::new("clouds", Kind::Clouds(Clouds::default())));
    assert!(sky.is_painted(12.0));
    assert_eq!(sky.behind_all_the_same(), ["clouds"], "it is over pieces in the list and behind them in the game");
    sky.layers[2].hidden = true;
    assert!(!sky.is_painted(12.0));
    sky.layers.insert(0, Layer::new("stars", Kind::Stars(Stars::default())));
    assert!(sky.behind_all_the_same().is_empty(), "stars under all pieces are where they are said to be");
    assert_eq!(sky.pieces().map(|(l, _)| &*l.id).collect::<Vec<_>>(), ["dome", "hills"]);
    assert!(!Sky::default().pieces().any(|_| true));
}

#[test]
fn a_piece_that_faces_the_eye_keeps_the_same_side_to_it_wherever_it_is() {
    let mut piece = Piece::new(cut(None), [300.0, 0.0, 60.0]);
    piece.turn = [25.0, -10.0, 5.0].map(Into::into);
    let sky = Sky { turn: 40.0, ..Sky::default() };
    let was = sky.stands(&piece, 0.0);
    // To say it faces the eye moves nothing, and nor does taking it back.
    let faces = piece.facing(true, 0.0);
    let same = |a: crate::Stands, b: crate::Stands| {
        near(a.at, b.at);
        a.axes.into_iter().zip(b.axes).for_each(|(a, b)| near(a, b));
    };
    same(sky.stands(&faces, 0.0), was);
    same(sky.stands(&faces.facing(false, 0.0), 0.0), was);
    // Where the eye is, as the piece sees it, stays when it is taken away.
    let to_eye = |piece: &Piece| {
        let s = sky.stands(piece, 0.0);
        s.axes.map(|a| -(0..3).map(|i| a[i] * s.at[i]).sum::<f32>())
    };
    let mut there = faces.clone();
    there.at = [-120.0, 200.0, 150.0].map(Into::into);
    let long = |v: [f32; 3]| v.iter().map(|c| c * c).sum::<f32>().sqrt();
    let unit = |v: [f32; 3]| v.map(|c| c / long(v));
    near(unit(to_eye(&there)), unit(to_eye(&faces)));
    let mut stays = piece.clone();
    stays.at.clone_from(&there.at);
    assert!((0..3).any(|i| (unit(to_eye(&stays))[i] - unit(to_eye(&piece))[i]).abs() > 0.1));
}
