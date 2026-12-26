//! `h2 playspace slopes [MAP...] [--out FILE]`: how steep the ground of
//! retail levels is where it is grass, dirt, sand, snow and rock, and the
//! slope at which one takes over from another. Studio's ground looks take
//! their limits from it (docs/apps/studio/ground.md, "Looks").
//!
//! Measured on each level's structure collision: its visible surfaces facing
//! up under open sky, near where the level is played, by the area each covers
//! seen from above. What a material is comes from its shader's name; when that
//! says no more than "ground", from the names of the pictures it draws with;
//! and when those say nothing either, from the surface the game takes it for
//! ([`Said`]). Every material is listed with its own slopes, its pictures and
//! which of the three spoke, so those can be read by hand. What is written is
//! numbers and tag names.
use std::path::PathBuf;

use anyhow::{Context, Result};
use content_kit::blockout::palette::collision_surfaces;
use ground_edit::Kind;
use pathfind::terrain::Sampler;
use scenario_edit::collision_view::LevelCollision;
use scenario_edit::scenario::Scenario;
use scenario_edit::{BlockKind, encounters, geometry, scene};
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
const BUILT: [&str; 13] = [
    "floor", "wall", "street", "tile", "metal", "concrete", "stucco", "brick", "building", "panel", "plate", "glass", "pier",
];
/// Names of water, and of what lies under it.
const WATER: [&str; 4] = ["sea", "ocean", "water", "underwater"];
/// Names of bare rock, whatever else is on it (`waterworks_cliff_moss_a`).
const BARE: [&str; 3] = ["rock", "cliff", "boulder"];
/// How far from where something is placed for play ground counts, in world
/// units: across, below it, and above it to the ground's lowest corner. The
/// tops of the cliffs round a level and the land beyond it are drawn to be
/// looked at, and say nothing of how ground that is walked on is painted.
const NEAR: [f32; 3] = [20.0, 10.0, 6.0];

/// Area by degree of slope.
type Slopes = [f64; BINS];

/// One level's outdoor ground.
struct Tally {
    kinds: [Slopes; KINDS.len()],
    /// Every material outdoors, largest area first.
    materials: Vec<Laid>,
    /// The area outdoors too far from play to count.
    beyond: f64,
}

/// One material of a level.
struct Laid {
    shader: String,
    /// The surface the game takes it for.
    surface: String,
    /// The ends of the names of the pictures it draws with.
    pictures: Vec<String>,
    said: Said,
    slopes: Slopes,
}

/// What a material is, and what said so.
#[derive(Clone, Debug, PartialEq)]
enum Said {
    /// Natural ground. Several kinds when it blends them in one shader: its
    /// area is shared evenly between them, since where each lies is in a
    /// picture and not in the ground's shape.
    Ground(Vec<Kind>, &'static str),
    /// Built, or water: no ground.
    NotGround,
    /// Ground, or so its surface says, of no kind that anything names.
    Nothing,
}

fn last(name: &str) -> String {
    name.rsplit('\\').next().unwrap_or(name).to_ascii_lowercase()
}

/// What one name says, folders left out.
fn named(last: &str) -> Option<Kind> {
    match Kind::of(last) {
        Some(Kind::ForerunnerFloor | Kind::ForerunnerWall) => None,
        Some(Kind::Snow) => Some(Kind::Snow),
        _ if BARE.iter().any(|w| last.contains(w)) => Some(Kind::Rock),
        kind => kind,
    }
}

impl Said {
    fn of(shader: &str, surface: &str, pictures: &[String]) -> Said {
        let name = last(shader);
        let word = |w: &&str| name.split(|c: char| !c.is_ascii_alphanumeric()).any(|n| n == *w);
        // `cliff_walls` is a cliff; `stone_floors` is a floor.
        let built = BUILT.iter().any(|w| name.contains(w)) && !BARE.iter().any(|w| name.contains(w));
        // The game's own word for the surface: earth of every sort has
        // "terrain" in it, and so has concrete.
        let earth = surface.is_empty() || (surface.contains("terrain") && !surface.contains("concrete"));
        if built || !earth || WATER.iter().any(word) {
            return Said::NotGround;
        }
        if let Some(kind) = named(&name) {
            return Said::Ground(vec![kind], "name");
        }
        let mut kinds: Vec<Kind> = Vec::new();
        for kind in pictures.iter().filter_map(|p| named(p)) {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        // Rough stone is a common grain for softer ground.
        if kinds.len() > 1 {
            kinds.retain(|k| *k != Kind::Rock);
        }
        let sounds = Kind::of(surface);
        match (kinds.as_slice(), sounds) {
            ([Kind::Rock], Some(soft)) if soft != Kind::Rock => Said::Ground(vec![soft], "surface"),
            ([_, ..], _) => Said::Ground(kinds, "pictures"),
            // Many grounds sound like stone; that alone does not make one
            // rock.
            ([], Some(soft)) if soft != Kind::Rock => Said::Ground(vec![soft], "surface"),
            _ => Said::Nothing,
        }
    }

    /// The share of its area that is `kind`.
    fn share(&self, kind: Kind) -> f64 {
        match self {
            Said::Ground(kinds, _) if kinds.contains(&kind) => 1.0 / kinds.len() as f64,
            _ => 0.0,
        }
    }
}

/// Where a level is played: every place its scenario puts a player, an enemy,
/// a weapon, a vehicle or a goal.
struct Played(Vec<[f32; 3]>);

impl Played {
    fn of(scenario: &Scenario) -> Played {
        use BlockKind::*;
        let placed = [Vehicles, Equipment, Weapons, StartingLocations, NetgameFlags, NetgameEquipment];
        let mut at: Vec<[f32; 3]> =
            geometry::markers(scenario).iter().filter(|m| placed.contains(&m.block)).map(|m| m.position).collect();
        let squads = scenario.encounters().source.squads.iter();
        at.extend(squads.flat_map(|s| &s.starts).map(|s| encounters::start_position(s)));
        Played(at)
    }

