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
    self, ClusterLight, Knobs, LiveBounce, NO_CLUSTER, NO_GATHER, Page, Surfel, WaterPatch, lamp, sky_word, tap, tap_weight,
};

use super::transport::{self, At, Transport, light_share, par_map, sender, sun_share};
use super::{Sources, V3, World, add, cross, dot, length, scale, sub};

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
/// The longest edge of a piece of water surface (world units, about 4.6
/// m); the pieces of a cell and facing form a patch.
const WATER_PIECE: f32 = 1.5;
/// The farthest a receiver sees a water patch (world units, about 90 m).
const WATER_RANGE: f32 = 30.0;
/// The least form factor a water tap keeps.
const WATER_MIN_SHARE: f32 = 5.0e-4;
/// The most form factors visibility is traced for, a receiver's best.
const WATER_TRACED: usize = 12;
/// A receiver's ray leaves its surface this far (`transport::LIFT`).
const WATER_LIFT: f32 = 1.0e-3;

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
    /// The bundle page's own texels where the receivers' grid is coarser
    /// than it ([`Fine`]): each page's texels then name the gather of
    /// their own chart nearest them on the bundle page's grid. `None`, or
    /// `None` for a page: the page's texels are the receivers' grid.
    pub fine: Option<&'a dyn Fn(u32) -> Option<Fine>>,
    /// Bright Dynamic's sources (dynamic-live-gi.md, "Bright Dynamic").
    /// `None`: no sky colour, lamp, glow or fill, and every key 1.
    pub dynamic: Option<Dynamic<'a>>,
}

/// A bundle page's level 0 as [`Inputs::fine`] gives it: its size and
/// each texel's chart (`receivers::Texel::chart`, row-major), `receivers::NONE`
/// for a texel no triangle covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Fine {
    pub size: [u32; 2],
    pub charts: Vec<u32>,
}

