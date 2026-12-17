//! One zone per possible Incursion ramp. Only a published ramp receives
//! squads. Its disconnected stores floor has a separate order.
use super::{Order, ScenarioAi, Zone, hold_orders, hunt_orders};
use anyhow::{Context, Result, ensure};
use h1_campaign::ai::{
    convert::Options,
    h2::{Area, FiringPosition},
};
use map::{FourCC, Map, TagId};
use pathfind::incursion::{self, Flight, OFFSETS};
use std::io::{Read, Seek};
use tags::{
    collision::Bsp,
    geometry::TagView,
    pathfinding::{PathfindingData, SBSP_COLLISION_FIELD},
};

fn structure<R: Read + Seek>(map: &Map<R>) -> Result<TagId> {
    let mut ids = map.tags().iter().filter(|t| t.group == FourCC(*b"sbsp"));
    let id = ids.next().context("missing Incursion structure")?.id;
    ensure!(ids.next().is_none(), "Incursion requires one structure");
    Ok(id)
}

// The generic Open pack trims disconnected sectors. Resolve against the
// complete table that starter_map::incursion::pack installs after the kit.
pub(super) fn prepare<R: Read + Seek>(map: &mut Map<R>) -> Result<(Vec<Zone>, Vec<Order>)> {
    let id = structure(map)?;
    let address = map
        .tag(id)?
        .location
        .context("missing Incursion structure payload")?
        .address;
    let bytes = map.read_tag_bytes(id)?;
    let view = TagView::new(&bytes, address);
    let root = view.at(0, 0x148)?;
    let records = view.block(root, SBSP_COLLISION_FIELD, Bsp::STRUCTURE_SIZE)?;
    let [row] = records.as_slice() else {
        anyhow::bail!("expected one Incursion collision BSP")
    };
    let bsp = Bsp::decode_structure(
        &bytes,
        address,
        row.as_ptr() as usize - bytes.as_ptr() as usize,
    )?;
    let checksum = u32::from_le_bytes(root[8..12].try_into().unwrap());
    let pf = incursion::tables(&bsp, checksum).map_err(anyhow::Error::msg)?;
    records_for(&pf)
}

pub(crate) fn verify_flights<R: Read + Seek>(map: &mut Map<R>, records: &ScenarioAi) -> Result<()> {
    let id = structure(map)?;
    let pf = PathfindingData::read(map, id)?.context("missing Incursion flight pathfinding")?;
    let (zones, orders) = records_for(&pf)?;
    ensure!(
        records.zones == zones && records.orders == orders,
        "Incursion zones or orders differ from packed flight sectors"
    );
    Ok(())
}

fn records_for(pf: &PathfindingData) -> Result<(Vec<Zone>, Vec<Order>)> {
    let mut zones = vec![];
    for index in 1..=4 {
        for y in OFFSETS {
            let flight = incursion::flight(pf, index, y).map_err(anyhow::Error::msg)?;
            zones.push(zone(zones.len(), &flight));
        }
    }
    let commands = orders(&zones)?;
    Ok((zones, commands))
}

fn orders(zones: &[Zone]) -> Result<Vec<Order>> {
    let indices = (0..zones.len()).collect::<Vec<_>>();
    // Separate orders prevent guards below dispatch from trying to reach
    // the disconnected landing. Area zero is the foot of the approach.
    let mut orders = hunt_orders(zones, &indices.repeat(2)).map_err(anyhow::Error::msg)?;
    for (i, order) in orders.iter_mut().enumerate() {
        let area = if i < zones.len() { 1 } else { 2 };
        order.primary_areas.retain(|p| p.area == area);
        ensure!(order.primary_areas.len() == 1, "missing defense area");
    }
    // Keep the original approach orders in place. The second bank uses
    // the same landing area as the first hunt bank, with normal perception
    // so a returning patrol doesn't acquire combat status from its route.
    let mut calm = hold_orders(zones, &indices.repeat(2)).map_err(anyhow::Error::msg)?;
    for (landing, hunt) in calm[zones.len()..].iter_mut().zip(&orders) {
        landing.primary_areas.clone_from(&hunt.primary_areas);
    }
    orders.extend(calm);
    Ok(orders)
}

