//! Fitting region controls to Halo 2's spaces: read the retail spaces
//! (`h2 playspace --tiles`) and archetypes (`h2 playspace archetypes
//! --out`), search the controls for each archetype and each of its main
//! source levels, and learn a feature-to-controls perceptron over the
//! results (docs/apps/studio-director/incursion-regions.md).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use forge_shapes::noise::Stream;
use pathfind::metrics::{self, FEATURES, GROUNDS, HISTOGRAMS, Profile, Tile};
use pathfind::metrics_json;
use serde_json::{Value, json};

use super::mlp::Mlp;
use super::{CONTROLS, Controls, build};

/// Weight of each feature, in `FEATURES` order, in [`gap`]: shape features
/// count fully, ground shares half.
pub const WEIGHTS: [f32; 16] = [1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 0.5, 0.5, 0.5, 0.5, 0.5, 0.5];
/// Loss added per unit of floor not reached from the route.
pub const REACH_WEIGHT: f32 = 0.25;
/// Loss of a region with no measurable space.
pub const EMPTY: f32 = 2.;
/// Seeds every search candidate is built with, and the held-out seeds the
/// winner is checked on.
pub const SEARCH_SEEDS: [u64; 3] = [1, 2, 3];
pub const CHECK_SEEDS: [u64; 4] = [11, 12, 13, 14];
/// Retail spaces drawn together for the baseline: about a region's count.
pub const GROUP: usize = 4;
/// Worker threads.
pub const THREADS: usize = 4;
/// Levels whose outside spaces stay out of the archetypes (`h2 playspace
/// archetypes --inside-only`): only their spaces at least half inside count.
pub const INSIDE_ONLY: [&str; 2] = ["04a_gasgiant", "04b_floodlab"];

/// Weighted RMS difference between two feature vectors.
pub fn gap(a: &[f32], b: &[f32]) -> f32 {
    let (mut s, mut w) = (0., 0.);
    for ((x, y), k) in a.iter().zip(b).zip(WEIGHTS) {
        s += k * (x - y) * (x - y);
        w += k;
    }
    (s / w).sqrt()
}

fn mean_features(tiles: &[&[f32]]) -> Vec<f32> {
    let mut out = vec![0.; FEATURES.len()];
    for t in tiles {
        out.iter_mut().zip(t.iter()).for_each(|(o, v)| *o += v);
    }
    out.iter_mut().for_each(|o| *o /= tiles.len().max(1) as f32);
    out
}

/// What a group of spaces scored against a target.
#[derive(Clone, Debug)]
pub struct Score {
    pub loss: f32,
    /// Mean profile distance over the spaces.
    pub distance: f32,
    /// [`gap`] between the spaces' mean features and the target centre.
    pub gap: f32,
    pub features: Vec<f32>,
    pub tiles: usize,
    pub reach: f32,
}

/// A space group to match: a retail archetype, or one level's share of it.
#[derive(Clone, Debug)]
pub struct Target {
    pub name: String,
    pub archetype: usize,
    pub map: Option<String>,
    pub ground: u8,
    pub profile: Profile,
    pub centre: Vec<f32>,
    /// Source levels and their space counts, most first.
    pub maps: Vec<(String, usize)>,
    pub spaces: usize,
    /// Expected loss of [`GROUP`] of the target's own retail spaces drawn
    /// at random, scored as a region is.
    pub baseline: f32,
    /// Mean of one retail space's distance plus gap, each on its own.
    pub baseline_tile: f32,
}

pub fn score(tiles: &[Tile], reach: f32, target: &Target) -> Score {
    if tiles.is_empty() {
        return Score { loss: EMPTY, distance: 1., gap: 1., features: vec![0.; FEATURES.len()], tiles: 0, reach };
    }
    let distance = tiles.iter().map(|t| metrics::distance(&t.profile, &target.profile)).sum::<f32>() / tiles.len() as f32;
    let features = mean_features(&tiles.iter().map(|t| t.features.as_slice()).collect::<Vec<_>>());
    let g = gap(&features, &target.centre);
    Score { loss: distance + g + REACH_WEIGHT * (1. - reach), distance, gap: g, features, tiles: tiles.len(), reach }
}

