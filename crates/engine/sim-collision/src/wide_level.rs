//! A wide level's collision BSPs and the hits the queries find in them
//! (docs/engine/wide-geometry.md, "Ids at the guest boundary").
//!
//! The loader builds a [`WideLevel`] from each structure's `wgeo`
//! collision block ([`WideLevel::add_block`]) and [`install`]s it; the
//! collision entries find a wide BSP by the guest pointer of its empty
//! header ([`WideLevel::named`]).
//!
//! A hit on a wide BSP reaches the guest as a live hull's hit does: J's
//! result record holds its fraction, plane and material, and no leaf,
//! surface or plane word (`+0x4c`, `+0x50` none, `+0x54` 0, `+0x58` and
//! `+0x59` 0, `+0x5a` none, as `Record::write_extra` in
//! `sim_collision_bridge::queries::query` writes them). Its 32-bit ids
//! go in a [`WideHit`], keyed by the result record's guest address and
//! the tick, which the Rust readers that replace the lifted ones read:
//! [`plane_of`], [`surface_of`]. [`clear_hits`] drops a tick's hits once
//! the next begins.
use crate::bsp::{Bsp, Consts, decode_collision};
use crate::Hit;
use level_geo::ids::{LeafId, PlaneId, SurfaceId};
use level_geo::{GeoLimits, Narrow};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

/// The wide BSPs of the loaded level, each named by its id: its index in
/// install order (per structure, its structure BSP and then each instanced
/// geometry definition's, as the collision block holds them).
#[derive(Debug, Default)]
pub struct WideLevel {
    bsps: Vec<Arc<Bsp>>,
}

impl WideLevel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `bsp` and returns its id.
    pub fn add(&mut self, bsp: Bsp) -> Result<u32, Narrow> {
        let id = u32::try_from(self.bsps.len()).map_err(|_| Narrow {
            record: "level",
            field: "bsps",
            value: self.bsps.len() as u64,
        })?;
        self.bsps.push(Arc::new(bsp));
        Ok(id)
    }

    /// Adds each BSP of one structure's collision block, decoded under
    /// the level's `limits` ([`decode_collision`]) and built under the
    /// image's `consts` ([`Bsp::from_wide`]), and returns the id of the
    /// first. `names[i]` is the guest pointer of BSP `i`'s empty header:
    /// one per BSP, or none at all for a level the guest names nothing
    /// of. Nothing is added unless every BSP is.
    pub fn add_block(
        &mut self,
        block: &[u8],
        limits: &GeoLimits,
        consts: &Consts,
        names: &[u32],
    ) -> Result<u32, Narrow> {
        let wide = decode_collision(block, limits)?;
        if !names.is_empty() && names.len() != wide.len() {
            return Err(Narrow {
                record: "collision",
                field: "names",
                value: names.len() as u64,
            });
        }
        let built = wide
            .iter()
            .enumerate()
            .map(|(i, w)| Bsp::from_wide(w, consts, names.get(i).copied()))
            .collect::<Result<Vec<_>, _>>()?;
        let first = self.bsps.len();
        let total = first + built.len();
        if u32::try_from(total).is_err() {
            return Err(Narrow {
                record: "level",
                field: "bsps",
                value: total as u64,
            });
        }
        self.bsps.extend(built.into_iter().map(Arc::new));
        Ok(first as u32)
    }

    /// The BSP with id `id`.
    pub fn bsp(&self, id: u32) -> Option<&Arc<Bsp>> {
        self.bsps.get(id as usize)
    }

    /// The BSP the guest names by the pointer `addr` of its empty header,
    /// and its id. Address 0 names nothing.
    pub fn named(&self, addr: u32) -> Option<(u32, &Arc<Bsp>)> {
        if addr == 0 {
            return None;
        }
        let i = self.bsps.iter().position(|b| b.addr() == addr)?;
        Some((i as u32, &self.bsps[i]))
    }

    pub fn len(&self) -> usize {
        self.bsps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bsps.is_empty()
    }
}

static LEVEL: RwLock<Option<Arc<WideLevel>>> = RwLock::new(None);
static HITS: Mutex<WideHits> = Mutex::new(WideHits::new());

/// Installs the level's wide BSPs, replacing any before; an empty level
/// uninstalls. Every [`WideHit`] goes with the old level.
pub fn install(level: WideLevel) {
    let level = (!level.is_empty()).then(|| Arc::new(level));
    *LEVEL.write().unwrap_or_else(|e| e.into_inner()) = level;
    hits().clear_all();
}

