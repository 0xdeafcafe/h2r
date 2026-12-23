//! The CPU solve (live-gi.md, "The solve, once per scene"), the reference
//! the GPU passes of slice G2 must equal: relight, bounce to convergence,
//! receive, probes. Linear in every source, so the bake solves each source
//! group once at unit strength and scales it by the authored colour.
//!
//! Units: a surfel's radiance out is `albedo * (direct + indirect) +
//! emission`, with indirect the link-weighted sum of its senders'
//! radiance out (cosine-weighted rays carry the 1/pi). A receiver's value
//! is its direct light plus the same gather.
use super::transport::{Transport, sender, weight};
use super::transport::{light_share, oct_decode, par_map, sun_share};
use super::{Group, Sources, V3, World, add, mul, scale};

/// Convergence: the largest change in a pass under this share of the
/// largest radiance, or this many passes.
const TOLERANCE: f32 = 1e-5;
const MAX_PASSES: usize = 200;
/// Surfels a worker reduces at a time in [`converge`]'s convergence test.
const REDUCE_CHUNK: usize = 8192;
/// The bounce colour's ceiling, so a fitted gain cannot make it diverge.
pub const MAX_REFLECTANCE: f32 = 0.95;

/// What one source group lights at unit strength, before any bounce.
#[derive(Clone, Debug, Default)]
pub struct Direct {
    /// Direct light arriving at each surfel (white).
    pub surfel: Vec<f32>,
    /// Emission of each surfel.
    pub emission: Vec<V3>,
    /// Radiance of each sky sender.
    pub sky: Vec<f32>,
    /// Direct light at each receiver (white). The sun's is what the
    /// shader adds at run time; a placed light's is what retail draws.
    pub receiver: Vec<f32>,
}

impl Direct {
    pub fn of(world: &World, t: &Transport, sources: &Sources, group: Group) -> Self {
        let mut d = Direct {
            surfel: vec![0.0; t.surfels.len()],
            emission: vec![[0.0; 3]; t.surfels.len()],
            sky: vec![0.0; t.skies as usize * super::transport::SKY_BINS],
            receiver: vec![0.0; t.receivers.len()],
        };
        let sky_of = |cluster: u32| sources.cluster_sky.get(cluster as usize).copied().flatten();
        match group {
            Group::Sun(k) => {
                let sun = sources.suns[k as usize];
                d.surfel = par_map(t.surfels.len(), |i| {
                    let s = &t.surfels[i];
                    if sky_of(s.cluster) == Some(sun.sky) {
                        sun_share(world, sun.direction, s.position, s.normal)
                    } else {
                        0.0
                    }
                });
                d.receiver = par_map(t.receivers.len(), |i| {
                    let r = &t.receivers[i];
                    if sky_of(r.cluster) == Some(sun.sky) {
                        sun_share(world, sun.direction, r.position, r.normal)
                    } else {
                        0.0
                    }
                });
            }
            Group::Sky(k) => {
                let n = super::transport::SKY_BINS;
                d.sky[k as usize * n..(k as usize + 1) * n].fill(1.0);
            }
            Group::Glow(g) => {
                for (e, s) in d.emission.iter_mut().zip(&t.surfels) {
                    if s.glow == Some(g) {
                        *e = s.emission;
                    }
                }
            }
            Group::Light(def) => {
                for f in &t.footprints {
                    if sources.lights[f.light as usize].definition == def {
                        for &(s, share) in &f.entries {
                            d.surfel[s as usize] += share;
                        }
                    }
                }
                let lights: Vec<_> = sources
                    .lights
                    .iter()
                    .filter(|l| l.definition == def)
                    .collect();
                d.receiver = par_map(t.receivers.len(), |i| {
                    let r = &t.receivers[i];
                    lights
                        .iter()
                        .filter_map(|l| {
                            light_share(world, l, r.position, r.normal)
                        })
                        .sum()
                });
            }
        }
        d
    }
}

/// A group's converged result at unit strength.
#[derive(Clone, Debug, Default)]
pub struct Solved {
    /// Radiance out of each surfel.
    pub surfel: Vec<V3>,
    /// Each receiver's direct light and its gathered light.
    pub direct: Vec<V3>,
    pub gathered: Vec<V3>,
    pub probes: Vec<[V3; 9]>,
    pub passes: usize,
}

impl Solved {
    pub fn receiver(&self, i: usize) -> V3 {
        add(self.direct[i], self.gathered[i])
    }
}

