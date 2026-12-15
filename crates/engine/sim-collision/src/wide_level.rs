//! A wide level's collision BSPs and the hits the queries find in them
//! (docs/engine/wide-geometry.md, "Ids at the guest boundary").
//!
//! The loader builds a [`WideLevel`] from each structure's `wgeo`
//! collision block ([`WideLevel::add_block`]) and [`install`]s it; the
//! collision entries find a wide BSP by the guest pointer of its empty
//! header ([`named`], which `CollisionWorld::bsp` asks before it reads a
//! guest header).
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
//!
//! A hit the guest copies into a record that outlives the tick (an item's
//! rest record, written by `0x10b850` and read by `0x10cf80`) is a held
//! hit ([`WideHits::hold`]), keyed by the record's owner alone (the
//! item's datum handle: the object pool's compaction moves a body, so an
//! address does not name a rest record for its life): it does not expire
//! with its tick, the record's next copy replaces it, a copy of a result
//! with no wide hit drops it, and so does the owner's deletion
//! ([`release_held`]).
//!
//! A level given its structure's `wgeo` lit block ([`WideLevel::set_lit`])
//! answers the leaf runs of lightmap triangles under a wide hit
//! ([`lit`]), which the lightmap sample's structure hit reads
//! (`engine::sim_lightmap::object::ray`).
//!
//! A level installed with its structure's collidables
//! ([`WideLevel::set_physics`], a [`StructureGeo`]) answers Havok's type 7
//! keys through [`structure_geo`] (docs/engine/wide-geometry.md, "Physics
//! keys").
use crate::bsp::{Bsp, Consts, WideEdge, WideVertex, decode_collision};
use crate::Hit;
use level_geo::ids::{LeafId, PlaneId, SurfaceId};
pub use level_geo::lit::Lit;
use level_geo::{GeoLimits, Narrow};
pub use level_geo::physics::{self, Collidable, Pane, StructureGeo};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

/// The wide BSPs of the loaded level, each named by its id: its index in
/// install order (per structure, its structure BSP and then each instanced
/// geometry definition's, as the collision block holds them).
#[derive(Debug, Default)]
pub struct WideLevel {
    bsps: Vec<Arc<Bsp>>,
    /// Each BSP's edges and vertices, by id: [`Bsp::from_wide`] keeps only
    /// the rings, and the volume search lists edge and vertex ids
    /// ([`Bsp::volume_search`]).
    edges: Vec<Arc<WideEdges>>,
    /// The id of each BSP the guest names, by the pointer of its empty
    /// header.
    names: HashMap<u32, u32>,
    /// The structure's collidables and their polygons, which answer its
    /// type 7 physics keys ([`physics`]); none for a level built without
    /// them, whose physics keys are not answered.
    physics: Option<Arc<StructureGeo>>,
    /// The structure BSP's id and the pathfinding ref of each of its
    /// surfaces (the `wgeo` path refs block, `level_geo::paths`); none for
    /// a level given no block, whose structure hits find no sector.
    path_refs: Option<(u32, Arc<[u32]>)>,
    /// The structure BSP's id and each of the structure's BSPs' leaf
    /// runs of lightmap triangles (the `wgeo` lit block, `level_geo::lit`),
    /// owner `i` the BSP with id `first + i`; none for a level given no
    /// block, whose structure hits find no lightmap triangle.
    lit: Option<(u32, Arc<Lit>)>,
}

/// A wide BSP's edges and vertices as the collision block holds them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WideEdges {
    pub edges: Vec<WideEdge>,
    pub vertices: Vec<WideVertex>,
}

