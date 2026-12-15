//! The store's life, from the game's start to each tick: the functions of
//! `0x17d190..0x17d860` that take no decal tag. Each walks the slots or
//! the buckets in retail's order, so a release that deletes a chain lands
//! where retail's does.
//!
//! The callers stay where they are: the game's init and dispose, the map's
//! start and end, the structure load (the owner rebuild), the cluster
//! moves, the tick (`update`). Which hook calls which is the bridge's.

use level_geo::ClusterId;

use super::record::{DecalRecord, KEPT, NONE, PERMANENT};
use super::slots::Slots;
use super::{Allocator, DecalLimits, Decals, OverlapEntry};
use crate::decal_build::{Fpu, GameTime, above, equal, tuning};

impl Decals {
    /// `DECALS_INITIALIZE` (`0x17d220`): the record array (a cleared header,
    /// not valid), the group block, and the vertex pool with every owner
    /// none. The pool's allocator is made beside it (`0x43890`).
    pub fn new(limits: DecalLimits) -> Self {
        Self {
            limits,
            slots: Slots::new(limits.records),
            heads: vec![0; limits.modes * limits.bucket_clusters],
            unclustered: 0,
            kept: 0,
            permanent: 0,
            history: vec![OverlapEntry::default(); limits.history],
            owners: vec![NONE; limits.allocations],
            vertices: vec![0; limits.vertex_bytes],
        }
    }

    /// `DECALS_DISPOSE` (`0x17d2a0`): the store goes; the allocator is the
    /// caller's to drop.
    pub fn dispose(self) {}

    /// `DECALS_RESET` (`0x17d2e0`), at the map's start: the group block
    /// zeroed (the counts and the history), every head none, the array made
    /// valid and emptied. The owner table is left as it was.
    pub fn reset(&mut self) {
        self.heads.fill(NONE);
        self.unclustered = NONE;
        self.kept = 0;
        self.permanent = 0;
        self.history.fill(OverlapEntry::default());
        self.slots.valid = true;
        self.slots.delete_all();
    }

    /// `DECALS_DISPOSE_FROM_OLD_MAP` (`0x17d330`): both flags dropped from
    /// every record, every allocation released (each release deletes its
    /// owner's chain), the array no longer valid.
    pub fn dispose_map(&mut self, alloc: &mut dyn Allocator) {
        self.drop_flags(true);
        for allocation in alloc.allocations() {
            self.release(alloc, allocation);
        }
        self.slots.valid = false;
    }

    /// `0x17d190`, after a structure load: each root's allocation is owned
    /// by it again. Entries no root claims keep what they held. Its stack
    /// argument is unread.
    pub fn rebuild_owners(&mut self) {
        if !self.slots.valid {
            return;
        }
        let mut i = -1;
        while let Some(at) = self.slots.next_live(i + 1) {
            i = at as i32;
            let handle = self.slots.handle_of(at).raw();
            let rec = self.slots.records[at];
            if rec.root != handle {
                continue;
            }
            let entry = (rec.allocation & 0xffff) as usize;
            match self.owners.get_mut(entry) {
                Some(o) => *o = handle,
                None => logging::gap!((), "decals: record {handle:#010x} holds allocation {:#x}, past the owner table (0x17d190)", rec.allocation),
            }
        }
    }

    /// `0x17d350`, after the structure's clusters are known: each record on
    /// the unclustered list whose position `cluster_of` places (retail's
    /// leaf lookup `0x14a280` and the leaf's cluster, none when the
    /// structure is not loaded) moves to its bucket.
    pub fn place_unclustered(&mut self, mut cluster_of: impl FnMut(&[u32; 3]) -> ClusterId) {
        if !self.slots.valid {
            return;
        }
        let mut h = self.unclustered;
        while h != NONE {
            let rec = *self.slots.at(h);
            let next = rec.next;
            let cluster = cluster_of(&rec.position);
            if !cluster.is_none() {
                if rec.next != NONE {
                    self.slots.at_mut(rec.next).prev = rec.prev;
                }
                if rec.prev != NONE {
                    self.slots.at_mut(rec.prev).next = rec.next;
                } else {
                    self.unclustered = rec.next;
                }
                self.link(rec.mode as i8 as i16, cluster, h);
            }
            h = next;
        }
    }