/// Each surfel's bounce colour under the albedo gain `gain`.
pub fn reflectance(t: &Transport, gain: f32) -> Vec<V3> {
    t.surfels
        .iter()
        .map(|s| s.albedo.map(|a| (a * gain).clamp(0.0, MAX_REFLECTANCE)))
        .collect()
}

/// Converges the bounce for one set of direct light and emission, then
/// receives it and projects the probes.
pub fn solve(
    t: &Transport,
    rho: &[V3],
    direct: &[V3],
    emission: &[V3],
    sky: &[f32],
    receiver_direct: &[V3],
) -> Solved {
    let (surfel, passes) = converge(t, rho, direct, emission, sky);
    let radiance = |i: usize| -> V3 {
        if i < surfel.len() {
            surfel[i]
        } else {
            [sky[i - surfel.len()]; 3]
        }
    };
    let gathered = par_map(t.receivers.len(), |r| gather(t.receiver_links.of(r), &radiance));
    let probes = par_map(t.probes.len(), |p| {
        let start = t.probe_links.offsets[p] as usize;
        let mut sh = [[0.0f32; 3]; 9];
        for (k, &l) in t.probe_links.of(p).iter().enumerate() {
            let dir = oct_decode(t.probe_dirs[start + k]);
            let y = sh9(dir);
            let c = scale(radiance(sender(l)), weight(l) * 4.0 * std::f32::consts::PI);
            for j in 0..9 {
                sh[j] = add(sh[j], scale(c, y[j]));
            }
        }
        sh
    });
    Solved {
        surfel,
        direct: receiver_direct.to_vec(),
        gathered,
        probes,
        passes,
    }
}

/// One source group at unit strength.
pub fn group(t: &Transport, rho: &[V3], d: &Direct) -> Solved {
    let white = |v: &Vec<f32>| v.iter().map(|&x| [x; 3]).collect::<Vec<V3>>();
    solve(
        t,
        rho,
        &white(&d.surfel),
        &d.emission,
        &d.sky,
        &white(&d.receiver),
    )
}

fn gather(links: &[u32], radiance: &impl Fn(usize) -> V3) -> V3 {
    links.iter().fold([0.0; 3], |acc, &l| {
        add(acc, scale(radiance(sender(l)), weight(l)))
    })
}

/// Jacobi passes of `R = rho * (direct + I) + emission`, `I` gathered
/// through the surfel links from the last pass. Pass one is the direct
/// light alone; each further pass adds one bounce.
fn converge(
    t: &Transport,
    rho: &[V3],
    direct: &[V3],
    emission: &[V3],
    sky: &[f32],
) -> (Vec<V3>, usize) {
    let n = t.surfels.len();
    let mut r: Vec<V3> = (0..n)
        .map(|i| add(mul(rho[i], direct[i]), emission[i]))
        .collect();
    for pass in 1..=MAX_PASSES {
        let radiance = |i: usize| -> V3 { if i < n { r[i] } else { [sky[i - n]; 3] } };
        let next: Vec<V3> = par_map(n, |i| {
            add(
                mul(
                    rho[i],
                    add(direct[i], gather(t.surfel_links.of(i), &radiance)),
                ),
                emission[i],
            )
        });
        // The largest radiance and change, by chunks in parallel: a max is
        // the same in any order.
        let (top, change) = par_map(n.div_ceil(REDUCE_CHUNK), |k| {
            let range = k * REDUCE_CHUNK..((k + 1) * REDUCE_CHUNK).min(n);
            let mut top = 0.0f32;
            let mut change = 0.0f32;
            for (a, b) in next[range.clone()].iter().zip(&r[range]) {
                for c in 0..3 {
                    top = top.max(a[c]);
                    change = change.max((a[c] - b[c]).abs());
                }
            }
            (top, change)
        })
        .into_iter()
        .fold((0.0f32, 0.0f32), |(t, c), (a, b)| (t.max(a), c.max(b)));
        r = next;
        if change <= TOLERANCE * top.max(f32::MIN_POSITIVE) {
            return (r, pass);
        }
    }
    (r, MAX_PASSES)
}

/// The nine real SH basis functions at `d`.
pub fn sh9(d: V3) -> [f32; 9] {
    let [x, y, z] = d;
    [
        0.282_095,
        0.488_603 * y,
        0.488_603 * z,
        0.488_603 * x,
        1.092_548 * x * y,
        1.092_548 * y * z,
        0.315_392 * (3.0 * z * z - 1.0),
        1.092_548 * x * z,
        0.546_274 * (x * x - y * y),
    ]
}