impl WideLevel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `bsp`, with no edges or vertices, and returns its id.
    pub fn add(&mut self, bsp: Bsp) -> Result<u32, Narrow> {
        self.add_with(bsp, WideEdges::default())
    }

    /// Adds `bsp` with its `edges` and returns its id.
    pub fn add_with(&mut self, bsp: Bsp, edges: WideEdges) -> Result<u32, Narrow> {
        let id = u32::try_from(self.bsps.len()).map_err(|_| Narrow {
            record: "level",
            field: "bsps",
            value: self.bsps.len() as u64,
        })?;
        self.name(id, &bsp);
        self.bsps.push(Arc::new(bsp));
        self.edges.push(Arc::new(edges));
        Ok(id)
    }

    /// Names BSP `id` by a second guest pointer `addr` as well (the
    /// engine's copies of a structure BSP's name,
    /// docs/engine/wide-geometry.md, "Loading and naming"). False when
    /// there is no such BSP, `addr` is 0, or it already names one.
    pub fn alias(&mut self, addr: u32, id: u32) -> bool {
        if addr == 0 || id as usize >= self.bsps.len() || self.names.contains_key(&addr) {
            return false;
        }
        self.names.insert(addr, id);
        true
    }

    /// Indexes `bsp`'s name under `id`; the first BSP given a name keeps it.
    fn name(&mut self, id: u32, bsp: &Bsp) {
        if bsp.addr() != 0 {
            self.names.entry(bsp.addr()).or_insert(id);
        }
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
        for (i, (b, w)) in built.into_iter().zip(wide).enumerate() {
            self.name((first + i) as u32, &b);
            self.bsps.push(Arc::new(b));
            self.edges.push(Arc::new(WideEdges {
                edges: w.edges,
                vertices: w.vertices,
            }));
        }
        Ok(first as u32)
    }

    /// The BSP with id `id`.
    pub fn bsp(&self, id: u32) -> Option<&Arc<Bsp>> {
        self.bsps.get(id as usize)
    }

    /// The edges and vertices of BSP `id`.
    pub fn edges(&self, id: u32) -> Option<&Arc<WideEdges>> {
        self.edges.get(id as usize)
    }

    /// The BSP the guest names by the pointer `addr` of its empty header,
    /// and its id. Address 0 names nothing.
    pub fn named(&self, addr: u32) -> Option<(u32, &Arc<Bsp>)> {
        let &id = self.names.get(&addr)?;
        Some((id, &self.bsps[id as usize]))
    }

    /// Sets the structure's collidables ([`StructureGeo`]), which answer
    /// its type 7 physics keys once the level is installed.
    pub fn set_physics(&mut self, geo: StructureGeo) {
        self.physics = Some(Arc::new(geo));
    }

    /// The structure's collidables, if the level was given them.
    pub fn physics(&self) -> Option<&Arc<StructureGeo>> {
        self.physics.as_ref()
    }

    /// Sets the pathfinding ref of each surface of BSP `bsp`, the
    /// structure's (the `wgeo` path refs block). Refused by name when the
    /// level has no such BSP (`geo: path refs: bsp <id>`) or the refs are
    /// not one per surface (`geo: path refs: surfaces <n>`); nothing is set.
    pub fn set_path_refs(&mut self, bsp: u32, refs: Vec<u32>) -> Result<(), Narrow> {
        let refuse = |field, value: usize| Narrow {
            record: "path refs",
            field,
            value: value as u64,
        };
        let b = self.bsp(bsp).ok_or_else(|| refuse("bsp", bsp as usize))?;
        if refs.len() != b.surfaces.len() {
            return Err(refuse("surfaces", refs.len()));
        }
        self.path_refs = Some((bsp, refs.into()));
        Ok(())
    }

    /// The pathfinding ref of surface `surface` of BSP `bsp`: a sector, a
    /// node of the pathfinding block's 2D BSP (bit 31), or none (`-1`).
    /// `None` when no block holds it: the level has none, or `bsp` is not
    /// the structure's.
    pub fn path_ref(&self, bsp: u32, surface: u32) -> Option<u32> {
        let (id, refs) = self.path_refs.as_ref()?;
        if *id != bsp {
            return None;
        }
        refs.get(surface as usize).copied()
    }

    /// Sets the structure's leaf runs of lightmap triangles, owner `i` the
    /// BSP with id `first + i`. Refused by name when the level has no BSP
    /// `first` (`geo: lit: bsp <id>`) or not one for every owner
    /// (`geo: lit: owners <n>`); nothing is set.
    pub fn set_lit(&mut self, first: u32, lit: Lit) -> Result<(), Narrow> {
        let refuse = |field, value: usize| Narrow {
            record: "lit",
            field,
            value: value as u64,
        };
        if self.bsp(first).is_none() {
            return Err(refuse("bsp", first as usize));
        }
        if first as usize + lit.owners.len() > self.bsps.len() {
            return Err(refuse("owners", lit.owners.len()));
        }
        self.lit = Some((first, Arc::new(lit)));
        Ok(())
    }

    /// The leaf runs and the id of the BSP that is owner 0, if the level
    /// was given them.
    pub fn lit(&self) -> Option<(u32, &Arc<Lit>)> {
        self.lit.as_ref().map(|(first, lit)| (*first, lit))
    }

    pub fn len(&self) -> usize {
        self.bsps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bsps.is_empty()
    }
}

