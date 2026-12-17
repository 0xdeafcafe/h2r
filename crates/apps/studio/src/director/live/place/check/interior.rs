//! Local side routes branch from the packed approach and rejoin at an
//! existing objective. Keep the main guides and all squad orders intact.
use super::{Place, Point, Value, World, json};

impl World<'_> {
    pub(super) fn interior(&self, place: &Place) -> Result<Option<Value>, String> {
        if place.route.is_none() {
            return Ok(None);
        }
        let [x, y, top] = place.deck;
        let s = y.signum();
        let stores = place.stores_point();
        let high = |u, v| [x + u, y + s * v, top];
        let low = |u, v| [x + u, y + s * v, stores[2]];
        let (name, activity, anchor, upper, lower) = match y.abs() as i32 {
            48 => (
                "wall_complex",
                "controls",
                place.deck,
                vec![
                    high(-10., 0.),
                    high(-10., -2.95),
                    high(5.25, -2.95),
                    high(5.25, 0.),
                    place.deck,
                ],
                vec![
                    low(0., -3.4),
                    low(-4.4, -3.4),
                    low(-4.4, 3.1),
                    low(2.5, 3.1),
                    stores,
                ],
            ),
            56 => (
                "relic_temple",
                "relic",
                stores,
                vec![
                    high(-9., 0.),
                    high(-9., -1.4),
                    high(-2.2, -1.4),
                    high(-2.2, -3.05),
                    high(6.6, -3.05),
                    high(6.6, 0.),
                    place.deck,
                ],
                vec![
                    [x - 2.65, y - s * 8., stores[2] - 0.03],
                    low(-2.65, -4.),
                    low(-2.65, 3.45),
                    stores,
                ],
            ),
            _ => return Ok(None),
        };
        let upper_grade = self.environment_walk(&upper, ["upper flank", "upper retreat"])?;
        let lower_grade = self.environment_walk(&lower, ["lower flank", "lower retreat"])?;
        self.clear(anchor, 1.2, 1.6)
            .map_err(|why| format!("{activity} interaction: {why}"))?;
        // A flank without intervening cover is just an offset walk. Sample
        // the eye lines from the through aisle across each partition.
        let screens: [[Point; 2]; 2] = if y.abs() == 48. {
            [
                [high(-6., 0.), high(-6., -2.95)],
                [low(0., -1.6), low(-4.4, -1.6)],
            ]
        } else {
            [
                [high(3., 0.), high(3., -3.05)],
                [low(0., 0.), low(0., 3.45)],
            ]
        };
        for sight in screens {
            if !self
                .solids
                .iter()
                .any(|h| pathfind::incursion::obscures_posts(&h.planes, sight))
            {
                return Err(format!("unprotected {name} flank at {sight:?}"));
            }
        }
        Ok(Some(json!({
            "name": name, "activity": activity, "interaction": anchor,
            "deck": place.deck, "stores": stores, "extraction": place.yard,
            "upper_flank": upper, "lower_flank": lower,
            "max_grade_deg": upper_grade.max(lower_grade),
        })))
    }
}

#[cfg(test)]
mod tests {
    use crate::director::live::place::{Design, Environment, Kind, Side, build, check};
    use serde_json::json;

    #[test]
    fn both_buildings_keep_the_original_flight_and_distinct_side_walks() {
        for (env, kind, name) in [
            (Environment::Gorge, Kind::Freight, "wall_complex"),
            (Environment::Island, Kind::Shore, "relic_temple"),
            (Environment::Seafront, Kind::Shore, "relic_temple"),
        ] {
            for (index, side, draw) in [(1, Side::North, 255), (4, Side::South, 0)] {
                let plan = Design {
                    kind,
                    side,
                    environment: Some(env),
                    shape: Some([draw; 8]),
                    ..Design::default()
                };
                let p = build(index, &plan).unwrap_or_else(|e| panic!("{env:?} {side:?}: {e}"));
                let checks = &p.report["checks"];
                let rooms = &checks["interior"];
                assert_eq!(rooms["name"], name);
                let anchor = if env == Environment::Gorge {
                    p.deck
                } else {
                    p.stores_point()
                };
                assert_eq!(rooms["interaction"], json!(anchor));
                assert_eq!(rooms["extraction"], json!(p.yard));
                assert!(rooms["max_grade_deg"].as_f64().unwrap() < 1.);
                let upper = rooms["upper_flank"].as_array().unwrap();
                let lower = rooms["lower_flank"].as_array().unwrap();
                assert_eq!(upper.last().unwrap(), &json!(p.deck));
                assert_eq!(lower.last().unwrap(), &json!(p.stores_point()));
                for path in [upper, lower] {
                    assert!(path.iter().any(|q| {
                        (q[1].as_f64().unwrap().abs() - f64::from(p.deck[1].abs())).abs() > 2.8
                    }));
                }
                let posts = checks["native_corridor"]["defense"].as_array().unwrap();
                for surface in [2, 3, 4] {
                    assert!(posts.iter().any(|post| post["surface"] == surface));
                }
            }
        }
    }

    #[test]
    fn removing_the_partition_invalidates_the_flank() {
        let design = Design {
            environment: Some(Environment::Island),
            kind: Kind::Shore,
            shape: Some([128; 8]),
            ..Design::default()
        };
        let mut p = build(1, &design).unwrap();
        p.instances.retain(|i| !i.id.contains(".temple_crypt:"));
        let error = check::verify(&p, &p.alternative).unwrap_err();
        assert!(error.contains("unprotected relic_temple flank"), "{error}");
    }

    #[test]
    fn a_screen_blocking_only_the_gallery_side_walk_refuses_the_place() {
        let design = Design {
            environment: Some(Environment::Gorge),
            shape: Some([128; 8]),
            ..Design::default()
        };
        let mut p = build(1, &design).unwrap();
        let [x, y, z] = p.deck;
        let screen = p
            .instances
            .iter()
            .filter(|item| item.id.contains(".wall_gallery:"))
            .flat_map(|item| &item.hulls)
            .find(|h| check::intersects(h, [x - 6., y - 1.5, z + 0.6], 0., 0.))
            .unwrap()
            .clone();
        let mut obstacle = crate::director::site::Instance {
            id: "gallery_obstruction".into(),
            hulls: vec![screen],
        };
        crate::director::expedition::crossing::place_on_chord(
            std::slice::from_mut(&mut obstacle),
            [0., -1.45, 0.],
            [0.; 2],
        );
        p.instances.push(obstacle);
        let error = check::verify(&p, &p.alternative).unwrap_err();
        assert!(error.contains("upper flank: blocked route"), "{error}");
    }
}
