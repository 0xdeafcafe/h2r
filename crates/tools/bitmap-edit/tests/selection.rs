//! Selections and layer masks: what each tool selects, how an edge grows
//! and softens, and what an edit through a selection reaches.

use bitmap_edit::{
    Adjustment, BlendMode, Canvas, Change, Combine, Document, Mask, MaskStart, NodeId, Place, Rect,
    Select, StepKind, ellipse, lasso, rectangle, wand,
};

const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn doc(w: u32, h: u32, c: [u8; 4]) -> (Document, NodeId) {
    let rgba = c.repeat((w * h) as usize);
    let d = Document::open("image", Canvas::from_rgba(w, h, &rgba).unwrap());
    let id = d.nodes()[0].id;
    (d, id)
}

fn px(d: &Document, id: NodeId, x: u32, y: u32) -> [u8; 4] {
    d.node(id).unwrap().canvas().unwrap().pixel(x, y)
}

fn rect(x: u32, y: u32, w: u32, h: u32) -> Select {
    Select::Rectangle {
        rect: Rect::new(x, y, w, h),
    }
}

/// How many pixels' worth a mask covers.
fn area(m: &Mask) -> f32 {
    m.to_bytes().iter().map(|v| f32::from(*v) / 255.0).sum()
}

// The tools.

#[test]
fn a_rectangle_is_clipped_to_the_picture() {
    let m = rectangle(8, 6, Rect::new(5, 4, 100, 100)).unwrap();
    assert_eq!(m.covered(), Rect::new(5, 4, 3, 2));
    assert_eq!(area(&m), 6.0);
    assert!(rectangle(8, 6, Rect::new(9, 9, 2, 2)).unwrap().is_empty());
}

#[test]
fn an_ellipse_covers_its_area_smoothly_or_in_whole_pixels() {
    let smooth = ellipse(20, 20, [5.0, 5.0, 10.0, 10.0], true).unwrap();
    assert!((area(&smooth) - 78.54).abs() < 0.5, "{}", area(&smooth));
    assert_eq!(smooth.covered(), Rect::new(5, 5, 10, 10));
    assert_eq!(smooth.value(10, 10), 255);
    assert!(smooth.to_bytes().iter().any(|v| *v > 0 && *v < 255));
    let hard = ellipse(20, 20, [5.0, 5.0, 10.0, 10.0], false).unwrap();
    assert!(hard.to_bytes().iter().all(|v| *v == 0 || *v == 255));
    assert!((area(&hard) - 78.54).abs() < 5.0);
    assert!(ellipse(20, 20, [0.0, 0.0, 0.0, 4.0], true).is_err());
}

#[test]
fn a_lasso_selects_what_it_goes_round() {
    let m = lasso(4, 4, &[[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]], true).unwrap();
    assert_eq!((m.value(0, 0), m.value(3, 0), m.value(3, 3)), (255, 128, 0));
    assert!((area(&m) - 8.0).abs() < 0.05);
    // A five pointed star crosses itself round its middle, which is in.
    let star: Vec<[f32; 2]> = (0..5)
        .map(|i| {
            let a = (i as f32) * 4.0 * std::f32::consts::PI / 5.0;
            [16.0 + 14.0 * a.sin(), 16.0 - 14.0 * a.cos()]
        })
        .collect();
    let m = lasso(32, 32, &star, true).unwrap();
    assert_eq!(m.value(16, 16), 255);
    assert_eq!(m.value(1, 1), 0);
    assert!(lasso(4, 4, &[[0.0, 0.0], [1.0, 1.0]], true).is_err());
    assert!(lasso(4, 4, &[[0.0, 0.0], [f32::NAN, 1.0], [2.0, 2.0]], true).is_err());
}

#[test]
fn a_lasso_that_runs_off_the_picture_keeps_what_is_inside() {
    let m = lasso(
        4,
        4,
        &[[-9.0, -9.0], [2.0, -9.0], [2.0, 9.0], [-9.0, 9.0]],
        true,
    )
    .unwrap();
    assert_eq!(m, rectangle(4, 4, Rect::new(0, 0, 2, 4)).unwrap());
}

