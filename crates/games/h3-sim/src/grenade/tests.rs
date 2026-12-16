//! The grenade slots' rules, the step over a host and the saved state against
//! hand-worked values (docs/games/h3/weapon-sim.md, slice 6). No tag or map
//! is read: the table is built from invented numbers, and the run tests drive
//! [`Halo3Grenade`] through the seam the way the unit update does.

use std::sync::Arc;

use sim_objects::grenade_steps::{
    Begin, Dropped, GrenadeStep, GrenadeStepHost, GrenadeSteps, Held, Loadout, MODE_THROW, MODE_THROW_DUAL, NoHost,
    PICKUP_FLAG, Refused, SLOTS, STATE_THROW_FALLBACK, Slots, ThrowCtx,
};
use sim_objects::grenade_steps;
use sim_objects::movement::MovementModel;
use sim_tags::grenade::{GrenadeSlot, Grenades};
use sim_tags::{AnyGroup, TagRef};
use sim_world::Store;

use super::slots::{self, NONE, NO_SLOT, Table};
use super::state::{GrenadeState, NO_THROW};
use super::{Halo3Grenade, NO_STORE, NO_TABLE};
use crate::H3Store;

/// The unit under test.
const UNIT: u32 = 0x8001_0002;

/// A table whose slot `i` carries `max[i]`, throws effect `0x10 + i` and
/// projectile `0x30 + i`, and is picked up as equipment `0x20 + i`.
fn table(max: [i16; SLOTS]) -> Table {
    let mut t = Table::EMPTY;
    for i in 0..SLOTS {
        t.max[i] = max[i];
        t.effect[i] = 0x10 + i as u32;
        t.equipment[i] = 0x20 + i as u32;
        t.projectile[i] = 0x30 + i as u32;
    }
    t
}

/// Two of each.
fn two() -> Table {
    table([2; SLOTS])
}

fn slots_of(counts: [i8; SLOTS]) -> Slots {
    Slots { selected: -1, wanted: -1, counts }
}

fn selected(selected: i8, counts: [i8; SLOTS]) -> Slots {
    Slots { selected, wanted: selected, counts }
}

fn ctx() -> ThrowCtx {
    ThrowCtx::default()
}

// The cycle.

#[test]
fn the_cycle_takes_the_wanted_slot_when_it_has_grenades() {
    let t = two();
    assert_eq!(slots::pick(&selected(2, [1, 1, 1, 1]), &t, 2, 0), 2);
    assert_eq!(slots::pick(&slots_of([0, 0, 0, 1]), &t, -1, 0), 3, "-1 starts at slot 0 and walks up to the first");
    assert_eq!(slots::pick(&slots_of([1, 0, 0, 0]), &t, -1, 0), 0);
}

#[test]
fn the_cycle_walks_up_through_empty_slots_and_wraps_through_the_ring_of_four() {
    let t = two();
    assert_eq!(slots::pick(&slots_of([0, 0, 0, 0]), &t, 1, 0), NO_SLOT);
    assert_eq!(slots::pick(&slots_of([2, 0, 0, 0]), &t, 1, 0), 0, "1, 2, 3, then 0");
    assert_eq!(slots::pick(&slots_of([0, 1, 0, 0]), &t, 2, 0), 1, "2, 3, 0, then 1");
    assert_eq!(slots::pick(&slots_of([0, 0, 1, 0]), &t, 0, 0), 2, "slot 2 is reached, which Halo 2's two slots never do");
}

#[test]
fn a_third_argument_passes_over_the_wanted_slot_and_walks_the_other_way_for_a_negative_one() {
    let t = two();
    let counts = [1, 1, 0, 1];
    assert_eq!(slots::pick(&slots_of(counts), &t, 0, 1), 1, "up from 0: 1 is the next with a count");
    assert_eq!(slots::pick(&slots_of(counts), &t, 0, -1), 3, "down from 0 wraps to 3");
    assert_eq!(slots::pick(&slots_of([1, 0, 0, 0]), &t, 0, 1), 0, "the wanted slot alone: it stays");
    assert_eq!(slots::pick(&slots_of([0, 0, 0, 0]), &t, 0, 1), NO_SLOT);
}

