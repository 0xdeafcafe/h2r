//! The live sun's bounce file from a BSP's transport
//! (docs/engine/native-render/lighting/live-bounce.md, "The live sun's bounce"):
//! the transport's surfels with their bounce colour, their links to other
//! surfels (a sky sender carries no sun and is dropped), and each lightmap
//! texel's taps on the surfels around it ([`level_packs::live_bounce`]).
use std::collections::HashMap;

use level_packs::live_bounce::{self, LiveBounce, Page, Surfel, TAPS, tap};

use super::transport::{At, Cell, Transport, sender};
use super::{V3, dot, length, sub};

/// Gutter texels a page's taps reach past the texels with receivers, so a
/// filtered fetch at a chart's edge reads the edge's light, not the baked
/// value under it (`finish::GUTTER`'s two texels).
pub const GUTTER: u32 = 2;
/// A tap's reach, in surfel cells: a surfel farther from the texel than
/// this is not one of its taps.
const REACH: f32 = 1.5;
/// The least agreement of a tap's normal with the texel's.
const FACING: f32 = 0.5;

/// What the file is made from beside the transport.
pub struct Inputs<'a> {
    pub state_hash: content_hash::Sha256,
    /// The bundle's first sun: its direction towards the sun and `k`.
    pub to_sun: V3,
    pub k: V3,
    /// Each surfel's bounce colour (`solve::reflectance` at the fit's gain).
    pub rho: &'a [V3],
    /// Whether the first sun lights a cluster (its lighting sky is the
    /// sun's).
    pub lit: &'a dyn Fn(u32) -> bool,
    /// The receivers' grid of a page: the retail page's size at the level
    /// the receivers were taken at. `None`: the page is left out.
    pub grid: &'a dyn Fn(u32) -> Option<[u32; 2]>,
}

/// The file for `t`. Refused when the transport has more surfels than a
/// word names ([`live_bounce::MAX_SURFELS`]).
pub fn make(t: &Transport, inputs: &Inputs) -> Result<LiveBounce, String> {
    let n = t.surfels.len();
    if n > live_bounce::MAX_SURFELS {
        return Err(format!("{n} surfels, over the {} a live bounce file holds", live_bounce::MAX_SURFELS));
    }
    let surfels = t
        .surfels
        .iter()
        .zip(inputs.rho)
        .map(|(s, &rho)| Surfel { position: s.position, normal: s.normal, rho, lit: (inputs.lit)(s.cluster) })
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
    Ok(LiveBounce {
        state_hash: inputs.state_hash,
        to_sun: inputs.to_sun,
        k: inputs.k,
        surfels,
        offsets,
        links,
        pages: pages(t, inputs.grid),
    })
}

/// Each page's taps: every texel receiver's ([`taps`]), spread
/// [`GUTTER`] texels past them, over the rectangle that holds them.
fn pages(t: &Transport, grid: &dyn Fn(u32) -> Option<[u32; 2]>) -> Vec<Page> {
    let index = t.cell_index();
    let mut by_page: HashMap<u32, HashMap<(u32, u32), [u32; TAPS]>> = HashMap::new();
    for r in &t.receivers {
        let At::Texel { page, x, y } = r.at else { continue };
        let Some([gw, gh]) = grid(page) else { continue };
        if u32::from(x) >= gw || u32::from(y) >= gh {
            continue;
        }
        let found = taps(t, &index, r.cluster, r.geometric, r.normal, r.position);
        if live_bounce::tap_weight(found[0]) > 0.0 {
            by_page.entry(page).or_default().insert((u32::from(x), u32::from(y)), found);
        }
    }
    let mut keys: Vec<u32> = by_page.keys().copied().collect();
    keys.sort_unstable();
    keys.into_iter()
        .filter_map(|page| {
            let g = grid(page)?;
            let held = spread(by_page.remove(&page)?, g);
            let x0 = held.keys().map(|k| k.0).min()?;
            let y0 = held.keys().map(|k| k.1).min()?;
            let x1 = held.keys().map(|k| k.0).max()? + 1;
            let y1 = held.keys().map(|k| k.1).max()? + 1;
            let (w, h) = (x1 - x0, y1 - y0);
            let mut taps = vec![[0u32; TAPS]; (w * h) as usize];
            for ((x, y), v) in held {
                taps[((y - y0) * w + (x - x0)) as usize] = v;
            }
            Some(Page { page, grid: g, crop: [x0, y0, w, h], taps })
        })
        .collect()
}

