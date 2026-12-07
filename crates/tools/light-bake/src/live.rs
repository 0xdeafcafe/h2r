//! The live light file from a BSP's transport
//! (docs/engine/native-render/lighting/live-bounce.md, "The live sun's
//! bounce", and dynamic-live-gi.md, "Bright Dynamic"): the transport's
//! surfels with their bounce colour, glow and sky visibility, their links
//! to other surfels (a sky sender's link is folded into the sky
//! visibility), each lightmap texel's gather (its receiver's own links to
//! the surfels), sky visibility, lamp taps, fill and cluster, the placed
//! lights' footprints, and each cluster's flat sky and key
//! ([`level_packs::live_bounce`]). No ray is traced but the lamp taps' and
//! the key's sun visibility: the sky is folded from the links the
//! transport traced.
use std::collections::{BTreeMap, HashMap};

use level_packs::live_bounce::{
    self, ClusterLight, Knobs, LiveBounce, NO_CLUSTER, NO_GATHER, Page, Surfel, lamp, sky_word, tap, tap_weight,
};

use super::transport::{self, At, Transport, light_share, par_map, sender, sun_share};
use super::{Sources, V3, World, dot, length, sub};

/// Gutter texels a page's gathers reach past the texels with receivers, so
/// a filtered fetch at a chart's edge reads the edge's light, not the
/// baked value under it (`finish::GUTTER`'s two texels).
pub const GUTTER: u32 = 2;
/// The least agreement of a grid neighbour's shading normal with a
/// texel's for its links to join the texel's gather.
const MERGE_AGREE: f32 = 0.9;
/// The most surfels a gather keeps.
pub const MAX_GATHER: usize = 32;
/// Full passes of the CPU solve that gives the keys and the meter.
const KEY_PASSES: u32 = 24;

/// What the file is made from beside the transport.
pub struct Inputs<'a> {
    pub state_hash: content_hash::Sha256,
    /// The bundle's first sun: its direction towards the sun and `k`.
    pub to_sun: super::V3,
    pub k: super::V3,
    /// Each surfel's bounce colour (`solve::reflectance` at the fit's gain).
    pub rho: &'a [super::V3],
    /// Whether the first sun lights a cluster (its lighting sky is the
    /// sun's).
    pub lit: &'a dyn Fn(u32) -> bool,
    /// The receivers' grid of a page: the retail page's size at the level
    /// the receivers were taken at. `None`: the page is left out.
    pub grid: &'a dyn Fn(u32) -> Option<[u32; 2]>,
    /// Bright Dynamic's sources (dynamic-live-gi.md, "Bright Dynamic").
    /// `None`: no sky colour, lamp, glow or fill, and every key 1.
    pub dynamic: Option<Dynamic<'a>>,
}

/// Bright Dynamic's sources, all in page units ("Units" of gpu-lightmaps.md).
pub struct Dynamic<'a> {
    /// The level, for the lamp taps' and the key's shadow rays.
    pub world: &'a World<'a>,
    /// The clusters' skies and the placed lights.
    pub sources: &'a Sources,
    /// Each sky sender's fitted exitance times the recipe's sky gain:
    /// `skies * SKY_BINS` values (`cache::Baseline::sky` over 255).
    pub sky: &'a [V3],
    /// Each glow group's fitted scale on its emission (`Baseline::glows`
    /// over 255).
    pub glows: &'a [V3],
    /// Each placed light definition's strength (`PageLight::lights`).
    pub lamps: &'a [V3],
    /// Each receiver's fill times the recipe's (`Baseline::page_fill`).
    pub fill: &'a [V3],
    /// Each receiver's fitted light less the sun's direct term
    /// (`Baseline::receivers` over 255): what a cluster's key matches.
    pub target: &'a [V3],
}

/// Each sky's flat colour: its senders' values weighted by the cosine of
/// each sender above the horizon (z up), so an open floor under it gathers
/// it. Black for a sky with no stored senders.
pub fn flat_skies(sky_dirs: &[V3], sky: &[V3], skies: u32) -> Vec<V3> {
    let bins = sky_dirs.len();
    (0..skies as usize)
        .map(|k| {
            let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
            for (b, d) in sky_dirs.iter().enumerate() {
                let w = d[2].max(0.0);
                if let Some(v) = sky.get(k * bins + b) {
                    (0..3).for_each(|c| sum[c] += w * v[c]);
                    weight += w;
                }
            }
            if weight > 0.0 { sum.map(|x| x / weight) } else { [0.0; 3] }
        })
        .collect()
}