    /// `0x17d440` past its first call (the scenario's clusters released,
    /// `0x23aa70`, the caller's): every bucket, cluster by cluster and mode
    /// by mode, moved whole to the front of the unclustered list, each
    /// record's cluster none.
    pub fn unplace_all(&mut self) {
        if !self.slots.valid {
            return;
        }
        let (modes, clusters) = (self.limits.modes, self.limits.bucket_clusters);
        for cluster in 0..clusters {
            for mode in 0..modes {
                let b = mode * clusters + cluster;
                let head = self.heads[b];
                if head == NONE {
                    continue;
                }
                let mut h = head;
                loop {
                    let rec = self.slots.at_mut(h);
                    rec.cluster = ClusterId::NONE;
                    if rec.next == NONE {
                        break;
                    }
                    h = rec.next;
                }
                let old = self.unclustered;
                self.slots.at_mut(h).next = old;
                if old != NONE {
                    self.slots.at_mut(old).prev = h;
                }
                self.unclustered = head;
                self.heads[b] = NONE;
            }
        }
    }

    /// `0x17d520`: kept flags dropped, the pool's stamp bumped, and every
    /// root that is not permanent released with its chain.
    pub fn flush(&mut self, alloc: &mut dyn Allocator) {
        self.drop_flags(false);
        alloc.next_stamp();
        let mut i = -1;
        while let Some(at) = self.slots.next_live(i + 1) {
            i = at as i32;
            let handle = self.slots.handle_of(at).raw();
            let rec = self.slots.records[at];
            if rec.root == handle && rec.flags & PERMANENT == 0 {
                self.release(alloc, rec.allocation);
            }
        }
    }

    /// `0x17d5f0`: every record's kept flag cleared, and its permanent flag
    /// too when `permanent`, the counts following.
    pub fn drop_flags(&mut self, permanent: bool) {
        if !self.slots.valid {
            return;
        }
        let mut i = -1;
        while let Some(at) = self.slots.next_live(i + 1) {
            i = at as i32;
            let rec = &mut self.slots.records[at];
            if rec.flags & KEPT != 0 {
                rec.flags &= !KEPT;
                self.kept -= 1;
            }
            if permanent && rec.flags & PERMANENT != 0 {
                rec.flags &= !PERMANENT;
                self.permanent -= 1;
            }
        }
    }

    /// `DECALS_UPDATE` (`0x17d690`), each tick: the pool's stamp bumped
    /// (`0x43990`), then each live record, in slot order, updated as a
    /// root ([`Decals::update_root`]).
    pub fn update(&mut self, alloc: &mut dyn Allocator, time: &GameTime, fpu: &mut Fpu) {
        if !self.slots.valid {
            return;
        }
        alloc.next_stamp();
        let mut i = -1;
        while let Some(at) = self.slots.next_live(i + 1) {
            i = at as i32;
            let handle = self.slots.handle_of(at).raw();
            self.update_root(alloc, handle, time, fpu);
        }
    }

    /// `0x17cc60`: a root steps its lifetime; unless that released it, its
    /// chain takes the opacity the root held before the step.
    pub fn update_root(&mut self, alloc: &mut dyn Allocator, handle: u32, time: &GameTime, fpu: &mut Fpu) {
        let rec = *self.slots.at(handle);
        if rec.root != handle {
            return;
        }
        let alpha = rec.colour >> 24;
        if self.step_lifetime(alloc, handle, time, fpu) {
            return;
        }
        let mut h = rec.chain;
        while h != NONE {
            let r = self.slots.at_mut(h);
            r.colour = (r.colour & 0x00ff_ffff) | (alpha << 24);
            h = r.chain;
        }
    }

