use super::*;

/// A box [lo, hi] as twelve triangles with flat outward normals.
fn cuboid(lo: [f32; 3], hi: [f32; 3], id: u32, out: &mut Vec<Tri>) {
    for axis in 0..3 {
        for (side, sign) in [(lo[axis], -1.0f32), (hi[axis], 1.0)] {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |i: f32, j: f32| {
                let mut p = [0.0; 3];
                p[axis] = side;
                p[a] = if i == 0.0 { lo[a] } else { hi[a] };
                p[b] = if j == 0.0 { lo[b] } else { hi[b] };
                p
            };
            let mut n = [0.0; 3];
            n[axis] = sign;
            let q = [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)];
            out.push(Tri { p: [q[0], q[1], q[2]], n: [n; 3], id });
            out.push(Tri { p: [q[0], q[2], q[3]], n: [n; 3], id });
        }
    }
}

/// A gun modelled with its barrel along `dir` (a unit axis vector, signed),
/// up along z unless the barrel is: a long body, a thicker stock end, a
/// grip, with the muzzle marker at the barrel end and a hand marker at the
/// grip.
fn gun(dir: [f32; 3], length: f32, height: f32) -> Weapon {
    // Build along +x with z up, then turn x to `dir`.
    let mut tris = vec![];
    cuboid([0.0, -0.01, 0.0], [length, 0.01, height * 0.45], 1, &mut tris);
    cuboid([0.0, -0.012, -height * 0.5], [length * 0.2, 0.012, 0.0], 2, &mut tris);
    cuboid([length * 0.35, -0.012, -height * 0.4], [length * 0.45, 0.012, 0.0], 3, &mut tris);
    // The model's x is `dir`; its z stays up unless the barrel is vertical.
    let (ey, ez) = if dir[2] != 0.0 {
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0])
    } else if dir[0] != 0.0 {
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0])
    } else {
        ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])
    };
    let turn = |p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| dir[k] * p[0] + ey[k] * p[1] + ez[k] * p[2]) };
    for t in &mut tris {
        t.p = t.p.map(turn);
        t.n = t.n.map(turn);
    }
    Weapon {
        label: "test gun".into(),
        tris,
        markers: vec![
            ("primary trigger".into(), turn([length, 0.0, height * 0.2])),
            ("left hand marine".into(), turn([length * 0.4, 0.0, -height * 0.1])),
        ],
    }
}

fn barrel_right(wp: &Weapon) {
    let view = orient(wp).unwrap();
    let (m, g) = (wp.muzzle().unwrap(), wp.grip().unwrap());
    let d = sub(m, g);
    assert!(dot(d, view.u) > 0.0, "{:?}: the muzzle is left of the grip", view.u);
    // u, v, w are a right-handed frame.
    for (a, b) in [(view.u, view.v), (view.u, view.w), (view.v, view.w)] {
        assert!(dot(a, b).abs() < 1e-4);
    }
    assert!(dot(cross(view.u, view.v), view.w) > 0.99);
}

#[test]
fn the_barrel_is_to_the_right_whichever_way_the_model_faces() {
    for dir in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
        let wp = gun(dir, 0.3, 0.1);
        barrel_right(&wp);
        let (g, _) = glyph(&wp).unwrap();
        assert!(g.is_retail_shaped(), "{dir:?}: {}x{}", g.width, g.height);
    }
}

#[test]
fn a_barrel_off_every_axis_is_laid_flat_and_a_hand_below_it_does_not_tilt_it() {
    // Turned 45 degrees about z: neither x nor y is within 32 degrees.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let mut wp = gun([1.0, 0.0, 0.0], 0.3, 0.1);
    let turn = |p: [f32; 3]| [p[0] * s - p[1] * s, p[0] * s + p[1] * s, p[2]];
    for t in &mut wp.tris {
        t.p = t.p.map(turn);
        t.n = t.n.map(turn);
    }
    for m in &mut wp.markers {
        m.1 = turn(m.1);
    }
    let view = orient(&wp).unwrap();
    assert!((dot(view.u, [s, s, 0.0]) - 1.0).abs() < 1e-3, "{:?}", view.u);
    assert_eq!(view.v, [0.0, 0.0, 1.0]);
    barrel_right(&wp);
    assert!(glyph(&wp).unwrap().0.is_retail_shaped());

    // The hand marker far below the muzzle's height (a pistol's grip): the
    // barrel is still along x, not tilted down toward the hand.
    let mut low = gun([1.0, 0.0, 0.0], 0.3, 0.1);
    low.markers[1].1[2] = -0.25;
    assert_eq!(orient(&low).unwrap().u, [1.0, 0.0, 0.0]);
}