/// The mean score over `seeds` of the region built from `c`, and every
/// space measured.
pub fn evaluate_tiles(c: &Controls, target: &Target, seeds: &[u64]) -> (Score, Vec<Tile>) {
    let mut all = Vec::new();
    let mut scores = Vec::new();
    for &s in seeds {
        let region = build(c, target.ground, s);
        let tiles = region.tiles();
        scores.push(score(&tiles, region.reach, target));
        all.extend(tiles);
    }
    let n = scores.len() as f32;
    let avg = |f: &dyn Fn(&Score) -> f32| scores.iter().map(f).sum::<f32>() / n;
    let mut features = vec![0.; FEATURES.len()];
    for s in &scores {
        features.iter_mut().zip(&s.features).for_each(|(o, v)| *o += v / n);
    }
    let score = Score {
        loss: avg(&|s| s.loss),
        distance: avg(&|s| s.distance),
        gap: avg(&|s| s.gap),
        features,
        tiles: scores.iter().map(|s| s.tiles).sum(),
        reach: avg(&|s| s.reach),
    };
    (score, all)
}

pub fn evaluate(c: &Controls, target: &Target, seeds: &[u64]) -> Score {
    evaluate_tiles(c, target, seeds).0
}

/// One evaluated candidate.
#[derive(Clone, Debug)]
pub struct Sample {
    pub controls: Controls,
    pub loss: f32,
    pub features: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct Search {
    pub best: Controls,
    pub loss: f32,
    pub samples: Vec<Sample>,
}

fn gauss(rng: &mut Stream) -> f32 {
    let u = rng.unit().max(1e-6);
    let v = rng.unit();
    (-2. * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
}

fn reflect(v: f32) -> f32 {
    let v = v.rem_euclid(2.);
    if v > 1. { 2. - v } else { v }
}

/// A (1+6) evolution strategy with step-size adaptation and restarts
/// (from a random point, or from the best so far with a wide step), for
/// `budget` evaluations on [`SEARCH_SEEDS`]. Deterministic for a seed.
pub fn search(target: &Target, budget: usize, seed: u32) -> Search {
    let mut rng = Stream::new(seed);
    let mut samples: Vec<Sample> = Vec::new();
    let eval = |c: Controls, samples: &mut Vec<Sample>| {
        let s = evaluate(&c, target, &SEARCH_SEEDS);
        samples.push(Sample { controls: c, loss: s.loss, features: s.features });
        s.loss
    };
    let random = |rng: &mut Stream| Controls(std::array::from_fn(|_| rng.unit()));
    // Start from the best of the middle and a few random points.
    let (mut best, mut best_loss) = (Controls::default(), eval(Controls::default(), &mut samples));
    for _ in 0..7 {
        let c = random(&mut rng);
        let l = eval(c, &mut samples);
        if l < best_loss {
            (best, best_loss) = (c, l);
        }
    }
    let mut parent = (best, best_loss);
    let mut sigma = 0.3f32;
    let mut stale = 0;
    while samples.len() < budget {
        let mut gen_best: Option<(Controls, f32)> = None;
        for _ in 0..6 {
            let c = Controls(std::array::from_fn(|k| reflect(parent.0.0[k] + sigma * gauss(&mut rng))));
            let l = eval(c, &mut samples);
            if gen_best.is_none_or(|g| l < g.1) {
                gen_best = Some((c, l));
            }
        }
        let g = gen_best.unwrap();
        if g.1 < parent.1 {
            parent = g;
            sigma = (sigma * 1.25).min(0.5);
            stale = 0;
        } else {
            sigma *= 0.85;
            stale += 1;
        }
        if parent.1 < best_loss {
            (best, best_loss) = parent;
        }
        if sigma < 0.03 || stale > 12 {
            parent = if rng.unit() < 0.5 {
                let c = random(&mut rng);
                (c, eval(c, &mut samples))
            } else {
                (best, best_loss)
            };
            sigma = 0.3;
            stale = 0;
        }
    }
    Search { best, loss: best_loss, samples }
}

/// One retail space.
#[derive(Clone, Debug)]
pub struct RetailTile {
    pub map: String,
    pub profile: Profile,
    pub features: Vec<f32>,
}

/// A profile from its JSON (`metrics_json::profile`).
pub fn read_profile(v: &Value) -> Option<Profile> {
    let histograms = HISTOGRAMS
        .iter()
        .map(|(name, edges)| {
            let share: Vec<f32> = v["histograms"][name]["share"].as_array()?.iter().map(|x| x.as_f64().unwrap_or(0.) as f32).collect();
            (share.len() == edges.len() + 1).then_some(share)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Profile { samples: v["samples"].as_u64().unwrap_or(0) as usize, histograms })
}

/// `tiles.jsonl`: one space a line, less the outside spaces of
/// [`INSIDE_ONLY`] levels.
pub fn read_tiles(text: &str) -> Result<Vec<RetailTile>, String> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, line)| {
            let v: Value = serde_json::from_str(line).map_err(|e| format!("line {}: {e}", i + 1))?;
            let profile = read_profile(&v).ok_or_else(|| format!("line {}: no profile", i + 1))?;
            let features: Vec<f32> = v["features"].as_array().ok_or("no features")?.iter().map(|x| x.as_f64().unwrap_or(0.) as f32).collect();
            if features.len() != FEATURES.len() {
                return Err(format!("line {}: {} features", i + 1, features.len()));
            }
            Ok(RetailTile { map: v["maps"][0].as_str().unwrap_or("?").to_owned(), profile, features })
        })
        .collect::<Result<Vec<_>, String>>()
        .map(|tiles| tiles.into_iter().filter(|t| !INSIDE_ONLY.contains(&t.map.as_str()) || t.features[0] >= 0.5).collect())
}

