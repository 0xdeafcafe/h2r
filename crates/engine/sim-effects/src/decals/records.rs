//! The record functions emit calls: a new root (`0x17cfa0`) with the keep
//! trim it may run (`0x17ce60`), and the spread of a root over the
//! clusters its radius reaches (`0x180b60`), one clone (`0x17d100`) for
//! each.

use level_geo::ClusterId;

use super::record::{KEPT, NONE, PERMANENT};
use super::{Decals, KEEP_BELOW, TRIM_BELOW};
use crate::decal_build::{DecalRng, DecalWorld, Fpu, Placement, above, tuning};

impl Decals {
    /// `DECAL_RECORD_NEW` (`0x17cfa0`): a record for `allocation`, linked in
    /// the bucket of `mode` and `cluster`; [`NONE`] when the array is full
    /// or the keep trim gives up.
    ///
    /// A root (`root` none) owns the allocation. A forced (scenario) record
    /// is permanent; any other draws the keep word, and a root whose draw
    /// is below [`KEEP_BELOW`] is kept. Past [`crate::decals::DecalLimits::kept_high`]
    /// kept records, [`Decals::keep_trim`] runs; when it fails the slot is
    /// freed unlinked, its owner entry and the kept count left as they are.
    ///
    /// A record with a root takes the root's kept flag and counts it, then
    /// has its flags overwritten (0, or permanent when forced) as a root's
    /// are: retail's order, kept here. Emit only makes roots.
    pub fn record_new(&mut self, rng: &mut DecalRng, root: u32, allocation: u32, cluster: ClusterId, mode: i16, forced: bool) -> u32 {
        let Some(handle) = self.slots.new_datum() else {
            if allocation != NONE {
                let entry = (allocation & 0xffff) as usize;
                if let Some(o) = self.owners.get_mut(entry) {
                    *o = NONE;
                }
            }
            return NONE;
        };
        let h = handle.raw();
        let is_root;
        {
            let root_kept = root != NONE && self.slots.at(root).flags & KEPT != 0;
            let rec = self.slots.at_mut(h);
            rec.allocation = allocation;
            if root != NONE {
                rec.root = root;
                if root_kept {
                    rec.flags |= KEPT;
                    self.kept += 1;
                } else {
                    rec.flags &= !KEPT;
                }
                is_root = false;
            } else {
                rec.root = h;
                is_root = true;
            }
            rec.chain = NONE;
        }
        if self.slots.at(h).root == h {
            let entry = (allocation & 0xffff) as usize;
            match self.owners.get_mut(entry) {
                Some(o) => *o = h,
                None => logging::gap!((), "decals: allocation {allocation:#x} is past the owner table (0x17d034 writes past it)"),
            }
        }
        if forced {
            self.slots.at_mut(h).flags = PERMANENT;
            self.permanent += 1;
        } else {
            let draw = rng.next_word() * 100;
            if draw < KEEP_BELOW && is_root {
                self.slots.at_mut(h).flags = KEPT;
                self.kept += 1;
            } else {
                self.slots.at_mut(h).flags = 0;
            }
        }
        if self.kept > self.limits.kept_high && !self.keep_trim(rng) {
            self.slots.delete(h);
            return NONE;
        }
        self.link(mode, cluster, h);
        h
    }

    /// `0x17ce60`: while more than [`crate::decals::DecalLimits::kept_low`]
    /// records are kept, the slots are walked in order; each kept root that
    /// is not permanent draws, and one whose draw is below [`TRIM_BELOW`],
    /// or which has no cluster, loses its kept flag with its chain's. A walk
    /// that ends starts again; `false` after
    /// [`crate::decals::DecalLimits::trim_passes`] walks.
    pub fn keep_trim(&mut self, rng: &mut DecalRng) -> bool {
        if self.kept <= self.limits.kept_low {
            return true;
        }
        let mut passes: u16 = 0;
        let mut i: i32 = -1;
        loop {
            match self.slots.next_live(i + 1) {
                None => {
                    passes = passes.wrapping_add(1);
                    i = -1;
                    if passes as i16 as i32 >= self.limits.trim_passes as i32 {
                        return false;
                    }
                }
                Some(at) => {
                    i = at as i32;
                    let handle = self.slots.handle_of(at).raw();
                    let rec = self.slots.records[at];
                    if rec.root == handle && rec.flags & PERMANENT == 0 && rec.flags & KEPT != 0 {
                        let draw = rng.next_word() * 100;
                        if draw < TRIM_BELOW || rec.cluster.is_none() {
                            self.slots.records[at].flags &= !KEPT;
                            self.kept -= 1;
                            let mut c = rec.chain;
                            while c != NONE {
                                let r = self.slots.at_mut(c);
                                if r.flags & KEPT != 0 {
                                    r.flags &= !KEPT;
                                    self.kept -= 1;
                                }
                                c = r.chain;
                            }
                        }
                    }
                }
            }
            if self.kept <= self.limits.kept_low {
                return true;
            }
        }
    }

    /// `0x17d100`: a copy of `source` in `cluster`'s bucket of the source's
    /// mode, with the source as its root and no chain; its flags count as
    /// the source's do. [`NONE`] when the array is full.
    pub fn record_clone(&mut self, cluster: ClusterId, source: u32) -> u32 {
        let Some(handle) = self.slots.new_datum() else { return NONE };
        let h = handle.raw();
        let src = *self.slots.at(source);
        let rec = self.slots.at_mut(h);
        *rec = src;
        rec.salt = handle.salt();
        rec.root = source;
        rec.chain = NONE;
        if src.flags & PERMANENT != 0 {
            self.permanent += 1;
        }
        if src.flags & KEPT != 0 {
            self.kept += 1;
        }
        self.link(src.mode as i8 as i16, cluster, h);
        h
    }

    /// `0x180b60`: the root cloned into each other cluster a sphere of
    /// `sqrt(radius_sq)` round the placement reaches, chained from the root
    /// in the flood's order. No cluster spreads nowhere; a radius not above
    /// 0 keeps the placement's cluster alone; a full array stops the spread.
    pub fn spread_clusters(
        &mut self,
        world: &(impl DecalWorld + ?Sized),
        fpu: &mut Fpu,
        placement: &Placement,
        radius_sq: u32,
        root: u32,
    ) {
        let x87 = &fpu.x87;
        let radius = x87.store32(x87.sqrt(x87.load32(radius_sq)));
        let home = placement.cluster;
        let mut list = Vec::new();
        if !home.is_none() {
            if above(fpu.sse.comiss(radius, tuning::ZERO)) {
                world.flood_clusters(home, placement.position, radius, self.limits.spread_clusters, &mut list);
                list.truncate(self.limits.spread_clusters);
            } else {
                list.push(home);
            }
        }
        let mut tail = root;
        for c in list {
            if c == home {
                continue;
            }
            let new = self.record_clone(c, root);
            if new == NONE {
                break;
            }
            self.slots.at_mut(tail).chain = new;
            tail = new;
        }
    }
}