impl Fine {
    /// The page's level 0 from the receivers' mesh (`receivers::raster`).
    pub fn of(mesh: &crate::receivers::Mesh, page: u32, size: [u32; 2]) -> Self {
        let r = crate::receivers::raster(mesh, page, size);
        Self {
            size,
            charts: r.texels.iter().map(|t| if t.covered() { t.chart } else { crate::receivers::NONE }).collect(),
        }
    }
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
    let made = gathers(t, inputs.grid, inputs.fine);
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
    // The smooth shading normal the bake's tangent frame is about, which
    // the arm lights the live sun's facing on (live-sun-facing.md).
    let texel_normal: Vec<u32> = owners.iter().map(|&r| live_bounce::normal_word(t.receivers[r].normal)).collect();
    // Water: the patches, and each surfel's and each gather's taps to them.
    let (water, water_rows, water_words, water_dirs) = match dynamic {
        Some(d) if !d.world.water.is_empty() => water_senders(t, d.world, inputs.lit, owners),
        _ => (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
    };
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
        texel_normal,
        clusters,
        water,
        water_rows,
        water_words,
        water_dirs,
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
    // The keys match the fitted light, which has no water.
    let knobs = Knobs { water: 0.0, ..Knobs::default() };
    // Hue first: the key is one number and cannot carry a cluster's colour.
    let targets: Vec<Option<V3>> = owners.iter().map(|&r| d.target.get(r).copied()).collect();
    live_bounce::fit_hue(lb, to_sun, &visible, &knobs, &targets);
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

/// A piece of water surface, area and all.
struct Piece {
    p: [V3; 3],
    cluster: u32,
}

/// `tri` cut at the midpoint of its longest edge until none is over
/// `edge`, into `out`.
fn split(tri: [V3; 3], edge: f32, cluster: u32, out: &mut Vec<Piece>) {
    let lens = [length(sub(tri[1], tri[0])), length(sub(tri[2], tri[1])), length(sub(tri[0], tri[2]))];
    let (k, &longest) = lens.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).expect("three edges");
    if longest <= edge || out.len() > live_bounce::MAX_WATER * 16 {
        out.push(Piece { p: tri, cluster });
        return;
    }
    let (a, b, c) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
    let m = scale(add(a, b), 0.5);
    split([a, m, c], edge, cluster, out);
    split([m, b, c], edge, cluster, out);
}

/// A water patch with the area it stands for.
struct Patch {
    patch: WaterPatch,
    area: f32,
}

/// The water patches of `world`: its surface cut into pieces of at most
/// [`WATER_PIECE`], the pieces of one cell (by position and by which way
/// they face) joined into a patch at their area-weighted mean, facing up.
/// At most [`live_bounce::MAX_WATER`], the largest kept.
fn water_patches(world: &World, lit: &dyn Fn(u32) -> bool) -> Vec<Patch> {
    let mut pieces = Vec::new();
    for t in &world.water {
        split(t.p, WATER_PIECE, t.cluster, &mut pieces);
    }
    // Cell -> (area, area * position, area * normal, cluster).
    let mut cells: BTreeMap<[i32; 4], (f32, V3, V3, u32)> = BTreeMap::new();
    for piece in &pieces {
        let c = cross(sub(piece.p[1], piece.p[0]), sub(piece.p[2], piece.p[0]));
        let area = 0.5 * length(c);
        if !(area > 1.0e-6) {
            continue;
        }
        let Some(mut n) = super::unit(c) else { continue };
        if n[2] < 0.0 {
            n = scale(n, -1.0);
        }
        let mid = scale(add(add(piece.p[0], piece.p[1]), piece.p[2]), 1.0 / 3.0);
        let key = [
            (mid[0] / WATER_PIECE).floor() as i32,
            (mid[1] / WATER_PIECE).floor() as i32,
            (mid[2] / WATER_PIECE).floor() as i32,
            // Level water and a bank's tilted water stay apart.
            (n[2] * 8.0).round() as i32,
        ];
        let e = cells.entry(key).or_insert((0.0, [0.0; 3], [0.0; 3], piece.cluster));
        e.0 += area;
        e.1 = add(e.1, scale(mid, area));
        e.2 = add(e.2, scale(n, area));
    }
    let mut patches: Vec<Patch> = cells
        .into_values()
        .filter_map(|(area, p, n, cluster)| {
            let normal = super::unit(n)?;
            Some(Patch { patch: WaterPatch { position: scale(p, 1.0 / area), normal, lit: lit(cluster), cluster }, area })
        })
        .collect();
    if patches.len() > live_bounce::MAX_WATER {
        patches.sort_by(|a, b| b.area.total_cmp(&a.area));
        patches.truncate(live_bounce::MAX_WATER);
    }
    patches
}

/// A receiver's water taps (live-bounce.md, "Water"): the patches it faces
/// and that face it within [`WATER_RANGE`], by form factor
/// (`cos at the receiver * cos at the patch * area / (pi * d^2)`), the
/// [`WATER_TRACED`] largest traced for a clear line (water is no part of
/// the world's rays), the [`live_bounce::MAX_WATER_TAPS`] largest of those
/// kept in patch order. Each tap is a [`lamp`] word of the patch and its
/// form factor and a [`sky_word`] of the direction from the patch to the
/// receiver.
fn water_taps(
    world: &World,
    patches: &[Patch],
    near: &HashMap<[i32; 3], Vec<u32>>,
    position: V3,
    normal: V3,
) -> Vec<(u32, u32)> {
    let o = add(position, scale(normal, WATER_LIFT));
    let cell = [
        (o[0] / WATER_RANGE).floor() as i32,
        (o[1] / WATER_RANGE).floor() as i32,
        (o[2] / WATER_RANGE).floor() as i32,
    ];
    let mut found: Vec<(u32, f32, V3, f32)> = Vec::new();
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let Some(list) = near.get(&[cell[0] + dx, cell[1] + dy, cell[2] + dz]) else { continue };
                for &j in list {
                    let w = &patches[j as usize];
                    let d = sub(w.patch.position, o);
                    let distance = length(d);
                    if !(distance > 1.0e-3 && distance < WATER_RANGE) {
                        continue;
                    }
                    let l = scale(d, 1.0 / distance);
                    let (at_receiver, at_patch) = (dot(normal, l), -dot(w.patch.normal, l));
                    if at_receiver <= 0.0 || at_patch <= 0.0 {
                        continue;
                    }
                    let share = (at_receiver * at_patch * w.area / (std::f32::consts::PI * distance * distance)).min(0.5);
                    if share >= WATER_MIN_SHARE {
                        found.push((j, share, l, distance));
                    }
                }
            }
        }
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    found.truncate(WATER_TRACED);
    let mut seen: Vec<(u32, f32, V3)> = found
        .into_iter()
        .filter(|&(_, _, l, distance)| !world.blocked(o, l, distance * 0.99))
        .map(|(j, share, l, _)| (j, share, l))
        .collect();
    seen.truncate(live_bounce::MAX_WATER_TAPS);
    seen.sort_unstable_by_key(|f| f.0);
    seen.into_iter().map(|(j, share, l)| (lamp(j, share), sky_word(scale(l, -1.0), 1.0))).collect()
}

