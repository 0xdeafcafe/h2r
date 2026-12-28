//! How a picture lies on a model, over two invented squares: one of
//! material 0 with all of its picture on it, one of material 1 beside it.

use native_render::model::{Model, ModelDraw, ModelVertex};
use scenario_edit::native_view::NativeModel;

use super::*;
use crate::app::model_view::{Orbit, Preset};

/// Two squares facing +x, side by side, their corners their own.
pub(crate) fn piece() -> Piece {
    let mut vertices = Vec::new();
    for middle in [-0.5f32, 0.5] {
        for [y, z] in [[-0.5f32, -0.5f32], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]] {
            vertices.push(ModelVertex { position: [0.0, middle + y, z], uv: [y + 0.5, 0.5 - z], normal: [1.0, 0.0, 0.0], weights: [1.0, 0.0, 0.0, 0.0], ..ModelVertex::default() });
        }
    }
    let draw = |material, first_index| ModelDraw { material, first_index, index_count: 6 };
    let model = Model {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
        draws: vec![draw(0, 0), draw(1, 6)],
        inverse_binds: vec![Matrix::IDENTITY],
        ..Model::default()
    };
    Piece { model: NativeModel::of_model(TagId(1), model), mode: TagId(1), untextured: vec![0, 1], picked: Vec::new(), left_off: Vec::new(), skeleton: Vec::new(), node_names: Vec::new() }
}

fn skinned(piece: &Piece) -> Skinned {
    let points: Vec<_> = piece.model.model.vertices.iter().map(|v| v.position).collect();
    Skinned::of(points.clone(), points, triangles(piece))
}

#[test]
fn a_material_has_its_own_faces_and_they_hang_together() {
    let piece = piece();
    assert_eq!(materials(&piece), [0, 1]);
    let laid = Laid::new(&piece, 1, Tile::default(), [64, 64]);
    assert_eq!((laid.faces(), laid.pieces()), (2, 1));
    assert!(laid.has(2) && laid.has(3) && !laid.has(0), "a face goes by its number in the whole piece");
    assert_eq!(laid.faces_in(laid.piece_of(2).unwrap()), [2, 3]);
    assert_eq!(laid.rim_of(&[2]).len(), 3);
    assert_eq!(laid.rim_of(&[2, 3]).len(), 4, "the side between its two faces is inside the piece");
    assert!(laid.piece_of(0).is_none() && laid.rim_of(&[0]).is_empty());
    assert_eq!(Laid::new(&piece, 7, Tile::default(), [64, 64]).faces(), 0);
}

#[test]
fn the_material_most_of_the_model_is_made_of_comes_first() {
    let sheet = || Sheet { name: "Base map".into(), bitmap: TagId(3), image: 0, tile: None };
    let made = |material, sheets| Made { material, shader: String::new(), sheets };
    let mut piece = piece();
    assert_eq!(most_worn(&piece, &[made(0, vec![sheet()]), made(1, vec![sheet()])]), Some(0), "the first of two that are even");
    piece.model.model.draws[0].index_count = 3;
    assert_eq!(most_worn(&piece, &[made(0, vec![sheet()]), made(1, vec![sheet()])]), Some(1));
    assert_eq!(most_worn(&piece, &[made(0, vec![sheet()]), made(1, Vec::new())]), Some(0), "one with no picture has nothing to lay");
    assert_eq!(most_worn(&piece, &[]), None);
}

#[test]
fn a_press_on_the_picture_finds_the_face_there() {
    let laid = Laid::new(&piece(), 0, Tile::default(), [64, 64]);
    // The corner at y -0.5, z -0.5 is at the picture's bottom left.
    assert_eq!(laid.all_at([0.75, 0.94], 9), [0], "nothing else lies there");
    assert_eq!(laid.all_at([0.25, 0.06], 9), [1]);
}

