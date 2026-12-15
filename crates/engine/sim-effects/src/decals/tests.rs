//! The store's behaviour as the lifted bodies have it: slots and salts,
//! the keep draw and the trim at the kept counts, the spread and the
//! chain's delete, the lifetime step, the cluster moves, the guest bytes.

use level_geo::ClusterId;

use super::*;
use crate::decal_build::tests::{TestWorld, f, fpu, placement, seed_for};
use crate::decal_build::{DecalRng, GameTime};

#[derive(Default)]
struct Pool {
    live: Vec<u32>,
    released: Vec<u32>,
    stamps: u32,
}

impl Allocator for Pool {
    fn allocate(&mut self, _: u32) -> u32 {
        let a = self.live.iter().max().map_or(0, |m| m + 1);
        self.live.push(a);
        a
    }
    fn vertex_space(&mut self, allocation: u32) -> Option<usize> {
        self.offset(allocation)
    }
    fn offset(&self, _: u32) -> Option<usize> {
        Some(0)
    }
    fn release(&mut self, allocation: u32) {
        self.live.retain(|&a| a != allocation);
        self.released.push(allocation);
    }
    fn allocations(&self) -> Vec<u32> {
        self.live.clone()
    }
    fn next_stamp(&mut self) {
        self.stamps += 1;
    }
}

fn store() -> Decals {
    let mut d = Decals::new(DecalLimits::RETAIL);
    d.reset();
    d
}

fn c(i: u32) -> ClusterId {
    ClusterId::new(i)
}

/// A permanent root: no draw.
fn root(d: &mut Decals, alloc: u32, cluster: u32, mode: i16) -> u32 {
    let h = d.record_new(&mut DecalRng::new(0), NONE, alloc, c(cluster), mode, true);
    assert_ne!(h, NONE);
    h
}

/// A root that is neither kept nor permanent (draw word `0xffff`).
fn plain_root(d: &mut Decals, alloc: u32, cluster: u32, mode: i16) -> u32 {
    let h = d.record_new(&mut DecalRng::new(seed_for(0xffff)), NONE, alloc, c(cluster), mode, false);
    assert_ne!(h, NONE);
    h
}

fn time(tick: i32) -> GameTime {
    GameTime { valid: true, seconds_per_tick: f(1.0), tick }
}

#[test]
fn retail_limits() {
    let l = DecalLimits::RETAIL;
    assert_eq!(l.groups_bytes(), 0x3c2c);
    assert_eq!((l.records, l.kept_low, l.kept_high), (0x400, 128, 256));
    assert_eq!((l.work_vertices, l.clip_points, l.bucket_clusters, l.vertex_bytes), (0x400, 12, 0x200, 0x14000));
    // `0x43890`: 0x500 units of 64 bytes, 0x400 blocks in a 0x613c-byte record.
    assert_eq!((l.pool_units(), l.pool_shift, l.allocations), (0x500, 6, 0x400));
    assert_eq!(crate::page_pool::record_bytes(l.allocations as u32), 0x613c);
}

#[test]
fn reset_empties_and_seeds_the_salt() {
    let d = store();
    let h = d.header();
    assert!(h.valid);
    assert_eq!(h.next_salt, 0xe564, "\"de\" with bit 15");
    assert!(d.heads.iter().all(|&x| x == NONE));
    assert_eq!(d.unclustered, NONE);
    assert!(d.owners().iter().all(|&x| x == NONE));
}

#[test]
fn a_forced_root_is_permanent_owns_and_links() {
    let mut d = store();
    let mut rng = DecalRng::new(5);
    let h = d.record_new(&mut rng, NONE, 5, c(3), 2, true);
    assert_eq!(h, 0xe564_0000);
    assert_eq!(rng.seed(), 5, "a forced record draws nothing");
    let r = d.record(h);
    assert_eq!((r.flags, r.root, r.chain, r.frame_mark, r.allocation), (PERMANENT, h, NONE, 0xffff, 5));
    assert_eq!((d.permanent(), d.kept()), (1, 0));
    assert_eq!(d.owners()[5], h);
    assert_eq!(d.head(2, c(3)), h);
}