/// The water of `world`: its patches, and compressed rows of taps over the
/// surfels, then over the gathers' owners ([`water_taps`]); the rows, the
/// words and the directions beside them.
fn water_senders(
    t: &Transport,
    world: &World,
    lit: &dyn Fn(u32) -> bool,
    owners: &[usize],
) -> (Vec<WaterPatch>, Vec<u32>, Vec<u32>, Vec<u32>) {
    let patches = water_patches(world, lit);
    if patches.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    }
    let mut near: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (j, w) in patches.iter().enumerate() {
        let p = w.patch.position;
        near.entry([
            (p[0] / WATER_RANGE).floor() as i32,
            (p[1] / WATER_RANGE).floor() as i32,
            (p[2] / WATER_RANGE).floor() as i32,
        ])
        .or_default()
        .push(j as u32);
    }
    let n = t.surfels.len();
    let taps = par_map(n + owners.len(), |i| {
        if i < n {
            let s = &t.surfels[i];
            water_taps(world, &patches, &near, s.position, s.normal)
        } else {
            let r = &t.receivers[owners[i - n]];
            water_taps(world, &patches, &near, r.position, r.normal)
        }
    });
    let (rows_a, words) = rows(taps.iter().map(|r| r.iter().map(|x| x.0).collect()).collect());
    let (_, dirs) = rows(taps.iter().map(|r| r.iter().map(|x| x.1).collect()).collect());
    (patches.into_iter().map(|p| p.patch).collect(), rows_a, words, dirs)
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
/// receivers, over the rectangle that holds them. A page whose receivers'
/// grid is coarser than the bundle's page and that `fine` describes is
/// laid on the bundle page's grid ([`refine`]).
fn gathers(t: &Transport, grid: &dyn Fn(u32) -> Option<[u32; 2]>, fine: Option<&dyn Fn(u32) -> Option<Fine>>) -> Gathers {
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
            let coarse = grid(page)?;
            let mut held = spread(by_page.remove(&page)?, coarse, GUTTER);
            let mut g = coarse;
            if let Some(f) = fine.and_then(|f| f(page)).filter(|f| f.size != coarse && f.charts.len() == (f.size[0] * f.size[1]) as usize) {
                let chart = |k: u32| t.receivers[owners[k as usize]].chart;
                held = refine(&held, coarse, &f, &chart);
                g = f.size;
            }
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
/// over them. The [`MAX_GATHER`] largest shares are kept, each dropped
/// one added to the kept surfel nearest it ([`nearest`]), so the gather
/// holds the share of the rays that met a surfel, from about where they met
/// it. The same receivers' links to the sky fold into the texel's sky
/// visibility (dynamic-live-gi.md, "Sky light"), the second value.
///
/// The shares are summed in the thread's own work space ([`GatherWork`]),
/// a slot a surfel: a gather allocates its words alone.
fn gather(t: &Transport, at: &HashMap<(u32, u32, u32), usize>, page: u32, x: u32, y: u32) -> (Vec<u32>, u32) {
    let n = t.surfels.len();
    let own = at[&(page, x, y)];
    let r = &t.receivers[own];
    GATHER.with_borrow_mut(|work| {
        if work.share.len() < n {
            work.share.resize(n, 0.0);
            work.touched_by.resize(n, 0);
        }
        work.number = work.number.wrapping_add(1);
        if work.number == 0 {
            work.touched_by.fill(0);
            work.number = 1;
        }
        work.surfels.clear();
        let mut members = 0u32;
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
                        if work.touched_by[s] != work.number {
                            work.touched_by[s] = work.number;
                            work.surfels.push(s as u32);
                            work.share[s] = 0.0;
                        }
                        work.share[s] += transport::weight(l);
                    } else {
                        fold.add(l, n, &t.sky_dirs);
                    }
                }
            }
        }
        work.surfels.sort_unstable();
        let members = members.max(1) as f32;
        let total: f32 = work.surfels.iter().map(|&s| work.share[s as usize]).sum::<f32>() / members;
        work.kept.clear();
        work.kept.extend(work.surfels.iter().map(|&s| (s, work.share[s as usize] / members)));
        work.kept.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let cut = work.kept.len().min(MAX_GATHER);
        work.dropped.clear();
        work.dropped.extend_from_slice(&work.kept[cut..]);
        work.kept.truncate(cut);
        for (k, &(s, _)) in work.kept.iter().enumerate() {
            for a in 0..3 {
                work.axes[a][k] = t.surfels[s as usize].position[a];
            }
        }
        // The slots past the kept lie at infinity: their squares drop out.
        for a in 0..3 {
            work.axes[a][work.kept.len()..].fill(f32::INFINITY);
        }
        // Each dropped share goes to the kept surfel nearest it, so the
        // light still comes from where it was met. Scaled over all the
        // kept, it went to the near, strong surfels: a far wall's many
        // small shares fell to the walls beside the texel.
        for i in 0..work.dropped.len() {
            let (s, w) = work.dropped[i];
            let near = nearest(&work.axes, &work.kept, &mut work.squared, t.surfels[s as usize].position);
            work.kept[near].1 += w;
        }
        let kept_sum: f32 = work.kept.iter().map(|k| k.1).sum::<f32>();
        let scale = if kept_sum > 0.0 { total / kept_sum } else { 0.0 };
        work.kept.sort_unstable_by_key(|k| k.0);
        work.words.clear();
        work.words.extend(work.kept.iter().map(|&(s, w)| tap(s, w * scale)).filter(|&w| tap_weight(w) > 0.0));
        (work.words.clone(), fold.word(members))
    })
}