#[test]
fn a_wand_takes_the_joined_pixels_or_every_like_one() {
    let row: Vec<u8> = [10u8, 20, 60, 20, 10]
        .into_iter()
        .flat_map(|v| [v, v, v, 255])
        .collect();
    let m = wand(5, 1, &row, [0, 0], 10, true).unwrap();
    assert_eq!(m.to_bytes(), [255, 255, 0, 0, 0]);
    let m = wand(5, 1, &row, [0, 0], 10, false).unwrap();
    assert_eq!(m.to_bytes(), [255, 255, 0, 255, 255]);
    let m = wand(5, 1, &row, [0, 0], 9, true).unwrap();
    assert_eq!(m.to_bytes(), [255, 0, 0, 0, 0]);
    // Clear pixels are alike, whatever colour they hide.
    let clear = [9, 9, 9, 0, 200, 0, 0, 0];
    assert_eq!(
        wand(2, 1, &clear, [0, 0], 0, true).unwrap().to_bytes(),
        [255, 255]
    );
    assert!(wand(5, 1, &row, [5, 0], 0, true).is_err());
}

// The edge.

#[test]
fn a_selection_grows_round_and_shrinks_square_corners() {
    let dot = rectangle(9, 9, Rect::new(4, 4, 1, 1)).unwrap();
    let m = dot.grown(2).unwrap();
    assert_eq!((m.value(6, 4), m.value(7, 4)), (255, 0));
    assert_eq!(m.value(5, 5), 255);
    assert!((1..128).contains(&m.value(6, 6)), "a corner is round");
    let m = rectangle(9, 9, Rect::new(2, 2, 5, 5)).unwrap();
    assert_eq!(
        m.grown(-1).unwrap(),
        rectangle(9, 9, Rect::new(3, 3, 3, 3)).unwrap()
    );
    assert_eq!(m.grown(0).unwrap(), m);
    assert!(m.grown(100_000).is_err());
}

#[test]
fn shrinking_does_not_come_in_from_the_pictures_edge() {
    let band = rectangle(9, 9, Rect::new(0, 0, 3, 9)).unwrap();
    assert_eq!(
        band.grown(-1).unwrap(),
        rectangle(9, 9, Rect::new(0, 0, 2, 9)).unwrap()
    );
}

#[test]
fn a_feather_softens_the_edge_and_leaves_the_middle() {
    let m = rectangle(64, 8, Rect::new(0, 0, 32, 8)).unwrap();
    let f = m.feathered(4.0).unwrap();
    let row = &f.to_bytes()[..64];
    assert_eq!((row[0], row[63]), (255, 0));
    assert!(row.windows(2).all(|w| w[0] >= w[1]), "{row:?}");
    let edge = i32::from(row[31]) + i32::from(row[32]);
    assert!((edge - 255).abs() <= 2, "{edge}");
    assert!(row[28] < 255 && row[36] > 0);
    // Rows are alike to the picture's top and bottom.
    assert_eq!(row, &f.to_bytes()[7 * 64..]);
    assert_eq!(m.feathered(0.0).unwrap(), m);
    assert!(m.feathered(-1.0).is_err());
}

// The document's selection.

#[test]
fn selections_add_take_away_and_meet() {
    let (mut d, _) = doc(8, 1, WHITE);
    let now = |d: &Document| {
        d.selection()
            .unwrap()
            .to_bytes()
            .iter()
            .map(|v| v / 255)
            .collect::<Vec<_>>()
    };
    d.select(&rect(0, 0, 4, 1), Combine::Subtract, 0.0).unwrap();
    assert_eq!(now(&d), [1, 1, 1, 1, 0, 0, 0, 0], "nothing to take from");
    d.select(&rect(6, 0, 1, 1), Combine::Add, 0.0).unwrap();
    assert_eq!(now(&d), [1, 1, 1, 1, 0, 0, 1, 0]);
    d.select(&rect(1, 0, 1, 1), Combine::Subtract, 0.0).unwrap();
    assert_eq!(now(&d), [1, 0, 1, 1, 0, 0, 1, 0]);
    d.select(&rect(2, 0, 9, 1), Combine::Intersect, 0.0)
        .unwrap();
    assert_eq!(now(&d), [0, 0, 1, 1, 0, 0, 1, 0]);
    d.invert_selection().unwrap();
    assert_eq!(now(&d), [1, 1, 0, 0, 1, 1, 0, 1]);
    assert_eq!(d.undo(), Some(StepKind::Selection));
    assert_eq!(now(&d), [0, 0, 1, 1, 0, 0, 1, 0]);
}