#[test]
fn a_standing_barrel_keeps_its_tilt() {
    // The flamethrower's markers lean 20 degrees off z: the view follows
    // them, not the nearest axis.
    let (sn, cs) = 20f32.to_radians().sin_cos();
    let mut wp = gun([0.0, 0.0, 1.0], 0.4, 0.15);
    wp.markers[0].1 = [0.0, 0.0, 0.4];
    wp.markers[1].1 = [0.0, 0.0, 0.16];
    let lean = |p: [f32; 3]| [p[0] * cs + p[2] * sn, p[1], -p[0] * sn + p[2] * cs];
    for t in &mut wp.tris {
        t.p = t.p.map(lean);
        t.n = t.n.map(lean);
    }
    for m in &mut wp.markers {
        m.1 = lean(m.1);
    }
    let view = orient(&wp).unwrap();
    let d = norm(sub(wp.muzzle().unwrap(), wp.grip().unwrap())).unwrap();
    assert!(dot(view.u, d) > 0.999, "{:?} vs {d:?}", view.u);
    barrel_right(&wp);
    assert!(glyph(&wp).unwrap().0.is_retail_shaped());
}

#[test]
fn the_markers_decide_not_the_longer_side() {
    // A model long along x with its muzzle marker at -x: faces left, so it
    // is turned, not left as the axis guess would have it.
    let wp = gun([-1.0, 0.0, 0.0], 0.3, 0.1);
    let view = orient(&wp).unwrap();
    assert_eq!(view.u, [-1.0, 0.0, 0.0]);
}

#[test]
fn a_weapon_without_both_markers_is_drawn_along_its_longest_axis() {
    // A sword: long along y, no markers at all: the axis, positive.
    let mut sword = gun([0.0, 1.0, 0.0], 0.9, 0.1);
    sword.markers.clear();
    assert_eq!(orient(&sword).unwrap().u, [0.0, 1.0, 0.0]);
    assert!(glyph(&sword).unwrap().0.is_retail_shaped());
    // A muzzle alone decides the sign: it sits at -x of the centre.
    let mut hammer = gun([1.0, 0.0, 0.0], 0.6, 0.15);
    hammer.markers = vec![("primary trigger".into(), [-0.3, 0.0, 0.0])];
    assert_eq!(orient(&hammer).unwrap().u, [-1.0, 0.0, 0.0]);
    // A grip alone: the blade runs away from it.
    hammer.markers = vec![("ground point".into(), [0.55, 0.0, 0.0])];
    assert_eq!(orient(&hammer).unwrap().u, [-1.0, 0.0, 0.0]);
    // A blade standing along z is looked at along z.
    let mut tall = gun([0.0, 0.0, 1.0], 0.9, 0.1);
    tall.markers.clear();
    assert_eq!(orient(&tall).unwrap().u, [0.0, 0.0, 1.0]);
    assert!(glyph(&tall).unwrap().0.is_retail_shaped());
    // A mesh with no extent still has no direction to name.
    let mut none = gun([1.0, 0.0, 0.0], 0.3, 0.1);
    none.markers.clear();
    none.tris.clear();
    assert!(matches!(orient(&none), Err(Error::NoBarrel(_))));
}