#[test]
fn the_cycle_skips_a_slot_whose_element_is_not_filled() {
    let mut t = two();
    t.projectile[1] = NONE;
    t.max[2] = 0;
    let s = slots_of([1, 1, 1, 1]);
    assert_eq!(slots::pick(&s, &t, 1, 0), 3, "slot 1 has no projectile and slot 2 no maximum");
    assert!(t.filled(0) && !t.filled(1) && !t.filled(2) && t.filled(3) && !t.filled(4));
}

#[test]
fn a_wanted_slot_outside_the_ring_answers_none() {
    let t = two();
    let s = slots_of([1; SLOTS]);
    assert_eq!(slots::pick(&s, &t, 4, 0), NO_SLOT);
    assert_eq!(slots::pick(&s, &t, -2, 0), NO_SLOT);
}

// Pickup and drop.

#[test]
fn a_pickup_fills_the_slot_whose_equipment_it_is_up_to_the_maximum() {
    let t = table([2, 2, 3, 2]);
    let s = selected(0, [1, 0, 2, 0]);
    let (slot, next) = slots::pickup(&s, &t, 0x22).expect("the spike's pickup");
    assert_eq!((slot, next.counts), (2, [1, 0, 3, 0]));
    assert_eq!((next.selected, next.wanted), (0, 0), "the selection stays");
    assert!(slots::pickup(&next, &t, 0x22).is_none(), "at the maximum: refused");
    let (slot, next) = slots::pickup(&s, &t, 0x20).unwrap();
    assert_eq!((slot, next.counts[0]), (0, 2));
    assert!(slots::pickup(&next, &t, 0x20).is_none(), "2 of 2");
}

#[test]
fn a_pickup_of_something_no_slot_names_is_refused() {
    let t = two();
    assert!(slots::pickup(&slots_of([0; SLOTS]), &t, 0x99).is_none());
    assert!(slots::pickup(&slots_of([0; SLOTS]), &t, NONE).is_none(), "a none reference never matches a none slot");
    assert!(slots::pickup(&slots_of([0; SLOTS]), &Table::EMPTY, 0x20).is_none());
}

#[test]
fn a_pickup_into_an_empty_selection_selects_its_slot() {
    let t = two();
    let (_, next) = slots::pickup(&slots_of([0; SLOTS]), &t, 0x23).unwrap();
    assert_eq!((next.selected, next.wanted, next.counts), (3, 3, [0, 0, 0, 1]));
}

#[test]
fn a_death_drops_one_item_per_count_in_slot_order_and_empties_the_slots() {
    let t = two();
    let (items, next) = slots::drops(&selected(1, [1, 2, 0, 2]), &t);
    let slot_of: Vec<u8> = items.iter().map(|d| d.slot).collect();
    assert_eq!(slot_of, [0, 1, 1, 3, 3]);
    assert_eq!(items[0], Dropped { slot: 0, equipment: 0x20 });
    assert_eq!(items[3].equipment, 0x23);
    assert_eq!((next.counts, next.selected, next.wanted), ([0; SLOTS], -1, -1));
}

#[test]
fn a_slot_with_no_equipment_empties_without_dropping() {
    let mut t = two();
    t.equipment[2] = NONE;
    let (items, next) = slots::drops(&slots_of([0, 0, 2, 0]), &t);
    assert!(items.is_empty());
    assert_eq!(next.counts, [0; SLOTS]);
}

// The throw.

#[test]
fn a_throw_asks_mode_0x22_and_with_two_weapons_0x70() {
    let t = two();
    let s = selected(2, [0, 0, 1, 0]);
    let one = slots::start(&s, &t, ctx()).unwrap();
    assert_eq!((one.slot, one.mode), (2, MODE_THROW));
    let dual = slots::start(&s, &t, ThrowCtx { dual: true, ..ctx() }).unwrap();
    assert_eq!(dual.mode, MODE_THROW_DUAL);
}