    /// `0x17ccd0`: the record's opacity is full, then: a permanent record
    /// stays; one whose lifetime is set and not past its age is released
    /// (its kept flags dropped first, the root's and the chain's); one in
    /// its decay window fades. `true` when it was released.
    pub fn step_lifetime(&mut self, alloc: &mut dyn Allocator, handle: u32, time: &GameTime, fpu: &mut Fpu) -> bool {
        let ticks = fpu.cvtsi2ss(time.tick.wrapping_sub(self.slots.at(handle).tick as i32));
        let age = fpu.sse.mul(ticks, time.seconds_per_tick);
        let rec = self.slots.at_mut(handle);
        let flags = rec.flags;
        rec.colour |= 0xff00_0000;
        if flags & PERMANENT != 0 {
            return false;
        }
        let rec: DecalRecord = *rec;
        let zero = tuning::ZERO;
        let o = fpu.sse.ucomiss(rec.lifetime, zero);
        if !equal(o) {
            let o = fpu.sse.comiss(rec.lifetime, age);
            if !above(o) {
                if flags & KEPT != 0 {
                    self.slots.at_mut(handle).flags = flags & !KEPT;
                    self.kept -= 1;
                    let mut h = rec.chain;
                    while h != NONE {
                        let r = self.slots.at_mut(h);
                        if r.flags & KEPT != 0 {
                            r.flags &= !KEPT;
                            self.kept -= 1;
                        }
                        h = r.chain;
                    }
                }
                self.release(alloc, rec.allocation);
                return true;
            }
        }
        if !above(fpu.sse.comiss(rec.lifetime, zero)) {
            return false;
        }
        if !above(fpu.sse.comiss(rec.decay, zero)) {
            return false;
        }
        let remaining = fpu.sse.sub(rec.lifetime, age);
        if !above(fpu.sse.comiss(rec.decay, remaining)) {
            return false;
        }
        let q = fpu.sse.div(remaining, rec.decay);
        let opacity = fpu.sse.mul(q, tuning::OPACITY_SCALE);
        let v = if above(fpu.sse.comiss(zero, opacity)) {
            zero
        } else if above(fpu.sse.comiss(opacity, tuning::OPACITY_LIMIT)) {
            tuning::OPACITY_LIMIT
        } else {
            opacity
        };
        let alpha = fpu.ftol(v) as u32;
        let rec = self.slots.at_mut(handle);
        rec.colour = (alpha << 24) | (rec.colour & 0x00ff_ffff);
        false
    }

    /// `0x17d710`, when a cluster's scenario decals go: in each mode's
    /// bucket of the cluster (for no cluster, the unclustered list, read as
    /// mode 0's only), each permanent root drops its flag and its chain's,
    /// and is released.
    pub fn release_permanent(&mut self, alloc: &mut dyn Allocator, cluster: ClusterId) {
        if !self.slots.valid {
            return;
        }
        for mode in 0..self.limits.modes as i16 {
            let head = if cluster.is_none() {
                if mode != 0 {
                    continue;
                }
                self.unclustered
            } else {
                match self.bucket(mode, cluster) {
                    Some(b) => self.heads[b],
                    None => {
                        logging::gap!((), "decals: cluster {cluster:?} is past the bucket table (0x17d710)");
                        continue;
                    }
                }
            };
            let mut h = head;
            while h != NONE {
                let rec = *self.slots.at(h);
                let next = rec.next;
                if rec.flags & PERMANENT != 0 && rec.root == h {
                    self.slots.at_mut(h).flags = rec.flags & !PERMANENT;
                    self.permanent -= 1;
                    let mut c = rec.chain;
                    while c != NONE {
                        let r = self.slots.at_mut(c);
                        if r.flags & PERMANENT != 0 {
                            r.flags &= !PERMANENT;
                            self.permanent -= 1;
                        }
                        c = r.chain;
                    }
                    self.release(alloc, rec.allocation);
                }
                h = next;
            }
        }
    }

    /// `0x17d810`: a record and the rest of its chain unlinked and freed,
    /// each chain word read before its record goes.
    pub fn delete_chain(&mut self, handle: u32) {
        let mut next = self.slots.at(handle).chain;
        self.unlink(handle);
        while next != NONE {
            let h = next;
            next = self.slots.at(h).chain;
            self.unlink(h);
        }
    }
}
