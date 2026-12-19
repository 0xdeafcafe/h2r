//! A composed place as a polygon soup for `pathfind::metrics`: every
//! terrain patch at 1 wu cells and every hull face, so the place is measured
//! the same way as a retail structure BSP
//! (docs/formats/pathfind/play-space-metrics.md).

use super::Place;
use crate::director::terrain::{CELLS, SIZE};
use pathfind::metrics::{self, Options, Profile};

/// Terrain cells per soup cell.
const STEP: usize = 2;
/// Grid cell size in wu.
const CELL: f32 = SIZE / CELLS as f32;

/// The place's ground and hull faces. A terrain cell with any hole in it
/// has no ground.
pub fn polygons(place: &Place) -> Vec<Vec<[f32; 3]>> {
    let mut out = ground(place);
    for i in &place.instances {
        for h in &i.hulls {
            out.extend(h.faces.iter().map(|f| f.ring.clone()));
        }
    }
    out
}

/// The place's terrain alone.
pub fn ground(place: &Place) -> Vec<Vec<[f32; 3]>> {
    let mut out = Vec::new();
    for p in &place.patches {
        let (ox, oy) = (p.at[0] as f32 * SIZE, p.at[1] as f32 * SIZE);
        let hole = |c: usize, r: usize| {
            let bit = r * CELLS + c;
            p.holes.get(bit / 8).is_some_and(|b| b >> (bit % 8) & 1 == 1)
        };
        let corner = |c: usize, r: usize| [ox + c as f32 * CELL, oy + r as f32 * CELL, p.z(c, r)];
        for r in (0..CELLS).step_by(STEP) {
            for c in (0..CELLS).step_by(STEP) {
                if (r..r + STEP).any(|rr| (c..c + STEP).any(|cc| hole(cc, rr))) {
                    continue;
                }
                let (a, b, d, e) = (corner(c, r), corner(c + STEP, r), corner(c + STEP, r + STEP), corner(c, r + STEP));
                out.push(vec![a, b, d]);
                out.push(vec![a, d, e]);
            }
        }
    }
    out
}

/// Floors count when they lie within this many wu across, and
/// [`PLAY_RISE`] up or down, of the place's route: the analogue of a retail
/// BSP's pathfinding sectors, so the island's far slopes don't count.
const PLAY_REACH: f32 = 16.;
const PLAY_RISE: f32 = 12.;

/// The route points the player walks: the waypoints, the walk to the deck,
/// the arrivals and the alternative, each densified to 4 wu steps, plus
/// the entry, yard, deck and exit.
fn route(place: &Place) -> Vec<[f32; 3]> {
    let mut out = vec![place.entry, place.yard, place.deck, place.exit];
    for line in [&place.waypoints, &place.to_deck, &place.arrivals, &place.alternative] {
        out.extend(line.iter().copied());
        for w in line.windows(2) {
            let (a, b) = (w[0], w[1]);
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 4.).ceil() as usize;
            out.extend((1..n).map(|k| {
                let t = k as f32 / n as f32;
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
            }));
        }
    }
    out
}

/// The place's play-space profile, sampled on the floors near its route.
pub fn profile(place: &Place) -> Option<Profile> {
    profile_of(place, polygons(place))
}

/// A profile of `polys` (the whole place, or a part of it such as
/// [`ground`]), sampled on its floors near the place's route.
pub fn profile_of(place: &Place, polys: Vec<Vec<[f32; 3]>>) -> Option<Profile> {
    let route = route(place);
    let near = |p: &[[f32; 3]]| {
        let n = p.len() as f32;
        let c = p.iter().fold([0.; 3], |s, v| [s[0] + v[0] / n, s[1] + v[1] / n, s[2] + v[2] / n]);
        route.iter().any(|r| (c[0] - r[0]).hypot(c[1] - r[1]) <= PLAY_REACH && (c[2] - r[2]).abs() <= PLAY_RISE)
    };
    let regions: Vec<Vec<[f32; 3]>> = polys.iter().filter(|p| near(p)).cloned().collect();
    metrics::measure_in(&polys, &regions, &Options::default())
}

#[cfg(test)]
mod tests {
    use super::super::{Biome, Design, Environment, build};
    use super::*;
    use pathfind::metrics::HISTOGRAMS;

    fn designs() -> Vec<(String, Design)> {
        let mut out = vec![("default".to_owned(), Design::default())];
        for env in [Environment::Gorge, Environment::Island, Environment::Seafront, Environment::Ridge] {
            for (s, shape) in [("lo", [64u8; 8]), ("hi", [192u8; 8])] {
                let d = Design { environment: Some(env), shape: Some(shape), biome: Some(Biome::Delta), ..Design::default() };
                out.push((format!("{env:?}-{s}"), d));
            }
        }
        out
    }

    #[test]
    fn a_destination_has_standing_room_in_every_histogram() {
        let place = build(1, &Design::default()).unwrap();
        let p = profile(&place).unwrap();
        assert!(p.samples > 500, "{}", p.samples);
        for h in &p.histograms {
            assert!((h.iter().sum::<f32>() - 1.).abs() < 1e-4);
        }
    }

    /// With `PLAYSPACE_RETAIL=<profile.json from h2 playspace --out>` and
    /// `PLAYSPACE_REPORT=<file>`, writes how far each test design sits from
    /// the retail profile, histogram by histogram. Without them it does
    /// nothing.
    #[test]
    fn report_distance_to_retail() {
        use std::fmt::Write;
        let (Ok(path), Ok(out)) = (std::env::var("PLAYSPACE_RETAIL"), std::env::var("PLAYSPACE_REPORT")) else {
            return;
        };
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let retail = Profile {
            samples: v["samples"].as_u64().unwrap() as usize,
            histograms: HISTOGRAMS
                .iter()
                .map(|(name, _)| v["histograms"][name]["share"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect())
                .collect(),
        };
        let row = |h: &[f32]| h.iter().map(|v| format!("{v:.2}")).collect::<Vec<_>>().join(" ");
        let mut text = String::new();
        for (name, design) in designs() {
            let Ok(place) = build(1, &design) else {
                writeln!(text, "{name}: no place").unwrap();
                continue;
            };
            let p = profile(&place).unwrap();
            let per = metrics::per_histogram(&p, &retail);
            let bare = profile_of(&place, ground(&place)).unwrap();
            let bare_per = metrics::per_histogram(&bare, &retail);
            writeln!(
                text,
                "{name}: {} samples, distance {:.3}, ground alone {:.3}",
                p.samples,
                metrics::distance(&p, &retail),
                metrics::distance(&bare, &retail)
            )
            .unwrap();
            for (k, (label, _)) in HISTOGRAMS.iter().enumerate() {
                writeln!(
                    text,
                    "  {label:<18} {:.2} ground {:.2}  ours {:<30} ground {:<30} retail {}",
                    per[k],
                    bare_per[k],
                    row(&p.histograms[k]),
                    row(&bare.histograms[k]),
                    row(&retail.histograms[k])
                )
                .unwrap();
            }
        }
        std::fs::write(out, text).unwrap();
    }
}
