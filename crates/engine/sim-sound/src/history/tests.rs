use super::*;
use sim_world::World;

fn gate(tick: i32) -> Gate {
    Gate {
        rate: 30,
        scale: 1.0,
        tick,
        local: true,
    }
}

#[test]
fn the_bit_count_is_a_ceiling_log() {
    assert_eq!(
        [0, 1, 2, 3, 4, 5, 8, 9, -1].map(bits_for),
        [1, 1, 1, 2, 2, 3, 3, 4, 32]
    );
}

#[test]
fn a_counter_sits_at_bits_n_plus_last() {
    assert_eq!(position(3, 2), 2 + 3 + 2);
    assert_eq!(position(9, 0), 4 + 9);
}

#[test]
fn the_walk_is_due_on_the_period_of_a_local_game() {
    assert!(due(&gate(60)));
    assert!(!due(&gate(61)));
    assert!(!due(&Gate {
        local: false,
        ..gate(60)
    }));
    assert_eq!(period(30, 1.0), 30);
    assert_eq!(period(30, 2.5), 75);
}

#[test]
fn not_local_never_faults_on_a_zero_period() {
    assert!(!due(&Gate {
        local: false,
        scale: 0.0,
        ..gate(30)
    }));
}

#[test]
#[should_panic(expected = "0x20b660")]
fn a_zero_period_is_the_divide_fault() {
    due(&Gate {
        scale: 0.0,
        ..gate(30)
    });
}

#[test]
fn the_counter_falls_by_one() {
    let mut h = History::default();
    let b = position(3, 2);
    h.set_counter(b, 0b10110);
    h.decay(&[b]);
    assert_eq!(h.counter(b), 0b10101);
    assert_eq!(h.cells.get(&(b - 1)), None, "the bits around are untouched");
}

#[test]
fn zero_stays_zero_and_two_sounds_on_one_counter_fall_twice() {
    let mut h = History::default();
    h.decay(&[7]);
    assert_eq!(h.counter(7), 0);
    h.set_counter(7, 9);
    h.decay(&[7, 7]);
    assert_eq!(h.counter(7), 7);
}

#[test]
fn overlapping_windows_see_each_others_writes() {
    let mut h = History::default();
    h.set_counter(0, 0b00001);
    h.set_counter(1, 0b00000);
    // Counter 0 reads 0b00000 after the second write cleared bit 1..; bit 0 stays.
    assert_eq!(h.counter(0), 1);
    h.decay(&[0, 1]);
    assert_eq!(h.counter(0), 0);
}

#[test]
fn the_cells_round_trip_through_their_section() {
    let mut h = History::default();
    h.set_counter(10, 21);
    h.set_counter(-3, 5);
    assert_eq!(History::decode(VERSION, &h.encode()), Ok(h));
}

#[test]
fn a_bad_cell_order_value_version_or_tail_is_refused_by_name() {
    let mut h = History::default();
    h.set(4, true);
    h.set(9, false);
    let good = h.encode();
    assert_eq!(
        History::decode(VERSION + 1, &good),
        Err(RestoreError::SectionVersion {
            kind: kind::SOUND_HISTORY,
            version: VERSION + 1
        })
    );
    let mut long = good.clone();
    long.push(0);
    assert_eq!(
        History::decode(VERSION, &long),
        Err(RestoreError::Trailing {
            kind: kind::SOUND_HISTORY
        })
    );
    let mut value = good.clone();
    value[8] = 2;
    assert!(matches!(
        History::decode(VERSION, &value),
        Err(RestoreError::Corrupt { .. })
    ));
    let mut order = Writer::new();
    order.u32(2);
    order.u32(9);
    order.u8(0);
    order.u32(4);
    order.u8(0);
    assert!(matches!(
        History::decode(VERSION, &order.finish()),
        Err(RestoreError::Corrupt { .. })
    ));
}

#[test]
fn the_world_saves_the_history_and_restores_it_into_the_shared_copy() {
    let mut h = History::default();
    h.set_counter(12, 17);
    let shared = Shared::new(Mutex::new(h));
    let mut world = World::new(1);
    world
        .attach(Box::new(HistoryStore(Arc::clone(&shared))))
        .expect("a world without one takes the store");
    let saved = world.save();
    let hash = world.sim_hash();
    let other = Shared::default();
    let mut w2 = World::new(1);
    w2.attach(Box::new(HistoryStore(Arc::clone(&other))))
        .unwrap();
    w2.restore_into(&saved).unwrap();
    assert_eq!(*lock(&other), *lock(&shared));
    assert_eq!(w2.sim_hash(), hash);
}