/// The installed level, or none (a level with no `wgeo` collision block).
pub fn level() -> Option<Arc<WideLevel>> {
    LEVEL.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The hits of the installed level.
pub fn hits() -> MutexGuard<'static, WideHits> {
    HITS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The plane of the wide hit J wrote to the result record at `record` in
/// `tick`, from the installed level ([`WideHits::plane`]).
pub fn plane_of(record: u32, tick: u32) -> Option<WidePlane> {
    let level = level()?;
    hits().plane(&level, record, tick)
}

/// The BSP and surface of the wide hit J wrote to the result record at
/// `record` in `tick` ([`WideHits::surface`]).
pub fn surface_of(record: u32, tick: u32) -> Option<(u32, SurfaceId)> {
    hits().surface(record, tick)
}

/// Drops every wide hit written before `tick`.
pub fn clear_hits(tick: u32) {
    hits().clear(tick);
}

/// A hit on a wide BSP: the ids J's result record cannot hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WideHit {
    /// The guest address of the result record J wrote the hit to.
    pub record: u32,
    /// The tick J ran in.
    pub tick: u32,
    /// The BSP's id in the installed [`WideLevel`].
    pub bsp: u32,
    /// The leaf the surface was found in.
    pub leaf: LeafId,
    pub surface: SurfaceId,
    /// The surface's plane, and whether the surface lies on it flipped
    /// (the guest's bit 15).
    pub plane: PlaneId,
    pub flip: bool,
}

impl WideHit {
    /// The ids of `hit`, a hit on BSP `bsp`, written to `record` in `tick`.
    pub fn new(bsp: u32, hit: &Hit, record: u32, tick: u32) -> Self {
        Self {
            record,
            tick,
            bsp,
            leaf: LeafId::new(hit.leaf),
            surface: SurfaceId::new(hit.surface),
            plane: PlaneId::new(hit.surface_plane),
            flip: hit.flip,
        }
    }
}

/// A wide hit's plane as the BSP holds it (`nx, ny, nz, d` bits) and the
/// flip a reader applies, as the guest does with its plane word's bit 15.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidePlane {
    pub id: PlaneId,
    pub plane: [u32; 4],
    pub flip: bool,
}

/// Wide hits held at once. J writes one per query that ends on a wide
/// surface; a tick's queries reuse a few result records (most on the
/// stack), and a record's newer hit replaces its older one, so a tick
/// holds about as many as it has distinct result records. Past the bound
/// the oldest hit goes, and [`WideHits::dropped`] counts it: its reader
/// then finds no hit, a gap the reader logs.
pub const MAX_WIDE_HITS: usize = 256;

/// The wide hits by result record and tick, oldest first.
#[derive(Debug)]
pub struct WideHits {
    hits: VecDeque<WideHit>,
    dropped: u64,
}

impl Default for WideHits {
    fn default() -> Self {
        Self::new()
    }
}

impl WideHits {
    pub const fn new() -> Self {
        Self {
            hits: VecDeque::new(),
            dropped: 0,
        }
    }

    fn position(&self, record: u32, tick: u32) -> Option<usize> {
        self.hits
            .iter()
            .position(|h| h.record == record && h.tick == tick)
    }

    /// Keeps `hit`. A hit at the same record and tick goes: J wrote over it.
    pub fn insert(&mut self, hit: WideHit) {
        self.forget(hit.record, hit.tick);
        if self.hits.len() >= MAX_WIDE_HITS {
            self.hits.pop_front();
            self.dropped += 1;
        }
        self.hits.push_back(hit);
    }

    /// Forgets the hit at `record` in `tick`: J wrote a result there that
    /// is not a wide hit. Whether there was one.
    pub fn forget(&mut self, record: u32, tick: u32) -> bool {
        match self.position(record, tick) {
            Some(i) => {
                self.hits.remove(i);
                true
            }
            None => false,
        }
    }

    /// The guest copied the result record at `from` to `to` in `tick`: the
    /// copy names the same hit. Whether `from` held one.
    pub fn copy(&mut self, from: u32, to: u32, tick: u32) -> bool {
        let Some(hit) = self.get(from, tick).copied() else {
            self.forget(to, tick);
            return false;
        };
        self.insert(WideHit { record: to, ..hit });
        true
    }

    /// The wide hit J wrote to `record` in `tick`.
    pub fn get(&self, record: u32, tick: u32) -> Option<&WideHit> {
        self.position(record, tick).map(|i| &self.hits[i])
    }

    /// The BSP id and surface of the hit at `record` in `tick`.
    pub fn surface(&self, record: u32, tick: u32) -> Option<(u32, SurfaceId)> {
        self.get(record, tick).map(|h| (h.bsp, h.surface))
    }

    /// The plane of the hit at `record` in `tick`, read from `level`.
    pub fn plane(&self, level: &WideLevel, record: u32, tick: u32) -> Option<WidePlane> {
        let h = self.get(record, tick)?;
        let plane = *level.bsp(h.bsp)?.planes.get(h.plane.get() as usize)?;
        Some(WidePlane {
            id: h.plane,
            plane,
            flip: h.flip,
        })
    }

    /// Drops every hit written before `tick`.
    pub fn clear(&mut self, tick: u32) {
        self.hits.retain(|h| h.tick >= tick);
    }

    fn clear_all(&mut self) {
        self.hits.clear();
    }

    pub fn len(&self) -> usize {
        self.hits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }

    /// Hits dropped past [`MAX_WIDE_HITS`].
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

#[cfg(test)]
mod tests;
