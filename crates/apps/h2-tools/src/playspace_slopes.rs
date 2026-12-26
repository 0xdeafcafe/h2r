//! `h2 playspace slopes [MAP...] [--out FILE]`: how steep the ground of
//! retail levels is where it is grass, dirt, sand, snow and rock, and the
//! slope at which one takes over from another. Studio's ground looks take
//! their limits from it (docs/apps/studio/ground.md, "Looks").
//!
//! Measured on each level's structure collision: its visible surfaces facing
//! up under open sky, by the area each covers seen from above. A material
//! counts as a kind when its shader's name says so. One that only the game's
//! surface speaks for does not: that is what it sounds like, and a grass and
//! dirt ground may sound like stone. Every material is listed with its own
//! slopes, so those can be read by hand. What is written is numbers and tag
//! names.
use std::path::PathBuf;

use anyhow::{Context, Result};
use content_kit::blockout::palette::collision_surfaces;
use ground_edit::Kind;
use pathfind::terrain::Sampler;
use scenario_edit::collision_view::LevelCollision;
use serde_json::{Value, json};
use studio_director::director::live::place::region::retail_disc::MAX_FLOOR_AREA;

/// Every level on the disc, measured when none is named; those without
/// natural ground outdoors are left out of the report.
const LEVELS: [&str; 27] = [
    "00a_introduction", "01a_tutorial", "01b_spacestation", "03a_oldmombasa", "03b_newmombasa", "04a_gasgiant", "04b_floodlab",
    "05a_deltaapproach", "05b_deltatowers", "06a_sentinelwalls", "06b_floodzone", "07a_highcharity", "07b_forerunnership",
    "08a_deltacliffs", "08b_deltacontrol", "ascension", "beavercreek", "burial_mounds", "coagulation", "colossus", "cyclotron",
    "foundation", "headlong", "lockout", "midship", "waterworks", "zanzibar",
];

/// The kinds measured, and what the report calls each.
const KINDS: [(Kind, &str); 5] =
    [(Kind::Grass, "grass"), (Kind::Dirt, "dirt"), (Kind::Sand, "sand"), (Kind::Snow, "snow"), (Kind::Rock, "rock")];
/// Bins of a degree.
const BINS: usize = 90;
/// Less of a kind than this, in square world units seen from above, says
/// nothing.
const LEAST: f64 = 100.0;
/// A surface flagged as unseen.
const INVISIBLE: u8 = 0x02;
/// Names of things built, which are no ground however they are made.
const BUILT: [&str; 5] = ["floor", "wall", "street", "tile", "metal"];

/// Area by degree of slope.
type Slopes = [f64; BINS];

/// One level's outdoor ground.
struct Tally {
    kinds: [Slopes; KINDS.len()],
    /// Every material outdoors, largest area first.
    materials: Vec<Laid>,
}

/// One material of a level.
struct Laid {
    shader: String,
    /// The surface the game takes it for.
    surface: String,
    /// What its name says it is, when that is natural ground.
    kind: Option<Kind>,
    slopes: Slopes,
}

impl Laid {
    fn new(shader: String, surface: String) -> Laid {
        let last = shader.rsplit('\\').next().unwrap_or(&shader).to_ascii_lowercase();
        let kind = Kind::of(&shader).filter(|_| !BUILT.iter().any(|w| last.contains(w)));
        Laid { shader, surface, kind, slopes: [0.0; BINS] }
    }

    fn area(&self) -> f64 {
        self.slopes.iter().sum()
    }
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let (mut maps, mut out, mut disc) = (Vec::new(), None, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => super::playspace_cmd::HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs FILE")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(super::playspace_cmd::HELP.unknown(s)),
            _ => maps.push(a),
        }
    }
    if maps.is_empty() {
        maps = LEVELS.map(str::to_owned).to_vec();
    }
    let mut levels = Vec::new();
    // Each level counts the same in the whole, however large it is.
    let mut whole = [[0.0; BINS]; KINDS.len()];
    for name in &maps {
        let tally = match tally(name, disc.clone()) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{name}: skipped: {e:#}");
                continue;
            }
        };
        let natural: f64 = tally.kinds.iter().flatten().sum();
        for m in tally.materials.iter().filter(|m| m.kind.is_none()).take(5) {
            eprintln!("{name}: {:.0} wu² of a material that says no kind: {} ({})", m.area(), m.shader, m.surface);
        }
        if natural < LEAST {
            eprintln!("{name}: no natural ground outdoors");
            continue;
        }
        for (whole, kind) in whole.iter_mut().zip(&tally.kinds) {
            for (sum, area) in whole.iter_mut().zip(kind) {
                *sum += area / natural;
            }
        }
        print(name, &tally.kinds, LEAST);
        let mut v = report(&tally.kinds, LEAST);
        v["map"] = json!(name);
        v["other_area"] = json!(tally.materials.iter().filter(|m| m.kind.is_none()).map(Laid::area).sum::<f64>().round());
        v["materials"] = tally.materials.iter().filter(|m| m.area() >= LEAST).map(material).collect();
        levels.push(v);
    }
    anyhow::ensure!(!levels.is_empty(), "no level with natural ground outdoors was measured");
    // A hundredth of a level's ground is enough to be heard in the whole.
    print("all levels", &whole, 0.01);
    if let Some(out) = out {
        let v = json!({ "source": "h2 playspace slopes", "levels": levels, "all": report(&whole, 0.01) });
        std::fs::write(&out, serde_json::to_string_pretty(&v)?).with_context(|| format!("write {}", out.display()))?;
    }
    Ok(())
}

