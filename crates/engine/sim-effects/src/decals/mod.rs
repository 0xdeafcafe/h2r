//! The decal store (docs/engine/wide-geometry.md, "Decals"): what retail
//! keeps in the game-state arena behind `[0x4ea950]` (the record array)
//! and `[0x4ea94c]` (the bucket table, the overlap history, the kept
//! counts), the allocation owner table at `0x4c8798`, and the vertices the
//! pool at `[0x509444]` holds.
//!
//! | Piece | Here | Retail |
//! |---|---|---|
//! | records | [`Decals::records`], [`DecalRecord`] | `0x400` datums of `0x40` bytes |
//! | buckets | one head per mode and cluster, and the unclustered list | `0xe00` heads, then `+0x3800` |
//! | kept counts | [`Decals::kept`], [`Decals::permanent`] | `+0x3804`, `+0x3808` |
//! | overlap history | [`Decals::history`], [`OverlapEntry`] | 24 entries at `+0x380c` |
//! | owners | [`Decals::owners`]: each allocation's root record | `0x400` words at `0x4c8798` |
//! | vertices | [`Decals::vertices`], a `Vec` | `0x14000` bytes at the arena's top |
//!
//! Every count and bound is a [`DecalLimits`] field; [`DecalLimits::RETAIL`]
//! holds retail's, and under it the store holds the records and vertices
//! retail would. A record converts to and from the guest's bytes
//! ([`DecalRecord::to_guest`]), and so does the whole store
//! ([`Decals::records_to_guest`], [`Decals::groups_to_guest`],
//! [`Decals::from_guest`]), so a differential can compare them and lifted
//! readers can be served.
//!
//! - [`lifecycle`]: the store's life from game start to the tick: init
//!   `0x17d220`, dispose `0x17d2a0`, the map's reset `0x17d2e0` and end
//!   `0x17d330`, the owner rebuild `0x17d190`, the cluster moves `0x17d350`
//!   and `0x17d440`, the flush `0x17d520`, the flag drop `0x17d5f0`, the
//!   tick `0x17d690` (with the root update `0x17cc60` and the lifetime step
//!   `0x17ccd0`), the cluster's release `0x17d710` and the chain delete
//!   `0x17d810`.
//! - [`records`]: `record_new` `0x17cfa0`, `keep_trim` `0x17ce60`,
//!   `record_clone` `0x17d100`, `spread_clusters` `0x180b60`.
//!
//! The vertex pool is a page pool (`crate::page_pool`, the `0x13d170`
//! record at `[0x509448]`) reached through [`Allocator`]; the store answers
//! the two callbacks the pool makes ([`Decals::allocation_released`]
//! `0x43820`, [`Decals::locked`] `0x43850`).

use level_geo::ids::Narrow;
use level_geo::ClusterId;

pub mod history;
pub mod lifecycle;
pub mod record;
pub mod records;
pub mod slots;

#[cfg(test)]
mod tests;

pub use history::{ENTRY_SIZE, OverlapEntry};
pub use record::{DecalRecord, KEPT, NONE, PERMANENT, RECORD_SIZE};
pub use slots::Slots;

/// Every count, length and bound of the store and the builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecalLimits {
    /// Record slots. A handle's index half is 16 bits, so at most `0x10000`.
    pub records: usize,
    /// The keep trim clears kept roots down to this count...
    pub kept_low: i32,
    /// ...when a new record takes the count past this.
    pub kept_high: i32,
    /// Passes over the records the trim makes before it gives up.
    pub trim_passes: u32,
    /// Entries of the overlap history.
    pub history: usize,
    /// Bucket rows: the tag layers a record is linked by.
    pub modes: usize,
    /// Bucket columns: the clusters.
    pub bucket_clusters: usize,
    /// Entries of the owner table: the vertex pool's allocations.
    pub allocations: usize,
    /// Vertices (and polygons) of the builder's work list.
    pub work_vertices: usize,
    /// Surfaces of each of gather's two lists: those reached and those to
    /// bend onto.
    pub work_surfaces: usize,
    /// Points a clipped polygon holds.
    pub clip_points: usize,
    /// Clusters a decal spreads to.
    pub spread_clusters: usize,
    /// Bytes of the vertex pool: its units ([`DecalLimits::pool_units`])
    /// times the unit. `0x43890` makes the pool with `0x500` units of 64
    /// bytes at the game-state arena's top; a larger pool needs that
    /// constructor, the arena's room and the owner table moved
    /// (docs/engine/sim-effects/page-pool.md, "Limits").
    pub vertex_bytes: usize,
    /// `log2` of a pool unit's bytes: an allocation is whole units.
    pub pool_shift: u32,
}