static LEVEL: RwLock<Option<Arc<WideLevel>>> = RwLock::new(None);
/// Whether a level is installed: the one load every collision query's BSP
/// lookup makes on a map with no `wgeo` collision block.
static INSTALLED: AtomicBool = AtomicBool::new(false);
static HITS: Mutex<WideHits> = Mutex::new(WideHits::new());

/// Installs the level's wide BSPs, replacing any before; an empty level
/// uninstalls. Every [`WideHit`], held or not, goes with the old level.
pub fn install(level: WideLevel) {
    let level = (!level.is_empty()).then(|| Arc::new(level));
    let mut slot = LEVEL.write().unwrap_or_else(|e| e.into_inner());
    INSTALLED.store(level.is_some(), Ordering::Release);
    *slot = level;
    drop(slot);
    hits().clear_all();
}

/// The installed level, or none (a level with no `wgeo` collision block).
pub fn level() -> Option<Arc<WideLevel>> {
    if !installed() {
        return None;
    }
    LEVEL.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether a wide level is installed.
pub fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

/// The installed level's leaf runs of lightmap triangles and the id of
/// its owner 0 ([`WideLevel::lit`]). None with no level installed, or one
/// installed without them.
pub fn lit() -> Option<(u32, Arc<Lit>)> {
    let level = level()?;
    level.lit().map(|(first, lit)| (first, Arc::clone(lit)))
}

/// The installed level's collidables ([`WideLevel::physics`]): on a
/// wide map the physics entries answer every level key from them. None
/// with no level installed, or one installed without them.
pub fn structure_geo() -> Option<Arc<StructureGeo>> {
    level()?.physics().cloned()
}

/// The guest's mask word of a pane (docs/engine/wide-geometry.md, "Glass"),
/// as the pane test `0x00184000` finds it: from `[0x4ed280]`, for
/// structure `[0x4686c4]` (`i16`), `+1 + 32 * structure` for the
/// structure's own panes and `+0x201 + 0x400 * structure + instance` for
/// an instance's, then the word `4 * (index >> 5)` past that. A set bit is
/// a whole pane.
pub const PANE_BITS: u32 = 0x004e_d280;

/// Where the pane states a key filter reads come from.
pub trait Panes {
    /// Whether `pane` is whole, or the address of a mask word that does
    /// not read.
    fn whole(&self, pane: Pane) -> Result<bool, u32>;
}

/// Every pane whole: a level read with no guest behind it (the writer of
/// the program, tests).
pub struct Whole;

impl Panes for Whole {
    fn whole(&self, _: Pane) -> Result<bool, u32> {
        Ok(true)
    }
}

/// The guest's mask, read through `G` as `0x00184000` reads it
/// ([`PANE_BITS`]).
pub struct GuestPanes<'a, G: ?Sized>(pub &'a G);

