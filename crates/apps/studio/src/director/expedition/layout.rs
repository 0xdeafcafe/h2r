//! Falls Road's authored places, in driving order on the Incursion lattice.
//! The place and join lists are keyed by id. Neither file order nor proximity
//! determines which two ports meet.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use crate::director::{site, templates, terrain};
use terrain::{Feature, SIZE};

const SOURCE: &str = include_str!("../../../../../../content/incursion/maps/falls-road.json");
const ROUTE: [(&str, [i32; 2]); 5] = [
    ("canyon", [1, -3]),
    ("cliff_base", [8, -2]),
    ("island", [16, -3]),
    ("raised_coast", [24, -2]),
    ("forest", [34, -3]),
];

#[derive(Clone, Debug)]
pub struct Place {
    pub id: String,
    pub stamp: templates::Stamp,
    pub cell: [i32; 2],
    pub size: [u32; 2],
    pub order: Value,
    pub encounters: Value,
    pub exit: Option<Connector>,
}

#[derive(Clone, Debug)]
pub struct Connector {
    pub id: String,
    pub kind: String,
    pub length_wu: f32,
    pub from: [f32; 3],
    pub to: [f32; 3],
}

#[derive(Deserialize)]
struct Map {
    format: String,
    id: String,
    run: Run,
    places: Vec<Value>,
    joins: Vec<Link>,
}

#[derive(Deserialize)]
struct Run {
    places: Vec<String>,
}

// Map ports add a neighbour to each template join. Remove only that key,
// preserving the bank's strict schema for the entire remaining template.
fn region(mut raw: Value) -> Result<(templates::Template, Vec<String>), String> {
    let id = raw["id"].as_str().ok_or("missing place id")?.to_owned();
    let mut neighbours = Vec::new();
    for port in raw["joins"]
        .as_array_mut()
        .ok_or_else(|| format!("{id}: expected joins"))?
    {
        let Some(Value::String(to)) = port.as_object_mut().and_then(|p| p.remove("to")) else {
            return Err(format!("{id}: missing port neighbour"));
        };
        neighbours.push(to);
    }
    let template = serde_json::from_value(raw).map_err(|e| format!("{id}: {e}"))?;
    Ok((template, neighbours))
}

#[derive(Deserialize)]
struct Link {
    id: String,
    kind: String,
    length_wu: f32,
}

pub fn load() -> Result<Vec<Place>, String> {
    parse(SOURCE)
}