impl DecalLimits {
    pub const RETAIL: Self = Self {
        records: 0x400,
        kept_low: 128,
        kept_high: 256,
        trim_passes: 100,
        history: 24,
        modes: 7,
        bucket_clusters: 512,
        allocations: 0x400,
        work_vertices: 0x400,
        work_surfaces: 0x400,
        clip_points: 12,
        spread_clusters: 0x200,
        vertex_bytes: 0x14000,
        pool_shift: 6,
    };

    /// Bytes of the guest's group block at `[0x4ea94c]`: the heads, the
    /// unclustered head, the two counts, the history (`0x3c2c` at
    /// [`DecalLimits::RETAIL`]).
    pub const fn groups_bytes(&self) -> usize {
        self.modes * self.bucket_clusters * 4 + 12 + self.history * ENTRY_SIZE
    }

    /// Units of the vertex pool (`[g+0x30]`, `0x500` at
    /// [`DecalLimits::RETAIL`]).
    pub const fn pool_units(&self) -> usize {
        self.vertex_bytes >> self.pool_shift
    }
}

impl Default for DecalLimits {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// The keep draw (`record_new`, `0x17d06d`): a root is kept when its
/// draw's top half times 100 is below this, one in ten.
pub const KEEP_BELOW: u32 = 0x9_fff6;
/// The trim draw (`keep_trim`, `0x17cf37`): a kept root is cleared when its
/// draw's top half times 100 is below this, about two in five.
pub const TRIM_BELOW: u32 = 0x28_ffd7;

/// The vertex pool's allocator, outside the store: the page pool at
/// `[0x509448]` (`crate::page_pool`). The store calls it where retail
/// does, and runs its half of the owner callback itself.
pub trait Allocator {
    /// `0x13d370(allocator, bytes, 1)`: an allocation of `bytes` (64-byte
    /// units), [`NONE`] when the pool has no room.
    fn allocate(&mut self, bytes: u32) -> u32;
    /// `DECAL_VERTEX_SPACE` (`0x439d0`, `render_bridge::decal_pool`): the
    /// byte offset of the allocation's vertices in [`Decals::vertices`],
    /// with the allocation's stamp written; `None` when the pool is not made.
    fn vertex_space(&mut self, allocation: u32) -> Option<usize>;
    /// The same offset with nothing written, as the draw reads it
    /// (`0x44161`): the allocation's `+8` shifted by the allocator's `+0x34`.
    fn offset(&self, allocation: u32) -> Option<usize>;
    /// `0x13d830` past its owner callback: the allocation's units are free.
    fn release(&mut self, allocation: u32);
    /// The live allocations in the allocator's own order, which `0x13d2b0`
    /// releases them in.
    fn allocations(&self) -> Vec<u32>;
    /// `0x43990`, inlined again in `0x17d520`: a new stamp and the limits'
    /// reset.
    fn next_stamp(&mut self);
}

/// The record array's header words beside the slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArrayHeader {
    pub free_scan: i32,
    pub high_water: i32,
    pub active: i32,
    pub next_salt: u16,
    pub valid: bool,
}

/// A guest block of the wrong size for the limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub what: &'static str,
    pub expected: usize,
    pub found: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decals {
    pub(crate) limits: DecalLimits,
    pub(crate) slots: Slots,
    /// `mode * bucket_clusters + cluster`: each bucket's first record.
    pub(crate) heads: Vec<u32>,
    /// `+0x3800`: the records with no cluster.
    pub(crate) unclustered: u32,
    /// `+0x3804`, `+0x3808`.
    pub(crate) kept: i32,
    pub(crate) permanent: i32,
    pub(crate) history: Vec<OverlapEntry>,
    pub(crate) owners: Vec<u32>,
    pub(crate) vertices: Vec<u8>,
}