/// A point's sky visibility from links to the sky senders, summed over
/// one or more points ([`SkyFold::word`]).
#[derive(Clone, Debug, Default)]
struct SkyFold {
    open: f32,
    bent: V3,
    /// Weight by sky.
    skies: BTreeMap<u32, f32>,
}

impl SkyFold {
    /// Adds a link `l` of a transport of `n` surfels whose sky senders
    /// point along `sky_dirs`; a link to a surfel adds nothing.
    fn add(&mut self, l: u32, n: usize, sky_dirs: &[V3]) {
        let s = sender(l);
        if s < n || sky_dirs.is_empty() {
            return;
        }
        let w = transport::weight(l);
        let (sky, bin) = (((s - n) / sky_dirs.len()) as u32, (s - n) % sky_dirs.len());
        self.open += w;
        let d = sky_dirs[bin];
        (0..3).for_each(|c| self.bent[c] += w * d[c]);
        *self.skies.entry(sky).or_default() += w;
    }

    /// The word for the mean over `members` points: openness their mean
    /// share of rays that left, the bent direction the open rays' mean
    /// direction (its length their agreement).
    fn word(&self, members: f32) -> u32 {
        if self.open <= 0.0 {
            return sky_word([0.0; 3], 0.0);
        }
        sky_word(self.bent.map(|x| x / self.open), (self.open / members.max(1.0)).min(1.0))
    }
}

