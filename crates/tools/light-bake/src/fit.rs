//! Calibration and the fill (live-gi.md, "Calibration and the fill"): the
//! source groups' strengths fitted to the retail lightmap texel for texel,
//! a third of the charts held out for the reported error, the fill that
//! closes what the fitted sources leave under retail, and the report.
use super::solve::{self, Direct, Solved};
use super::transport::{At, Transport, weight};
use super::{Group, Sources, V3, World, add, luminance, mul, scale, sub};
use std::collections::{BTreeMap, HashMap};

/// The transfer from the solve's linear light to the lightmap's stored value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Transfer {
    Linear,
    Gamma22,
}

impl Transfer {
    /// A stored value (0..255 a channel) as linear light in the same range.
    pub fn linear(self, stored: V3) -> V3 {
        match self {
            Self::Linear => stored,
            Self::Gamma22 => stored.map(|v| 255.0 * (v.max(0.0) / 255.0).powf(2.2)),
        }
    }
}

/// A receiver whose link weights sum under this has little model behind it
/// (a texel under geometry, the model near 0): left out of fit and error.
const MIN_LINK_WEIGHT: f32 = 0.5;
const IRLS_PASSES: usize = 8;
const FILL_PASSES: usize = 4;
/// The fill's passes stop once a pass changes no receiver's term by more
/// than this share of the largest gap: later passes only move it by less
/// than a lightmap's 8-bit step (1/255 is 4e-3).
const FILL_BAR: f32 = 1e-3;
/// The scale passes stop once a pass moves no group's strength by more
/// than this share of the largest strength.
const IRLS_BAR: f64 = 1e-4;
/// The gain rounds stop once a round lowers the best held-out median by
/// less than this (a relative error: 1e-3 is a tenth of a percent of
/// retail's value), the gains running in order.
const GAIN_BAR: f32 = 1e-3;
/// Fit rows a worker accumulates at a time in a scale pass: fixed, so the
/// sums add in the same order whatever the core count.
const ROW_CHUNK: usize = 4096;
/// Every third chart is held out of the fit.
pub fn held_out(chart: u32) -> bool {
    chart % 3 == 2
}