#[test]
fn one_scale_holds_across_weapons_inside_retails_range() {
    // Small and large weapons keep their proportions at the one scale
    // until retail's limits bite.
    let (pistol, rifle) = (scale(0.088, 0.091), scale(0.289, 0.107));
    assert_eq!(rifle.1, 22);
    assert!(pistol.0 < rifle.0 / 2 && pistol.1 >= crate::MIN_HEIGHT);
    // Same ppu: the rifle's width is its length at 205 px a unit.
    assert_eq!(rifle.0, (0.289 * PX_PER_UNIT).round() as usize);
    // The sniper rifle is held to 100 wide, and no lower than 18 tall.
    let sniper = scale(0.619, 0.107);
    assert_eq!(sniper, (100, 18));
    // A tall weapon is held to 23.
    assert_eq!(scale(0.573, 0.291).1, 23);
    for (eu, ev) in [(0.05, 0.05), (0.6, 0.02), (0.2, 0.5), (1.0, 1.0), (0.001, 0.001)] {
        let (w, h) = scale(eu, ev);
        assert!((1..=100).contains(&w) && (18..=23).contains(&h), "{eu} x {ev}: {w}x{h}");
    }
}

#[test]
fn a_glyph_has_line_work_inside() {
    let (g, _) = glyph(&gun([1.0, 0.0, 0.0], 0.3, 0.1)).unwrap();
    let (w, h) = (usize::from(g.width), usize::from(g.height));
    let levels: std::collections::BTreeSet<_> = g.alpha.iter().copied().collect();
    assert!(levels.contains(&crate::FILL) && levels.contains(&crate::LINE));
    // Lines that are not on the outline: bright pixels with ink all round.
    let inner = (1..h - 1)
        .flat_map(|y| (1..w - 1).map(move |x| (x, y)))
        .filter(|&(x, y)| g.at(x, y) >= crate::LINE && g.at(x - 1, y) > 0 && g.at(x + 1, y) > 0 && g.at(x, y - 1) > 0 && g.at(x, y + 1) > 0)
        .count();
    assert!(inner >= 8, "{inner} interior line pixels");
}

#[test]
fn fit_keeps_proportions_inside_the_box() {
    assert_eq!(fit(0.30, 0.10, 34, 12), (34, 11));
    assert_eq!(fit(0.10, 0.10, 34, 12), (12, 12));
    assert_eq!(fit(0.30, 0.02, 34, 12), (34, 2));
    assert_eq!(fit(1e-3, 1.0, 34, 12), (1, 12));
}

#[test]
fn an_icon_is_drawn_into_its_box_barrel_to_the_right() {
    let wp = gun([1.0, 0.0, 0.0], 0.8, 0.2);
    let (icon, log) = icon(&wp, 34, 12).unwrap();
    assert!(icon.width <= 34 && icon.height <= 12 && icon.width > 12, "{log}");
    assert_eq!(icon.cover.len(), icon.width * icon.height);
    assert_eq!(icon.cut.len(), icon.cover.len());
    assert!(icon.cover.iter().all(|c| (0.0..=1.0).contains(c)));
    // Ink touches both ends of the long axis, and the barrel end is the
    // thinner one on the right half: the stock block is on the left.
    let col = |x: usize| (0..icon.height).map(|y| icon.cover[y * icon.width + x]).sum::<f32>();
    assert!(col(0) > 0.0 && col(icon.width - 1) > 0.0);
    assert!(col(0) > col(icon.width - 1) || col(icon.width / 2) > 0.0);
}

#[test]
fn an_icon_into_an_empty_box_is_an_error() {
    let wp = gun([1.0, 0.0, 0.0], 0.8, 0.2);
    assert!(icon(&wp, 0, 12).is_err());
}

#[test]
fn a_model_with_seams_has_cut_pixels() {
    let wp = gun([1.0, 0.0, 0.0], 0.8, 0.2);
    let (icon, _) = icon(&wp, 68, 24).unwrap();
    assert!(icon.cut.iter().any(|&c| c > 0.0));
}

fn assert_composed(fitted: &Icon, composed: &Icon, x: usize, y: usize) {
    let assert_layer = |fitted_layer: &[f32], layer: &[f32]| {
        let mut expected = vec![0.0; composed.width * composed.height];
        for (row, pixels) in fitted_layer.chunks_exact(fitted.width).enumerate() {
            let dst = (y + row) * composed.width + x;
            expected[dst..dst + fitted.width].copy_from_slice(pixels);
        }
        assert_eq!(layer, expected.as_slice());
    };
    assert_layer(&fitted.cover, &composed.cover);
    assert_layer(&fitted.cut, &composed.cut);
}