#[test]
fn the_keep_draw_keeps_one_root_in_ten() {
    for (word, kept) in [(0u16, true), (6553, true), (6554, false), (0xffff, false)] {
        let mut d = store();
        let h = d.record_new(&mut DecalRng::new(seed_for(word)), NONE, 1, c(0), 0, false);
        assert_eq!(d.record(h).flags == KEPT, kept, "word {word}");
        assert_eq!(d.kept(), i32::from(kept));
    }
}

#[test]
fn a_record_with_a_root_counts_the_root_s_keep_then_drops_it() {
    let mut d = store();
    let r = d.record_new(&mut DecalRng::new(seed_for(0)), NONE, 1, c(0), 0, false);
    assert_eq!(d.kept(), 1);
    let h = d.record_new(&mut DecalRng::new(seed_for(0)), r, 9, c(1), 0, false);
    assert_eq!(d.record(h).flags, 0);
    assert_eq!(d.record(h).root, r);
    assert_eq!(d.kept(), 2, "retail counts the inherited flag it then overwrites");
    assert_eq!(d.owners()[9], NONE);
}

#[test]
fn a_freed_slot_is_taken_first() {
    let mut d = store();
    let mut pool = Pool::default();
    let a = plain_root(&mut d, 1, 0, 0);
    let _b = plain_root(&mut d, 2, 0, 0);
    let t = plain_root(&mut d, 3, 0, 0);
    d.release(&mut pool, 2);
    assert_eq!(pool.released, vec![2]);
    assert!(!d.records()[1].live());
    assert_eq!(d.header().high_water, 3);
    let n = plain_root(&mut d, 4, 0, 0);
    assert_eq!(n & 0xffff, 1);
    assert_eq!(n >> 16, u32::from(0xe564u16 + 3));
    assert_eq!(d.head(0, c(0)), n);
    assert_eq!(d.record(n).next, t, "in front of the bucket's head");
    assert_eq!(d.record(a).prev, t, "the middle record is unlinked");
    assert_eq!(d.record(t).next, a);
}

#[test]
fn a_full_array_refuses_and_clears_the_owner() {
    let limits = DecalLimits { records: 2, ..DecalLimits::RETAIL };
    let mut d = Decals::new(limits);
    d.reset();
    plain_root(&mut d, 1, 0, 0);
    plain_root(&mut d, 2, 0, 0);
    d.owners[7] = 0x1234;
    assert_eq!(d.record_new(&mut DecalRng::new(0), NONE, 7, c(0), 0, false), NONE);
    assert_eq!(d.owners()[7], NONE);
    assert_eq!(d.record_clone(c(1), 0xe564_0000), NONE);
}

/// `n` kept roots with no cluster, linked nowhere.
fn kept_roots(d: &mut Decals, n: usize) {
    for _ in 0..n {
        let h = d.slots.new_datum().unwrap().raw();
        let r = d.record_mut(h);
        r.flags = KEPT;
        r.root = h;
        r.chain = NONE;
        r.cluster = ClusterId::NONE;
    }
    d.kept += n as i32;
}

#[test]
fn the_trim_clears_kept_roots_in_slot_order() {
    let mut d = store();
    kept_roots(&mut d, 200);
    let mut rng = DecalRng::new(77);
    assert!(d.keep_trim(&mut rng));
    assert_eq!(d.kept(), 128);
    assert!(d.records()[..72].iter().all(|r| r.flags == 0));
    assert!(d.records()[72..200].iter().all(|r| r.flags == KEPT));
    let mut expect = DecalRng::new(77);
    (0..72).for_each(|_| {
        expect.next_word();
    });
    assert_eq!(rng.seed(), expect.seed(), "one draw for each root it looked at");
}