/// The archetypes file: each group's mean profile and centre.
pub fn read_archetypes(text: &str) -> Result<Vec<(Profile, Vec<f32>)>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    v.as_array()
        .ok_or("not a list")?
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let p = read_profile(a).ok_or_else(|| format!("archetype {i}: no profile"))?;
            let c = FEATURES.iter().map(|f| a["centre"][f].as_f64().map(|x| x as f32)).collect::<Option<Vec<_>>>();
            Ok((p, c.ok_or_else(|| format!("archetype {i}: no centre"))?))
        })
        .collect()
}

fn ground_of(centre: &[f32]) -> u8 {
    let g = &centre[FEATURES.len() - GROUNDS.len()..];
    (0..GROUNDS.len()).max_by(|&a, &b| g[a].total_cmp(&g[b])).unwrap_or(0) as u8
}

/// The baselines of `members` against a profile and centre.
fn baselines(members: &[&RetailTile], profile: &Profile, centre: &[f32]) -> (f32, f32) {
    if members.is_empty() {
        return (0., 0.);
    }
    let tile = members.iter().map(|t| metrics::distance(&t.profile, profile) + gap(&t.features, centre)).sum::<f32>()
        / members.len() as f32;
    let mut rng = Stream::new(0xba5e);
    let draws = 300;
    let mut total = 0.;
    for _ in 0..draws {
        let group: Vec<&RetailTile> = (0..GROUP).map(|_| members[rng.next_u32() as usize % members.len()]).collect();
        let d = group.iter().map(|t| metrics::distance(&t.profile, profile)).sum::<f32>() / GROUP as f32;
        let f = mean_features(&group.iter().map(|t| t.features.as_slice()).collect::<Vec<_>>());
        total += d + gap(&f, centre);
    }
    (total / draws as f32, tile)
}

/// The targets: every archetype, then for each the levels giving it at
/// least `min_level` spaces, up to `levels` of them.
pub fn targets(tiles: &[RetailTile], archetypes: &[(Profile, Vec<f32>)], levels: usize, min_level: usize) -> Vec<Target> {
    let d2 = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>();
    let group: Vec<usize> = tiles
        .iter()
        .map(|t| (0..archetypes.len()).min_by(|&a, &b| d2(&t.features, &archetypes[a].1).total_cmp(&d2(&t.features, &archetypes[b].1))).unwrap())
        .collect();
    let mut out = Vec::new();
    let mut variants = Vec::new();
    for (a, (profile, centre)) in archetypes.iter().enumerate() {
        let members: Vec<&RetailTile> = tiles.iter().zip(&group).filter(|(_, g)| **g == a).map(|(t, _)| t).collect();
        let mut maps: Vec<(String, usize)> = Vec::new();
        for m in &members {
            match maps.iter_mut().find(|(n, _)| *n == m.map) {
                Some(e) => e.1 += 1,
                None => maps.push((m.map.clone(), 1)),
            }
        }
        maps.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
        let (baseline, baseline_tile) = baselines(&members, profile, centre);
        let ground = ground_of(centre);
        out.push(Target {
            name: format!("a{a}"),
            archetype: a,
            map: None,
            ground,
            profile: profile.clone(),
            centre: centre.clone(),
            maps: maps.clone(),
            spaces: members.len(),
            baseline,
            baseline_tile,
        });
        for (map, n) in maps.iter().take(levels).filter(|(_, n)| *n >= min_level) {
            let own: Vec<&RetailTile> = members.iter().copied().filter(|t| t.map == *map).collect();
            let profiles: Vec<Profile> = own.iter().map(|t| t.profile.clone()).collect();
            let Some(p) = metrics::mean(&profiles) else { continue };
            let c = mean_features(&own.iter().map(|t| t.features.as_slice()).collect::<Vec<_>>());
            let (baseline, baseline_tile) = baselines(&own, &p, &c);
            variants.push(Target {
                name: format!("a{a}/{map}"),
                archetype: a,
                map: Some(map.clone()),
                ground: ground_of(&c),
                profile: p,
                centre: c,
                maps: vec![(map.clone(), *n)],
                spaces: *n,
                baseline,
                baseline_tile,
            });
        }
    }
    out.extend(variants);
    out
}

