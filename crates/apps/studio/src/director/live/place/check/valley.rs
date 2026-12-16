//! Compare the web valley's survey with a solved destination. Ick plan
//! brief bfe84520e83a, valley-landmarks, forerunner-architecture and
//! forerunner-terrain, articles only. No meshes enter the survey.
use super::World;
use crate::director::live::place::{self, Design, Environment, Place, Point, native};
use crate::director::live::{Plan, creative::Counts};
use pathfind::{corridor, incursion};
use scenario_edit::nav_view::LevelPathfinding;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod mesh;

const METRES: f32 = 3.048;
const SPURS: [&str; 4] = ["reserve", "uplink", "vault", "ruin"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Survey {
    format: String,
    seed: u32,
    places: [Station; 7],
    routes: [Trail; 6],
    #[serde(default)]
    walk_cells: Vec<[f32; 6]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Station {
    id: String,
    at: Point,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trail {
    to: String,
    points: Vec<Point>,
}

fn horizontal(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

impl Survey {
    fn validate(&self) -> Result<(Point, f32), String> {
        if self.format != "incursion.valley/1" {
            return Err("expected incursion.valley/1".into());
        }
        mesh::validate(&self.walk_cells)?;
        let bounded = |p: &Point| p.iter().all(|n| n.is_finite() && n.abs() <= 250.);
        let sites: BTreeMap<_, _> = self.places.iter().map(|s| (s.id.as_str(), s.at)).collect();
        for id in ["intake", "relay", "gauge"].into_iter().chain(SPURS) {
            if !sites.get(id).is_some_and(bounded) {
                return Err(format!("missing or out-of-bounds site {id}"));
            }
        }
        let [a, b] = [sites["intake"], sites["relay"]];
        if (a[0] - b[0]).abs() < 1. || (a[2] - b[2]).abs() > 0.05 || (a[1] - b[1]).abs() > 0.05 {
            return Err("intake and relay must span a level crossing".into());
        }
        let middle = std::array::from_fn(|i| (a[i] + b[i]) * 0.5);
        let banks: Vec<_> = self.routes.iter().filter(|r| r.to == "gauge").collect();
        if banks.len() != 2
            || banks[0].points == banks[1].points
            || SPURS
                .iter()
                .any(|&id| self.routes.iter().filter(|r| r.to == id).count() != 1)
        {
            return Err("expected two distinct gauge routes and one route to each spur".into());
        }
        for r in &self.routes {
            if !(2..=256).contains(&r.points.len()) || !r.points.iter().all(bounded) {
                return Err(format!("{} needs 2–256 points in the valley", r.to));
            }
            let start = r.points[0];
            let joined = if r.to == "gauge" {
                horizontal(start, middle) <= 0.05
            } else {
                banks
                    .iter()
                    .any(|bank| bank.points.iter().any(|&p| horizontal(start, p) <= 0.05))
            };
            if !joined || horizontal(*r.points.last().unwrap(), sites[r.to.as_str()]) > 0.05 {
                return Err(format!("disconnected {} route", r.to));
            }
            let mut length = 0.;
            for pair in r.points.windows(2) {
                let step = horizontal(pair[0], pair[1]);
                length += step;
                if step < 0.001 || length > 512. {
                    return Err(format!("degenerate or overlong {} route", r.to));
                }
            }
        }
        Ok((a, (b[0] - a[0]).signum()))
    }
}

// Use the same checked seams, conservative budgets and five-sector flight as
// the live worker. Keep the comparison fixed across web seeds.
fn reference(index: u32) -> Result<(Place, Counts), String> {
    let mut previous = place::canyon()?;
    let mut counts = Counts::default().including(&previous)?;
    for slot in 1..=index {
        let mut plan = Plan::default();
        if slot == index {
            plan.design = Design {
                environment: Some(Environment::Gorge),
                shape: Some([0; 8]),
                ..Design::default()
            };
        }
        (previous, counts) = counts.checked(&previous, slot, &plan)?;
    }
    Ok((previous, counts))
}

pub(crate) fn survey(p: &Value) -> Result<Value, String> {
    let index = p
        .get("index")
        .map_or(Some(1), Value::as_u64)
        .filter(|&n| (1..=u64::from(place::MAX_INDEX)).contains(&n))
        .ok_or("survey index must be 1 through 4")? as u32;
    let data = Survey::deserialize(&p["survey"]).map_err(|e| format!("survey: {e}"))?;
    if p["survey"].get("walk_cells").is_some() && data.walk_cells.is_empty() {
        return Err("supply at least one walk cell or omit walk_cells".into());
    }
    let (intake, side) = data.validate()?;
    let (base, counts) = reference(index)?;
    let world = World {
        cells: base.patches.iter().map(|p| (p.at, p)).collect(),
        solids: base.instances.iter().flat_map(|i| &i.hulls).collect(),
        gate: Vec::new(),
    };
    let corridor = &base.report["checks"]["native_corridor"];
    let anchor = Point::deserialize(&corridor["start"]).map_err(|e| e.to_string())?;
    // Web metres, Y up. Orient the relay towards the outer bank. Keep
    // relative elevations, even when the point misses its support.
    let project = |[x, y, z]: Point| {
        [
            anchor[0] + (z - intake[2]) / METRES,
            anchor[1] + side * (x - intake[0]) / METRES,
            anchor[2] + (y - intake[1]) / METRES,
        ]
    };
    let quads = incursion::quads(index as u8, base.deck[1] as i32)?;
    let pf = corridor::from_quads(&quads)?;
    let mut level = LevelPathfinding::default();
    level.add(0, map::TagId::NULL, Some(&pf));
    let islands = level.islands();
    let locate = |p| {
        level
            .locate(p, Some(0))
            .filter(|h| h.floor && h.distance <= native::LIFT)
    };
    let origin = locate(anchor).ok_or("missing native survey anchor")?;
    let mut sites = Vec::new();
    for site in &data.places {
        let at = project(site.at);
        let ground = world.z(at[0], at[1]);
        let walk = ground.clone().and_then(|z| world.footing(at, z));
        let hit = locate(at);
        let blocker = match &hit {
            None => Some("outside the packed flight"),
            Some(h) if islands[h.index] != islands[origin.index] => {
                Some("separate navigation island")
            }
            _ => None,
        };
        sites.push(json!({
            "id":site.id, "world":at, "ground_z":ground.ok(), "walk_blocker":walk.err(),
            "local_sector":hit.map(|h| h.sector), "native_blocker":blocker,
        }));
    }
    let mut routes = Vec::new();
    for route in &data.routes {
        let line: Vec<_> = route.points.iter().copied().map(project).collect();
        let walk = world.environment_walk(&line, ["out", "back"]);
        routes.push(json!({
            "to":route.to, "points":line.len(), "walk_blocker":walk.as_ref().err(),
            "max_walk_grade_deg":walk.as_ref().ok(),
        }));
    }
    let supported = sites.iter().filter(|s| s["walk_blocker"].is_null()).count();
    let connected = sites
        .iter()
        .filter(|s| s["native_blocker"].is_null())
        .count();
    let walked = routes
        .iter()
        .filter(|r| r["walk_blocker"].is_null())
        .count();
    let mut report = json!({
        "scope":"offline", "seed":data.seed, "index":index,
        "status":if supported == sites.len() && connected == sites.len() && walked == routes.len() {
            "samples_match"
        } else { "conflicts" },
        "projection":{"intake_m":intake, "anchor":anchor, "cross_bank_sign":side, "metres_per_unit":METRES},
        "base":{"design":base.report["design"],"native_corridor":corridor,"seam_checked":true,
                "patches":base.patches.len(),"instances":base.instances.len(),
                "free_instances":super::INSTANCE_LIMIT - base.instances.len()},
        "counts":counts, "sites":sites, "routes":routes,
        "summary":{"supported_sites":supported,"connected_sites":connected,"walkable_routes":walked},
        "limits":"Status compares samples with the reference gorge. The optional walk_mesh checks local floor connectivity independently. Neither check covers structure geometry, materials, actor clearance, squad paths or live streaming."
    });
    if !data.walk_cells.is_empty() {
        report["walk_mesh"] = mesh::inspect(&data.walk_cells, &data.places);
    }
    Ok(report)
}