impl Decals {
    pub fn limits(&self) -> &DecalLimits {
        &self.limits
    }

    /// Every slot, live or not: index `i` is the record a handle with index
    /// half `i` names.
    pub fn records(&self) -> &[DecalRecord] {
        &self.slots.records
    }

    /// The record a handle names (its index half; the salt is not checked,
    /// as retail does not).
    pub fn record(&self, handle: u32) -> &DecalRecord {
        self.slots.at(handle)
    }

    pub fn record_mut(&mut self, handle: u32) -> &mut DecalRecord {
        self.slots.at_mut(handle)
    }

    pub fn header(&self) -> ArrayHeader {
        let s = &self.slots;
        ArrayHeader { free_scan: s.free_scan, high_water: s.high_water, active: s.active, next_salt: s.next_salt, valid: s.valid }
    }

    pub fn kept(&self) -> i32 {
        self.kept
    }

    pub fn permanent(&self) -> i32 {
        self.permanent
    }

    pub fn history(&self) -> &[OverlapEntry] {
        &self.history
    }

    pub fn history_mut(&mut self) -> &mut [OverlapEntry] {
        &mut self.history
    }

    pub fn owners(&self) -> &[u32] {
        &self.owners
    }

    pub fn vertices(&self) -> &[u8] {
        &self.vertices
    }

    pub fn vertices_mut(&mut self) -> &mut [u8] {
        &mut self.vertices
    }

    /// The head of a mode's bucket for a cluster; none for the unclustered
    /// list.
    pub fn head(&self, mode: u8, cluster: ClusterId) -> u32 {
        if cluster.is_none() {
            return self.unclustered;
        }
        self.bucket(mode as i8 as i16, cluster).map_or(NONE, |b| self.heads[b])
    }

    /// The bucket a mode and a cluster index, none when either is outside
    /// the table.
    pub(crate) fn bucket(&self, mode: i16, cluster: ClusterId) -> Option<usize> {
        let (modes, clusters) = (self.limits.modes, self.limits.bucket_clusters);
        let c = cluster.get() as usize;
        (!cluster.is_none() && mode >= 0 && (mode as usize) < modes && c < clusters).then(|| mode as usize * clusters + c)
    }

    /// `DECAL_LINK_BUCKET` (`0x17ce00`): the record goes in front of its
    /// bucket, its mode, cluster and frame mark set.
    pub fn link(&mut self, mode: i16, cluster: ClusterId, handle: u32) {
        let bucket = self.bucket(mode, cluster);
        let old = bucket.map_or(NONE, |b| self.heads[b]);
        let rec = self.slots.at_mut(handle);
        rec.prev = NONE;
        rec.next = old;
        rec.cluster = cluster;
        rec.mode = mode as u8;
        rec.frame_mark = 0xffff;
        let Some(bucket) = bucket else {
            // Retail indexes its table at `mode * 512 + (i16)cluster`
            // unchecked; the builder never links a record with no cluster.
            logging::gap!((), "decals: link: record {handle:#010x} has mode {mode} and cluster {cluster:?}, outside the bucket table (0x17ce00)");
            return;
        };
        if old != NONE {
            self.slots.at_mut(old).prev = handle;
        }
        self.heads[bucket] = handle;
    }

    /// `DECAL_UNLINK_BUCKET` (`0x17d860`): out of its bucket, then the slot
    /// freed.
    pub fn unlink(&mut self, handle: u32) {
        let rec = *self.slots.at(handle);
        if rec.next != NONE {
            self.slots.at_mut(rec.next).prev = rec.prev;
        }
        if rec.prev != NONE {
            self.slots.at_mut(rec.prev).next = rec.next;
        } else if rec.cluster.is_none() {
            self.unclustered = rec.next;
        } else if let Some(b) = self.bucket(rec.mode as i8 as i16, rec.cluster) {
            self.heads[b] = rec.next;
        } else {
            logging::gap!((), "decals: unlink: record {handle:#010x} heads mode {} cluster {:?}, outside the bucket table (0x17d860)", rec.mode, rec.cluster);
        }
        self.slots.delete(handle);
    }