fn parse(source: &str) -> Result<Vec<Place>, String> {
    let map: Map = serde_json::from_str(source).map_err(|e| format!("falls-road: {e}"))?;
    if map.format != "incursion-map/1" || map.id != "falls-road" {
        return Err(format!("unsupported map {} ({})", map.id, map.format));
    }
    if map.run.places != ROUTE.map(|(id, _)| id) {
        return Err("falls-road: run.places must follow the five places in driving order".into());
    }
    let mut regions = BTreeMap::new();
    for raw in map.places {
        let (t, neighbours) = region(raw)?;
        let id = t.id.clone();
        if regions.insert(id.clone(), (t, neighbours)).is_some() {
            return Err(format!("duplicate place {id}"));
        }
    }
    let mut links = BTreeMap::new();
    for link in map.joins {
        let id = link.id.clone();
        if links.insert(id.clone(), link).is_some() {
            return Err(format!("duplicate join {id}"));
        }
    }

    let volume = starter_map::Template::named("incursion")
        .map_err(|e| e.to_string())?
        .volume
        .ok_or("incursion has no play volume")?;
    let roles = templates::roles_for("incursion");
    let mut cells = BTreeSet::new();
    let mut ports = BTreeMap::new();
    let mut places = Vec::new();
    for (id, cell) in ROUTE {
        let (t, neighbours) = regions
            .remove(id)
            .ok_or_else(|| format!("missing place {id}"))?;
        let size = t.footprint.cells;
        let [x, y] = cell.map(|c| c as f32 * SIZE);
        let [w, h] = size.map(|c| c as f32 * SIZE);
        if !volume.holds([x, y, t.terrain.base]) || !volume.holds([x + w, y + h, t.terrain.base]) {
            return Err(format!("{id}: footprint outside the play volume"));
        }
        check_region(&t, w, h, volume.min[2]..=volume.max[2]).map_err(|e| format!("{id}: {e}"))?;
        for (to, join) in neighbours.into_iter().zip(&t.joins) {
            let key = format!("{id}>{to}");
            let at = [x + join.at[0], y + join.at[1], join.z];
            let edge_x = match join.edge.as_str() {
                "w" => 0.0,
                "e" => w,
                _ => return Err(format!("{key}: expected an east or west port")),
            };
            if join.at[0] != edge_x || !(0.0..=h).contains(&join.at[1]) || !volume.holds(at) {
                return Err(format!("{key}: port outside its edge or play volume"));
            }
            if ports
                .insert(key.clone(), (at, join.kind.clone(), join.edge.clone()))
                .is_some()
            {
                return Err(format!("duplicate port {key}"));
            }
        }
        let stamp = templates::instantiate(&t, cell, 0.0, &roles)?;
        terrain::validate(&stamp.terrain, id).map_err(|e| format!("{id}: {e}"))?;
        for &c in &stamp.terrain.cells {
            if !cells.insert(c) {
                return Err(format!("{id}: overlapping cell {c:?}"));
            }
        }
        for (name, spec) in &stamp.sites {
            site::validate(spec, name).map_err(|e| format!("{id}.{name}: {e}"))?;
        }
        places.push(Place {
            id: t.id,
            cell,
            size,
            stamp,
            order: t.order,
            encounters: t.encounters,
            exit: None,
        });
    }
    if let Some(id) = regions.keys().next() {
        return Err(format!("off-route place {id}"));
    }

    for (place, pair) in places.iter_mut().zip(map.run.places.windows(2)) {
        let id = format!("{}>{}", pair[0], pair[1]);
        let reverse = format!("{}>{}", pair[1], pair[0]);
        let link = links
            .remove(&id)
            .ok_or_else(|| format!("missing join {id}"))?;
        let (from, a, east) = ports
            .remove(&id)
            .ok_or_else(|| format!("missing port {id}"))?;
        let (to, b, west) = ports
            .remove(&reverse)
            .ok_or_else(|| format!("missing port {reverse}"))?;
        if east != "e"
            || west != "w"
            || a != link.kind
            || b != link.kind
            || !matches!(link.kind.as_str(), "road" | "tunnel" | "descent")
        {
            return Err(format!("{id}: mismatched port direction or kind"));
        }
        let chord = (from[0] - to[0])
            .hypot(from[1] - to[1])
            .hypot(from[2] - to[2]);
        if !link.length_wu.is_finite() || link.length_wu <= 0.0 || link.length_wu < chord {
            return Err(format!(
                "{id}: length {} wu cannot span {chord} wu",
                link.length_wu
            ));
        }
        place.exit = Some(Connector {
            id,
            kind: link.kind,
            length_wu: link.length_wu,
            from,
            to,
        });
    }
    if let Some(id) = links.keys().chain(ports.keys()).next() {
        return Err(format!("off-route join or port {id}"));
    }
    Ok(places)
}