#[test]
fn reset_centres_the_existing_icon_pixel_for_pixel() {
    let wp = gun([1.0, 0.0, 0.0], 0.8, 0.2);
    for (width, height) in [(35, 17), (81, 9), (1, 1)] {
        let (fitted, _) = icon(&wp, width, height).unwrap();
        let reset = adjusted_icon(&wp, width, height, 0.0, 100.0, [0, 0], 50.0).unwrap();
        assert_eq!((reset.width, reset.height), (width, height));
        assert_composed(&fitted, &reset, (width - fitted.width) / 2, (height - fitted.height) / 2);
        assert_eq!(reset, adjusted_icon(&wp, width, height, 360.0, 100.0, [0, 0], 50.0).unwrap());
    }
}

#[test]
fn turning_foreshortens_the_model_and_changes_which_parts_are_visible() {
    let mut tris = vec![];
    cuboid([0.0, -0.06, -0.08], [0.3, 0.06, 0.08], 1, &mut tris);
    cuboid([0.3, -0.03, -0.04], [0.5, 0.03, 0.04], 2, &mut tris);
    let wp = Weapon {
        label: "test model".into(),
        tris,
        markers: vec![
            ("primary trigger".into(), [0.5, 0.0, 0.0]),
            ("ground point".into(), [0.0, 0.0, 0.0]),
        ],
    };
    let draw = |turn| adjusted_icon(&wp, 60, 24, turn, 100.0, [0, 0], 50.0).unwrap();
    let side = draw(0.0);
    let muzzle = draw(90.0);
    let back = draw(-90.0);
    assert!(muzzle.cover.iter().sum::<f32>() < side.cover.iter().sum::<f32>() / 2.0);
    assert_eq!(muzzle.cover, back.cover);
    assert!(muzzle.cut.iter().any(|&cut| cut > 0.0));
    assert!(back.cut.iter().all(|&cut| cut == 0.0));
}

#[test]
fn line_depth_changes_the_cut_without_changing_the_silhouette() {
    let wp = gun([1.0, 0.0, 0.0], 0.8, 0.2);
    let draw = |lines| adjusted_icon(&wp, 68, 24, 0.0, 100.0, [0, 0], lines).unwrap();
    let bare = draw(0.0);
    let standard = draw(50.0);
    let deep = draw(100.0);
    assert_eq!(bare.cover, standard.cover);
    assert_eq!(deep.cover, standard.cover);
    assert!(bare.cut.iter().all(|&cut| cut == 0.0));
    assert!(standard.cut.iter().any(|&cut| cut > 0.0));
    assert!(deep.cut.iter().zip(&standard.cut).all(|(&deep, &standard)| deep == 2.0 * standard));
}

#[test]
fn size_and_placement_fit_without_cropping() {
    let wp = gun([1.0, 0.0, 0.0], 0.8, 0.2);
    let (width, height) = (80, 40);
    let (half, _) = icon(&wp, width / 2, height / 2).unwrap();
    let (dx, dy) = (width - half.width, height - half.height);
    let draw = |place| adjusted_icon(&wp, width, height, 0.0, 50.0, place, 50.0).unwrap();
    assert_composed(&half, &draw([3, -2]), dx / 2 + 3, dy / 2 - 2);
    assert_composed(&half, &draw([i32::MIN, i32::MAX]), 0, dy);
    assert_composed(&half, &draw([i32::MAX, i32::MIN]), dx, 0);

    let max = adjusted_icon(&wp, width, height, 0.0, 100.0, [0, 0], 50.0).unwrap();
    assert_eq!(max, adjusted_icon(&wp, width, height, 0.0, 200.0, [0, 0], 50.0).unwrap());
}

#[test]
fn adjusted_icons_reject_invalid_boxes_and_non_finite_controls() {
    let wp = gun([1.0, 0.0, 0.0], 0.8, 0.2);
    for (width, height) in [(0, 12), (24, 0), (usize::MAX, 2)] {
        assert!(adjusted_icon(&wp, width, height, 0.0, 100.0, [0, 0], 50.0).is_err());
    }
    for (turn, size, lines) in [(f32::NAN, 100.0, 50.0), (0.0, f32::INFINITY, 50.0), (0.0, 100.0, f32::NEG_INFINITY)] {
        assert!(adjusted_icon(&wp, 24, 12, turn, size, [0, 0], lines).is_err());
    }
}