/// The relative gap between two squared distances past which the greater
/// one has the greater [`length`]: the square root halves the gap (to
/// `2^-21` here), far over a root's `2^-24` of rounding.
const NEAR_SURE: f32 = 1.0 / (1 << 20) as f32;

/// Of the kept surfels, the one nearest the surfel at `p`: the one least
/// far by [`length`], and of two at one length the lower surfel. `length`
/// is the square root of `dot`, and two squared distances [`NEAR_SURE`]
/// apart have roots in their order, so the squares pick the least and the
/// roots are taken for it and for those that could round to its root.
fn nearest(axes: &[[f32; MAX_GATHER]; 3], kept: &[(u32, f32)], squared: &mut [f32; MAX_GATHER], p: V3) -> usize {
    let [xs, ys, zs] = axes;
    for i in 0..MAX_GATHER {
        let (dx, dy, dz) = (xs[i] - p[0], ys[i] - p[1], zs[i] - p[2]);
        squared[i] = dx * dx + dy * dy + dz * dz;
    }
    let mut least = 0;
    for i in 1..MAX_GATHER {
        if squared[i] < squared[least] {
            least = i;
        }
    }
    let limit = squared[least] * (1.0 + NEAR_SURE);
    let (mut best, mut best_d) = (least, squared[least].sqrt());
    for i in 0..MAX_GATHER {
        if i == least || squared[i] > limit {
            continue;
        }
        let d = squared[i].sqrt();
        if d < best_d || (d == best_d && kept[i].0 < kept[best].0) {
            best = i;
            best_d = d;
        }
    }
    best
}

/// [`gather`]'s work space, each thread's own ([`GATHER`]).
#[derive(Default)]
struct GatherWork {
    /// The share of each surfel that has one in the gather being made.
    share: Vec<f32>,
    /// The number of the gather that last gave each surfel its share.
    touched_by: Vec<u32>,
    /// The gather being made's number.
    number: u32,
    /// The surfels with a share, in surfel order once sorted.
    surfels: Vec<u32>,
    /// The shares kept ([`MAX_GATHER`] at the most), largest first.
    kept: Vec<(u32, f32)>,
    /// The shares not kept, largest first.
    dropped: Vec<(u32, f32)>,
    /// The kept surfels' positions, an axis at a time.
    axes: [[f32; MAX_GATHER]; 3],
    /// Each kept slot's squared distance from the dropped surfel being placed.
    squared: [f32; MAX_GATHER],
    words: Vec<u32>,
}

thread_local! {
    static GATHER: std::cell::RefCell<GatherWork> = std::cell::RefCell::new(GatherWork::default());
}