/// The file for `t`. Refused when the transport has more surfels than a
/// word names ([`live_bounce::MAX_SURFELS`]) or more placed lights
/// ([`live_bounce::MAX_LAMPS`]).
pub fn make(t: &Transport, inputs: &Inputs) -> Result<LiveBounce, String> {
    let n = t.surfels.len();
    if n > live_bounce::MAX_SURFELS {
        return Err(format!("{n} surfels, over the {} a live bounce file holds", live_bounce::MAX_SURFELS));
    }
    let dynamic = inputs.dynamic.as_ref();
    let lights = dynamic.map_or(0, |d| d.sources.lights.len());
    if lights > live_bounce::MAX_LAMPS {
        return Err(format!("{lights} placed lights, over the {} a live bounce file holds", live_bounce::MAX_LAMPS));
    }
    let glow_of = |s: &transport::Surfel| -> V3 {
        match (dynamic, s.glow) {
            (Some(d), Some(g)) => {
                let k = d.glows.get(g as usize).copied().unwrap_or([0.0; 3]);
                std::array::from_fn(|c| s.emission[c] * k[c])
            }
            _ => [0.0; 3],
        }
    };
    let surfels = t
        .surfels
        .iter()
        .enumerate()
        .zip(inputs.rho)
        .map(|((i, s), &rho)| {
            let mut fold = SkyFold::default();
            t.surfel_links.of(i).iter().for_each(|&l| fold.add(l, n, &t.sky_dirs));
            Surfel {
                position: s.position,
                normal: s.normal,
                rho,
                lit: (inputs.lit)(s.cluster),
                cluster: s.cluster,
                sky: fold.word(1.0),
                glow: glow_of(s),
            }
        })
        .collect();
    let mut offsets = Vec::with_capacity(n + 1);
    let mut links = Vec::new();
    offsets.push(0);
    for i in 0..n {
        for &l in t.surfel_links.of(i) {
            let s = sender(l);
            if s < n {
                let units = ((l >> 20) & 0xff) + 1;
                links.push(live_bounce::link(s as u32, units));
            }
        }
        offsets.push(links.len() as u32);
    }
    let made = gathers(t, inputs.grid);
    // Each placed light's strength, and each surfel's footprints.
    let lamps: Vec<V3> = dynamic.map_or(Vec::new(), |d| {
        d.sources.lights.iter().map(|l| d.lamps.get(l.definition as usize).copied().unwrap_or([0.0; 3])).collect()
    });
    let mut per_surfel: Vec<Vec<u32>> = vec![Vec::new(); n];
    if dynamic.is_some() {
        for f in &t.footprints {
            if (f.light as usize) < lamps.len() {
                for &(s, share) in &f.entries {
                    if let Some(row) = per_surfel.get_mut(s as usize)
                        && share > 0.0
                    {
                        row.push(lamp(f.light, share));
                    }
                }
            }
        }
    }
    let (lamp_rows, lamp_words) = rows(per_surfel);
    let owners = &made.owners;
    let taps = match dynamic {
        Some(d) => par_map(owners.len(), |g| lamp_taps(d, &lamps, &t.receivers[owners[g]])),
        None => vec![Vec::new(); owners.len()],
    };
    let (tap_rows, tap_words) = rows(taps);
    let texel_cluster: Vec<u32> = owners.iter().map(|&r| t.receivers[r].cluster).collect();
    let texel_fill: Vec<V3> = owners.iter().map(|&r| dynamic.and_then(|d| d.fill.get(r).copied()).unwrap_or([0.0; 3])).collect();
    // The clusters' flat skies; keys come after the file's solve.
    let count = t
        .surfels
        .iter()
        .map(|s| s.cluster)
        .chain(t.receivers.iter().map(|r| r.cluster))
        .filter(|&c| c != NO_CLUSTER)
        .map(|c| c as usize + 1)
        .max()
        .unwrap_or(0)
        .max(dynamic.map_or(0, |d| d.sources.cluster_sky.len()));
    let flat = dynamic.map_or(Vec::new(), |d| flat_skies(&t.sky_dirs, d.sky, t.skies));
    let clusters: Vec<ClusterLight> = (0..count)
        .map(|c| {
            let sky = dynamic
                .and_then(|d| d.sources.cluster_sky.get(c).copied().flatten())
                .and_then(|k| flat.get(k as usize).copied())
                .unwrap_or([0.0; 3]);
            ClusterLight { sky, key: 1.0 }
        })
        .collect();
    let lit_skies: Vec<V3> = flat.iter().copied().filter(|s| s.iter().any(|&c| c > 0.0)).collect();
    let tint = if lit_skies.is_empty() {
        [1.0; 3]
    } else {
        let mean: V3 = std::array::from_fn(|c| lit_skies.iter().map(|s| s[c]).sum::<f32>() / lit_skies.len() as f32);
        let top = mean[0].max(mean[1]).max(mean[2]);
        mean.map(|x| x / top)
    };
    let mut lb = LiveBounce {
        state_hash: inputs.state_hash,
        to_sun: inputs.to_sun,
        k: inputs.k,
        surfels,
        offsets,
        links,
        gathers: made.offsets,
        gather_words: made.words,
        pages: made.pages,
        lamps,
        lamp_rows,
        lamp_words,
        tap_rows,
        tap_words,
        texel_sky: made.sky,
        texel_cluster,
        texel_fill,
        clusters,
        tint,
        meter_ref: 0.0,
    };
    if let Some(d) = dynamic {
        key(&mut lb, d, owners);
    }
    Ok(lb)
}

/// The keys and the meter (dynamic-live-gi.md, "Staying bright"): the
/// file's live model solved on the CPU at the authored state (the baked
/// sun, every dial at its default, sun visibility by the bake's shadow
/// ray), then per cluster the log-mean luminance of each texel's fitted
/// light (`Dynamic::target`) over that of its live light, held in
/// `KEY_RANGE`; and the surfels' log-mean `D + I`, which auto exposure
/// holds the live meter to.
fn key(lb: &mut LiveBounce, d: &Dynamic, owners: &[usize]) {
    let to_sun = lb.to_sun;
    let visible: Vec<f32> = par_map(lb.surfels.len(), |i| {
        let s = &lb.surfels[i];
        if sun_share(d.world, to_sun, s.position, s.normal) > 0.0 { 1.0 } else { 0.0 }
    });
    let knobs = Knobs::default();
    let (radiance, e) = live_bounce::converge(lb, to_sun, &visible, &knobs, KEY_PASSES);
    lb.meter_ref = live_bounce::meter(&e);
    let mut sums: Vec<(f64, u32)> = vec![(0.0, 0); lb.clusters.len()];
    for (g, &r) in owners.iter().enumerate() {
        let c = lb.texel_cluster[g];
        let Some(target) = d.target.get(r) else { continue };
        let (want, got) = (live_bounce::luminance(*target), live_bounce::luminance(live_bounce::terms(lb, g as u32, &radiance, &knobs).sum()));
        if want <= live_bounce::METER_FLOOR || got <= live_bounce::METER_FLOOR {
            continue;
        }
        if let Some(s) = sums.get_mut(c as usize) {
            s.0 += f64::from(want.ln() - got.ln());
            s.1 += 1;
        }
    }
    let (lo, hi) = live_bounce::KEY_RANGE;
    for (cl, (sum, count)) in lb.clusters.iter_mut().zip(sums) {
        cl.key = if count == 0 { 1.0 } else { ((sum / f64::from(count)).exp() as f32).clamp(lo, hi) };
    }
}