#[test]
fn the_trim_draws_for_clustered_roots_and_clears_their_chain() {
    let mut d = store();
    kept_roots(&mut d, 130);
    // Slot 0 is clustered: it is cleared only by a low draw; its chain
    // (slot 1) loses its flag with it.
    d.records_mut_for_test(0).cluster = c(4);
    d.records_mut_for_test(0).chain = 0xe564_0001 + 0x1_0000;
    d.records_mut_for_test(1).root = 0xe564_0000;
    let mut rng = DecalRng::new(seed_for(0));
    assert!(d.keep_trim(&mut rng));
    assert_eq!(d.records()[0].flags, 0);
    assert_eq!(d.records()[1].flags, 0, "cleared through the chain");
    assert_eq!(d.kept(), 128);
}

#[test]
fn the_trim_gives_up_after_its_passes() {
    let mut d = store();
    kept_roots(&mut d, 129);
    for r in &mut d.slots.records[..129] {
        r.root = 0xdead_0000;
    }
    let mut rng = DecalRng::new(3);
    assert!(!d.keep_trim(&mut rng));
    assert_eq!(rng.seed(), 3, "no root, no draw");
    assert_eq!(d.kept(), 129);
}

#[test]
fn past_the_high_count_a_failed_trim_frees_the_new_record() {
    let mut d = store();
    kept_roots(&mut d, 257);
    for r in &mut d.slots.records[..257] {
        r.root = 0xdead_0000;
    }
    let active = d.header().active;
    let mut rng = DecalRng::new(seed_for(0xffff));
    let h = d.record_new(&mut rng, NONE, 50, c(0), 0, false);
    assert_eq!(h, NONE);
    assert_eq!(d.header().active, active, "the slot is freed");
    assert_eq!(d.kept(), 257);
    assert_eq!(d.owners()[50], 0xe564_0000 + (257 << 16) + 257, "its owner entry stays");
    assert_eq!(d.head(0, c(0)), NONE, "it was never linked");
    let mut once = DecalRng::new(seed_for(0xffff));
    once.next_word();
    assert_eq!(rng.seed(), once.seed(), "the keep draw only: the trim found no root");
}

#[test]
fn the_spread_clones_into_each_other_cluster_and_the_release_deletes_the_chain() {
    let mut world = TestWorld::default();
    world.flood = vec![c(0), c(3), c(5)];
    let p = placement();
    let mut d = store();
    let mut pool = Pool { live: vec![1], ..Pool::default() };
    let r = root(&mut d, 1, 0, 1);
    d.spread_clusters(&world, &mut fpu(), &p, f(4.0), r);
    let a = d.record(r).chain;
    let b = d.record(a).chain;
    assert_eq!((d.record(a).cluster, d.record(b).cluster), (c(3), c(5)));
    assert_eq!((d.record(a).root, d.record(b).root, d.record(b).chain), (r, r, NONE));
    assert_eq!(d.record(a).mode, 1);
    assert_eq!(d.head(1, c(3)), a);
    assert_eq!(d.permanent(), 3);

    d.release(&mut pool, 1);
    assert!(d.records().iter().all(|x| !x.live()));
    assert_eq!(d.head(1, c(0)), NONE);
    assert_eq!(d.head(1, c(5)), NONE);
    assert_eq!(d.owners()[1], NONE);
    assert_eq!(d.permanent(), 3, "a release leaves the counts; release_permanent drops them first");
}

#[test]
fn a_spread_with_no_radius_stays_home() {
    let mut world = TestWorld::default();
    world.flood = vec![c(3)];
    let mut d = store();
    let r = root(&mut d, 1, 0, 1);
    d.spread_clusters(&world, &mut fpu(), &placement(), f(0.0), r);
    assert_eq!(d.record(r).chain, NONE);
    let mut none = placement();
    none.cluster = ClusterId::NONE;
    d.spread_clusters(&world, &mut fpu(), &none, f(4.0), r);
    assert_eq!(d.record(r).chain, NONE);
}

/// A root (not kept) with a lifetime, a decay window and a colour.
fn living(d: &mut Decals, alloc: u32, lifetime: f32, decay: f32) -> u32 {
    let h = plain_root(d, alloc, 0, 0);
    let r = d.record_mut(h);
    r.tick = 0;
    r.lifetime = f(lifetime);
    r.decay = f(decay);
    r.colour = 0x0011_2233;
    h
}