impl<G: crate::GuestRead + ?Sized> Panes for GuestPanes<'_, G> {
    fn whole(&self, pane: Pane) -> Result<bool, u32> {
        let g = self.0;
        let structure = g.u16(crate::layout::BSP_INDEX).map_err(|f| f.addr)? as i16 as i32 as u32;
        let table = g.u32(PANE_BITS).map_err(|f| f.addr)?;
        let base = if pane.instance == u32::MAX {
            (structure << 5).wrapping_add(table).wrapping_add(1)
        } else {
            (structure << 10).wrapping_add(table).wrapping_add(pane.instance).wrapping_add(0x201)
        };
        let index = u32::from(pane.breakable);
        let at = base.wrapping_add(4 * (index >> 5));
        let word = g.u32(at).map_err(|f| f.addr)?;
        Ok(word & (1 << (index & 31)) != 0)
    }
}

/// What a level key is on a wide map: the one answer Havok's level key
/// pass, its ray callbacks and the native level agents all keep or drop a
/// key by (docs/engine/wide-geometry.md, "Physics keys").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAnswer {
    /// Type 7, naming a collidable with a polygon (a whole pane, or no
    /// pane).
    Polygon,
    /// Type 7, naming a pane whose bit in the guest's mask is clear: dropped
    /// as retail's filter `0x001ef3e0` drops a broken pane's type 1 or 5
    /// key.
    Broken,
    /// Type 7, naming a pane whose mask word at this address does not read.
    MaskUnread(u32),
    /// Type 6, a live face still published.
    Live,
    /// Type 6, a live face gone or edited.
    Stale,
    /// Type 7, naming no collidable with a polygon: the program and the
    /// collidables disagree.
    Unknown,
    /// Any other type, which names guest geometry a wide map does not
    /// have.
    Foreign(u32),
}

impl KeyAnswer {
    /// What `key` is on a wide map whose collidables are `geo`, its panes'
    /// states read from `panes`.
    pub fn of(geo: &StructureGeo, key: u32, panes: &dyn Panes) -> Self {
        match physics::key_type(key) {
            physics::KEY_TYPE if geo.polygon(key).is_some() => {
                let pane = physics::unpack(key).and_then(|i| geo.pane(i));
                match pane.map(|p| panes.whole(p)) {
                    None | Some(Ok(true)) => Self::Polygon,
                    Some(Ok(false)) => Self::Broken,
                    Some(Err(at)) => Self::MaskUnread(at),
                }
            }
            physics::KEY_TYPE => Self::Unknown,
            crate::live_faces::KEY_TYPE => match crate::live_faces::face(key) {
                crate::live_faces::Lookup::Live(_) => Self::Live,
                crate::live_faces::Lookup::Stale => Self::Stale,
            },
            kind => Self::Foreign(kind),
        }
    }

    /// Whether the level's filter keeps the key: a polygon or a published
    /// live face. A broken pane and a stale live key are dropped as on any
    /// map; the others are dropped as gaps, and [`KeyAnswer::gap`] says why.
    pub fn kept(self) -> bool {
        matches!(self, Self::Polygon | Self::Live)
    }

    /// Why a dropped key is a gap, for the caller's log (this crate logs
    /// nothing); none for a key kept, a broken pane or a stale live key.
    pub fn gap(self, geo: &StructureGeo, key: u32) -> Option<String> {
        match self {
            Self::Unknown => Some(format!("wide key {key:#010x} names no collidable with a polygon (the level has {}); dropped", geo.len())),
            Self::Foreign(kind) => Some(format!("level key {key:#010x} of type {kind} on a wide map, whose guest collision is empty; dropped")),
            Self::MaskUnread(at) => Some(format!("wide key {key:#010x} names a pane whose mask word at {at:#010x} does not read; dropped")),
            Self::Polygon | Self::Broken | Self::Live | Self::Stale => None,
        }
    }
}

/// [`KeyAnswer::of`] reduced to keep or drop, with the gap's reason for a
/// dropped key that is one: `Ok(kept)` or `Err(reason)`.
pub fn keeps(geo: &StructureGeo, key: u32, panes: &dyn Panes) -> Result<bool, String> {
    let answer = KeyAnswer::of(geo, key, panes);
    match answer.gap(geo, key) {
        Some(reason) => Err(reason),
        None => Ok(answer.kept()),
    }
}

