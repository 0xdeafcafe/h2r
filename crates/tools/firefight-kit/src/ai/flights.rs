//! Each Incursion ramp has a zone with a separate stores order. Optional
//! beach zones, then the larger islands' camp zones, and their orders
//! follow the mainland banks in the same scenario.
use super::{Order, ScenarioAi, Zone, hold_orders, hunt_orders};
use anyhow::{Context, Result, ensure};
use h1_campaign::ai::{
    convert::Options,
    h2::{Area, FiringPosition},
};
use map::{FourCC, Map, TagId};
use pathfind::incursion::{self, BEACH_OFFSETS, FLIGHTS, Flight, OFFSETS};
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
    for index in 1..=4 {
        for y in BEACH_OFFSETS {
            let beach = incursion::beach(pf, index, y).map_err(anyhow::Error::msg)?;
            let mut patrol = empty_zone(zones.len());
            add_area(
                &mut patrol,
                "beach",
                beach
                    .posts
                    .into_iter()
                    .enumerate()
                    .map(|(i, point)| (beach.sectors[i % 2], point)),
            );
            zones.push(patrol);
        }
    }
    // Every camp follows every beach, in the same order.
    for index in 1..=4 {
        for y in BEACH_OFFSETS {
            let camp = incursion::camp(pf, index, y).map_err(anyhow::Error::msg)?;
            let mut patrol = empty_zone(zones.len());
            add_area(
                &mut patrol,
                "camp",
                camp.posts
                    .into_iter()
                    .enumerate()
                    .map(|(i, point)| (camp.sectors[i % 2], point)),
            );
            zones.push(patrol);
        }
    }
    let commands = orders(&zones)?;
    Ok((zones, commands))
}

fn orders(zones: &[Zone]) -> Result<Vec<Order>> {
    let mut indices = (0..FLIGHTS).collect::<Vec<_>>().repeat(2);
    // Separate orders prevent guards below dispatch from trying to reach
    // the disconnected landing. Area zero is the foot of the approach.
    let mut orders = hunt_orders(zones, &indices).map_err(anyhow::Error::msg)?;
    for (i, order) in orders.iter_mut().enumerate() {
        let area = if i < FLIGHTS { 1 } else { 2 };
        order.primary_areas.retain(|p| p.area == area);
        ensure!(order.primary_areas.len() == 1, "missing defense area");
    }
    // Keep the original approach orders in place. The second bank uses
    // the same landing area as the first hunt bank, with normal perception
    // so a returning patrol doesn't acquire combat status from its route.
    // Beach patrols keep their own area and acquire targets normally.
    // Do not interleave them with the mainland order numbers.
    indices.extend(FLIGHTS..zones.len());
    let mut calm = hold_orders(zones, &indices).map_err(anyhow::Error::msg)?;
    for (landing, hunt) in calm[FLIGHTS..2 * FLIGHTS].iter_mut().zip(&orders) {
        landing.primary_areas.clone_from(&hunt.primary_areas);
    }
    orders.extend(calm);
    Ok(orders)
}

fn empty_zone(i: usize) -> Zone {
    Zone {
        name: format!("ff_drop_{i:02}"),
        flags: Options::default().zone_flags,
        manual_bsp: 0,
        firing_positions: vec![],
        areas: vec![],
    }
}

fn zone(i: usize, flight: &Flight) -> Zone {
    let crest = flight.quads[3][0][0];
    let y = (flight.quads[3][0][1] + flight.quads[3][3][1]) * 0.5;
    let mut zone = empty_zone(i);
    for (area, (name, offsets)) in [
        ("approach", &[0.5f32, 1.5][..]),
        ("landing", &[1.5, 4.5, 7.5, 10.5][..]),
        ("stores", &incursion::STORES_OFFSETS[..]),
    ]
    .into_iter()
    .enumerate()
    {
        let sector = [0, 3, 4][area];
        let [origin, _, floor] = flight.quads[sector][0];
        let x = if area == 2 { crest + 12. } else { origin };
        add_area(
            &mut zone,
            name,
            offsets
                .iter()
                .map(|&dx| (flight.sectors[sector], [x + dx, y, floor])),
        );
    }
    zone
}