#[test]
fn the_lifetime_step_fades_in_the_decay_window() {
    let mut d = store();
    let mut pool = Pool::default();
    let h = living(&mut d, 1, 10.0, 5.0);
    assert!(!d.step_lifetime(&mut pool, h, &time(7), &mut fpu()));
    // (10 - 7) / 5 * 256 = 153.6, truncated.
    assert_eq!(d.record(h).colour, 0x9911_2233);
    assert!(!d.step_lifetime(&mut pool, h, &time(2), &mut fpu()));
    assert_eq!(d.record(h).colour >> 24, 0xff, "before the window: full");
}

#[test]
fn the_lifetime_step_releases_at_the_lifetime() {
    let mut d = store();
    let mut pool = Pool::default();
    let h = living(&mut d, 1, 10.0, 5.0);
    d.record_mut(h).flags = KEPT;
    d.kept = 1;
    assert!(d.step_lifetime(&mut pool, h, &time(10), &mut fpu()));
    assert_eq!(pool.released, vec![1]);
    assert!(!d.records()[0].live());
    assert_eq!(d.kept(), 0);
}

#[test]
fn permanent_and_endless_records_stay_full() {
    let mut d = store();
    let mut pool = Pool::default();
    let p = living(&mut d, 1, 1.0, 1.0);
    d.record_mut(p).flags = PERMANENT;
    let e = living(&mut d, 2, 0.0, 1.0);
    for h in [p, e] {
        assert!(!d.step_lifetime(&mut pool, h, &time(100), &mut fpu()));
        assert_eq!(d.record(h).colour, 0xff11_2233);
    }
    assert!(pool.released.is_empty());
}

#[test]
fn the_chain_takes_the_root_s_opacity_a_tick_late() {
    let mut world = TestWorld::default();
    world.flood = vec![c(3)];
    let mut d = store();
    let mut pool = Pool::default();
    let h = living(&mut d, 1, 10.0, 5.0);
    d.spread_clusters(&world, &mut fpu(), &placement(), f(4.0), h);
    let a = d.record(h).chain;
    d.update(&mut pool, &time(7), &mut fpu());
    assert_eq!(pool.stamps, 1);
    assert_eq!(d.record(h).colour >> 24, 0x99);
    assert_eq!(d.record(a).colour >> 24, 0x00, "the root's opacity before the step");
    d.update(&mut pool, &time(7), &mut fpu());
    assert_eq!(d.record(a).colour >> 24, 0x99);
}

#[test]
fn the_flush_releases_all_but_permanent_roots() {
    let mut d = store();
    let mut pool = Pool { live: vec![1, 2], ..Pool::default() };
    let p = root(&mut d, 1, 0, 0);
    let k = d.record_new(&mut DecalRng::new(seed_for(0)), NONE, 2, c(0), 0, false);
    assert_eq!(d.kept(), 1);
    d.flush(&mut pool);
    assert_eq!(pool.stamps, 1);
    assert_eq!(pool.released, vec![2]);
    assert!(d.record(p).live());
    assert!(!d.records()[(k & 0xffff) as usize].live());
    assert_eq!(d.kept(), 0, "the kept flags drop first");
}

#[test]
fn the_end_of_the_map_drops_both_flags_and_releases_everything() {
    let mut d = store();
    let mut pool = Pool { live: vec![2, 1], ..Pool::default() };
    root(&mut d, 1, 0, 0);
    plain_root(&mut d, 2, 4, 0);
    d.dispose_map(&mut pool);
    assert_eq!(pool.released, vec![2, 1], "in the allocator's order");
    assert!(d.records().iter().all(|r| !r.live()));
    assert_eq!((d.kept(), d.permanent()), (0, 0));
    assert!(!d.header().valid);
}

