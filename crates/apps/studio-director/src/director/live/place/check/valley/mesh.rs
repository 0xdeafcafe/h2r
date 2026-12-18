//! Build a temporary pathfinding graph from the exported one-metre cells.
//! Shared edges are the only portals. These tiny sectors establish topology
//! alone and do not imply passage for an actor of any particular size.
use super::{METRES, Point, Station};
use pathfind::corridor;
use scenario_edit::nav_view::LevelPathfinding;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

type Cell = [f32; 6];
type Quad = [Point; 4];

pub(super) fn validate(cells: &[Cell]) -> Result<(), String> {
    if cells.len() > 4000 {
        return Err("at most 4000 walk cells".into());
    }
    let mut keys = BTreeSet::new();
    let mut corners = BTreeMap::new();
    for cell in cells {
        let [x, z, a, b, c, d] = *cell;
        if !cell.iter().all(|n| n.is_finite() && n.abs() <= 250.)
            || x.fract() != 0.
            || z.fract() != 0.
            || x >= 250.
            || z >= 250.
        {
            return Err("expected integer walk cell origins and corners within ±250 m".into());
        }
        let (x, z) = (x as i32, z as i32);
        if !keys.insert((x, z)) {
            return Err(format!("duplicate walk cell at {x},{z}"));
        }
        for (i, j, h) in [(x, z, a), (x + 1, z, b), (x + 1, z + 1, c), (x, z + 1, d)] {
            if corners.insert((i, j), h).is_some_and(|prior| prior != h) {
                return Err(format!("inconsistent walk cell corner at {i},{j}"));
            }
        }
    }
    Ok(())
}

fn local([x, h, z]: Point) -> Point {
    [x / METRES, -z / METRES, h / METRES]
}

fn append(quads: &mut Vec<Quad>, [x, z, a, b, c, d]: Cell) {
    let [a, b, c, d] = [
        [x, a, z],
        [x + 1., b, z],
        [x + 1., c, z + 1.],
        [x, d, z + 1.],
    ]
    .map(local);
    // Keep the 00→11 diagonal on twisted cells. Reverse winding after -Z
    // and average shared edges symmetrically for bit-identical endpoints.
    let midpoint = |p: Point, q: Point| std::array::from_fn(|i| (p[i] + q[i]) * 0.5);
    for [p, q, r] in [[a, c, b], [a, d, c]] {
        let centre = std::array::from_fn(|i| (p[i] + q[i] + r[i]) / 3.);
        let [pq, qr, rp] = [midpoint(p, q), midpoint(q, r), midpoint(r, p)];
        quads.extend([
            [p, pq, centre, rp],
            [q, qr, centre, pq],
            [r, rp, centre, qr],
        ]);
    }
}

pub(super) fn inspect(cells: &[Cell], sites: &[Station]) -> Value {
    let mut quads = Vec::with_capacity(cells.len() * 6);
    for &cell in cells {
        append(&mut quads, cell);
    }
    let pf = match corridor::from_quads(&quads) {
        Ok(pf) => pf,
        Err(error) => {
            return json!({
                "status":"error","error":error,"cells":cells.len(),"quads":quads.len()
            });
        }
    };
    let mut level = LevelPathfinding::default();
    level.add(0, map::TagId::NULL, Some(&pf));
    let islands = level.islands();
    let components = islands.iter().collect::<BTreeSet<_>>().len();
    let mut matches = Vec::new();
    let mut supported = 0;
    for site in sites {
        let p = local(site.at);
        let nearest = level
            .sectors
            .iter()
            .enumerate()
            .filter(|(_, s)| s.floor())
            .map(|(i, s)| {
                let c = s.center();
                let d = (p[0] - c[0]).hypot(p[1] - c[1]).hypot(p[2] - c[2]) * METRES;
                (d, s.sector, islands[i])
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let hit = nearest.filter(|n| n.0 <= 0.6);
        supported += usize::from(hit.is_some());
        matches.push(json!({
            "id":site.id,"sector":hit.map(|n| n.1),"component":hit.map(|n| n.2),
            "distance_m":nearest.map(|n| n.0)
        }));
    }
    let status = if components != 1 {
        "disconnected"
    } else if supported != sites.len() {
        "missing_sites"
    } else {
        "connected"
    };
    json!({
        "status":status,"cells":cells.len(),"quads":quads.len(),
        "sectors":pf.sectors.len(),"links":pf.links.len(),"components":components,
        "supported_sites":supported,"sites":matches
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incursion_survey_twisted_neighbours_share_portals() {
        let a = [0., 0., 0., 0.1, 0., 0.2];
        let b = [1., 0., 0.1, 0., 0.2, 0.];
        let mut places = [
            Station {
                id: "one".into(),
                at: [0., 0., 0.],
            },
            Station {
                id: "two".into(),
                at: [2., 0.2, 1.],
            },
        ];
        validate(&[a, b]).unwrap();
        let mesh = inspect(&[a, b], &places);
        assert_eq!(mesh["status"], "connected", "{mesh}");
        assert_eq!(mesh["sectors"], 12);
        assert_eq!(mesh["components"], 1);
        assert_eq!(mesh["supported_sites"], 2);
        places[1].at[1] = 4.;
        let mesh = inspect(&[a, b], &places);
        assert_eq!(mesh["status"], "missing_sites");
        assert!(mesh["sites"][1]["sector"].is_null());
        let mesh = inspect(&[a, [1., 1., 0., 0., 0., 0.]], &places);
        assert_eq!(mesh["status"], "disconnected");
        assert_eq!(mesh["components"], 2);
    }

    #[test]
    fn incursion_survey_invalid_cells_and_unwalkable_floors() {
        let flat = [0.; 6];
        assert!(validate(&[flat, flat]).is_err());
        assert!(validate(&[flat, [1., 0., 1., 0., 0., 0.]]).is_err());
        assert!(validate(&vec![flat; 4001]).is_err());
        for bad in [f32::NAN, 0.5, 250., -251.] {
            assert!(validate(&[[bad, 0., 0., 0., 0., 0.]]).is_err());
        }
        let mesh = inspect(&[[0., 0., 0., 4., 4., 0.]], &[]);
        assert_eq!(mesh["status"], "error");
        assert!(mesh["error"].is_string());
    }
}