fn add_area(zone: &mut Zone, name: &str, posts: impl Iterator<Item = (u16, [f32; 3])>) {
    let first = zone.firing_positions.len();
    let opts = Options::default();
    for (sector, position) in posts {
        zone.firing_positions.push(FiringPosition {
            position,
            reference_frame: -1,
            flags: opts.firing_position_flags,
            area: zone.areas.len() as i16,
            cluster: 0,
            sector: u32::from(sector),
            normal: [0., std::f32::consts::FRAC_PI_2],
        });
    }
    let points = &zone.firing_positions[first..];
    let count = points.len() as f32;
    let mean: [f32; 3] =
        std::array::from_fn(|k| points.iter().map(|p| p.position[k]).sum::<f32>() / count);
    let deviation = (points
        .iter()
        .map(|p| {
            (0..3)
                .map(|k| (p.position[k] - mean[k]).powi(2))
                .sum::<f32>()
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beach_hold_orders_follow_the_mainland_and_bind_both_real_sectors() {
        let mut bsp = Bsp::default();
        incursion::append(&mut bsp).unwrap();
        let pf = pathfind::generate::generate(&bsp, 0, 0, &Default::default()).unwrap();
        let (zones, commands) = records_for(&pf).unwrap();
        assert_eq!((zones.len(), commands.len()), (56, 176));
        assert_eq!(&commands[..160], orders(&zones[..FLIGHTS]).unwrap());
        for index in 1..=4 {
            for y in BEACH_OFFSETS {
                let beach = incursion::beach(&pf, index, y).unwrap();
                let b = incursion::beach_index(index, y).unwrap();
                let zone = &zones[FLIGHTS + b];
                assert_eq!(zone.name, format!("ff_drop_{}", 40 + b));
                assert_eq!(zone.areas.len(), 1);
                assert_eq!(zone.firing_positions.len(), 4);
                let area = &zone.areas[0];
                assert_eq!((area.first, area.count), (0, 4));
                assert_eq!(
                    area.mean,
                    [beach.quads[1][0][0], y.signum() as f32 * 380.75, 2.5]
                );
                assert!((area.deviation.powi(2) - 12.6875).abs() < 0.0001);
                for (i, p) in zone.firing_positions.iter().enumerate() {
                    assert_eq!((p.area, p.cluster, p.reference_frame), (0, 0, -1));
                    assert_eq!(p.position, beach.posts[i]);
                    assert_eq!(p.sector, u32::from(beach.sectors[i % 2]));
                }
                let order = &commands[4 * FLIGHTS + b];
                assert_eq!(order.name, format!("ff_hold_{}", 80 + b));
                assert_eq!(order.force_combat_status, 0);
                assert_eq!(order.primary_areas.len(), 1);
                assert_eq!(order.primary_areas[0].zone, (FLIGHTS + b) as i16);
                assert_eq!(order.primary_areas[0].area, 0);
                assert!(order.secondary_areas.is_empty());
            }
        }
    }

    #[test]
    fn camp_hold_orders_follow_every_beach_and_bind_both_camp_sectors() {
        use incursion::{BEACHES, camp, camp_index};
        let mut bsp = Bsp::default();
        incursion::append(&mut bsp).unwrap();
        let pf = pathfind::generate::generate(&bsp, 0, 0, &Default::default()).unwrap();
        let (zones, commands) = records_for(&pf).unwrap();
        for index in 1..=4 {
            for y in BEACH_OFFSETS {
                let c = camp(&pf, index, y).unwrap();
                let k = BEACHES + camp_index(index, y).unwrap();
                let zone = &zones[FLIGHTS + k];
                assert_eq!(zone.name, format!("ff_drop_{}", FLIGHTS + k));
                assert_eq!(zone.firing_positions.len(), 4);
                for (i, p) in zone.firing_positions.iter().enumerate() {
                    assert_eq!(p.position, c.posts[i]);
                    assert_eq!(p.sector, u32::from(c.sectors[i % 2]));
                }
                let order = &commands[4 * FLIGHTS + k];
                assert_eq!(order.name, format!("ff_hold_{}", 2 * FLIGHTS + k));
                assert_eq!(order.primary_areas.len(), 1);
                assert_eq!(order.primary_areas[0].zone, (FLIGHTS + k) as i16);
            }
        }
    }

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