/// The pathfinding ref of surface `surface` of the installed level's BSP
/// `bsp` ([`WideLevel::path_ref`]).
pub fn path_ref(bsp: u32, surface: u32) -> Option<u32> {
    level()?.path_ref(bsp, surface)
}

/// The installed BSP the guest names by the pointer `addr` of its empty
/// header, and its id ([`WideLevel::named`]).
pub fn named(addr: u32) -> Option<(u32, Arc<Bsp>)> {
    if addr == 0 {
        return None;
    }
    let level = level()?;
    level.named(addr).map(|(id, b)| (id, b.clone()))
}

/// [`named`], with the BSP's edges and vertices ([`WideLevel::edges`]).
pub fn named_edges(addr: u32) -> Option<(Arc<Bsp>, Arc<WideEdges>)> {
    if addr == 0 {
        return None;
    }
    let level = level()?;
    let (id, bsp) = level.named(addr)?;
    Some((bsp.clone(), level.edges(id)?.clone()))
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

/// The plane of the hit held under the key `rest` ([`WideHits::hold`]).
pub fn held_plane_of(rest: u32) -> Option<WidePlane> {
    let level = level()?;
    hits().held_plane(&level, rest)
}

/// The BSP and surface of the hit held under the key `rest`.
pub fn held_surface_of(rest: u32) -> Option<(u32, SurfaceId)> {
    hits().held(rest).map(|h| (h.bsp, h.surface))
}

/// The wide hit J wrote to the result record at `record` in `tick`.
pub fn hit_of(record: u32, tick: u32) -> Option<WideHit> {
    if !installed() {
        return None;
    }
    hits().get(record, tick).copied()
}

/// The plane of `hit`'s surface, read from the installed level.
pub fn plane_of_hit(hit: &WideHit) -> Option<WidePlane> {
    let level = level()?;
    plane_in(&level, hit)
}

/// Drops the hit held under `rest`: its owner was deleted. Nothing
/// happens with no level installed. Whether there was one.
pub fn release_held(rest: u32) -> bool {
    installed() && hits().release(rest)
}

/// Drops every wide hit written before `tick`. Held hits stay.
pub fn clear_hits(tick: u32) {
    hits().clear(tick);
}

/// A hit on a wide BSP: the ids J's result record cannot hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WideHit {
    /// The guest address of the result record J wrote the hit to; of a
    /// held hit, the key it is held under (its owner's datum handle).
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
    /// The surface's flags and breakable index, as J writes them to a
    /// retail hit's record (`+0x58`, `+0x59`): a pane has flag 8
    /// (docs/engine/wide-geometry.md, "Glass").
    pub flags: u8,
    pub breakable: u8,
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
            flags: hit.flags,
            breakable: hit.breakable,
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

/// Held hits at once ([`WideHits::hold`]): one per object slot, as each
/// item keeps one rest record, for the largest pool a handle names (a
/// slot is a signed 16-bit index: `0x7fff`, past retail's 2,048 and any
/// raised pool, `sim_objects::limits`). Past the bound the oldest goes,
/// and [`WideHits::held_dropped`] counts it.
pub const MAX_HELD_HITS: usize = 0x7fff;

/// The wide hits by result record and tick, oldest first, and the held
/// hits by the record that keeps them.
#[derive(Debug)]
pub struct WideHits {
    hits: VecDeque<WideHit>,
    held: VecDeque<WideHit>,
    dropped: u64,
    held_dropped: u64,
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
            held: VecDeque::new(),
            dropped: 0,
            held_dropped: 0,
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

    /// Forgets the hit at `record` in `tick`. Whether there was one.
    pub fn forget(&mut self, record: u32, tick: u32) -> bool {
        match self.position(record, tick) {
            Some(i) => {
                self.hits.remove(i);
                true
            }
            None => false,
        }
    }

    /// Forgets every hit at `record`, whatever its tick: J wrote a result
    /// there that is not a wide hit. Whether there was one.
    pub fn forget_record(&mut self, record: u32) -> bool {
        let before = self.hits.len();
        self.hits.retain(|h| h.record != record);
        self.hits.len() != before
    }

    /// The guest copied J's result at `from`, written in `tick`, into a
    /// record that outlives the tick, kept under the key `rest` (an item's
    /// rest record, `0x10b850`, under the item's datum handle). A wide hit
    /// at `from` is held for `rest` in place of any before; with none,
    /// `rest` holds none. Whether one is held.
    pub fn hold(&mut self, from: u32, tick: u32, rest: u32) -> bool {
        self.release(rest);
        let Some(hit) = self.get(from, tick).copied() else {
            return false;
        };
        if self.held.len() >= MAX_HELD_HITS {
            self.held.pop_front();
            self.held_dropped += 1;
        }
        self.held.push_back(WideHit { record: rest, ..hit });
        true
    }

    /// Drops the hit held for `rest`: the record was written with
    /// something that is not a wide hit. Whether there was one.
    pub fn release(&mut self, rest: u32) -> bool {
        match self.held.iter().position(|h| h.record == rest) {
            Some(i) => {
                self.held.remove(i);
                true
            }
            None => false,
        }
    }

    /// The hit held for the record at `rest`.
    pub fn held(&self, rest: u32) -> Option<&WideHit> {
        self.held.iter().find(|h| h.record == rest)
    }

    /// The plane of the hit held for `rest`, read from `level`.
    pub fn held_plane(&self, level: &WideLevel, rest: u32) -> Option<WidePlane> {
        plane_in(level, self.held(rest)?)
    }

    /// The wide hit J wrote to `record` in `tick`.
    pub fn get(&self, record: u32, tick: u32) -> Option<&WideHit> {
        self.position(record, tick).map(|i| &self.hits[i])
    }

    /// The latest hit of `tick` on BSP `bsp` whose surface is pane
    /// `breakable` (the breakable flag set): the surface the pane break
    /// floods from when its caller passes no seed (docs/engine/wide-geometry.md, "Glass").
    pub fn latest_pane(&self, bsp: u32, breakable: u8, tick: u32) -> Option<&WideHit> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.tick == tick && h.bsp == bsp && h.flags & crate::bsp::SURFACE_BREAKABLE != 0 && h.breakable == breakable)
    }

    /// The BSP id and surface of the hit at `record` in `tick`.
    pub fn surface(&self, record: u32, tick: u32) -> Option<(u32, SurfaceId)> {
        self.get(record, tick).map(|h| (h.bsp, h.surface))
    }

    /// The plane of the hit at `record` in `tick`, read from `level`.
    pub fn plane(&self, level: &WideLevel, record: u32, tick: u32) -> Option<WidePlane> {
        plane_in(level, self.get(record, tick)?)
    }

    /// Drops every hit written before `tick`. Held hits stay.
    pub fn clear(&mut self, tick: u32) {
        self.hits.retain(|h| h.tick >= tick);
    }

    fn clear_all(&mut self) {
        self.hits.clear();
        self.held.clear();
    }

    pub fn len(&self) -> usize {
        self.hits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }

    /// Held hits kept now.
    pub fn held_len(&self) -> usize {
        self.held.len()
    }

    /// Hits dropped past [`MAX_WIDE_HITS`].
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Held hits dropped past [`MAX_HELD_HITS`].
    pub fn held_dropped(&self) -> u64 {
        self.held_dropped
    }
}

fn plane_in(level: &WideLevel, h: &WideHit) -> Option<WidePlane> {
    let plane = *level.bsp(h.bsp)?.planes.get(h.plane.get() as usize)?;
    Some(WidePlane {
        id: h.plane,
        plane,
        flip: h.flip,
    })
}

#[cfg(test)]
mod tests;