fn check_region(
    t: &templates::Template,
    w: f32,
    h: f32,
    z: std::ops::RangeInclusive<f32>,
) -> Result<(), String> {
    if t.kind != templates::Kind::Region || !t.terrain.cells.is_empty() {
        return Err("expected a region with local terrain".into());
    }
    let inside = |[x, y]: [f32; 2]| (0.0..=w).contains(&x) && (0.0..=h).contains(&y);
    for (i, feature) in t.terrain.features.iter().enumerate() {
        let ok = match feature {
            Feature::Hill { at, .. } | Feature::Hole { at, .. } | Feature::Basin { at, .. } => {
                inside(*at)
            }
            Feature::Pad { at, z: height, .. } | Feature::Terrace { at, z: height, .. } => {
                inside(*at) && z.contains(height)
            }
            Feature::Ridge { from, to, .. } => inside(*from) && inside(*to),
            Feature::Ramp { from, to, .. } => [from, to]
                .iter()
                .all(|p| inside([p[0], p[1]]) && z.contains(&p[2])),
            Feature::Road {
                points, z: ends, ..
            } => points.iter().copied().all(inside) && ends.iter().flatten().all(|v| z.contains(v)),
        };
        if !ok {
            return Err(format!(
                "terrain feature {i} outside the footprint or play volume"
            ));
        }
    }
    let mut sites = BTreeSet::new();
    for site in &t.sites {
        if site.id.trim().is_empty() || !sites.insert(site.id.as_str()) {
            return Err(format!("empty or duplicate site id {:?}", site.id));
        }
        if !inside(site.spec.at) {
            return Err(format!("site {} outside the footprint", site.id));
        }
    }
    if t.order_text().trim().is_empty()
        || t.order["kind"].as_str().is_none_or(|s| s.trim().is_empty())
    {
        return Err("order requires text and kind".into());
    }
    if let Some(at) = t.order.get("at") {
        if !at.as_str().is_some_and(|id| sites.contains(id)) {
            return Err(format!("order refers to missing site {at}"));
        }
    }
    let lines = t.lines.as_array().ok_or("expected two driving lines")?;
    let ids: BTreeSet<_> = lines
        .iter()
        .filter_map(|v| v["id"].as_str())
        .filter(|s| !s.trim().is_empty())
        .collect();
    if lines.len() != 2 || ids.len() != 2 {
        return Err("expected two distinct driving line ids".into());
    }
    if !t.encounters.is_array() {
        return Err("expected an encounters array".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn real_route_stamps_sites_materials_and_ports_in_world_units() {
        let places = load().unwrap();
        assert_eq!(places.len(), 5);
        assert_eq!(
            places
                .iter()
                .map(|p| p.stamp.terrain.cells.len())
                .sum::<usize>(),
            137
        );
        assert_eq!(places[0].stamp.sites[0].1.at, [54.0, -1.0]);
        assert_eq!(places[4].stamp.sites[2].1.at, [1262.0, -4.0]);
        assert!(
            places[0]
                .stamp
                .terrain
                .materials
                .flat
                .ends_with("coag_ground")
        );
        assert_eq!(places[1].order["at"], "winch");
        assert_eq!(places[0].encounters[0]["squads"][0]["at"], "riverbed");
        let expected = [
            ([224., -8., 7.], [256., 0., 7.], 40.),
            ([416., 0., 5.], [512., 0., 4.], 120.),
            ([736., -4., 4.], [768., -12., 4.], 40.),
            ([992., -12., 9.], [1088., 0., 8.], 140.),
        ];
        for (pair, ends) in places.windows(2).zip(expected) {
            let exit = pair[0].exit.as_ref().unwrap();
            assert_eq!(exit.id, format!("{}>{}", pair[0].id, pair[1].id));
            assert_eq!((exit.from, exit.to, exit.length_wu), ends);
        }
        assert!(places[4].exit.is_none());
    }

    #[test]
    fn route_uses_ids_even_if_the_tables_are_reordered() {
        let mut file: Value = serde_json::from_str(SOURCE).unwrap();
        file["places"].as_array_mut().unwrap().reverse();
        file["joins"].as_array_mut().unwrap().reverse();
        let p = parse(&file.to_string()).unwrap();
        assert_eq!(p[0].id, "canyon");
        assert_eq!(p[1].exit.as_ref().unwrap().kind, "tunnel");
    }

    fn rejects(path: &str, value: Value, why: &str) {
        let mut file: Value = serde_json::from_str(SOURCE).unwrap();
        *file.pointer_mut(path).unwrap() = value;
        let error = parse(&file.to_string()).unwrap_err();
        assert!(error.contains(why), "{path}: {error}");
    }

    #[test]
    fn route_requires_one_matching_pair_of_ports_per_join() {
        rejects("/run/places/2", json!("forest"), "run.places");
        rejects("/places/1/id", json!("canyon"), "duplicate place");
        rejects(
            "/joins/0/id",
            json!("island>raised_coast"),
            "duplicate join",
        );
        rejects("/places/1/joins/0/to", json!("forest"), "missing port");
        rejects("/places/1/joins/0/to", json!("island"), "duplicate port");
        rejects("/places/1/joins/0/kind", json!("descent"), "mismatched");
        rejects("/places/1/joins/0/at/0", json!(5), "outside its edge");
        rejects("/joins/2/length_wu", json!(30), "cannot span");
    }

    #[test]
    fn invalid_stamps_are_rejected_before_any_build() {
        rejects("/places/4/footprint/cells/0", json!(8), "play volume");
        rejects(
            "/places/0/terrain/features/0/from/1",
            json!(150),
            "footprint",
        );
        rejects("/places/1/joins/1/z", json!(170), "play volume");
        rejects(
            "/places/0/terrain/materials/flat",
            json!("role:lava"),
            "unknown role",
        );
        rejects("/places/0/sites/1/id", json!("outpost"), "duplicate site");
        rejects("/places/1/order/at", json!("lost"), "missing site");
        rejects(
            "/places/2/lines/1/id",
            json!("beach"),
            "distinct driving line",
        );
    }
}