    /// `0x13d830` with its owner callback: the store's half, then the
    /// allocator's.
    pub fn release(&mut self, alloc: &mut dyn Allocator, allocation: u32) {
        self.allocation_released(allocation);
        alloc.release(allocation);
    }

    /// `0x43820`, the pool's owner callback: the allocation's root and its
    /// chain are deleted, and its owner word cleared.
    pub fn allocation_released(&mut self, allocation: u32) {
        let i = (allocation & 0xffff) as usize;
        let Some(&owner) = self.owners.get(i) else {
            return logging::gap!((), "decals: allocation {allocation:#x} is past the owner table (0x43820)");
        };
        if owner != NONE {
            self.delete_chain(owner);
            self.owners[i] = NONE;
        }
    }

    /// `0x43850`, the pool's eviction test: whether the allocation's owner
    /// is kept or permanent, so the pool must not take its units.
    pub fn locked(&self, allocation: u32) -> bool {
        let owner = self.owners.get((allocation & 0xffff) as usize).copied().unwrap_or(NONE);
        match self.slots.records.get((owner & 0xffff) as usize) {
            Some(r) => r.flags & (KEPT | PERMANENT) != 0,
            None => logging::gap!(false, "decals: allocation {allocation:#x} has no owner record (0x43850 reads past the array)"),
        }
    }

    /// Every slot's guest bytes, `limits.records * 0x40`.
    pub fn records_to_guest(&self) -> Result<Vec<u8>, Narrow> {
        let mut out = Vec::with_capacity(self.slots.records.len() * RECORD_SIZE);
        for r in &self.slots.records {
            out.extend_from_slice(&r.to_guest()?);
        }
        Ok(out)
    }

    /// The group block's guest bytes ([`DecalLimits::groups_bytes`]).
    pub fn groups_to_guest(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.limits.groups_bytes());
        for h in &self.heads {
            out.extend_from_slice(&h.to_le_bytes());
        }
        for w in [self.unclustered, self.kept as u32, self.permanent as u32] {
            out.extend_from_slice(&w.to_le_bytes());
        }
        for e in &self.history {
            out.extend_from_slice(&e.to_guest());
        }
        out
    }

    /// A store from the guest's blocks: the array header, every slot's
    /// bytes, the group block, the owner table and the pool's bytes.
    pub fn from_guest(
        limits: DecalLimits,
        header: ArrayHeader,
        records: &[u8],
        groups: &[u8],
        owners: &[u32],
        vertices: &[u8],
    ) -> Result<Self, Shape> {
        let check = |what, expected: usize, found: usize| if expected == found { Ok(()) } else { Err(Shape { what, expected, found }) };
        check("records", limits.records * RECORD_SIZE, records.len())?;
        check("groups", limits.groups_bytes(), groups.len())?;
        check("owners", limits.allocations, owners.len())?;
        check("vertices", limits.vertex_bytes, vertices.len())?;
        let word = |at: usize| u32::from_le_bytes([groups[at], groups[at + 1], groups[at + 2], groups[at + 3]]);
        let heads_end = limits.modes * limits.bucket_clusters * 4;
        let slots = Slots {
            records: records.chunks_exact(RECORD_SIZE).map(|c| DecalRecord::from_guest(c.try_into().unwrap())).collect(),
            free_scan: header.free_scan,
            high_water: header.high_water,
            active: header.active,
            next_salt: header.next_salt,
            valid: header.valid,
            void: Slots::blank(),
        };
        Ok(Self {
            limits,
            slots,
            heads: (0..heads_end).step_by(4).map(word).collect(),
            unclustered: word(heads_end),
            kept: word(heads_end + 4) as i32,
            permanent: word(heads_end + 8) as i32,
            history: groups[heads_end + 12..].chunks_exact(ENTRY_SIZE).map(|c| OverlapEntry::from_guest(c.try_into().unwrap())).collect(),
            owners: owners.to_vec(),
            vertices: vertices.to_vec(),
        })
    }
}