#[test]
fn a_picture_that_repeats_lies_as_often_as_its_material_says() {
    let lane = |at, name| Lane { at, name };
    let whole = [lane(0, "Across"), lane(1, "Down"), lane(2, "Shift across"), lane(3, "Shift down")];
    let tile = Tile::of(&whole, [2.0, 4.0, 0.5, 0.0]).unwrap();
    assert_eq!(tile, Tile { times: [2.0, 4.0], from: [0.5, 0.0] });
    assert_eq!(tile.at([1.0, 0.5]), [2.5, 2.0]);
    let two = [lane(0, "Across"), lane(1, "Down"), lane(2, "Across"), lane(3, "Down")];
    assert_eq!(Tile::of(&two, [1.0; 4]), None, "one slot for two pictures is not read as either");
    assert_eq!(Tile::of(&whole, [f32::NAN; 4]), None);
    assert!(stand_in(r"shaders\default_bitmaps\bitmaps\gray_50_percent") && !stand_in(r"objects\a\bitmaps\b"));
}

#[test]
fn a_face_is_found_on_the_model_and_has_a_line_round_it() {
    let piece = piece();
    let on = skinned(&piece);
    let camera = Orbit::from(Preset::Front).camera(([-1.0; 3], [1.0; 3]), [200, 200]);
    let (at, _) = project(&camera, 1.0, [0.0, 0.75, -0.25]).unwrap();
    let (face, material, far) = on.at(&camera, 1.0, at).unwrap();
    assert_eq!((face, material), (2, 1));
    assert!(far > 0.0);
    assert_eq!(on.at(&camera, 1.0, [0.0, 0.0]), None);

    assert_eq!(on.rim(&[2]).len(), 3);
    assert_eq!(on.rim(&[2, 3]).len(), 4);
    // The two squares touch, with corners of their own.
    assert_eq!(on.rim(&[0, 1, 2, 3]).len(), 6);
    assert_eq!(on.seen(&on.rim(&[2, 3]), &camera, 1.0).len(), 4);
    let (lo, hi) = on.bounds(&[2, 3]).unwrap();
    assert!(lo[1] < 0.0 && hi[1] > 1.0, "with some room round it: {lo:?} {hi:?}");
    assert_eq!(on.bounds(&[]), None);
}

#[test]
fn the_squares_go_on_its_faces_alone() {
    let piece = Arc::new(piece());
    let posed = Posed {
        nodes: vec![Matrix::IDENTITY],
        parents: vec![-1],
        things: Vec::new(),
        bounds: ([-1.0; 3], [1.0; 3]),
        reach: Vec::new(),
        visible: Default::default(),
        sphere: ([0.0; 3], 1.0),
        markers: Vec::new(),
        entry: None,
        frame: 0.0,
        notes: Vec::new(),
        piece: piece.clone(),
    };
    let laid = Arc::new(Laid::new(&piece, 0, Tile::default(), [2, 2]));
    let squares = Arc::new(Picture { width: 1, height: 1, rgba: vec![200, 0, 0, 255] });
    let camera = Orbit::from(Preset::Front).camera(posed.bounds, [100, 100]);
    let canvas = Shown { laid, look: Look::Checker, squares }.draw(&posed, &camera, [100, 100]);
    let colour = |p: [f32; 3]| {
        let (at, _) = project(&camera, 1.0, p).unwrap();
        let i = ((at[1] * 100.0) as usize * 100 + (at[0] * 100.0) as usize) * 4;
        [canvas.rgba[i], canvas.rgba[i + 1], canvas.rgba[i + 2]]
    };
    let (ours, beside) = (colour([0.0, -0.5, 0.0]), colour([0.0, 0.5, 0.0]));
    assert!(ours[0] > 60 && ours[1] == 0, "{ours:?}");
    assert!(beside[0] == beside[1] && beside[0] > 20, "{beside:?}");
}