#[test]
fn a_refused_throw_falls_back_to_state_0x8a_only_for_weapon_modes_0_and_7() {
    let t = two();
    let s = selected(0, [1, 0, 0, 0]);
    for (mode, fallback) in [(0, true), (7, true), (1, false), (8, false), (-1, false)] {
        let throw = slots::start(&s, &t, ThrowCtx { weapon_mode: mode, ..ctx() }).unwrap();
        assert_eq!(throw.fallback, fallback.then_some((MODE_THROW, STATE_THROW_FALLBACK)), "weapon mode {mode}");
    }
}

#[test]
fn a_throw_is_refused_with_nothing_selected_nothing_left_or_a_weapon_that_prevents_it() {
    let t = two();
    assert_eq!(slots::start(&slots_of([1; SLOTS]), &t, ctx()), Err(Refused::NoGrenade), "nothing selected");
    assert_eq!(slots::start(&selected(1, [1, 0, 1, 1]), &t, ctx()), Err(Refused::NoGrenade), "slot 1 is empty");
    assert_eq!(slots::start(&selected(4, [1; SLOTS]), &t, ctx()), Err(Refused::NoGrenade));
    let mut unfilled = two();
    unfilled.projectile[0] = NONE;
    assert_eq!(slots::start(&selected(0, [1; SLOTS]), &unfilled, ctx()), Err(Refused::NoGrenade));
    assert_eq!(slots::start(&selected(0, [1; SLOTS]), &t, ThrowCtx { prevents: true, ..ctx() }), Err(Refused::Weapon));
    assert_eq!(
        slots::start(&selected(1, [1, 0, 1, 1]), &t, ThrowCtx { unlimited: true, ..ctx() }).map(|s| s.slot),
        Ok(1),
        "unlimited grenades throw from an empty slot"
    );
}

#[test]
fn a_release_takes_one_and_names_the_slot_s_effect_and_projectile() {
    let t = two();
    let s = selected(3, [0, 0, 0, 2]);
    let r = slots::release(&s, &t, 3, false).unwrap();
    assert_eq!((r.slot, r.effect, r.projectile), (3, 0x13, 0x33));
    assert_eq!(r.slots.counts, [0, 0, 0, 1]);
    assert_eq!(r.slots.selected, 3, "the slot still has one");
}

#[test]
fn an_emptied_selected_slot_moves_the_selection_to_the_next_with_a_count() {
    let t = two();
    let r = slots::release(&selected(1, [0, 1, 0, 1]), &t, 1, false).unwrap();
    assert_eq!((r.slots.counts, r.slots.selected, r.slots.wanted), ([0, 0, 0, 1], 3, 3));
    let last = slots::release(&selected(1, [0, 1, 0, 0]), &t, 1, false).unwrap();
    assert_eq!((last.slots.counts, last.slots.selected), ([0; SLOTS], 1), "nothing left: the selection stays");
    let other = slots::release(&selected(0, [1, 1, 0, 0]), &t, 1, false).unwrap();
    assert_eq!(other.slots.selected, 0, "a release of a slot that is not selected leaves the selection");
}

#[test]
fn a_release_with_none_left_or_an_unfilled_slot_throws_nothing() {
    let t = two();
    assert!(slots::release(&selected(0, [0; SLOTS]), &t, 0, false).is_none());
    let mut unfilled = two();
    unfilled.projectile[2] = NONE;
    assert!(slots::release(&selected(2, [0, 0, 1, 0]), &unfilled, 2, false).is_none());
    assert!(slots::release(&selected(0, [1; SLOTS]), &t, 4, false).is_none());
}

#[test]
fn unlimited_grenades_throw_without_spending() {
    let t = two();
    let r = slots::release(&selected(0, [1, 0, 0, 0]), &t, 0, true).unwrap();
    assert_eq!(r.slots.counts, [1, 0, 0, 0]);
    let empty = slots::release(&selected(0, [0; SLOTS]), &t, 0, true).unwrap();
    assert_eq!(empty.slots.counts, [0; SLOTS]);
}