#[test]
fn a_selection_of_nothing_is_refused_not_dropped() {
    let (mut d, _) = doc(4, 4, WHITE);
    d.select(&rect(0, 0, 2, 2), Combine::Replace, 0.0).unwrap();
    let steps = d.undo_len();
    assert!(d.select(&rect(0, 0, 4, 4), Combine::Subtract, 0.0).is_err());
    assert!(d.grow_selection(-3).is_err());
    assert_eq!(d.undo_len(), steps);
    assert_eq!(d.selection().unwrap().covered(), Rect::new(0, 0, 2, 2));
    d.select(&rect(0, 0, 2, 2), Combine::Replace, 0.0).unwrap();
    assert_eq!(d.undo_len(), steps, "the same selection is no step");
    d.deselect().unwrap();
    assert!(d.selection().is_none());
    assert!(d.invert_selection().is_err());
}

#[test]
fn a_fill_goes_only_as_far_as_the_selection() {
    let (mut d, id) = doc(4, 1, WHITE);
    d.set_selection(Some(Mask::from_bytes(4, 1, &[0, 128, 255, 0]).unwrap()))
        .unwrap();
    let n = d.fill(id, BLACK, BlendMode::Normal, 1.0).unwrap();
    assert_eq!(n, 2);
    assert_eq!(px(&d, id, 0, 0), WHITE);
    assert_eq!(px(&d, id, 1, 0), [127, 127, 127, 255]);
    assert_eq!(px(&d, id, 2, 0), BLACK);
    d.clear(id).unwrap();
    assert_eq!(px(&d, id, 1, 0), [127, 127, 127, 127]);
    assert_eq!(px(&d, id, 2, 0)[3], 0);
    assert_eq!(px(&d, id, 3, 0), WHITE);
    assert!(d.fill(id, BLACK, BlendMode::Normal, 2.0).is_err());
}

#[test]
fn an_adjustment_can_be_written_into_what_is_selected() {
    let (mut d, id) = doc(4, 1, [10, 20, 30, 200]);
    d.select(&rect(1, 0, 1, 1), Combine::Replace, 0.0).unwrap();
    assert_eq!(d.adjust(id, &Adjustment::Invert).unwrap(), 1);
    assert_eq!(px(&d, id, 0, 0), [10, 20, 30, 200]);
    assert_eq!(px(&d, id, 1, 0), [245, 235, 225, 200]);
}

#[test]
fn locked_alpha_stays_whatever_is_filled_or_cleared() {
    let (mut d, _) = doc(2, 1, WHITE);
    let top = d
        .add_pixels("top", 2, 1, &[0, 0, 0, 0, 9, 9, 9, 100], Place::Top)
        .unwrap();
    d.set(top, Change::LockAlpha(true)).unwrap();
    d.fill(top, RED, BlendMode::Normal, 1.0).unwrap();
    assert_eq!(px(&d, top, 0, 0), [0, 0, 0, 0]);
    assert_eq!(px(&d, top, 1, 0), [255, 0, 0, 100]);
    assert_eq!(d.clear(top).unwrap(), 0);
}

#[test]
fn a_wand_on_the_document_reads_the_picture_or_a_layer() {
    let (mut d, base) = doc(4, 1, WHITE);
    let top = d.add_layer("top", Place::Top).unwrap();
    d.write_pixels(top, Rect::new(0, 0, 2, 1), &BLACK.repeat(2))
        .unwrap();
    let wand = |layer| Select::Wand {
        at: [0, 0],
        tolerance: 0,
        contiguous: true,
        layer,
    };
    let picture = d.selected_by(&wand(None)).unwrap();
    assert_eq!(picture.covered(), Rect::new(0, 0, 2, 1));
    let layer = d.selected_by(&wand(Some(base))).unwrap();
    assert_eq!(layer.covered(), Rect::new(0, 0, 4, 1));
    d.select_layer(top, Combine::Replace).unwrap();
    assert_eq!(d.selection().unwrap(), &picture);
}