/// `held` laid on the bundle page's own grid (`fine`), from a coarser
/// receivers' grid `coarse` (a BSP over the transport's receiver cap takes
/// its receivers at page level 1). Each covered texel of the page takes
/// the gather of its own chart whose grid texel's centre is nearest its
/// own, of the 4 by 4 grid texels about it; one with none, and the gutter,
/// take the nearest's on the page's grid ([`spread`]).
///
/// The receive pass blends a texel's grid texels bilinearly without
/// knowing their charts (`Page::grid_taps`): on a coarse grid a texel at a
/// chart's edge read the gathers of whatever chart lay beside it in the
/// atlas, which is no neighbour in the world, and drew a line of other
/// light along every chart edge (lab audit 02, 07, 11: Coagulation's
/// terrain, whose charts end at its triangles' edges). On the page's own
/// grid each texel reads its own gather alone.
fn refine(held: &HashMap<(u32, u32), u32>, coarse: [u32; 2], fine: &Fine, chart: &dyn Fn(u32) -> u32) -> HashMap<(u32, u32), u32> {
    let [w, h] = fine.size;
    let at = |v: u32, n: u32, gn: u32| (v as f32 + 0.5) * gn as f32 / n.max(1) as f32 - 0.5;
    let mut out: HashMap<(u32, u32), u32> = HashMap::new();
    for y in 0..h {
        for x in 0..w {
            let c = fine.charts[(y * w + x) as usize];
            if c == crate::receivers::NONE {
                continue;
            }
            let (fx, fy) = (at(x, w, coarse[0]), at(y, h, coarse[1]));
            let (x0, y0) = (fx.floor() as i64, fy.floor() as i64);
            let mut best: Option<(f32, u32)> = None;
            for gy in y0 - 1..=y0 + 2 {
                for gx in x0 - 1..=x0 + 2 {
                    if gx < 0 || gy < 0 {
                        continue;
                    }
                    let Some(&g) = held.get(&(gx as u32, gy as u32)) else { continue };
                    if chart(g) != c {
                        continue;
                    }
                    let d = (gx as f32 - fx).powi(2) + (gy as f32 - fy).powi(2);
                    if best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, g));
                    }
                }
            }
            if let Some((_, g)) = best {
                out.insert((x, y), g);
            }
        }
    }
    let scale = w.div_ceil(coarse[0].max(1)).max(h.div_ceil(coarse[1].max(1))).max(1);
    spread(out, fine.size, GUTTER * scale)
}