#[test]
fn counts_never_go_below_zero() {
    let t = two();
    let mut s = selected(0, [2, 0, 0, 0]);
    for _ in 0..5 {
        if let Some(r) = slots::release(&s, &t, 0, false) {
            s = r.slots;
        }
    }
    assert_eq!(s.counts, [0; SLOTS]);
}

// The loadout.

#[test]
fn a_biped_s_type_and_count_fill_its_slot_and_select_it() {
    let t = two();
    let s = slots::loadout(&Slots { selected: -1, wanted: -1, counts: [0; SLOTS] }, &t, Loadout { kind: 2, count: 1, variant: None });
    assert_eq!((s.counts, s.selected, s.wanted), ([0, 0, 1, 0], 2, 2));
    let high = slots::loadout(&slots_of([0; SLOTS]), &t, Loadout { kind: 2, count: 9, variant: None });
    assert_eq!(high.counts[2], 2, "clamped to the slot's maximum");
}

#[test]
fn a_variant_s_counts_replace_the_counts_clamped_to_each_slot_s_maximum() {
    let t = table([2, 2, 1, 2]);
    let s = slots::loadout(&slots_of([2, 0, 0, 0]), &t, Loadout { kind: 0, count: 2, variant: Some([0, 5, 4, -3]) });
    assert_eq!(s.counts, [0, 2, 1, 0]);
    assert_eq!((s.selected, s.wanted), (1, 1), "the first slot with a count");
}

#[test]
fn a_loadout_keeps_a_selection_the_unit_already_wants() {
    let t = two();
    let held = selected(3, [0, 0, 0, 1]);
    let s = slots::loadout(&held, &t, Loadout { kind: 5, count: 2, variant: Some([1, 1, 1, 1]) });
    assert_eq!((s.selected, s.wanted, s.counts), (3, 3, [1; SLOTS]));
    let none = slots::loadout(&slots_of([0; SLOTS]), &t, Loadout::default());
    assert_eq!((none.selected, none.wanted), (-1, -1));
}

// The step.

struct Host {
    table: Option<Arc<Grenades>>,
    store: H3Store,
}

impl GrenadeStepHost for Host {
    fn store(&mut self, k: u16) -> Option<&mut dyn Store> {
        (k == crate::store::KIND).then_some(&mut self.store as &mut dyn Store)
    }
    fn grenades(&mut self) -> Option<Arc<Grenades>> {
        self.table.clone()
    }
}

/// The globals' table: four slots of the maximums `max`, naming the same
/// tags as [`table`].
fn globals(max: [i16; SLOTS]) -> Arc<Grenades> {
    let slot = |i: usize| GrenadeSlot {
        maximum_count: max[i],
        throwing_effect: TagRef::<AnyGroup>::new(0x10 + i as u32),
        equipment: TagRef::<AnyGroup>::new(0x20 + i as u32),
        projectile: TagRef::<AnyGroup>::new(0x30 + i as u32),
    };
    Arc::new(Grenades { slots: (0..SLOTS).map(slot).collect() })
}

fn host() -> Host {
    Host { table: Some(globals([2; SLOTS])), store: H3Store::new() }
}

#[test]
fn the_table_of_the_globals_is_read_per_slot_and_a_missing_slot_is_empty() {
    let t = Table::of(&globals([2, 2, 3, 1]));
    assert_eq!((t.max, t.effect[3], t.equipment[2], t.projectile[0]), ([2, 2, 3, 1], 0x13, 0x22, 0x30));
    let mut short = Grenades { slots: Vec::new() };
    assert_eq!(Table::of(&short), Table::EMPTY);
    short.slots.push(globals([2; 4]).slots[0]);
    let t = Table::of(&short);
    assert!(t.filled(0) && !t.filled(1) && t.equipment[1] == NONE);
}