fn tally(name: &str, disc: Option<PathBuf>) -> Result<Tally> {
    let mut map = cli_common::load_map(name, disc).with_context(|| format!("open {name}"))?;
    let level = LevelCollision::read(&mut map, &[]).with_context(|| format!("read {name}'s collision"))?;
    for (i, why) in &level.errors {
        eprintln!("{name}: BSP {i} skipped: {why}");
    }
    let materials = collision_surfaces(&mut map)?;
    // Each material of each BSP, as its place in `laid`.
    let mut laid: Vec<Laid> = Vec::new();
    let mut places: Vec<Vec<Option<usize>>> = Vec::new();
    for bsp in &materials {
        let mut row = Vec::new();
        for (shader, surface) in bsp {
            let name = map.tag(*shader).ok().and_then(|t| t.name.clone());
            row.push(name.map(|name| {
                laid.iter().position(|m| m.shader == name && m.surface == *surface).unwrap_or_else(|| {
                    laid.push(Laid::new(name, surface.clone()));
                    laid.len() - 1
                })
            }));
        }
        places.push(row);
    }
    let seen: Vec<_> = level.surfaces.iter().filter(|s| s.flags & INVISIBLE == 0 && s.area() <= MAX_FLOOR_AREA).collect();
    let solids: Vec<Vec<[f32; 3]>> = seen.iter().map(|s| s.ring.clone()).collect();
    let sky = Sampler::new(&[], &solids);
    for s in seen {
        // Instances name their materials in their own definition's list.
        if s.instance.is_some() || s.normal()[2] <= 0.0 {
            continue;
        }
        let place = places.get(s.bsp).and_then(|k| k.get(usize::from(s.material)));
        let Some(place) = place.copied().flatten() else { continue };
        let up = f64::from(s.normal()[2]).min(1.0);
        let area: f64 = s
            .triangles()
            .iter()
            .filter(|t| {
                let [x, y, z] = [0, 1, 2].map(|a| (t[0][a] + t[1][a] + t[2][a]) / 3.0);
                !sky.covered(x, y, z)
            })
            .map(|t| seen_from_above(t))
            .sum();
        laid[place].slopes[(up.acos().to_degrees() as usize).min(BINS - 1)] += area;
    }
    laid.retain(|m| m.area() > 0.0);
    laid.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let mut kinds = [[0.0; BINS]; KINDS.len()];
    for (sum, (kind, _)) in kinds.iter_mut().zip(KINDS) {
        for m in laid.iter().filter(|m| m.kind == Some(kind)) {
            for (sum, area) in sum.iter_mut().zip(m.slopes) {
                *sum += area;
            }
        }
    }
    Ok(Tally { kinds, materials: laid })
}

/// A material's own row of the report.
fn material(m: &Laid) -> Value {
    let kind = KINDS.iter().find(|(k, _)| Some(*k) == m.kind).map(|(_, name)| *name);
    json!({
        "shader": m.shader,
        "surface": m.surface,
        "kind": kind,
        "area": m.area().round(),
        "p10": tenth(percentile(&m.slopes, 0.1)),
        "p50": tenth(percentile(&m.slopes, 0.5)),
        "p90": tenth(percentile(&m.slopes, 0.9)),
    })
}

fn seen_from_above(t: &[[f32; 3]; 3]) -> f64 {
    let d = |k: usize, a: usize| f64::from(t[k][a]) - f64::from(t[0][a]);
    ((d(1, 0) * d(2, 1) - d(1, 1) * d(2, 0)) / 2.0).abs()
}