#[test]
fn a_wrap_is_looked_over_piece_by_piece() {
    // Both squares are of one material here, and have all of the picture.
    let mut piece = piece();
    piece.model.model.draws[1].material = 0;
    let laid = Laid::new(&piece, 0, Tile::default(), [64, 32]);
    let all = laid.survey();
    assert_eq!((all.rows.len(), all.places), (2, 1), "they lie on each other");
    for row in &all.rows {
        assert_eq!((row.faces, row.round, row.there), (2, 1, 2));
        assert!((row.covers - 1.0).abs() < 1e-3 && (row.sharp - 1.0).abs() < 1e-3, "{row:?}");
        assert_eq!(row.ends, [[0.0, 0.0], [64.0, 32.0]]);
    }
    assert!(all.free < 0.01 && all.far.is_empty() && all.outside.is_empty() && all.nowhere.is_empty());
    assert_eq!(all.there(laid.piece_of(0).unwrap()).len(), 2);
    let (n, row) = all.row(laid.piece_of(2).unwrap()).unwrap();
    assert_eq!((n, laid.faces_in(row.piece)), (1, vec![2, 3]));
    assert_eq!(laid.sharing(&[0, 1]), [2, 3]);
    assert_eq!(laid.rim_of(&[0, 1]).len(), 4);
    assert_eq!(laid.rim_of(&[0, 1, 2, 3]).len(), 4, "one on the other is one");
}

#[test]
fn what_is_wrong_with_a_wrap_is_said_face_by_face() {
    let mut piece = piece();
    piece.model.model.draws[1].material = 0;
    // The second square, a quarter as wide on the model, is a sliver that
    // hangs over the edge, and one of the first's faces has no place.
    let of = &mut piece.model.model.vertices;
    for v in &mut of[4..8] {
        v.position = v.position.map(|p| p * 0.25);
        v.uv = [v.uv[0] * 0.25 + 0.9, v.uv[1] / 256.0];
    }
    of[1].uv = of[0].uv;
    let laid = Laid::new(&piece, 0, Tile::default(), [64, 64]);
    let all = laid.survey();
    assert_eq!(all.nowhere, [0]);
    assert_eq!(all.outside, [2, 3]);
    assert_eq!(all.far, [2, 3], "the one with no place is told apart");
    assert_eq!(all.places, 2);
    let small = all.row(laid.piece_of(2).unwrap()).unwrap().1;
    assert!(small.sharp < EVEN[0], "{small:?}");
    assert!((small.covers - 1.0 / 1024.0).abs() < 1e-5);
}

#[test]
fn a_piece_a_little_over_the_edge_is_told_from_a_picture_that_goes_round() {
    let mut piece = piece();
    piece.model.model.draws[1].material = 0;
    // The second square is a quarter of the picture, on the copy after this
    // one, and two pixels past the foot of that.
    for v in &mut piece.model.model.vertices[4..8] {
        v.uv = [v.uv[0] * 0.25 + 1.5, v.uv[1] * 0.25 + 0.75 + 2.0 / 256.0];
    }
    let read = |times| Laid::new(&piece, 0, Tile { times, from: [0.0; 2] }, [256, 256]).survey();
    let all = read([1.0; 2]);
    assert_eq!(all.over.len(), 1);
    assert!((all.over[0].1 - 2.0).abs() < 0.01 && all.outside.is_empty(), "{:?}", all.over);
    // Under half a pixel is rounding.
    let coarse = Laid::new(&piece, 0, Tile::default(), [32, 32]).survey();
    assert!(coarse.over.is_empty() && coarse.outside.is_empty());
    // The same on a picture that repeats is no fault.
    let all = read([2.0; 2]);
    assert!(all.over.is_empty() && !all.outside.is_empty());
}

/// The fade of every shadow is in most materials: as a picture of the
/// Warthog it had the whole game wear what the Warthog wears.
#[test]
fn what_the_renderer_works_with_is_no_picture_of_a_model() {
    assert!(stand_in(r"rasterizer\linear_corner_fade"));
    assert!(stand_in(r"shaders\default_bitmaps\bitmaps\default_detail"));
    assert!(!stand_in(r"objects\vehicles\warthog\bitmaps\warthog_standard"));
}