#[test]
fn a_unit_picks_up_throws_and_runs_out_through_the_step_and_its_store() {
    let mut host = host();
    let step = Halo3Grenade;
    assert_eq!(step.model(), MovementModel::Halo3);

    // Creation: the biped carries one spike grenade.
    let made = step.loadout(UNIT, Loadout { kind: 2, count: 1, variant: None }, Held::NONE, &mut host).unwrap();
    assert_eq!((made.counts, made.selected, made.wanted), ([0, 0, 1, 0], 2, 2));
    let mut held = made.held();
    assert_eq!(host.store.grenade(UNIT).unwrap().high, [1, 0], "slot 2 is in the store, slots 0 and 1 in the body's bytes");

    // A frag grenade is picked up: slot 0 is the body's byte, slot 2 untouched.
    let got = step.pickup(UNIT, 0x20, held, &mut host).unwrap().expect("the frag grenade");
    assert_eq!((got.slot, got.flags, got.slots.counts), (0, PICKUP_FLAG, [1, 0, 1, 0]));
    held = got.slots.held();
    assert_eq!(host.store.grenade(UNIT).unwrap().high, [1, 0]);

    // The cycle from the spike reaches the frag grenade and back.
    assert_eq!(step.pick(UNIT, 2, 0, held, &mut host), Ok(2));
    assert_eq!(step.pick(UNIT, 2, 1, held, &mut host), Ok(0), "up from 2 wraps through 3 to 0");
    assert_eq!(step.pick(UNIT, 0, -1, held, &mut host), Ok(2), "down from 0 wraps to 3, then 2");

    // The throw of the spike: start, then release takes it.
    let go = step.start(UNIT, ctx(), held, &mut host).unwrap().unwrap();
    assert_eq!((go.slot, go.mode), (2, MODE_THROW));
    assert_eq!(host.store.grenade(UNIT).unwrap().throwing, 2);
    assert_eq!(host.store.grenade(UNIT).unwrap().high, [1, 0], "nothing is spent at the start");
    let out = step.release(UNIT, 2, ctx(), held, &mut host).unwrap().unwrap();
    assert_eq!((out.slot, out.effect, out.projectile), (2, 0x12, 0x32));
    assert_eq!(out.slots.counts, [1, 0, 0, 0]);
    assert_eq!((out.slots.selected, out.slots.wanted), (0, 0), "the emptied slot hands the selection to the frag grenade");
    assert_eq!(host.store.grenade(UNIT).unwrap().high, [0, 0]);
    assert_eq!(host.store.grenade(UNIT).unwrap().throwing, NO_THROW);

    // The frag grenade is the last one.
    held = out.slots.held();
    step.start(UNIT, ctx(), held, &mut host).unwrap().unwrap();
    let last = step.release(UNIT, 0, ctx(), held, &mut host).unwrap().unwrap();
    assert_eq!(last.slots.counts, [0; SLOTS]);
    assert_eq!(step.start(UNIT, ctx(), last.slots.held(), &mut host), Ok(Err(Refused::NoGrenade)));
}

#[test]
fn a_release_needs_the_start_of_the_same_slot() {
    let mut host = host();
    let step = Halo3Grenade;
    let held = Held { selected: 3, wanted: 3, low: [0, 0] };
    host.store.grenade_mut(UNIT).high = [0, 2];
    assert_eq!(step.release(UNIT, 3, ctx(), held, &mut host), Ok(None), "no start");
    step.start(UNIT, ctx(), held, &mut host).unwrap().unwrap();
    assert_eq!(step.release(UNIT, 2, ctx(), held, &mut host), Ok(None), "another slot's release");
    assert_eq!(host.store.grenade(UNIT).unwrap().throwing, 3, "a mismatch leaves the throw in flight");
    assert_eq!(host.store.grenade(UNIT).unwrap().high, [0, 2], "and takes nothing");
    assert!(step.release(UNIT, 3, ctx(), held, &mut host).unwrap().is_some());
    assert_eq!(step.release(UNIT, 3, ctx(), held, &mut host), Ok(None), "one release per start");
    assert_eq!(host.store.grenade(UNIT).unwrap().high, [0, 1]);
}