#[test]
fn a_copied_layer_holds_what_was_selected() {
    let (mut d, id) = doc(4, 1, RED);
    d.select(&rect(1, 0, 2, 1), Combine::Replace, 0.0).unwrap();
    let copy = d.layer_via_copy(id, "copy").unwrap();
    assert_eq!(px(&d, copy, 1, 0), RED);
    assert_eq!(px(&d, copy, 3, 0)[3], 0);
    assert_eq!(px(&d, id, 1, 0), RED);
    assert_eq!(d.nodes()[1].id, copy);
}

#[test]
fn selection_tools_are_json_values() {
    let s: Select =
        serde_json::from_str(r#"{"shape": "ellipse", "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0}"#)
            .unwrap();
    assert_eq!(
        s,
        Select::Ellipse {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
            smooth: true
        }
    );
    let s: Select = serde_json::from_str(r#"{"shape": "wand", "at": [3, 4]}"#).unwrap();
    let text = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<Select>(&text).unwrap(), s);
}

// Layer masks.

#[test]
fn a_mask_hides_part_of_a_layer_until_it_is_off_or_applied() {
    let (mut d, _) = doc(2, 1, WHITE);
    let top = d
        .add_pixels("top", 2, 1, &BLACK.repeat(2), Place::Top)
        .unwrap();
    d.select(&rect(0, 0, 1, 1), Combine::Replace, 0.0).unwrap();
    d.add_mask(top, MaskStart::HideSelection).unwrap();
    assert_eq!(d.composite(), [WHITE, BLACK].concat());
    d.enable_mask(top, false).unwrap();
    assert_eq!(d.composite(), [BLACK, BLACK].concat());
    d.enable_mask(top, true).unwrap();
    d.apply_mask(top).unwrap();
    assert!(d.node(top).unwrap().mask.is_none());
    assert_eq!(px(&d, top, 0, 0)[3], 0);
    assert_eq!(d.composite(), [WHITE, BLACK].concat());
    assert!(d.apply_mask(top).is_err());
    d.add_mask(top, MaskStart::HideAll).unwrap();
    assert_eq!(d.composite(), [WHITE, WHITE].concat());
}

#[test]
fn a_mask_limits_an_adjustment_and_a_group() {
    let (mut d, _) = doc(2, 1, [10, 20, 30, 255]);
    let a = d
        .add_adjustment("invert", Adjustment::Invert, Place::Top)
        .unwrap();
    d.set_mask(a, Some(Mask::from_bytes(2, 1, &[255, 0]).unwrap()))
        .unwrap();
    assert_eq!(
        d.composite(),
        [[245, 235, 225, 255], [10, 20, 30, 255]].concat()
    );
    d.set_mask(a, None).unwrap();
    let g = d.group("g", &[a]).unwrap();
    d.set_mask(g, Some(Mask::from_bytes(2, 1, &[0, 255]).unwrap()))
        .unwrap();
    assert_eq!(
        d.composite(),
        [[10, 20, 30, 255], [245, 235, 225, 255]].concat()
    );
    assert!(d.set_mask(g, Some(Mask::new(3, 1, 0).unwrap())).is_err());
}

#[test]
fn a_resize_takes_the_masks_and_the_selection_with_it() {
    let (mut d, id) = doc(4, 4, WHITE);
    d.select(&rect(0, 0, 2, 4), Combine::Replace, 0.0).unwrap();
    d.add_mask(id, MaskStart::RevealSelection).unwrap();
    d.resize(2, 2).unwrap();
    let half = rectangle(2, 2, Rect::new(0, 0, 1, 2)).unwrap();
    assert_eq!(d.selection(), Some(&half));
    assert_eq!(d.node(id).unwrap().mask.as_ref().unwrap().cover, half);
}