/// A texel receiver's lamp taps: the placed lights with a strength whose
/// reach holds it and that light it (`transport::light_share`: facing,
/// falloff or the frustum's fade, a shadow ray), the [`live_bounce::MAX_TAPS`]
/// brightest kept, in light order.
fn lamp_taps(d: &Dynamic, lamps: &[V3], r: &transport::Receiver) -> Vec<u32> {
    let mut found: Vec<(u32, f32, f32)> = d
        .sources
        .lights
        .iter()
        .enumerate()
        .filter_map(|(j, l)| {
            let strength = super::luminance(lamps[j]);
            if strength <= 0.0 || length(sub(l.position, r.position)) > l.radius + crate::placed::REACH_PAD {
                return None;
            }
            let share = light_share(d.world, l, r.position, r.normal)?;
            (share > 0.0).then_some((j as u32, share, share * strength))
        })
        .collect();
    found.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    found.truncate(live_bounce::MAX_TAPS);
    found.sort_unstable_by_key(|f| f.0);
    found.into_iter().map(|(j, share, _)| lamp(j, share)).collect()
}

/// Rows of words as compressed rows: the offsets and the words.
fn rows(per: Vec<Vec<u32>>) -> (Vec<u32>, Vec<u32>) {
    let mut offsets = Vec::with_capacity(per.len() + 1);
    offsets.push(0u32);
    let mut words = Vec::new();
    for r in per {
        words.extend(r);
        offsets.push(words.len() as u32);
    }
    (offsets, words)
}

/// The texels' gathers.
struct Gathers {
    /// Compressed rows of [`tap`] words.
    offsets: Vec<u32>,
    words: Vec<u32>,
    /// Each gather's sky visibility ([`sky_word`]).
    sky: Vec<u32>,
    /// Each gather's own receiver.
    owners: Vec<usize>,
    pages: Vec<Page>,
}

/// Every texel receiver's gather ([`gather`]) in compressed rows, and each
/// page's texels naming them, spread [`GUTTER`] texels past the
/// receivers, over the rectangle that holds them.
fn gathers(t: &Transport, grid: &dyn Fn(u32) -> Option<[u32; 2]>) -> Gathers {
    let mut at: HashMap<(u32, u32, u32), usize> = HashMap::new();
    for (i, r) in t.receivers.iter().enumerate() {
        let At::Texel { page, x, y } = r.at else { continue };
        let Some([gw, gh]) = grid(page) else { continue };
        let (x, y) = (u32::from(x), u32::from(y));
        if x < gw && y < gh {
            at.insert((page, x, y), i);
        }
    }
    let mut keys: Vec<(u32, u32, u32)> = at.keys().copied().collect();
    keys.sort_unstable();
    let rows = par_map(keys.len(), |k| {
        let (page, x, y) = keys[k];
        gather(t, &at, page, x, y)
    });
    let mut offsets = Vec::with_capacity(keys.len() + 1);
    offsets.push(0u32);
    let mut words = Vec::new();
    let mut sky = Vec::with_capacity(keys.len());
    let mut owners = Vec::with_capacity(keys.len());
    let mut by_page: HashMap<u32, HashMap<(u32, u32), u32>> = HashMap::new();
    for (k, (row, word)) in rows.into_iter().enumerate() {
        let (page, x, y) = keys[k];
        words.extend(row);
        sky.push(word);
        owners.push(at[&keys[k]]);
        by_page.entry(page).or_default().insert((x, y), k as u32);
        offsets.push(words.len() as u32);
    }
    let mut numbers: Vec<u32> = by_page.keys().copied().collect();
    numbers.sort_unstable();
    let pages = numbers
        .into_iter()
        .filter_map(|page| {
            let g = grid(page)?;
            let held = spread(by_page.remove(&page)?, g);
            let x0 = held.keys().map(|k| k.0).min()?;
            let y0 = held.keys().map(|k| k.1).min()?;
            let x1 = held.keys().map(|k| k.0).max()? + 1;
            let y1 = held.keys().map(|k| k.1).max()? + 1;
            let (w, h) = (x1 - x0, y1 - y0);
            let mut texels = vec![NO_GATHER; (w * h) as usize];
            for ((x, y), v) in held {
                texels[((y - y0) * w + (x - x0)) as usize] = v;
            }
            Some(Page { page, grid: g, crop: [x0, y0, w, h], texels })
        })
        .collect();
    Gathers { offsets, words, sky, owners, pages }
}

