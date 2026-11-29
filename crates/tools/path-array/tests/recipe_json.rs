//! The recipe is a value Studio saves: its JSON shape and defaults.

use path_array::{Align, ControlPoint, Layout, PathRecipe, PieceSpec, Spacing};

fn sample() -> PathRecipe {
    let mut r = PathRecipe::polyline(&[[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 1.0]], false);
    r.points[1].tilt = 12.5;
    r.points[2].scale = 2.0;
    r.pieces = vec![PieceSpec { length: 1.0 }, PieceSpec { length: 0.5 }];
    r.spacing = Spacing::Gap { gap: 0.25 };
    r.align = Align::Upright;
    r.bank = 5.0;
    r.start_offset = 0.5;
    r.end_offset = 0.25;
    r.scale_to_fit = true;
    r.offset = [0.0, 0.1, 0.0];
    r
}

#[test]
fn the_recipe_round_trips() {
    let r = sample();
    let json = serde_json::to_string(&r).unwrap();
    let back: PathRecipe = serde_json::from_str(&json).unwrap();
    assert_eq!(back, r);
    assert_eq!(back.place().unwrap(), r.place().unwrap());
}

#[test]
fn the_layout_round_trips() {
    let layout = sample().place().unwrap();
    assert!(!layout.placements.is_empty());
    let json = serde_json::to_string(&layout).unwrap();
    let back: Layout = serde_json::from_str(&json).unwrap();
    assert_eq!(back, layout);
}

#[test]
fn missing_fields_take_their_defaults() {
    let r: PathRecipe = serde_json::from_str("{}").unwrap();
    assert_eq!(r, PathRecipe::default());
    assert_eq!(r.spacing, Spacing::PieceLength);
    assert_eq!(r.pieces, vec![PieceSpec { length: 1.0 }]);

    let r: PathRecipe = serde_json::from_str(
        r#"{"closed":true,"spacing":{"mode":"count","count":5},"align":"upright",
            "points":[{"position":[1,2,3]},{"position":[4,5,6],"tilt":10}]}"#,
    )
    .unwrap();
    assert!(r.closed);
    assert_eq!(r.spacing, Spacing::Count { count: 5 });
    assert_eq!(r.align, Align::Upright);
    assert_eq!(r.points[0], ControlPoint::corner([1.0, 2.0, 3.0]));
    assert_eq!(r.points[1].tilt, 10.0);
    assert_eq!(r.points[1].scale, 1.0);
}

#[test]
fn spacing_modes_have_stable_names() {
    let json = serde_json::to_string(&Spacing::PieceLength).unwrap();
    assert_eq!(json, r#"{"mode":"piece_length"}"#);
    let json = serde_json::to_string(&Spacing::Gap { gap: 0.5 }).unwrap();
    assert_eq!(json, r#"{"mode":"gap","gap":0.5}"#);
}

#[test]
fn placing_twice_gives_the_same_answer() {
    let r = sample();
    assert_eq!(r.place().unwrap(), r.place().unwrap());
}