pub struct Config {
    pub gains: Vec<f32>,
    pub transfers: Vec<Transfer>,
    /// Light over retail's costs this many times light under it; the
    /// held-out median picks one.
    pub over_costs: Vec<f32>,
    /// Per receiver: retail's value there is unreliable (a halved texel
    /// whose 2 by 2 taps disagree). Left out of fit and error, still
    /// filled. Empty: none.
    pub flagged: Vec<bool>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            gains: vec![0.5, 0.7, 0.85, 1.0, 1.15],
            transfers: vec![Transfer::Linear, Transfer::Gamma22],
            over_costs: vec![1.0, 2.0, 4.0],
            flagged: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Errors {
    /// Of the retail lightmap's luminance, the share the fitted sources
    /// give without the fill.
    pub explained: f32,
    pub median: f32,
    pub p90: f32,
    /// Mean distance in rg chromaticity, over texels brighter than 4 steps.
    pub colour: f32,
    pub samples: usize,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct ClusterRow {
    pub cluster: u32,
    pub explained: f32,
    pub receivers: usize,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Report {
    pub gain: f32,
    /// The picked over-cost.
    pub over_cost: f32,
    /// Receivers with a target left out of fit and error: flagged, and
    /// with link weights under [`MIN_LINK_WEIGHT`] (the two may overlap;
    /// `left_out` is the union).
    pub flagged: usize,
    pub low_link: usize,
    pub left_out: usize,
    pub transfer: Transfer,
    pub scales: Vec<(Group, V3)>,
    /// Held-out charts, fill off.
    pub held_out: Errors,
    /// Every receiver with a target, fill on.
    pub with_fill: Errors,
    pub clusters: Vec<ClusterRow>,
    /// The sun's fitted scale against the split's `k` (`None`: no sun or no split).
    pub split_k: Option<V3>,
    pub passes: usize,
}

/// The fitted level: the report and the baseline the cache keeps.
pub struct Fitted {
    pub report: Report,
    /// Per receiver: the fitted sources' light without the sun's direct
    /// term (the shader adds that), plus the fill.
    pub baseline_receivers: Vec<V3>,
    pub baseline_surfels: Vec<V3>,
    pub baseline_probes: Vec<[V3; 9]>,
    /// The fitted radiance of each sky sender, sky by sky and bin by bin: a
    /// sky's scale in every bin (the fit has one strength a sky, not one a
    /// direction). Zero for a sky that has no fitted group.
    pub baseline_sky: Vec<V3>,
    /// Per receiver: the fill alone, and the fitted model with no fill.
    pub fill: Vec<V3>,
    pub model: Vec<V3>,
    /// Where the fit's time went, in order.
    pub timings: Vec<(&'static str, std::time::Duration)>,
}

struct Candidate {
    median: f32,
    p90: f32,
    gain: f32,
    over_cost: f32,
    transfer: Transfer,
    scales: Vec<V3>,
    /// The gain's place in `Config::gains`: its bases are kept while it
    /// holds the best.
    gain_index: usize,
}

/// Keeps `c` when its held-out median is lowest (the p90 breaks a tie).
fn keep_best(best: &mut Option<Candidate>, c: Candidate) {
    if best
        .as_ref()
        .is_none_or(|b| c.median < b.median || (c.median == b.median && c.p90 < b.p90))
    {
        *best = Some(c);
    }
}

/// A gain round that took the best median from `before` to `after` (the
/// first round has no `before`) lowered it by under [`GAIN_BAR`], so the
/// later gains are not tried.
fn gain_settled(before: Option<f32>, after: Option<f32>) -> bool {
    match (before, after) {
        (Some(b), Some(a)) => b - a < GAIN_BAR,
        _ => false,
    }
}

/// Per receiver: its link weights sum under [`MIN_LINK_WEIGHT`].
fn low_link(t: &Transport) -> Vec<bool> {
    (0..t.receivers.len())
        .map(|i| {
            t.receiver_links.of(i).iter().map(|&l| weight(l)).sum::<f32>() < MIN_LINK_WEIGHT
        })
        .collect()
}

/// Fits every source group of `sources` to `targets` (the retail value
/// of each receiver in stored units; `None` where there is none).
pub fn fit(
    world: &World,
    t: &Transport,
    sources: &Sources,
    targets: &[Option<V3>],
    config: &Config,
) -> Fitted {
    assert_eq!(targets.len(), t.receivers.len());
    let mut timings = Vec::new();
    let mut clock = std::time::Instant::now();
    let mut lap = |what: &'static str| {
        timings.push((what, clock.elapsed()));
        clock = std::time::Instant::now();
    };
    let groups = Group::all(sources);
    let tints: Vec<Option<V3>> = groups.iter().map(|&g| sources.tint(g)).collect();
    let unknowns = Unknowns::new(&tints);
    // Each group's direct light is its own: a few at once, each already
    // spread over the cores for the work with shadow rays.
    let directs: Vec<Direct> =
        crate::transport::par_each(groups.len(), |k| Direct::of(world, t, sources, groups[k]));
    lap("direct light");
    let interior = interior(t);
    let flagged = |i: usize| config.flagged.get(i).copied().unwrap_or(false);
    let low = low_link(t);
    let counted: Vec<usize> = (0..t.receivers.len())
        .filter(|&i| targets[i].is_some())
        .collect();
    let n_flagged = counted.iter().filter(|&&i| flagged(i)).count();
    let n_low = counted.iter().filter(|&&i| low[i]).count();
    let n_left_out = counted.iter().filter(|&&i| flagged(i) || low[i]).count();
    // Fit and error read these receivers only.
    let used: Vec<bool> = (0..t.receivers.len())
        .map(|i| !flagged(i) && !low[i])
        .collect();
    // Fit rows: the same for every gain and transfer (a transfer keeps
    // which receivers have a target).
    let fit_rows: Vec<usize> = (0..t.receivers.len())
        .filter(|&i| {
            targets[i].is_some() && interior[i] && used[i] && !held_out(t.receivers[i].chart)
        })
        .collect();
    let combos: Vec<(Transfer, f32)> = config
        .transfers
        .iter()
        .flat_map(|&tr| config.over_costs.iter().map(move |&oc| (tr, oc)))
        .collect();
    let targets_by: Vec<Vec<Option<V3>>> = config
        .transfers
        .iter()
        .map(|tr| targets.iter().map(|x| x.map(|v| tr.linear(v))).collect())
        .collect();
    let target_of = |tr: Transfer| {
        let k = config.transfers.iter().position(|&x| x == tr).expect("a configured transfer");
        &targets_by[k]
    };
    let mut best: Option<Candidate> = None;
    let mut best_bases: Option<Vec<Solved>> = None;
    for (gi, &gain) in config.gains.iter().enumerate() {
        let rho = solve::reflectance(t, gain);
        let bases: Vec<Solved> =
            crate::transport::par_each(directs.len(), |k| solve::group(t, &rho, &directs[k]));
        lap("bounce solves");
        // Each channel's design over the fit rows, then every transfer and
        // over-cost's reweighted passes at once, the three channels in one
        // solve: a tinted group's strength is shared by them.
        let designs = crate::transport::par_each(3, |c| Design::new(&bases, &fit_rows, c));
        let picked = crate::transport::par_each(combos.len(), |m| {
            let (transfer, over_cost) = combos[m];
            let target = target_of(transfer);
            let scales = scales_joint(&designs, &unknowns, target, &fit_rows, over_cost);
            let model = model(&bases, &scales, t.receivers.len());
            let e = errors(&model, target, |i| used[i] && held_out(t.receivers[i].chart));
            (scales, e)
        });
        lap("scales");
        let before = best.as_ref().map(|b| b.median);
        for ((transfer, over_cost), (scales, e)) in combos.iter().copied().zip(picked) {
            keep_best(
                &mut best,
                Candidate {
                    median: e.median,
                    p90: e.p90,
                    gain,
                    over_cost,
                    transfer,
                    scales,
                    gain_index: gi,
                },
            );
        }
        // Only this gain's candidates carry its index.
        if best.as_ref().is_some_and(|b| b.gain_index == gi) {
            best_bases = Some(bases);
        }
        // The held-out median over the gains is a bowl: a round that did
        // not lower it past the bar has passed the bottom.
        if gain_settled(before, best.as_ref().map(|b| b.median)) {
            break;
        }
    }
    let Candidate {
        gain,
        over_cost,
        transfer,
        scales,
        ..
    } = best.expect("at least one gain, transfer and over-cost");
    let bases = best_bases.expect("the best candidate's bases");
    let rho = solve::reflectance(t, gain);
    let target: Vec<Option<V3>> = targets
        .iter()
        .map(|x| x.map(|v| transfer.linear(v)))
        .collect();
    let model = model(&bases, &scales, t.receivers.len());
    let mut held = errors(&model, &target, |i| {
        used[i] && held_out(t.receivers[i].chart)
    });
    held.explained = explained(&model, &target, |i| used[i]);

    // The fill: a static direct term whose light and bounce close the gap.
    let gap: Vec<V3> = (0..model.len())
        .map(|i| target[i].map_or([0.0; 3], |v| sub(v, model[i]).map(|x| x.max(0.0))))
        .collect();
    lap("model");
    let fill = fill(t, &rho, &gap);
    lap("fill");
    let lit: Vec<V3> = model
        .iter()
        .zip(&fill.receivers)
        .map(|(m, f)| add(*m, *f))
        .collect();
    let mut with_fill = errors(&lit, &target, |i| used[i]);
    with_fill.explained = held.explained;

    let mut clusters: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, r) in t.receivers.iter().enumerate() {
        if target[i].is_some() {
            clusters.entry(r.cluster).or_default().push(i);
        }
    }
    let clusters = clusters
        .into_iter()
        .map(|(cluster, rows)| ClusterRow {
            cluster,
            explained: explained_rows(&model, &target, &rows),
            receivers: rows.len(),
        })
        .collect();

    let sun_direct = |i: usize| {
        groups
            .iter()
            .zip(&bases)
            .zip(&scales)
            .fold([0.0; 3], |acc, ((g, b), s)| match g {
                Group::Sun(_) => add(acc, mul(b.direct[i], *s)),
                _ => acc,
            })
    };
    let baseline_receivers = (0..model.len())
        .map(|i| add(sub(model[i], sun_direct(i)), fill.receivers[i]))
        .collect();
    let mut baseline_surfels = fill.surfels.clone();
    let mut baseline_probes = fill.probes.clone();
    for (b, s) in bases.iter().zip(&scales) {
        for (out, r) in baseline_surfels.iter_mut().zip(&b.surfel) {
            *out = add(*out, mul(*r, *s));
        }
        for (out, p) in baseline_probes.iter_mut().zip(&b.probes) {
            for j in 0..9 {
                out[j] = add(out[j], mul(p[j], *s));
            }
        }
    }
    let mut baseline_sky = vec![[0.0f32; 3]; t.skies as usize * super::transport::SKY_BINS];
    for (g, s) in groups.iter().zip(&scales) {
        if let Group::Sky(k) = g {
            let n = super::transport::SKY_BINS;
            baseline_sky[*k as usize * n..(*k as usize + 1) * n].fill(*s);
        }
    }
    let passes = bases.iter().map(|b| b.passes).max().unwrap_or(0);
    lap("baseline");
    Fitted {
        report: Report {
            gain,
            over_cost,
            flagged: n_flagged,
            low_link: n_low,
            left_out: n_left_out,
            transfer,
            scales: groups.into_iter().zip(scales.iter().copied()).collect(),
            held_out: held,
            with_fill,
            clusters,
            split_k: None,
            passes,
        },
        baseline_receivers,
        baseline_surfels,
        baseline_probes,
        baseline_sky,
        fill: fill.receivers,
        model,
        timings,
    }
}

fn model(bases: &[Solved], scales: &[V3], n: usize) -> Vec<V3> {
    (0..n)
        .map(|i| {
            bases
                .iter()
                .zip(scales)
                .fold([0.0; 3], |acc, (b, s)| add(acc, mul(b.receiver(i), *s)))
        })
        .collect()
}

/// Receivers away from chart edges: a texel whose four neighbours are
/// receivers of its chart. Vertices count as interior.
fn interior(t: &Transport) -> Vec<bool> {
    let at: HashMap<(u32, u16, u16), u32> = t
        .receivers
        .iter()
        .filter_map(|r| match r.at {
            At::Texel { page, x, y } => Some(((page, x, y), r.chart)),
            At::Vertex { .. } => None,
        })
        .collect();
    t.receivers
        .iter()
        .map(|r| match r.at {
            At::Vertex { .. } => true,
            At::Texel { page, x, y } => {
                [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .all(|(dx, dy)| {
                        let (nx, ny) = (i32::from(x) + dx, i32::from(y) + dy);
                        u16::try_from(nx)
                            .ok()
                            .zip(u16::try_from(ny).ok())
                            .and_then(|(nx, ny)| at.get(&(page, nx, ny)))
                            == Some(&r.chart)
                    })
            }
        })
        .collect()
}

/// One channel of the fit's design over its rows: per row, the groups
/// whose basis is not zero there and their values, in group order. A zero
/// term adds nothing to the normal equations (their sums start at `+0`),
/// so the passes skip it. An entry is the group's index and the basis
/// value as the solve stored it (an `f32`, widened exactly where it is
/// read): 8 bytes, the fit's largest buffer (three channels of every fit
/// row's groups, [`Design::bytes`]).
struct Design {
    offsets: Vec<usize>,
    entries: Vec<(u32, f32)>,
}

impl Design {
    fn new(bases: &[Solved], rows: &[usize], c: usize) -> Self {
        let mut offsets = Vec::with_capacity(rows.len() + 1);
        offsets.push(0);
        let mut entries = Vec::new();
        for &i in rows {
            for (j, b) in bases.iter().enumerate() {
                let a = b.receiver(i)[c];
                if a != 0.0 {
                    entries.push((u32::try_from(j).expect("under 4 G groups"), a));
                }
            }
            offsets.push(entries.len());
        }
        Self { offsets, entries }
    }

    /// Row `n`'s groups and their values.
    fn row(&self, n: usize) -> impl Iterator<Item = (usize, f64)> + Clone + '_ {
        self.entries[self.offsets[n]..self.offsets[n + 1]]
            .iter()
            .map(|&(x, a)| (x as usize, f64::from(a)))
    }

    /// The heap the design holds.
    fn bytes(&self) -> usize {
        self.offsets.capacity() * std::mem::size_of::<usize>()
            + self.entries.capacity() * std::mem::size_of::<(u32, f32)>()
    }
}

/// The fit's unknowns (docs/engine/native-render/lighting/fit-tints.md): a
/// group with a tint ([`Sources::tint`]) has one strength for its three
/// channels, its basis times the tint's channel; any other group one a
/// channel.
struct Unknowns {
    /// Per group and channel: the unknown and the factor on its basis.
    at: Vec<[(usize, f64); 3]>,
    count: usize,
}

impl Unknowns {
    fn new(tints: &[Option<V3>]) -> Self {
        let mut count = 0;
        let at = tints
            .iter()
            .map(|t| {
                let u = count;
                match t {
                    Some(t) => {
                        count += 1;
                        std::array::from_fn(|c| (u, f64::from(t[c])))
                    }
                    None => {
                        count += 3;
                        std::array::from_fn(|c| (u + c, 1.0))
                    }
                }
            })
            .collect();
        Self { at, count }
    }

    /// Each group's scale from the solve's `s`: a tinted group's strength
    /// times its tint.
    fn scales(&self, s: &[f64]) -> Vec<V3> {
        self.at
            .iter()
            .map(|g| std::array::from_fn(|c| (s[g[c].0] * g[c].1) as f32))
            .collect()
    }
}

/// The groups' scales: non-negative least squares by iteratively
/// reweighted passes over the three channels' `designs` (each over
/// `rows`) at once, light over the target costing `over_cost` times light
/// under it and large residuals down-weighted (Huber, each channel by its
/// own median). A tinted group's one strength is shared by its channels
/// ([`Unknowns`]), so its fitted colour is its tint's.
fn scales_joint(
    designs: &[Design],
    unknowns: &Unknowns,
    target: &[Option<V3>],
    rows: &[usize],
    over_cost: f32,
) -> Vec<V3> {
    let m = unknowns.count;
    let b = |i: usize, c: usize| f64::from(target[i].expect("fit rows have targets")[c]);
    // Channel `c`'s row `n` over the unknowns, in group order.
    let row = move |c: usize, n: usize| {
        designs[c].row(n).map(move |(x, a)| {
            let (u, f) = unknowns.at[x][c];
            (u, a * f)
        })
    };
    use crate::transport::par_map;
    let mut w = vec![vec![1.0f64; rows.len()]; 3];
    let mut s = vec![0.0f64; m];
    let chunks = rows.len().div_ceil(ROW_CHUNK);
    for pass in 0..IRLS_PASSES {
        // The normal equations: each chunk of rows summed on its own core,
        // the chunks added in order.
        let parts = par_map(chunks, |k| {
            let range = k * ROW_CHUNK..((k + 1) * ROW_CHUNK).min(rows.len());
            let mut g = vec![0.0f64; m * m];
            let mut h = vec![0.0f64; m];
            for (c, wc) in w.iter().enumerate() {
                for n in range.clone() {
                    let i = rows[n];
                    for (x, a) in row(c, n) {
                        let ax = a * wc[n];
                        if ax == 0.0 {
                            continue;
                        }
                        h[x] += ax * b(i, c);
                        let gx = &mut g[x * m..(x + 1) * m];
                        for (y, ay) in row(c, n) {
                            gx[y] += ax * ay;
                        }
                    }
                }
            }
            (g, h)
        });
        let mut parts = parts.into_iter();
        let (mut g, mut h) = parts.next().unwrap_or_else(|| (vec![0.0; m * m], vec![0.0; m]));
        for (pg, ph) in parts {
            g.iter_mut().zip(&pg).for_each(|(a, b)| *a += b);
            h.iter_mut().zip(&ph).for_each(|(a, b)| *a += b);
        }
        let prev = std::mem::replace(&mut s, nnls(&g, &h, m));
        // Settled: the strengths moved by under the bar of the largest.
        let top = s.iter().fold(0.0f64, |t, &x| t.max(x));
        let moved = s.iter().zip(&prev).fold(0.0f64, |t, (a, b)| t.max((a - b).abs()));
        if pass > 0 && moved <= IRLS_BAR * top {
            break;
        }
        for (c, wc) in w.iter_mut().enumerate() {
            let residual: Vec<f64> = par_map(rows.len(), |n| {
                row(c, n).map(|(x, a)| a * s[x]).sum::<f64>() - b(rows[n], c)
            });
            let mut abs: Vec<f64> = residual.iter().map(|r| r.abs()).collect();
            // The median: the value a full sort would put at the middle.
            let mad = if abs.is_empty() {
                0.0
            } else {
                let mid = abs.len() / 2;
                *abs.select_nth_unstable_by(mid, f64::total_cmp).1
            };
            let delta = (1.345 * 1.4826 * mad).max(1.0);
            for (wn, r) in wc.iter_mut().zip(&residual) {
                let asym = if *r > 0.0 { f64::from(over_cost) } else { 1.0 };
                *wn = asym * (delta / r.abs().max(delta));
            }
        }
    }
    unknowns.scales(&s)
}

/// Non-negative solution of the normal equations `G s = h` by projected
/// coordinate descent.
pub fn nnls(g: &[f64], h: &[f64], k: usize) -> Vec<f64> {
    let mut s = vec![0.0f64; k];
    for _ in 0..5000 {
        let mut moved = 0.0f64;
        for j in 0..k {
            let d = g[j * k + j];
            if d <= 0.0 {
                continue;
            }
            let grad: f64 = (0..k).map(|x| g[j * k + x] * s[x]).sum::<f64>() - h[j];
            let next = (s[j] - grad / d).max(0.0);
            moved = moved.max((next - s[j]).abs());
            s[j] = next;
        }
        let top = s.iter().fold(0.0f64, |m, &x| m.max(x));
        if moved <= 1e-12 * (1.0 + top) {
            break;
        }
    }
    s
}

fn errors(model: &[V3], target: &[Option<V3>], keep: impl Fn(usize) -> bool) -> Errors {
    let mut rel = Vec::new();
    let mut colour = (0.0f64, 0usize);
    for (i, t) in target.iter().enumerate() {
        let Some(t) = t else { continue };
        if !keep(i) {
            continue;
        }
        let (lm, lt) = (luminance(model[i]), luminance(*t));
        rel.push((lm - lt).abs() / lt.max(1.0));
        let (sm, st) = (model[i].iter().sum::<f32>(), t.iter().sum::<f32>());
        if lt > 4.0 && sm > 0.0 {
            let d = [model[i][0] / sm - t[0] / st, model[i][1] / sm - t[1] / st];
            colour.0 += f64::from(d[0].hypot(d[1]));
            colour.1 += 1;
        }
    }
    rel.sort_by(f32::total_cmp);
    let at = |q: f32| {
        rel.get(((rel.len() as f32 - 1.0) * q).round() as usize)
            .copied()
            .unwrap_or(0.0)
    };
    Errors {
        explained: explained(model, target, keep),
        median: at(0.5),
        p90: at(0.9),
        colour: if colour.1 == 0 {
            0.0
        } else {
            (colour.0 / colour.1 as f64) as f32
        },
        samples: rel.len(),
    }
}

fn explained(model: &[V3], target: &[Option<V3>], keep: impl Fn(usize) -> bool) -> f32 {
    let (mut got, mut all) = (0.0f64, 0.0f64);
    for (i, t) in target.iter().enumerate() {
        if let Some(t) = t
            && keep(i)
        {
            let lt = f64::from(luminance(*t));
            got += f64::from(luminance(model[i])).min(lt);
            all += lt;
        }
    }
    if all > 0.0 { (got / all) as f32 } else { 0.0 }
}

/// [`explained`] over `rows` alone (ascending, each with a target): the
/// same sums in the same order, without a pass over every receiver.
fn explained_rows(model: &[V3], target: &[Option<V3>], rows: &[usize]) -> f32 {
    let (mut got, mut all) = (0.0f64, 0.0f64);
    for &i in rows {
        if let Some(t) = &target[i] {
            let lt = f64::from(luminance(*t));
            got += f64::from(luminance(model[i])).min(lt);
            all += lt;
        }
    }
    if all > 0.0 { (got / all) as f32 } else { 0.0 }
}

pub struct Fill {
    /// Per receiver: the fill's direct term plus its bounce.
    pub receivers: Vec<V3>,
    pub surfels: Vec<V3>,
    pub probes: Vec<[V3; 9]>,
}

/// The static direct term that closes `gap` with its own bounce: the
/// receivers take the gap less the bounce; the surfels emit the mean of
/// their receivers' term, low-passed over neighbouring cells, so the fill
/// bounces and reaches probes.
pub fn fill(t: &Transport, rho: &[V3], gap: &[V3]) -> Fill {
    use crate::transport::par_map;
    let index = t.cell_index();
    let owner: Vec<Option<u32>> = par_map(t.receivers.len(), |i| {
        let r = &t.receivers[i];
        t.surfel_at(&index, r.cluster, r.normal, r.position)
    });
    let none = vec![[0.0f32; 3]; t.surfels.len()];
    let sky = vec![0.0f32; t.skies as usize * super::transport::SKY_BINS];
    let zero_r = vec![[0.0f32; 3]; t.receivers.len()];
    let top = gap.iter().flatten().fold(0.0f32, |m, &x| m.max(x));
    let mut term = gap.to_vec();
    let mut sum = vec![([0.0f32; 3], 0u32); t.surfels.len()];
    let mut solved: Option<Solved> = None;
    for _ in 0..FILL_PASSES {
        sum.fill(([0.0; 3], 0));
        for (r, o) in owner.iter().enumerate() {
            if let Some(s) = o {
                let e = &mut sum[*s as usize];
                e.0 = add(e.0, term[r]);
                e.1 += 1;
            }
        }
        let mean: Vec<V3> = par_map(sum.len(), |i| {
            let (v, n) = sum[i];
            if n == 0 { [0.0; 3] } else { scale(v, 1.0 / n as f32) }
        });
        let direct = low_pass(t, &index, &mean);
        let now = solve::solve(t, rho, &direct, &none, &sky, &zero_r);
        let next: Vec<V3> = par_map(gap.len(), |i| sub(gap[i], now.gathered[i]).map(|x| x.max(0.0)));
        // The term's change in this pass; under the bar it has settled.
        let change = par_map(next.len(), |i| {
            (0..3).fold(0.0f32, |m, c| m.max((next[i][c] - term[i][c]).abs()))
        })
        .into_iter()
        .fold(0.0f32, f32::max);
        term = next;
        solved = Some(now);
        if change <= FILL_BAR * top {
            break;
        }
    }
    let solved = solved.expect("at least one fill pass");
    Fill {
        receivers: term
            .iter()
            .zip(&solved.gathered)
            .map(|(f, b)| add(*f, *b))
            .collect(),
        surfels: solved.surfel,
        probes: solved.probes,
    }
}

/// Area-weighted mean over each surfel's cell and its 26 neighbours of the
/// same cluster and facing.
fn low_pass(t: &Transport, index: &HashMap<super::transport::Cell, u32>, v: &[V3]) -> Vec<V3> {
    crate::transport::par_map(t.surfels.len(), |n| {
            let s = &t.surfels[n];
            let (mut sum, mut area) = ([0.0f32; 3], 0.0f32);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let at = [s.cell.at[0] + dx, s.cell.at[1] + dy, s.cell.at[2] + dz];
                        if let Some(&j) = index.get(&super::transport::Cell { at, ..s.cell }) {
                            let o = &t.surfels[j as usize];
                            sum = add(sum, scale(v[j as usize], o.area));
                            area += o.area;
                        }
                    }
                }
            }
            if area > 0.0 {
                scale(sum, 1.0 / area)
            } else {
                [0.0; 3]
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(over_cost: f32, median: f32, p90: f32) -> Candidate {
        Candidate {
            median,
            p90,
            gain: 1.0,
            over_cost,
            transfer: Transfer::Linear,
            scales: Vec::new(),
            gain_index: 0,
        }
    }

    /// The passes as a dense sum over every group and a full sort for the
    /// median: the reference [`scales_joint`] must equal bit for bit.
    fn dense_scales(
        bases: &[Solved],
        tints: &[Option<V3>],
        target: &[Option<V3>],
        rows: &[usize],
        over_cost: f32,
    ) -> Vec<V3> {
        let k = bases.len();
        let u = Unknowns::new(tints);
        let m = u.count;
        let a = |i: usize, j: usize, c: usize| f64::from(bases[j].receiver(i)[c]) * u.at[j][c].1;
        let b = |i: usize, c: usize| f64::from(target[i].unwrap()[c]);
        let mut w = vec![vec![1.0f64; rows.len()]; 3];
        let mut s = vec![0.0f64; m];
        for _ in 0..IRLS_PASSES {
            let mut g = vec![0.0f64; m * m];
            let mut h = vec![0.0f64; m];
            for c in 0..3 {
                for (n, &i) in rows.iter().enumerate() {
                    for x in 0..k {
                        let ax = a(i, x, c) * w[c][n];
                        if ax == 0.0 {
                            continue;
                        }
                        let ux = u.at[x][c].0;
                        h[ux] += ax * b(i, c);
                        for y in 0..k {
                            g[ux * m + u.at[y][c].0] += ax * a(i, y, c);
                        }
                    }
                }
            }
            s = nnls(&g, &h, m);
            for c in 0..3 {
                let residual: Vec<f64> = rows
                    .iter()
                    .map(|&i| (0..k).map(|j| a(i, j, c) * s[u.at[j][c].0]).sum::<f64>() - b(i, c))
                    .collect();
                let mut abs: Vec<f64> = residual.iter().map(|r| r.abs()).collect();
                abs.sort_by(f64::total_cmp);
                let mad = abs.get(abs.len() / 2).copied().unwrap_or(0.0);
                let delta = (1.345 * 1.4826 * mad).max(1.0);
                for (wn, r) in w[c].iter_mut().zip(&residual) {
                    let asym = if *r > 0.0 { f64::from(over_cost) } else { 1.0 };
                    *wn = asym * (delta / r.abs().max(delta));
                }
            }
        }
        u.scales(&s)
    }

    /// Bases over `n` receivers: an even sky over all, and a lamp lighting
    /// the first half, white at unit strength.
    fn sky_and_lamp(n: usize) -> Vec<Solved> {
        let sky = Solved { direct: vec![[0.0; 3]; n], gathered: vec![[1.0; 3]; n], ..Solved::default() };
        let lamp = Solved {
            direct: (0..n).map(|i| if i < n / 2 { [2.0; 3] } else { [0.0; 3] }).collect(),
            gathered: vec![[0.0; 3]; n],
            ..Solved::default()
        };
        vec![sky, lamp]
    }

    #[test]
    fn a_placed_light_fits_one_strength_in_its_tags_colour() {
        // Retail: a blue-grey sky everywhere and a pink lamp (the red
        // base's `mp_sphere_red`, 0.99 0.65 0.69) under it.
        let n = 64;
        let bases = sky_and_lamp(n);
        let pink = [0.99, 0.65, 0.69];
        let target: Vec<Option<V3>> = (0..n)
            .map(|i| {
                let lamp = if i < n / 2 { 2.0 * 30.0 } else { 0.0 };
                Some(std::array::from_fn(|c| [20.0, 22.0, 26.0][c] + lamp * pink[c]))
            })
            .collect();
        let rows: Vec<usize> = (0..n).collect();
        let designs: Vec<Design> = (0..3).map(|c| Design::new(&bases, &rows, c)).collect();
        let tint = crate::hue(pink);
        let unknowns = Unknowns::new(&[None, Some(tint)]);
        assert_eq!(unknowns.count, 4, "three for the sky, one for the lamp");
        let got = scales_joint(&designs, &unknowns, &target, &rows, 1.0);
        let lamp = got[1];
        // Its colour is the tag's, whatever the strength.
        for c in 0..3 {
            assert!((lamp[c] / lamp[0] - pink[c] / pink[0]).abs() < 1e-4, "{lamp:?}");
        }
        assert!((lamp[0] - 30.0 * pink[0]).abs() < 0.3, "{lamp:?}");
        assert!((got[0][2] - 26.0).abs() < 0.3, "the sky keeps its own colour: {:?}", got[0]);
        // A white tint against a pink target is still white: the target
        // never recolours a tinted group.
        let white = Unknowns::new(&[None, Some([1.0; 3])]);
        let grey = scales_joint(&designs, &white, &target, &rows, 1.0)[1];
        assert!(grey[0] == grey[1] && grey[1] == grey[2], "{grey:?}");
    }

    #[test]
    fn a_definitions_tint_is_its_tags_hue_and_a_glow_or_sky_has_its_own() {
        let s = Sources { light_colours: vec![[0.8, 0.8, 0.91], [0.0; 3]], definitions: 3, ..Sources::default() };
        let blue = s.tint(Group::Light(0)).unwrap();
        assert!((blue[2] - 1.0).abs() < 1e-6 && (blue[0] - 0.8 / 0.91).abs() < 1e-6, "{blue:?}");
        assert_eq!(s.tint(Group::Light(1)), Some([1.0; 3]), "black is white");
        assert_eq!(s.tint(Group::Light(2)), Some([1.0; 3]), "past the end is white");
        assert_eq!(s.tint(Group::Glow(0)), Some([1.0; 3]));
        assert_eq!((s.tint(Group::Sky(0)), s.tint(Group::Sun(0))), (None, None));
    }

    #[test]
    fn the_sparse_passes_equal_the_dense_ones_within_the_bar() {
        // 700 rows are one chunk; 9500 span several, summed in chunk order.
        for n in [700usize, 9500] {
            sparse_against_dense(n);
        }
    }

    fn sparse_against_dense(n: usize) {
        let h = |i: u32| crate::transport::hash01(i);
        let k = 7usize;
        // Most groups light few receivers, as glows and placed lights do.
        let bases: Vec<Solved> = (0..k)
            .map(|j| {
                let v = |i: usize, salt: u32| {
                    let r = h((i * 31 + j * 7) as u32 ^ salt);
                    if r < 0.6 - 0.07 * j as f32 { 0.0 } else { 10.0 * h((i * 13 + j) as u32 ^ salt ^ 0x55) }
                };
                Solved {
                    direct: (0..n).map(|i| [v(i, 1), v(i, 2), v(i, 3)]).collect(),
                    gathered: (0..n).map(|i| [v(i, 4), 0.0, v(i, 5)]).collect(),
                    ..Solved::default()
                }
            })
            .collect();
        let target: Vec<Option<V3>> = (0..n)
            .map(|i| (i % 11 != 0).then(|| [40.0 * h(i as u32 ^ 9), 30.0 * h(i as u32 ^ 10), 5.0]))
            .collect();
        let rows: Vec<usize> = (0..n).filter(|&i| target[i].is_some() && i % 3 != 1).collect();
        let designs: Vec<Design> = (0..3).map(|c| Design::new(&bases, &rows, c)).collect();
        for design in &designs {
            // 8 bytes an entry, no more than a group a row.
            assert!(design.bytes() <= (rows.len() + 1) * 8 + design.entries.len().max(1) * 2 * 8);
            assert!(design.entries.len() <= rows.len() * k);
        }
        // No tint (the channels apart), and the last three groups tinted
        // as glows and placed lights are.
        let none = vec![None; k];
        let some: Vec<Option<V3>> =
            (0..k).map(|j| (j >= k - 3).then_some([1.0, 0.5 + 0.1 * j as f32, 0.25])).collect();
        for tints in [none, some] {
            let unknowns = Unknowns::new(&tints);
            for over_cost in [1.0, 2.0, 4.0] {
                let want = dense_scales(&bases, &tints, &target, &rows, over_cost);
                let got = scales_joint(&designs, &unknowns, &target, &rows, over_cost);
                // The passes stop early and add in chunks: equal within the
                // bar's share of the largest strength, not bit for bit.
                let top = want.iter().flatten().fold(0.0f32, |m, &x| m.max(x));
                for (g, w) in got.iter().flatten().zip(want.iter().flatten()) {
                    assert!((g - w).abs() <= 1e-3 * top, "{n} rows, over-cost {over_cost}, tints {tints:?}: {got:?} against {want:?}");
                }
                assert!(want.iter().flatten().any(|&x| x > 0.0));
            }
        }
    }

    #[test]
    fn the_gain_rounds_stop_past_the_bottom() {
        assert!(!gain_settled(None, Some(0.4)), "the first round always goes on");
        assert!(!gain_settled(Some(0.40), Some(0.30)), "still falling");
        assert!(gain_settled(Some(0.30), Some(0.30)), "no better");
        assert!(gain_settled(Some(0.3005), Some(0.30)), "under the bar");
    }

    #[test]
    fn the_pick_takes_the_lowest_held_out_median() {
        let mut best = None;
        for c in [
            candidate(1.0, 0.40, 0.9),
            candidate(2.0, 0.31, 0.8),
            candidate(4.0, 0.35, 0.5),
        ] {
            keep_best(&mut best, c);
        }
        assert_eq!(best.as_ref().map(|b| b.over_cost), Some(2.0));
        // A tie in the median goes to the lower p90; a later equal one does not displace.
        keep_best(&mut best, candidate(8.0, 0.31, 0.7));
        assert_eq!(best.as_ref().map(|b| b.over_cost), Some(8.0));
        keep_best(&mut best, candidate(16.0, 0.31, 0.7));
        assert_eq!(best.as_ref().map(|b| b.over_cost), Some(8.0));
    }
}