#[test]
fn unplace_and_place_move_buckets_through_the_unclustered_list() {
    let mut d = store();
    let a = plain_root(&mut d, 1, 3, 0);
    let b = plain_root(&mut d, 2, 5, 2);
    let e = plain_root(&mut d, 3, 3, 0);
    d.record_mut(a).position = [f(3.0); 3];
    d.record_mut(b).position = [f(5.0); 3];
    d.record_mut(e).position = [f(-1.0); 3];
    d.unplace_all();
    assert!(d.heads.iter().all(|&x| x == NONE));
    // Cluster 3's bucket (e, a) goes first, then cluster 5's in front.
    assert_eq!(d.unclustered, b);
    assert_eq!(d.record(b).next, e);
    assert_eq!(d.record(e).next, a);
    assert!([a, b, e].iter().all(|&h| d.record(h).cluster.is_none()));

    d.place_unclustered(|p| if f32::from_bits(p[0]) < 0.0 { ClusterId::NONE } else { c(f32::from_bits(p[0]) as u32) });
    assert_eq!(d.unclustered, e, "no cluster: it stays");
    assert_eq!(d.record(e).prev, NONE);
    assert_eq!(d.head(0, c(3)), a);
    assert_eq!(d.head(2, c(5)), b);
}

#[test]
fn a_cluster_s_release_drops_permanent_flags_with_the_chain() {
    let mut world = TestWorld::default();
    world.flood = vec![c(5)];
    let mut d = store();
    let mut pool = Pool::default();
    let p = root(&mut d, 1, 0, 0);
    let mut pl = placement();
    pl.cluster = c(0);
    d.spread_clusters(&world, &mut fpu(), &pl, f(4.0), p);
    let other = root(&mut d, 2, 6, 0);
    assert_eq!(d.permanent(), 3);
    d.release_permanent(&mut pool, c(0));
    assert_eq!(pool.released, vec![1]);
    assert_eq!(d.permanent(), 1);
    assert!(d.record(other).live());
}

#[test]
fn the_owner_rebuild_names_each_root() {
    let mut d = store();
    let a = root(&mut d, 4, 0, 0);
    let b = plain_root(&mut d, 6, 1, 0);
    d.owners.fill(NONE);
    d.rebuild_owners();
    assert_eq!((d.owners()[4], d.owners()[6]), (a, b));
}

#[test]
fn the_pool_s_lock_follows_the_owner_s_flags() {
    let mut d = store();
    root(&mut d, 4, 0, 0);
    plain_root(&mut d, 6, 1, 0);
    assert!(d.locked(4));
    assert!(!d.locked(6));
}

#[test]
fn guest_bytes_round_trip() {
    let mut d = store();
    let mut world = TestWorld::default();
    world.flood = vec![c(2), c(7)];
    let r = root(&mut d, 1, 2, 3);
    d.spread_clusters(&world, &mut fpu(), &placement(), f(1.0), r);
    d.record_mut(r).colour = 0x8012_3456;
    d.history_mut()[3].tag = 9;
    let records = d.records_to_guest().unwrap();
    let groups = d.groups_to_guest();
    assert_eq!(records.len(), 0x400 * 0x40);
    assert_eq!(groups.len(), 0x3c2c);
    assert_eq!(&groups[0x3804..0x3808], &d.kept().to_le_bytes());
    let back = Decals::from_guest(DecalLimits::RETAIL, d.header(), &records, &groups, d.owners(), d.vertices()).unwrap();
    assert_eq!(back, d);
    let one = d.records()[0];
    assert_eq!(DecalRecord::from_guest(&one.to_guest().unwrap()), one);
    assert_eq!(&one.to_guest().unwrap()[0xa..0xc], &[2, 0]);
}

#[test]
fn a_cluster_past_a_u16_refuses_by_name() {
    let rec = DecalRecord { cluster: c(0x1_0000), ..DecalRecord::default() };
    assert!(rec.to_guest().is_err());
    let none = DecalRecord { cluster: ClusterId::NONE, ..DecalRecord::default() };
    assert_eq!(&none.to_guest().unwrap()[0xa..0xc], &[0xff, 0xff]);
}

impl Decals {
    fn records_mut_for_test(&mut self, i: usize) -> &mut DecalRecord {
        &mut self.slots.records[i]
    }
}