#[test]
fn a_new_start_replaces_a_throw_that_never_released() {
    let mut host = host();
    let step = Halo3Grenade;
    host.store.grenade_mut(UNIT).high = [1, 1];
    let held = |s: i8| Held { selected: s, wanted: s, low: [0, 0] };
    step.start(UNIT, ctx(), held(2), &mut host).unwrap().unwrap();
    step.start(UNIT, ctx(), held(3), &mut host).unwrap().unwrap();
    assert_eq!(host.store.grenade(UNIT).unwrap().throwing, 3);
    assert_eq!(step.release(UNIT, 2, ctx(), held(3), &mut host), Ok(None));
}

#[test]
fn a_refused_start_leaves_the_store_alone() {
    let mut host = host();
    let step = Halo3Grenade;
    let r = step.start(UNIT, ctx(), Held { selected: 0, wanted: 0, low: [0, 0] }, &mut host).unwrap();
    assert_eq!(r, Err(Refused::NoGrenade));
    assert_eq!(host.store.grenade(UNIT).unwrap().throwing, NO_THROW);
}

#[test]
fn a_death_drops_the_slots_and_clears_the_state() {
    let mut host = host();
    let step = Halo3Grenade;
    host.store.grenade_mut(UNIT).high = [1, 2];
    host.store.grenade_mut(UNIT).throwing = 3;
    let (items, after) = step.drops(UNIT, Held { selected: 0, wanted: 0, low: [1, 0] }, &mut host).unwrap();
    assert_eq!(items.iter().map(|d| (d.slot, d.equipment)).collect::<Vec<_>>(), [(0, 0x20), (2, 0x22), (3, 0x23), (3, 0x23)]);
    assert_eq!(after.counts, [0; SLOTS]);
    assert_eq!(*host.store.grenade(UNIT).unwrap(), GrenadeState::new(UNIT));
}

#[test]
fn deleting_the_unit_drops_its_state() {
    let mut host = host();
    host.store.grenade_mut(UNIT).high = [1, 1];
    host.store.grenade_mut(0x8002_0003).high = [2, 2];
    Halo3Grenade.forget(UNIT, &mut host);
    assert!(host.store.grenade(UNIT).is_none());
    assert!(host.store.grenade(0x8002_0003).is_some());
    host.store.remove(0x8002_0003);
    assert_eq!(host.store.grenades().count(), 0, "the store's own remove covers it too");
}

#[test]
fn every_type_of_grenade_spends_one_of_its_own_and_makes_its_own_projectile() {
    // The throw as the engine runs it (`sim-bridge` `sim_grenade.rs`): the
    // step's start and release together, for frag (0), plasma (1), spike (2)
    // and firebomb (3) with two of each.
    for slot in 0..SLOTS {
        let mut host = host();
        host.store.grenade_mut(UNIT).high = [2, 2];
        let held = Held { selected: slot as i8, wanted: slot as i8, low: [2, 2] };
        let step = Halo3Grenade;
        let made = grenade_steps::begin(
            Some((MovementModel::Halo3, &step as &dyn GrenadeStep)),
            UNIT,
            ctx(),
            held,
            true,
            &mut host,
        );
        let Begin::Made { projectile, slots: Some(after) } = made else { panic!("slot {slot}: not made") };
        assert_eq!(projectile, 0x30 + slot as u32, "slot {slot} makes its own projectile");
        let mut want = [2i8; SLOTS];
        want[slot] = 1;
        assert_eq!(after.counts, want, "slot {slot} spends one of its type and no other");
        assert_eq!(host.store.grenade(UNIT).unwrap().high, [want[2], want[3]]);
        assert_eq!(host.store.grenade(UNIT).unwrap().throwing, NO_THROW);
    }
}

#[test]
fn a_pick_reads_the_store_without_creating_state() {
    let mut host = host();
    assert_eq!(Halo3Grenade.pick(UNIT, 0, 0, Held { selected: 0, wanted: 0, low: [1, 0] }, &mut host), Ok(0));
    assert!(host.store.grenade(UNIT).is_none());
}