/// The slope under which `share` of the area lies, in degrees.
fn percentile(s: &Slopes, share: f64) -> f64 {
    let want = s.iter().sum::<f64>() * share;
    let mut under = 0.0;
    for (degree, &area) in s.iter().enumerate() {
        if area > 0.0 && under + area >= want {
            return degree as f64 + (want - under) / area;
        }
        under += area;
    }
    BINS as f64
}

/// Where one kind gives way to another as the ground gets steeper.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TakeOver {
    /// The slopes at which the steeper kind is a quarter, half and three
    /// quarters of the two. `None` where it is that much from the flattest
    /// ground on, or never.
    at: [Option<f64>; 3],
    /// The share of the two that a clean limit at the half would paint
    /// wrongly.
    wrong: Option<f64>,
}

/// How `high` takes over from `low`, both by area. The share of `high` is
/// taken never to fall as it gets steeper, which evens out bins with little
/// ground in them (isotonic regression, by area).
fn take_over(low: &Slopes, high: &Slopes) -> TakeOver {
    // Runs of bins with one share: the area of `high` and of both, and the
    // slopes of the first and last bin.
    let mut runs: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for (degree, (l, h)) in low.iter().zip(high).enumerate() {
        if l + h <= 0.0 {
            continue;
        }
        let middle = degree as f64 + 0.5;
        runs.push(([*h, l + h], [middle, middle]));
        while let [.., (a, [from, _]), (b, [_, to])] = runs[..] {
            if a[0] / a[1] < b[0] / b[1] {
                break;
            }
            runs.truncate(runs.len() - 2);
            runs.push(([a[0] + b[0], a[1] + b[1]], [from, to]));
        }
    }
    let points: Vec<[f64; 2]> = runs.iter().flat_map(|(area, ends)| ends.map(|x| [x, area[0] / area[1]])).collect();
    let at = [0.25, 0.5, 0.75].map(|share| {
        points.windows(2).find(|w| w[0][1] < share && w[1][1] >= share).map(|w| {
            let [[x0, y0], [x1, y1]] = [w[0], w[1]];
            x0 + (x1 - x0) * (share - y0) / (y1 - y0)
        })
    });
    let wrong = at[1].map(|limit| {
        let steep = |degree: usize| degree as f64 + 0.5 >= limit;
        let of = |s: &Slopes, side: bool| (0..BINS).filter(|&d| steep(d) == side).map(|d| s[d]).sum::<f64>();
        (of(low, true) + of(high, false)) / (low.iter().sum::<f64>() + high.iter().sum::<f64>())
    });
    TakeOver { at, wrong }
}

/// The pairs of kinds there is `least` of both of, the one found flatter
/// first.
fn pairs(kinds: &[Slopes; KINDS.len()], least: f64) -> Vec<(usize, usize, TakeOver)> {
    let there: Vec<usize> = (0..KINDS.len()).filter(|&k| kinds[k].iter().sum::<f64>() >= least).collect();
    let mut out = Vec::new();
    for (n, &a) in there.iter().enumerate() {
        for &b in &there[n + 1..] {
            let flatter = percentile(&kinds[a], 0.5) <= percentile(&kinds[b], 0.5);
            let (low, high) = if flatter { (a, b) } else { (b, a) };
            out.push((low, high, take_over(&kinds[low], &kinds[high])));
        }
    }
    out
}