/// `held` with each texel within `rings` of one taking the nearest's
/// gather, ring by ring, the lowest `(y, x)` first among equals.
fn spread(mut held: HashMap<(u32, u32), u32>, grid: [u32; 2], rings: u32) -> HashMap<(u32, u32), u32> {
    for _ in 0..rings {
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

#[cfg(test)]
mod refine_tests {
    use super::*;

    /// Two charts side by side in the atlas, unrelated in the world: chart
    /// 7 at page texels 0..4 and chart 9 at 4..8 of an 8 by 2 page whose
    /// receivers are its level 1 (4 by 1). Every texel names a gather of
    /// its own chart, so the receive pass, which reads a texel's own
    /// grid texel alone on the page's grid, never draws chart 9's light on
    /// chart 7 (the lines along Coagulation's chart edges, lab audit 11).
    #[test]
    fn a_coarse_grid_laid_on_the_page_keeps_each_texel_in_its_chart() {
        let coarse = [4u32, 1u32];
        // Gathers 0, 1 of chart 7 at grid x 0, 1; 2, 3 of chart 9 at 2, 3.
        let held: HashMap<(u32, u32), u32> = (0..4).map(|x| ((x, 0), x)).collect();
        let chart = |g: u32| if g < 2 { 7 } else { 9 };
        let fine = Fine {
            size: [8, 2],
            charts: (0..16).map(|i| if i % 8 < 4 { 7 } else { 9 }).collect(),
        };
        let out = refine(&held, coarse, &fine, &chart);
        for y in 0..2 {
            for x in 0..8 {
                let g = out[&(x, y)];
                assert_eq!(chart(g), fine.charts[(y * 8 + x) as usize], "({x}, {y}) took gather {g}");
            }
        }
        // Texel 3 (chart 7, beside chart 9 in the atlas): grid x 1, not 2.
        assert_eq!(out[&(3, 0)], 1);
        assert_eq!(out[&(4, 0)], 2);
        // On the page's own grid a texel's taps are its own grid texel.
        let texels = (0..16).map(|i| out[&(i % 8, i / 8)]).collect();
        let page = Page { page: 0, grid: fine.size, crop: [0, 0, 8, 2], texels };
        assert_eq!(page.grid_taps(3, 0, fine.size), Some(vec![(1, 1.0)]));
        // On the coarse grid the same texel read chart 9's gather too.
        let old = Page { page: 0, grid: coarse, crop: [0, 0, 4, 1], texels: vec![0, 1, 2, 3] };
        let taps = old.grid_taps(3, 0, fine.size).unwrap();
        assert!(taps.iter().any(|&(g, w)| chart(g) == 9 && w > 0.0), "{taps:?}");
    }

    /// A covered texel with no gather of its chart near it, and the gutter
    /// about the page's charts, take the nearest texel's.
    #[test]
    fn the_page_grid_fills_its_gaps_and_gutter() {
        let held: HashMap<(u32, u32), u32> = [((0, 0), 0u32)].into_iter().collect();
        let fine = Fine {
            size: [6, 2],
            charts: vec![1, 1, 2, crate::receivers::NONE, crate::receivers::NONE, crate::receivers::NONE, 1, 1, 2, 9, 9, 9],
        };
        let out = refine(&held, [3, 1], &fine, &|_| 1);
        // Chart 2 has no gather: it takes its neighbour's; the gutter too.
        assert_eq!(out.get(&(2, 0)), Some(&0));
        assert_eq!(out.get(&(3, 0)), Some(&0));
        assert!((0..6).all(|x| out.contains_key(&(x, 1))));
    }
}

#[cfg(test)]
mod water_tests {
    use super::*;
    use crate::{Material, Solid, Tri};

    fn tri(p: [V3; 3]) -> Tri {
        Tri { p, uv: [[0.0; 2]; 3], material: 0, cluster: 0 }
    }

    /// A level of one wall far from a 6 by 6 sheet of water at z = 0.
    fn lake() -> World<'static> {
        let wall = tri([[20.0, -1.0, 0.0], [20.0, 1.0, 0.0], [20.0, 0.0, 1.0]]);
        let mut world = World::new(vec![wall], vec![Material { albedo: [0.5; 3], emission: [0.0; 3], glow: None }], &Solid);
        world.water = vec![
            tri([[0.0, 0.0, 0.0], [6.0, 0.0, 0.0], [6.0, 6.0, 0.0]]),
            tri([[0.0, 0.0, 0.0], [6.0, 6.0, 0.0], [0.0, 6.0, 0.0]]),
        ];
        world
    }

    fn index(patches: &[Patch]) -> HashMap<[i32; 3], Vec<u32>> {
        let mut near: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (j, w) in patches.iter().enumerate() {
            let p = w.patch.position;
            near.entry([(p[0] / WATER_RANGE).floor() as i32, (p[1] / WATER_RANGE).floor() as i32, (p[2] / WATER_RANGE).floor() as i32])
                .or_default()
                .push(j as u32);
        }
        near
    }

    #[test]
    fn a_sheet_of_water_becomes_patches_of_its_whole_area_facing_up() {
        let world = lake();
        let patches = water_patches(&world, &|_| true);
        let area: f32 = patches.iter().map(|p| p.area).sum();
        assert!((area - 36.0).abs() < 1e-2, "the patches hold {area}");
        assert!(patches.len() >= 16, "cut to cells: {}", patches.len());
        assert!(patches.iter().all(|p| p.patch.normal[2] > 0.99 && p.patch.lit));
        let mut pieces = Vec::new();
        split(world.water[0].p, WATER_PIECE, 0, &mut pieces);
        assert!(pieces.iter().all(|p| (0..3).all(|k| length(sub(p.p[(k + 1) % 3], p.p[k])) <= WATER_PIECE * 1.5)));
    }

    #[test]
    fn what_faces_the_water_gets_taps_and_what_looks_away_or_lies_under_it_gets_none() {
        let world = lake();
        let patches = water_patches(&world, &|_| true);
        let near = index(&patches);
        // An underside over the water, facing it.
        let under = water_taps(&world, &patches, &near, [3.0, 3.0, 2.0], [0.0, 0.0, -1.0]);
        assert!(!under.is_empty() && under.len() <= live_bounce::MAX_WATER_TAPS);
        for &(w, d) in &under {
            assert!(live_bounce::lamp_of(w) < patches.len() && live_bounce::lamp_share(w) > 0.0);
            assert!(live_bounce::bent(d)[2] > 0.0, "the direction runs from the water up to the receiver");
        }
        let words: Vec<u32> = under.iter().map(|x| x.0).collect();
        assert!(words.windows(2).all(|w| live_bounce::lamp_of(w[0]) < live_bounce::lamp_of(w[1])), "in patch order");
        // The top of a roof over it faces away.
        assert!(water_taps(&world, &patches, &near, [3.0, 3.0, 2.0], [0.0, 0.0, 1.0]).is_empty());
        // The bed under it is lit through the water by the sun, not by its reflection.
        assert!(water_taps(&world, &patches, &near, [3.0, 3.0, -1.0], [0.0, 0.0, 1.0]).is_empty());
        // Out of range.
        assert!(water_taps(&world, &patches, &near, [3.0, 3.0, 2.0 + 2.0 * WATER_RANGE], [0.0, 0.0, -1.0]).is_empty());
    }

    #[test]
    fn a_wall_between_a_receiver_and_the_water_takes_the_taps() {
        let mut world = lake();
        // A roof over the whole sheet at z = 1.
        let big = 100.0;
        world.tris = vec![tri([[-big, -big, 1.0], [big, -big, 1.0], [0.0, big, 1.0]])];
        world.bvh = crate::bvh::Bvh::new(&world.tris);
        let patches = water_patches(&world, &|_| true);
        let near = index(&patches);
        assert!(water_taps(&world, &patches, &near, [3.0, 3.0, 2.0], [0.0, 0.0, -1.0]).is_empty(), "the roof is in the way");
        assert!(!water_taps(&world, &patches, &near, [3.0, 3.0, 0.5], [0.0, 0.0, -1.0]).is_empty(), "under the roof it sees the water");
    }
}

#[cfg(test)]
mod gather_tests {
    use super::*;
    use crate::transport::{Cell, Links, Receiver, Surfel};

    /// [`gather`] as it first stood, the shares in a `BTreeMap` and each
    /// dropped share's nearest kept surfel found over the roots of every
    /// distance: [`gather`] gives what it gives, word for word.
    fn gather_tree(t: &Transport, at: &HashMap<(u32, u32, u32), usize>, page: u32, x: u32, y: u32) -> (Vec<u32>, u32) {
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
        let dropped = kept.split_off(kept.len().min(MAX_GATHER));
        for (s, w) in dropped {
            let p = t.surfels[s as usize].position;
            let near = kept
                .iter_mut()
                .min_by(|a, b| {
                    let d = |k: u32| length(sub(t.surfels[k as usize].position, p));
                    d(a.0).total_cmp(&d(b.0)).then(a.0.cmp(&b.0))
                })
                .expect("a gather keeps a surfel when it drops one");
            near.1 += w;
        }
        let kept_sum: f32 = kept.iter().map(|k| k.1).sum();
        let scale = if kept_sum > 0.0 { total / kept_sum } else { 0.0 };
        kept.sort_unstable_by_key(|k| k.0);
        let words = kept.into_iter().map(|(s, w)| tap(s, w * scale)).filter(|&w| tap_weight(w) > 0.0).collect();
        (words, fold.word(members))
    }

    /// A fixed run of numbers, the same at every call.
    struct Chance(u64);

    impl Chance {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 11
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    /// A transport of `n` surfels on a lattice of quarter units (every
    /// ninth a copy of another's place, so distances tie) and texel
    /// receivers on a grid of each of two pages, in blocks of charts whose
    /// normals agree or do not, with links whose weights come from a few
    /// steps (so shares tie) and one in five to the sky; the corner of
    /// each page has none, so its gathers meet no surfel.
    fn scatter(n: usize, seed: u64) -> (Transport, HashMap<(u32, u32, u32), usize>) {
        let mut chance = Chance(seed);
        let cell = Cell { cluster: 0, facing: 2, at: [0; 3] };
        let mut surfels: Vec<Surfel> = (0..n)
            .map(|_| Surfel {
                position: [-32.0 + 0.25 * chance.below(256) as f32, -32.0 + 0.25 * chance.below(256) as f32, 0.25 * chance.below(64) as f32],
                normal: [0.0, 0.0, 1.0],
                area: 1.0,
                albedo: [0.5; 3],
                emission: [0.0; 3],
                glow: None,
                cluster: 0,
                cell,
            })
            .collect();
        for s in (9..n).step_by(9) {
            surfels[s].position = surfels[s / 3].position;
        }
        let steps = [1u32, 2, 3, 8, 64, 255, 256];
        let (side, block) = (14u32, 5u32);
        let mut receivers = Vec::new();
        let mut rows: Vec<Vec<u32>> = Vec::new();
        let mut at = HashMap::new();
        for page in [7u32, 9u32] {
            for y in 0..side {
                for x in 0..side {
                    let tilt = [0.0, 0.2, 0.7][chance.below(3) as usize];
                    let l = length([tilt, 0.0, 1.0]);
                    let i = receivers.len();
                    let in_grid = (x * 7 + y * 3 + page) % 11 != 0;
                    receivers.push(Receiver {
                        position: [x as f32, y as f32, 0.0],
                        normal: [tilt / l, 0.0, 1.0 / l],
                        geometric: [0.0, 0.0, 1.0],
                        cluster: 0,
                        chart: (x / block) * 4 + y / block + page,
                        at: if in_grid { At::Texel { page, x: x as u16, y: y as u16 } } else { At::Vertex { run: page, index: i as u32 } },
                    });
                    if in_grid {
                        at.insert((page, x, y), i);
                    }
                    let links = if x < 3 && y < 3 { 0 } else { 1 + chance.below(90) };
                    rows.push(
                        (0..links)
                            .map(|_| {
                                let sky = chance.below(5) == 0;
                                let s = if sky { n + chance.below(transport::SKY_BINS as u64) as usize } else { chance.below(n as u64) as usize };
                                transport::pack(s as u32, steps[chance.below(steps.len() as u64) as usize], chance.below(16) as u8)
                            })
                            .collect(),
                    );
                }
            }
        }
        let mut offsets = Vec::with_capacity(rows.len() + 1);
        offsets.push(0u32);
        let mut packed = Vec::new();
        for row in &rows {
            packed.extend_from_slice(row);
            offsets.push(packed.len() as u32);
        }
        let t = Transport {
            surfels,
            surfel_links: Links::default(),
            receivers,
            receiver_links: Links { offsets, packed },
            probes: Vec::new(),
            probe_links: Links::default(),
            probe_dirs: Vec::new(),
            skies: 1,
            sky_dirs: transport::fibonacci(transport::SKY_BINS),
            footprints: Vec::new(),
            back_rays: 0,
            back_by_origin: [0; 3],
            lost_rays: 0,
            cell: 1.0,
        };
        (t, at)
    }

    /// The shares a gather sums are found by surfel and its dropped shares'
    /// nearest kept surfels by squared distance, where it first summed them
    /// in a tree and took every root: on ties of share, of order and of
    /// distance the one is the other.
    #[test]
    fn a_gather_is_what_summing_the_shares_in_a_tree_gives_word_for_word() {
        let (t, at) = scatter(220, 0x5eed);
        let mut keys: Vec<(u32, u32, u32)> = at.keys().copied().collect();
        keys.sort_unstable();
        let (mut full, mut bare, mut tied) = (0usize, 0usize, 0usize);
        for &(page, x, y) in &keys {
            let mine = gather(&t, &at, page, x, y);
            let tree = gather_tree(&t, &at, page, x, y);
            assert_eq!(mine, tree, "page {page}, texel {x}, {y}");
            full += usize::from(mine.0.len() == MAX_GATHER);
            bare += usize::from(mine.0.is_empty());
            tied += usize::from(mine.0.len() > 0 && mine.0.len() < MAX_GATHER);
        }
        // The run covers a gather at the cap (shares dropped and placed),
        // one with no surfel, and those between.
        assert!(full > 100 && bare > 0 && tied > 0, "{full} at the cap, {bare} bare, {tied} between");
    }

    /// The same gathered over threads, each with a work space of its own.
    #[test]
    fn gathers_made_side_by_side_are_each_the_tree_s() {
        let (t, at) = scatter(120, 0x5eed + 1);
        let mut keys: Vec<(u32, u32, u32)> = at.keys().copied().collect();
        keys.sort_unstable();
        let mine = par_map(keys.len(), |k| {
            let (page, x, y) = keys[k];
            gather(&t, &at, page, x, y)
        });
        for (&(page, x, y), mine) in keys.iter().zip(mine) {
            assert_eq!(mine, gather_tree(&t, &at, page, x, y), "page {page}, texel {x}, {y}");
        }
    }
}