/// Runs `f` over `items` on [`THREADS`] threads, results in order.
pub fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..THREADS.min(items.len().max(1)) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= items.len() {
                        break;
                    }
                    let r = f(i, &items[i]);
                    out.lock().unwrap()[i] = Some(r);
                }
            });
        }
    });
    out.into_inner().unwrap().into_iter().map(|r| r.unwrap()).collect()
}

fn round(v: f32) -> f64 {
    metrics_json::round(&v)
}

fn controls_json(c: &Controls) -> Value {
    Value::Object(CONTROLS.iter().zip(c.0).map(|(n, v)| (n.to_string(), json!(round(v.clamp(0., 1.))))).collect())
}

fn features_json(f: &[f32]) -> Value {
    Value::Object(FEATURES.iter().zip(f).map(|(n, v)| (n.to_string(), json!(round(*v)))).collect())
}

/// The features a fitted region misses most: `(name, ours - retail)`.
fn misses(ours: &[f32], target: &[f32], n: usize) -> Vec<(String, f32)> {
    let mut d: Vec<(String, f32)> = FEATURES
        .iter()
        .zip(ours.iter().zip(target))
        .zip(WEIGHTS)
        .filter(|(_, w)| *w >= 1.)
        .map(|((name, (a, b)), _)| (name.to_string(), a - b))
        .collect();
    d.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    d.truncate(n);
    d
}

/// The histograms a fitted region misses most, by mean distance.
fn worst_histograms(tiles: &[Tile], target: &Profile, n: usize) -> Vec<(String, f32)> {
    if tiles.is_empty() {
        return Vec::new();
    }
    let mut sum = vec![0.; HISTOGRAMS.len()];
    for t in tiles {
        sum.iter_mut().zip(metrics::per_histogram(&t.profile, target)).for_each(|(s, v)| *s += v / tiles.len() as f32);
    }
    let mut d: Vec<(String, f32)> = HISTOGRAMS.iter().zip(sum).map(|((name, _), v)| (name.to_string(), v)).collect();
    d.sort_by(|a, b| b.1.total_cmp(&a.1));
    d.truncate(n);
    d
}

/// The trainer's settings.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Evaluations per target.
    pub budget: usize,
    /// Levels fitted on their own per archetype, and the fewest spaces one
    /// needs to be.
    pub levels: usize,
    pub min_level: usize,
    pub mlp_epochs: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self { budget: 600, levels: 2, min_level: 60, mlp_epochs: 600 }
    }
}