fn tenth(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn report(kinds: &[Slopes; KINDS.len()], least: f64) -> Value {
    let total: f64 = kinds.iter().flatten().sum();
    let each: Vec<Value> = kinds
        .iter()
        .zip(KINDS)
        .filter(|(s, _)| s.iter().sum::<f64>() >= least)
        .map(|(s, (_, name))| {
            let area: f64 = s.iter().sum();
            // Shares of the kind, in bins of 5 degrees.
            let by_slope: Vec<f64> = s.chunks(5).map(|b| (b.iter().sum::<f64>() / area * 1000.0).round() / 1000.0).collect();
            json!({
                "kind": name,
                "share": (area / total * 1000.0).round() / 1000.0,
                "p10": tenth(percentile(s, 0.1)),
                "p50": tenth(percentile(s, 0.5)),
                "p90": tenth(percentile(s, 0.9)),
                "by_5_degrees": by_slope,
            })
        })
        .collect();
    let over: Vec<Value> = pairs(kinds, least)
        .into_iter()
        .map(|(low, high, t)| {
            json!({
                "from": KINDS[low].1,
                "to": KINDS[high].1,
                "quarter": t.at[0].map(tenth),
                "half": t.at[1].map(tenth),
                "three_quarters": t.at[2].map(tenth),
                "wrong": t.wrong.map(|w| (w * 1000.0).round() / 1000.0),
            })
        })
        .collect();
    json!({ "kinds": each, "takes_over": over })
}

fn print(name: &str, kinds: &[Slopes; KINDS.len()], least: f64) {
    println!("{name}");
    let total: f64 = kinds.iter().flatten().sum();
    for (s, (_, kind)) in kinds.iter().zip(KINDS) {
        let area: f64 = s.iter().sum();
        if area >= least {
            let [a, b, c] = [0.1, 0.5, 0.9].map(|p| percentile(s, p));
            println!("  {kind:<6} {:>5.1}%  slope {a:>4.1} {b:>4.1} {c:>4.1} (10, 50, 90%)", area / total * 100.0);
        }
    }
    for (low, high, t) in pairs(kinds, least) {
        let [a, b, c] = t.at.map(|v| v.map_or("  - ".to_owned(), |v| format!("{v:>4.1}")));
        let wrong = t.wrong.map_or("-".to_owned(), |w| format!("{:.0}%", w * 100.0));
        println!("  {} to {}: {a} {b} {c} (25, 50, 75%), a clean limit is wrong for {wrong}", KINDS[low].1, KINDS[high].1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_makes_a_material_a_kind() {
        let kind = |shader: &str, surface: &str| Laid::new(shader.to_owned(), surface.to_owned()).kind;
        assert_eq!(kind(r"scenarios\shaders\test\ground_moss_a", "tough_terrain_dirt"), Some(Kind::Grass));
        assert_eq!(kind(r"scenarios\shaders\test\test_ground", "hard_terrain_stone"), None);
        assert_eq!(kind(r"scenarios\shaders\test\stone_floors", "hard_terrain_stone"), None);
        assert_eq!(kind(r"scenarios\shaders\test\tower_metal_dirty", "hard_metal_thick_for"), None);
    }

    /// `area` in each bin from `from` up to `to`.
    fn band(from: usize, to: usize, area: f64) -> Slopes {
        std::array::from_fn(|d| if (from..to).contains(&d) { area } else { 0.0 })
    }

    #[test]
    fn a_clean_change_is_found_where_it_is() {
        let t = take_over(&band(0, 35, 10.0), &band(35, 70, 2.0));
        assert_eq!(t, TakeOver { at: [Some(34.75), Some(35.0), Some(35.25)], wrong: Some(0.0) });
    }

    #[test]
    fn a_gradual_change_is_half_way_in_the_middle_and_its_width_is_its_width() {
        // From all grass at 30 degrees to all rock at 50.
        let rock: Slopes = std::array::from_fn(|d| ((d as f64 + 0.5 - 30.0) / 20.0).clamp(0.0, 1.0));
        let grass = rock.map(|v| 1.0 - v);
        let t = take_over(&grass, &rock);
        for (at, want) in t.at.into_iter().zip([35.0, 40.0, 45.0]) {
            assert!((at.expect("it takes over") - want).abs() < 0.6, "{:?}", t.at);
        }
        assert!((0.04..0.07).contains(&t.wrong.expect("a limit")), "{:?}", t.wrong);
    }

    #[test]
    fn a_kind_that_is_never_half_takes_over_nowhere() {
        let t = take_over(&band(0, 60, 9.0), &band(0, 60, 3.0));
        assert_eq!(t, TakeOver { at: [None; 3], wrong: None });
    }

    #[test]
    fn the_flatter_kind_comes_first_and_little_ground_says_nothing() {
        let mut kinds = [[0.0; BINS]; KINDS.len()];
        kinds[0] = band(30, 60, 10.0);
        kinds[1] = band(0, 20, 10.0);
        kinds[4] = band(80, 81, 1.0);
        let got: Vec<_> = pairs(&kinds, 100.0).into_iter().map(|(a, b, _)| (KINDS[a].1, KINDS[b].1)).collect();
        assert_eq!(got, [("dirt", "grass")]);
        let v = report(&kinds, 100.0);
        assert_eq!(v["kinds"].as_array().map(Vec::len), Some(2));
        assert_eq!(v["kinds"][1]["p50"], json!(10.0));
    }

    #[test]
    fn area_is_seen_from_above() {
        let t = [[0.0, 0.0, 0.0], [2.0, 0.0, 5.0], [0.0, 3.0, -4.0]];
        assert_eq!(seen_from_above(&t), 3.0);
    }
}