fn zone(i: usize, flight: &Flight) -> Zone {
    let opts = Options::default();
    let crest = flight.quads[3][0][0];
    let y = (flight.quads[3][0][1] + flight.quads[3][3][1]) * 0.5;
    let mut zone = Zone {
        name: format!("ff_drop_{i:02}"),
        flags: opts.zone_flags,
        manual_bsp: 0,
        firing_positions: vec![],
        areas: vec![],
    };
    for (area, (name, offsets)) in [
        ("approach", &[0.5f32, 1.5][..]),
        ("landing", &[1.5, 4.5, 7.5, 10.5][..]),
        ("stores", &incursion::STORES_OFFSETS[..]),
    ]
    .into_iter()
    .enumerate()
    {
        let first = zone.firing_positions.len();
        for &dx in offsets {
            let sector = [0, 3, 4][area];
            let [origin, _, floor] = flight.quads[sector][0];
            zone.firing_positions.push(FiringPosition {
                position: [if area == 2 { crest + 12. } else { origin } + dx, y, floor],
                reference_frame: -1,
                flags: opts.firing_position_flags,
                area: area as i16,
                cluster: 0,
                sector: u32::from(flight.sectors[sector]),
                normal: [0., std::f32::consts::FRAC_PI_2],
            });
        }
        let points = &zone.firing_positions[first..];
        let count = points.len() as f32;
        let mean =
            std::array::from_fn(|k| points.iter().map(|p| p.position[k]).sum::<f32>() / count);
        let deviation = (points
            .iter()
            .map(|p| (p.position[0] - mean[0]).powi(2) + (p.position[2] - mean[2]).powi(2))
            .sum::<f32>()
            / count)
            .sqrt();
        // The Incursion pad and all live cells share the starter's sole cluster.
        let mut clusters = [0; 16];
        clusters[0] = 1;
        zone.areas.push(Area {
            name: name.into(),
            flags: 0,
            mean,
            reference_frame: -1,
            deviation,
            first: first as i16,
            count: points.len() as i16,
            clusters,
            manual_reference_frame: -1,
        });
    }
    zone
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_orders_on_every_strip_exclude_the_disconnected_floor() {
        let mut zones = vec![];
        for index in 1..=4 {
            for y in OFFSETS {
                let flight = Flight {
                    quads: incursion::quads(index, y).unwrap(),
                    sectors: [33, 42, 45, 57, 58],
                    surfaces: [2, 3, 4, 5, 6],
                };
                let z = zone(zones.len(), &flight);
                for point in &z.firing_positions {
                    let sector = [0, 3, 4][point.area as usize];
                    let q = flight.quads[sector];
                    assert_eq!(point.sector, u32::from(flight.sectors[sector]));
                    let [x, py, h] = point.position;
                    assert_eq!(py, y as f32);
                    assert!(x > q[0][0] && x < q[1][0]);
                    let t = (x - q[0][0]) / (q[1][0] - q[0][0]);
                    assert!((h - (q[0][2] + t * (q[1][2] - q[0][2]))).abs() < 0.0001);
                }
                zones.push(z);
            }
        }
        let commands = orders(&zones).unwrap();
        assert_eq!(zones.len(), incursion::FLIGHTS);
        assert_eq!(commands.len(), 4 * zones.len());
        // The guest resolves each group by a two-digit suffix.
        assert_eq!(zones.last().unwrap().name, "ff_drop_39");
        assert_eq!(commands[2 * zones.len() - 1].name, "ff_hunt_79");
        assert_eq!(commands[3 * zones.len() - 1].name, "ff_hold_39");
        assert_eq!(commands[3 * zones.len()].name, "ff_hold_40");
        assert_eq!(commands.last().unwrap().name, "ff_hold_79");
        for (i, o) in commands.iter().enumerate() {
            assert_eq!(o.primary_areas.len(), 1);
            assert_eq!(o.primary_areas[0].zone, (i % zones.len()) as i16);
            assert_eq!(o.primary_areas[0].area, [1, 2, 0, 1][i / zones.len()]);
            assert_eq!(
                o.force_combat_status,
                if i < 2 * zones.len() { 4 } else { 0 }
            );
            assert!(o.secondary_areas.is_empty());
        }
    }
}