    fn near(&self, t: &[[f32; 3]; 3]) -> bool {
        let middle = [0, 1, 2].map(|a| (t[0][a] + t[1][a] + t[2][a]) / 3.0);
        let lowest = t[0][2].min(t[1][2]).min(t[2][2]);
        let [across, below, above] = NEAR;
        self.0.iter().any(|p| {
            let [dx, dy] = [0, 1].map(|a| middle[a] - p[a]);
            dx * dx + dy * dy <= across * across && middle[2] >= p[2] - below && lowest <= p[2] + above
        })
    }
}

impl Laid {
    fn new(shader: String, surface: String, pictures: Vec<String>) -> Laid {
        let said = Said::of(&shader, &surface, &pictures);
        Laid { shader, surface, pictures, said, slopes: [0.0; BINS] }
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
        for m in tally.materials.iter().filter(|m| m.said == Said::Nothing && m.area() >= LEAST).take(5) {
            eprintln!("{name}: {:.0} wu² of ground that says no kind: {} ({})", m.area(), m.shader, m.surface);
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
        let area = |said: Said| tally.materials.iter().filter(|m| m.said == said).map(Laid::area).sum::<f64>().round();
        v["not_ground_area"] = json!(area(Said::NotGround));
        v["no_kind_area"] = json!(area(Said::Nothing));
        v["beyond_area"] = json!(tally.beyond.round());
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
    let played = Played::of(&Scenario::read(&mut map).with_context(|| format!("read {name}'s scenario"))?);
    let materials = collision_surfaces(&mut map)?;
    // Each material of each BSP, as its place in `laid`.
    let mut laid: Vec<Laid> = Vec::new();
    let mut places: Vec<Vec<Option<usize>>> = Vec::new();
    for bsp in &materials {
        let mut row = Vec::new();
        for (shader, surface) in bsp {
            let Some(name) = map.tag(*shader).ok().and_then(|t| t.name.clone()) else {
                row.push(None);
                continue;
            };
            let known = laid.iter().position(|m| m.shader == name && m.surface == *surface);
            row.push(Some(known.unwrap_or_else(|| {
                let bitmaps = scene::shader_bitmaps(&mut map, *shader).map(|(_, b)| b).unwrap_or_default();
                let mut pictures: Vec<String> =
                    bitmaps.into_iter().filter_map(|b| map.tag(b).ok()?.name.as_deref().map(last)).collect();
                pictures.sort();
                pictures.dedup();
                laid.push(Laid::new(name, surface.clone(), pictures));
                laid.len() - 1
            })));
        }
        places.push(row);
    }
    let seen: Vec<_> = level.surfaces.iter().filter(|s| s.flags & INVISIBLE == 0 && s.area() <= MAX_FLOOR_AREA).collect();
    let solids: Vec<Vec<[f32; 3]>> = seen.iter().map(|s| s.ring.clone()).collect();
    let sky = Sampler::new(&[], &solids);
    let mut beyond = 0.0;
    for s in seen {
        // Instances name their materials in their own definition's list.
        if s.instance.is_some() || s.normal()[2] <= 0.0 {
            continue;
        }
        let place = places.get(s.bsp).and_then(|k| k.get(usize::from(s.material)));
        let Some(place) = place.copied().flatten() else { continue };
        let up = f64::from(s.normal()[2]).min(1.0);
        let slope = (up.acos().to_degrees() as usize).min(BINS - 1);
        for t in &s.triangles() {
            let [x, y, z] = [0, 1, 2].map(|a| (t[0][a] + t[1][a] + t[2][a]) / 3.0);
            if sky.covered(x, y, z) {
                continue;
            }
            if played.near(t) {
                laid[place].slopes[slope] += seen_from_above(t);
            } else {
                beyond += seen_from_above(t);
            }
        }
    }
    laid.retain(|m| m.area() > 0.0);
    laid.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let mut kinds = [[0.0; BINS]; KINDS.len()];
    for (sum, (kind, _)) in kinds.iter_mut().zip(KINDS) {
        for m in &laid {
            let share = m.said.share(kind);
            for (sum, area) in sum.iter_mut().zip(m.slopes) {
                *sum += area * share;
            }
        }
    }
    Ok(Tally { kinds, materials: laid, beyond })
}

/// A material's own row of the report.
fn material(m: &Laid) -> Value {
    let kinds: Vec<&str> = KINDS.iter().filter(|(k, _)| m.said.share(*k) > 0.0).map(|(_, name)| *name).collect();
    let by = match m.said {
        Said::Ground(_, by) => by,
        Said::NotGround => "not ground",
        Said::Nothing => "nothing",
    };
    json!({
        "shader": m.shader,
        "surface": m.surface,
        "pictures": m.pictures,
        "kinds": kinds,
        "said_by": by,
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

    fn said(shader: &str, surface: &str, pictures: &[&str]) -> Said {
        Laid::new(format!(r"scenarios\shaders\test\{shader}"), surface.to_owned(), pictures.iter().map(|p| (*p).to_owned()).collect()).said
    }

    #[test]
    fn a_name_speaks_first_then_the_pictures_then_the_surface() {
        use Kind::*;
        let ground = |kinds: &[Kind], by| Said::Ground(kinds.to_vec(), by);
        assert_eq!(said("ground_moss_a", "tough_terrain_dirt", &["rough_dirt"]), ground(&[Grass], "name"));
        assert_eq!(said("test_ground", "tough_terrain_dirt", &["dirt_pebble", "test_grass", "test_ground"]), ground(&[Dirt, Grass], "pictures"));
        assert_eq!(said("test_ground", "tough_terrain_dirt", &["test_ground", "default_detail"]), ground(&[Dirt], "surface"));
        // A stone grain in soft ground, and a ground that only sounds hard.
        assert_eq!(said("test_ground", "tough_terrain_sand", &["rock_grain"]), ground(&[Sand], "surface"));
        assert_eq!(said("test_ground", "hard_terrain_stone_rough", &["rock_grain", "test_snow"]), ground(&[Snow], "pictures"));
        assert_eq!(said("test_ground", "hard_terrain_stone_rough", &["test_ground"]), Said::Nothing);
    }

    #[test]
    fn rock_is_rock_whatever_grows_on_it() {
        for name in ["test_cliff_moss_a", "beach_rock", "cliff_walls", "stone_slope"] {
            assert_eq!(said(name, "hard_terrain_stone_rough", &["test_grass"]), Said::Ground(vec![Kind::Rock], "name"), "{name}");
        }
    }

    #[test]
    fn what_is_built_and_what_is_under_water_is_no_ground() {
        for (name, surface) in [
            ("test_ground", "hard_terrain_concrete"),
            ("tower_metal_dirty", "hard_metal_thick_for"),
            ("snow_plate", "hard_metal_thick"),
            ("ground_window", "brittle_glass_for_unbreakable"),
            ("stone_floors", "hard_terrain_stone"),
            ("beach_sandwet", "liquid_thin_water_bottomless"),
            ("sea", "hard_terrain_stone_rough"),
            ("stone_underwater", "hard_terrain_stone"),
        ] {
            assert_eq!(said(name, surface, &["rough_dirt"]), Said::NotGround, "{name}");
        }
    }

    #[test]
    fn a_blended_ground_is_shared_between_its_kinds() {
        let blend = said("test_ground", "tough_terrain_dirt", &["dirt_pebble", "test_grass"]);
        assert_eq!([Kind::Grass, Kind::Dirt, Kind::Rock].map(|k| blend.share(k)), [0.5, 0.5, 0.0]);
        assert_eq!(Said::Nothing.share(Kind::Grass), 0.0);
    }

    #[test]
    fn a_cliff_s_foot_is_near_play_and_its_top_and_far_land_are_not() {
        let played = Played(vec![[0.0, 0.0, 0.0]]);
        let flat = |x: f32, z: f32| [[x, 0.0, z], [x + 1.0, 0.0, z], [x, 1.0, z]];
        assert!(played.near(&flat(5.0, -2.0)));
        assert!(played.near(&[[10.0, 0.0, 0.0], [12.0, 0.0, 30.0], [12.0, 3.0, 30.0]]), "a tall face from the floor up");
        assert!(!played.near(&flat(12.0, 30.0)), "its top");
        assert!(!played.near(&flat(60.0, 0.0)));
        assert!(!played.near(&flat(5.0, -40.0)), "the sea bed far below");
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