#[test]
fn the_step_is_unported_without_a_table_or_a_store() {
    let step = Halo3Grenade;
    assert_eq!(step.pick(UNIT, 0, 0, Held::NONE, &mut NoHost), Err(NO_TABLE));
    assert_eq!(step.pickup(UNIT, 0x20, Held::NONE, &mut NoHost), Err(NO_TABLE));
    assert_eq!(step.start(UNIT, ctx(), Held::NONE, &mut NoHost), Err(NO_TABLE));
    struct Bare;
    impl GrenadeStepHost for Bare {
        fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
            None
        }
        fn grenades(&mut self) -> Option<Arc<Grenades>> {
            Some(globals([2; SLOTS]))
        }
    }
    assert_eq!(step.pick(UNIT, 0, 0, Held::NONE, &mut Bare), Err(NO_STORE));
    assert_eq!(step.loadout(UNIT, Loadout::default(), Held::NONE, &mut Bare), Err(NO_STORE));
}

#[test]
fn the_registry_holds_the_grenade_step_under_halo_3() {
    let mut steps = GrenadeSteps::default();
    crate::seam::register_grenades_in(&mut steps);
    // The shared router (`sim_objects::bridge`): Halo 3's data under Halo
    // 3's model runs the step; any other pair is a gap here (no Halo 2 entry).
    let route = |want, data| format!("{:?}", steps.route(want, data));
    assert_eq!(route(MovementModel::Halo3, MovementModel::Halo3), "Step(halo3)");
    assert!(route(MovementModel::Halo2, MovementModel::Halo3).starts_with("Gap"));
    assert!(route(MovementModel::Halo3, MovementModel::Halo2).starts_with("Gap"));
}

// The saved state.

fn world_with(states: impl IntoIterator<Item = GrenadeState>) -> sim_world::World {
    let mut s = H3Store::new();
    for g in states {
        s.grenades.insert(g.handle, g);
    }
    let mut world = sim_world::World::new(7);
    world.attach(Box::new(s)).unwrap();
    world
}

fn held_two(handle: u32) -> GrenadeState {
    GrenadeState { handle, high: [2, 1], throwing: 3 }
}

#[test]
fn a_save_restores_the_grenade_state_byte_equal_and_the_hash_covers_it() {
    let world = world_with([held_two(3), held_two(9)]);
    let saved = world.save();
    let mut back = sim_world::World::new(7);
    back.attach(Box::new(H3Store::new())).unwrap();
    back.restore_into(&saved).unwrap();
    assert_eq!(back.save(), saved);
    assert_eq!(back.get::<H3Store>().grenade(9), Some(&held_two(9)));

    let other = GrenadeState { high: [2, 2], ..held_two(3) };
    assert_ne!(world_with([other, held_two(9)]).save(), saved);
    let throwing = GrenadeState { throwing: NO_THROW, ..held_two(3) };
    assert_ne!(world_with([throwing, held_two(9)]).save(), saved);
}

#[test]
fn a_section_with_grenade_states_out_of_order_or_a_bad_state_is_refused() {
    let s = H3Store::new();
    let body = |states: &[GrenadeState]| {
        let mut w = sim_world::Writer::new();
        w.u32(0);
        w.u32(states.len() as u32);
        for g in states {
            g.write(&mut w);
        }
        w.u32(0);
        w.u32(0);
        w.u32(0);
        w.finish()
    };
    assert!(s.decode(crate::store::VERSION, &body(&[held_two(4), held_two(5)])).is_ok());
    assert!(s.decode(crate::store::VERSION, &body(&[held_two(5), held_two(4)])).is_err());
    assert!(s.decode(crate::store::VERSION, &body(&[held_two(4), held_two(4)])).is_err());
    let past = GrenadeState { throwing: 4, ..held_two(4) };
    assert!(s.decode(crate::store::VERSION, &body(&[past])).is_err(), "a throw of a slot past 3");
    let negative = GrenadeState { high: [-1, 0], ..held_two(4) };
    assert!(s.decode(crate::store::VERSION, &body(&[negative])).is_err(), "a negative count");
}
