//! The Clanker mesh of a composed place (`bots::live_nav`): what a bot
//! walks on in a live run must hold every walk this place's checks proved.
use super::*;
use bots::cache::MapData;
use bots::live_nav::{Ground, build};
use sim_collision::hulls::Hull;
use sim_collision::patches::{Grid, Set};
use std::sync::Arc;

fn ground(place: &Place) -> Ground {
    let grids: Vec<Arc<Grid>> = place
        .patches
        .iter()
        .map(|p| {
            let mut holes = [0u64; 64];
            for (row, c) in holes.iter_mut().zip(p.holes.chunks_exact(8)) {
                *row = u64::from_le_bytes(c.try_into().unwrap());
            }
            Arc::new(Grid::new(p.at, p.z0, p.heights.clone(), holes).unwrap())
        })
        .collect();
    let hulls: Vec<Hull> = place
        .instances
        .iter()
        .flat_map(|i| &i.hulls)
        .map(|h| Hull { planes: h.planes.clone() })
        .collect();
    Ground::of(None, &Set::new().with(&grids), &hulls, &mut Default::default())
}

/// Every line of points in the checks: a walk the place was checked by.
fn walks(v: &serde_json::Value, key: &str, out: &mut Vec<(String, Point, Point)>) {
    let point = |p: &serde_json::Value| serde_json::from_value::<Point>(p.clone()).ok();
    match v {
        serde_json::Value::Array(items) if items.len() >= 2 && items.iter().all(|p| point(p).is_some()) => {
            out.push((key.to_owned(), point(&items[0]).unwrap(), point(items.last().unwrap()).unwrap()));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|i| walks(i, key, out)),
        serde_json::Value::Object(map) => map.iter().for_each(|(k, i)| walks(i, &format!("{key}.{k}"), out)),
        _ => {}
    }
}

fn on_mesh(data: &MapData, p: Point) -> Option<u32> {
    data.nav.nearest(p, 1.0, 1.0, 1.5).map(|(i, _)| i)
}

fn check(name: &str, place: &Place) -> usize {
    let data = build(&ground(place), bots::vis::Threads { count: 2, background: false }).unwrap();
    let joins = [("entry", place.entry), ("exit", place.exit)];
    let marks = [("yard", place.yard), ("deck", place.deck), ("stores", place.stores_point())];
    for (what, p) in joins.iter().chain(&marks) {
        assert!(on_mesh(&data, *p).is_some(), "{name}: the mesh misses the {what} at {p:?}");
    }
    let mut lines = Vec::new();
    walks(&place.report["checks"], "checks", &mut lines);
    walks(&json!(place.to_deck), "to_deck", &mut lines);
    assert!(!lines.is_empty(), "{name}: no walk checks");
    let mut broken = Vec::new();
    for (key, a, b) in &lines {
        let (from, to) = (on_mesh(&data, *a), on_mesh(&data, *b));
        let (Some(from), Some(to)) = (from, to) else {
            broken.push(format!("{key} ends off the mesh: {a:?} {from:?}, {b:?} {to:?}"));
            continue;
        };
        if data.nav.corridor(from, to).is_none() {
            broken.push(format!("{key} does not connect {a:?} to {b:?}"));
        }
    }
    let kinds = data.nav.edges.iter().fold(std::collections::BTreeMap::new(), |mut m, e| {
        *m.entry(format!("{:?}", e.kind)).or_insert(0) += 1;
        m
    });
    eprintln!("{name}: {} polygons, links {kinds:?}, {} walks", data.nav.polys.len(), lines.len());
    assert!(broken.is_empty(), "{name}: {} of {} walks broken:\n{}", broken.len(), lines.len(), broken.join("\n"));
    lines.len()
}

#[test]
fn every_checked_walk_connects_on_the_live_mesh_and_it_covers_the_yard_deck_stores_and_joins() {
    let mut checked = 0;
    checked += check("destination 1", &build_place(1, &Design::default()));
    checked += check("terminal court", &build_place(MAX_INDEX, &Design::default()));
    let island = Design { kind: Kind::Shore, environment: Some(Environment::Island), ..Design::default() };
    if let Ok(place) = super::build(2, &island) {
        checked += check("island", &place);
    }
    assert!(checked >= 4, "{checked}");
}

fn build_place(index: u32, design: &Design) -> Place {
    super::build(index, design).unwrap()
}
