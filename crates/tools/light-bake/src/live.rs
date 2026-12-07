//! The live sun's bounce file from a BSP's transport
//! (docs/engine/native-render/lighting/live-bounce.md, "The live sun's bounce"):
//! the transport's surfels with their bounce colour, their links to other
//! surfels (a sky sender carries no sun and is dropped), and each lightmap
//! texel's gather: its receiver's own links to the surfels
//! ([`level_packs::live_bounce`]).
use std::collections::{BTreeMap, HashMap};

use level_packs::live_bounce::{self, LiveBounce, NO_GATHER, Page, Surfel, tap, tap_weight};

use super::dot;
use super::transport::{self, At, Transport, par_map, sender};

/// Gutter texels a page's gathers reach past the texels with receivers, so
/// a filtered fetch at a chart's edge reads the edge's light, not the
/// baked value under it (`finish::GUTTER`'s two texels).
pub const GUTTER: u32 = 2;
/// The least agreement of a grid neighbour's shading normal with a
/// texel's for its links to join the texel's gather.
const MERGE_AGREE: f32 = 0.9;
/// The most surfels a gather keeps.
pub const MAX_GATHER: usize = 32;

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
    let (gathers, gather_words, pages) = gathers(t, inputs.grid);
    Ok(LiveBounce {
        state_hash: inputs.state_hash,
        to_sun: inputs.to_sun,
        k: inputs.k,
        surfels,
        offsets,
        links,
        gathers,
        gather_words,
        pages,
    })
}

/// Every texel receiver's gather ([`gather`]) in compressed rows, and each
/// page's texels naming them, spread [`GUTTER`] texels past the
/// receivers, over the rectangle that holds them.
fn gathers(t: &Transport, grid: &dyn Fn(u32) -> Option<[u32; 2]>) -> (Vec<u32>, Vec<u32>, Vec<Page>) {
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
    let mut by_page: HashMap<u32, HashMap<(u32, u32), u32>> = HashMap::new();
    for (k, row) in rows.into_iter().enumerate() {
        let (page, x, y) = keys[k];
        words.extend(row);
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
    (offsets, words, pages)
}

/// The gather of the texel receiver at grid texel `(x, y)` of `page`
/// (live-bounce.md, "Gathers"): the receiver's links to surfels, traced
/// about its shading normal from the surface itself, with those of the
/// receivers beside it on the grid in the same chart whose shading normal
/// agrees with its own by [`MERGE_AGREE`]; each surfel's share is the mean
/// over them. The [`MAX_GATHER`] largest shares are kept, scaled to the
/// whole's sum, so the gather holds the share of the rays that met a
/// surfel. A link to the sky carries no sun and is left out.
fn gather(t: &Transport, at: &HashMap<(u32, u32, u32), usize>, page: u32, x: u32, y: u32) -> Vec<u32> {
    let n = t.surfels.len();
    let own = at[&(page, x, y)];
    let r = &t.receivers[own];
    let mut members = 0u32;
    let mut share: BTreeMap<u32, f32> = BTreeMap::new();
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
    kept.into_iter().map(|(s, w)| tap(s, w * scale)).filter(|&w| tap_weight(w) > 0.0).collect()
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