/// Fits every target from the retail files in `dir` (`tiles.jsonl`,
/// `archetypes-14.json`). Returns the report JSON and a text table.
pub fn train(dir: &Path, settings: Settings, log: &(dyn Fn(&str) + Sync)) -> Result<(Value, String), String> {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|e| format!("{name}: {e}"));
    let tiles = read_tiles(&read("tiles.jsonl")?)?;
    let archetypes = read_archetypes(&read("archetypes-14.json")?)?;
    let targets = targets(&tiles, &archetypes, settings.levels, settings.min_level);
    log(&format!("{} retail spaces, {} archetypes, {} targets", tiles.len(), archetypes.len(), targets.len()));

    let results: Vec<(Search, Score, Vec<Tile>)> = parallel(&targets, |i, t| {
        let start = std::time::Instant::now();
        let s = search(t, settings.budget, 0x5ea7 + i as u32);
        let (check, tiles) = evaluate_tiles(&s.best, t, &CHECK_SEEDS);
        log(&format!(
            "{:<28} baseline {:.3}  fitted {:.3}  held-out {:.3}  ({:.0}s)",
            t.name,
            t.baseline,
            s.loss,
            check.loss,
            start.elapsed().as_secs_f32()
        ));
        (s, check, tiles)
    });

    // The perceptron: each target's centre to its best controls, plus
    // near-best candidates' measured features to their controls.
    let mut data: Vec<(Vec<f32>, Vec<f32>)> = Vec::new();
    for (t, (s, _, _)) in targets.iter().zip(&results) {
        for _ in 0..8 {
            data.push((t.centre.clone(), s.best.0.to_vec()));
        }
        let mut near: Vec<&Sample> = s.samples.iter().filter(|x| x.loss <= s.loss * 1.1 + 0.01).collect();
        near.sort_by(|a, b| a.loss.total_cmp(&b.loss));
        data.extend(near.iter().take(200).map(|x| (x.features.clone(), x.controls.0.to_vec())));
    }
    let mut mlp = Mlp::new(FEATURES.len(), 24, CONTROLS.len(), 0x31b);
    let mse = mlp.train(&data, settings.mlp_epochs, 3e-3, 7);
    log(&format!("perceptron: {} pairs, mse {mse:.4}", data.len()));
    let archetype_targets: Vec<&Target> = targets.iter().filter(|t| t.map.is_none()).collect();
    let mlp_scores: Vec<Score> = parallel(&archetype_targets, |_, t| {
        let c = Controls(std::array::from_fn(|k| mlp.forward(&t.centre)[k]));
        evaluate(&c, t, &CHECK_SEEDS)
    });

    let mut table = String::from(
        "| target | spaces | ground | retail baseline | fitted | held-out | perceptron | most missed features | most missed histograms |\n|---|---|---|---|---|---|---|---|---|\n",
    );
    let mut entries = Vec::new();
    let mut m = 0;
    for (t, (s, check, tiles)) in targets.iter().zip(&results) {
        let mlp_loss = if t.map.is_none() {
            m += 1;
            Some(mlp_scores[m - 1].loss)
        } else {
            None
        };
        let miss = misses(&check.features, &t.centre, 3);
        let worst = worst_histograms(tiles, &t.profile, 3);
        let fmt = |v: &[(String, f32)], signed: bool| {
            v.iter().map(|(n, d)| if signed { format!("{n} {d:+.2}") } else { format!("{n} {d:.2}") }).collect::<Vec<_>>().join(", ")
        };
        table.push_str(&format!(
            "| {} | {} | {} | {:.3} | {:.3} | {:.3} | {} | {} | {} |\n",
            t.name,
            t.spaces,
            GROUNDS[t.ground as usize],
            t.baseline,
            s.loss,
            check.loss,
            mlp_loss.map_or("-".to_owned(), |l| format!("{l:.3}")),
            fmt(&miss, true),
            fmt(&worst, false)
        ));
        let measured = metrics::mean(&tiles.iter().map(|t| t.profile.clone()).collect::<Vec<_>>());
        entries.push(json!({
            "name": t.name,
            "archetype": t.archetype,
            "map": t.map,
            "spaces": t.spaces,
            "maps": t.maps.iter().map(|(n, c)| json!({"map": n, "spaces": c})).collect::<Vec<_>>(),
            "ground": GROUNDS[t.ground as usize],
            "controls": controls_json(&s.best),
            "loss": {
                "fitted": round(s.loss),
                "held_out": round(check.loss),
                "distance": round(check.distance),
                "gap": round(check.gap),
                "reach": round(check.reach),
                "perceptron": mlp_loss.map(round),
            },
            "baseline": { "group": round(t.baseline), "tile": round(t.baseline_tile) },
            "centre": features_json(&t.centre),
            "measured": features_json(&check.features),
            "missed_features": miss.iter().map(|(n, d)| json!({"feature": n, "ours_minus_retail": round(*d)})).collect::<Vec<_>>(),
            "missed_histograms": worst.iter().map(|(n, d)| json!({"histogram": n, "distance": round(*d)})).collect::<Vec<_>>(),
            "histograms": {
                "retail": metrics_json::profile(&[], &t.profile)["histograms"],
                "region": measured.map(|p| metrics_json::profile(&[], &p)["histograms"].clone()),
            },
            "evaluations": s.samples.len(),
        }));
    }
    let report = json!({
        "region": { "width": super::WIDTH, "tile": metrics::TILE },
        "controls": CONTROLS,
        "features": FEATURES,
        "grounds": GROUNDS,
        "loss": {
            "formula": "mean tile profile distance + weighted RMS feature gap to the centre + reach weight x unreached share",
            "feature_weights": WEIGHTS,
            "reach_weight": REACH_WEIGHT,
            "search_seeds": SEARCH_SEEDS,
            "check_seeds": CHECK_SEEDS,
            "baseline_group": GROUP,
        },
        "budget": settings.budget,
        "targets": entries,
        "perceptron": { "mse": round(mse), "pairs": data.len(), "weights": mlp.to_json() },
    });
    Ok((report, table))
}
