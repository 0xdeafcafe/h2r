use water_edit::{Bend, Body};

use super::*;

fn body(id: &str, shape: Shape) -> Op {
    let of = serde_json::json!({"id": id, "look": "sea", "shape": shape});
    Op::Put { body: serde_json::from_value::<Body>(of).expect("a body"), at: None }
}

/// A valley down to the east, with a pond's worth of water by its foot.
fn waters() -> Waters {
    let mut waters = Waters::default();
    let bend = |x: f32| Bend { at: [x, 0.0], width: 4.0 };
    for op in [
        body("beck", Shape::River { path: vec![bend(-24.0), bend(0.0), bend(24.0)], deep: 0.5, speed: 1.5 }),
        body("pool", Shape::Rectangle { at: [0.0, 20.0], size: [6.0, 6.0], turn: 0.0, z: 3.0 }),
    ] {
        waters.apply(&op).expect("it takes it");
    }
    waters
}

fn ground() -> Arc<Ground> {
    Arc::new(Ground::flat([-1, -1], [2, 2], 1.0).expect("a ground"))
}

#[test]
fn the_picture_and_the_game_get_the_same_water() {
    let drawn = draw(&waters(), Some(ground()), true).expect("it draws");
    let doc = drawn.doc(None);
    assert_eq!(doc.check(), Ok(()));
    assert_eq!(doc.sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["beck", "pool"]);
    assert_eq!((doc.sheets[0].drift, doc.sheets[1].drift), ([0.0, -1.5], [0.0, 0.0]), "a river's v runs against it");
    assert!(level_packs::water_authored::Doc::parse(&doc.to_yaml().unwrap()).is_ok_and(|read| read == doc));
    let pools = drawn.pools(None);
    for (pool, sheet) in pools.iter().zip(&doc.sheets) {
        assert_eq!((&pool.triangles, pool.colour), (&sheet.triangles, sheet.look.colour));
        assert!(pool.corners.iter().zip(&sheet.corners).all(|(p, s)| p[..4] == s[..4]));
        let shore = sheet.shore.expect("a shore");
        assert_eq!(pool.shore, [shore.reach, shore.foam], "foam lies as far out in both");
        // The nearer the shore the more foam, by the corner's own measure.
        assert!(pool.corners.iter().zip(&sheet.corners).all(|(p, s)| (p[4] < shore.reach) == (s[5] > 0.0) || (p[4] - shore.reach).abs() < 0.05));
    }
    let light = Some([0.5, 0.25, 2.0]);
    let pool = &drawn.pools(light)[0];
    assert_eq!((pool.colour, pool.light.as_slice()), (doc.sheets[0].look.colour, &[light.unwrap()][..]), "its foam is lit too");
    assert!(pool.corners.iter().all(|c| c[4] > level_picture::dress::UNKNOWN));
}

#[test]
fn a_drag_draws_fewer_triangles_and_many_bodies_share_them() {
    let count = |waters: &Waters, fine| -> usize {
        draw(waters, Some(ground()), fine).expect("it draws").sheets.iter().map(|s| s.triangles.len()).sum()
    };
    let few = waters();
    assert!(count(&few, false) <= TRIANGLES_DRAGGED && count(&few, true) <= TRIANGLES);
    let mut many = Waters::default();
    for k in 0..40 {
        let at = [-28.0 + 7.0 * (k % 8) as f32, -28.0 + 7.0 * (k / 8) as f32];
        many.apply(&body(&format!("p{k}"), Shape::Rectangle { at, size: [6.0, 6.0], turn: 0.0, z: 3.0 }))
            .expect("it takes it");
    }
    assert!(count(&many, true) <= TRIANGLES);
}

#[test]
fn a_level_with_no_height_sheet_has_pools_and_no_lakes_or_rivers() {
    let laid = lay(&waters(), None).expect("it lays");
    assert_eq!(laid.left_out, ["beck"]);
    let pool = laid.pools.get("pool").expect("the pool");
    assert_eq!((pool.z, pool.extent(&laid.ground).size), (Some(3.0), [6.0, 6.0]));
    assert!(pool.notes.is_empty());
    let drawn = draw(&waters(), None, true).expect("it draws");
    assert!(drawn.sheets[0].corners.iter().all(|c| c[3] == 4.0), "as deep as it says");
}

#[test]
fn water_is_as_bright_as_the_light_on_it() {
    let half = lit([0.2, 0.4, 0.8], Some([0.5, 0.5, 2.0]));
    assert_eq!(half, [0.1, 0.2, 1.0]);
    assert_eq!(lit([0.2, 0.4, 0.8], None), [0.2, 0.4, 0.8]);
}