/// `held` with each texel within [`GUTTER`] of one taking the nearest's
/// taps, ring by ring, the lowest `(y, x)` first among equals.
fn spread(mut held: HashMap<(u32, u32), [u32; TAPS]>, grid: [u32; 2]) -> HashMap<(u32, u32), [u32; TAPS]> {
    for _ in 0..GUTTER {
        let mut add: HashMap<(u32, u32), [u32; TAPS]> = HashMap::new();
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

/// The surfels a texel's light is read from: those in its cluster, of
/// any facing cell, within [`REACH`] cells, whose normal agrees with the
/// texel's shading normal by more than [`FACING`]. Each weighs
/// `(1 - d / reach) · ramp`, the ramp going from 0 at [`FACING`] to 1 at
/// a normal the texel's own; the [`TAPS`] heaviest are kept, each less the
/// weight of the heaviest left out, and they sum to 1. Every weight is
/// continuous in the texel's position and shading normal, both continuous
/// across a triangle's edge, so the bounce is too: no triangle's face
/// normal picks its taps (live-bounce.md, "Taps"). The texel's own surfel
/// stands alone where no other is near.
fn taps(t: &Transport, index: &HashMap<Cell, u32>, cluster: u32, geometric: V3, normal: V3, p: V3) -> [u32; TAPS] {
    let home = Cell::of(cluster, geometric, p, t.cell);
    let reach = REACH * t.cell;
    let mut near: Vec<(f32, u32)> = Vec::new();
    for facing in 0..6u8 {
        for dx in -2..=2 {
            for dy in -2..=2 {
                for dz in -2..=2 {
                    let at = [home.at[0] + dx, home.at[1] + dy, home.at[2] + dz];
                    let Some(&i) = index.get(&Cell { cluster, facing, at }) else { continue };
                    let s = &t.surfels[i as usize];
                    let w = tap_share(length(sub(s.position, p)) / reach, dot(s.normal, normal));
                    if w > 0.0 {
                        near.push((w, i));
                    }
                }
            }
        }
    }
    near.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let left_out = near.get(TAPS).map_or(0.0, |n| n.0);
    near.truncate(TAPS);
    let mut weights: Vec<f32> = near.iter().map(|&(w, _)| w - left_out).collect();
    if weights.iter().sum::<f32>() <= 1e-6 {
        weights = near.iter().map(|&(w, _)| w).collect();
    }
    if near.is_empty() {
        if let Some(i) = t.surfel_at(index, cluster, geometric, p) {
            near.push((1.0, i));
            weights.push(1.0);
        }
    }
    let total: f32 = weights.iter().sum();
    let mut out = [0u32; TAPS];
    for (k, (&(_, i), w)) in near.iter().zip(weights).enumerate() {
        out[k] = tap(i, w / total);
    }
    out
}

/// A surfel's share of a texel's light before the taps are normalised:
/// `d` its distance over the reach, `agree` its normal's dot with the
/// texel's. Zero at the reach and at [`FACING`], so a surfel comes in and
/// goes out of the taps without a step.
fn tap_share(d: f32, agree: f32) -> f32 {
    let ramp = ((agree - FACING) / (1.0 - FACING)).clamp(0.0, 1.0);
    (1.0 - d).max(0.0) * ramp
}