/// The gather of the texel receiver at grid texel `(x, y)` of `page`
/// (live-bounce.md, "Gathers"): the receiver's links to surfels, traced
/// about its shading normal from the surface itself, with those of the
/// receivers beside it on the grid in the same chart whose shading normal
/// agrees with its own by [`MERGE_AGREE`]; each surfel's share is the mean
/// over them. The [`MAX_GATHER`] largest shares are kept, scaled to the
/// whole's sum, so the gather holds the share of the rays that met a
/// surfel. The same receivers' links to the sky fold into the texel's sky
/// visibility (dynamic-live-gi.md, "Sky light"), the second value.
fn gather(t: &Transport, at: &HashMap<(u32, u32, u32), usize>, page: u32, x: u32, y: u32) -> (Vec<u32>, u32) {
    let n = t.surfels.len();
    let own = at[&(page, x, y)];
    let r = &t.receivers[own];
    let mut members = 0u32;
    let mut share: BTreeMap<u32, f32> = BTreeMap::new();
    let mut fold = SkyFold::default();
    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
            if nx < 0 || ny < 0 {
                continue;
            }
            let Some(&j) = at.get(&(page, nx as u32, ny as u32)) else { continue };
            let o = &t.receivers[j];
            if j != own && (o.chart != r.chart || dot(o.normal, r.normal) < MERGE_AGREE) {
                continue;
            }
            members += 1;
            for &l in t.receiver_links.of(j) {
                let s = sender(l);
                if s < n {
                    *share.entry(s as u32).or_default() += transport::weight(l);
                } else {
                    fold.add(l, n, &t.sky_dirs);
                }
            }
        }
    }
    let members = members.max(1) as f32;
    let total: f32 = share.values().sum::<f32>() / members;
    let mut kept: Vec<(u32, f32)> = share.into_iter().map(|(s, w)| (s, w / members)).collect();
    kept.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    kept.truncate(MAX_GATHER);
    let kept_sum: f32 = kept.iter().map(|k| k.1).sum();
    let scale = if kept_sum > 0.0 { total / kept_sum } else { 0.0 };
    kept.sort_unstable_by_key(|k| k.0);
    let words = kept.into_iter().map(|(s, w)| tap(s, w * scale)).filter(|&w| tap_weight(w) > 0.0).collect();
    (words, fold.word(members))
}

/// `held` with each texel within [`GUTTER`] of one taking the nearest's
/// gather, ring by ring, the lowest `(y, x)` first among equals.
fn spread(mut held: HashMap<(u32, u32), u32>, grid: [u32; 2]) -> HashMap<(u32, u32), u32> {
    for _ in 0..GUTTER {
        let mut add: HashMap<(u32, u32), u32> = HashMap::new();
        let mut keys: Vec<(u32, u32)> = held.keys().copied().collect();
        keys.sort_unstable_by_key(|&(x, y)| (y, x));
        for (x, y) in keys {
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
                if nx < 0 || ny < 0 || nx >= i64::from(grid[0]) || ny >= i64::from(grid[1]) {
                    continue;
                }
                let at = (nx as u32, ny as u32);
                if !held.contains_key(&at) {
                    add.entry(at).or_insert(held[&(x, y)]);
                }
            }
        }
        held.extend(add);
    }
    held
}
