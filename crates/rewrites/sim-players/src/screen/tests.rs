use super::*;
use sim_world::World;

fn inputs() -> ShakeInputs {
    // User 0 mapped, the rest not; 4 game ticks at a scale of 2: a fall of
    // 255 / 8 = 31.
    ShakeInputs {
        mapped: [true, false, false, false],
        now: 100,
        ticks: 4,
        scale: 2.0,
    }
}

fn shake() -> Shake {
    Shake {
        hold: -1,
        ..Shake::default()
    }
}

#[test]
fn the_hold_ends_when_its_time_is_up() {
    for (start, held, want) in [(90u32, 0u8, -1i16), (95, 0, 5), (90, 1, 5)] {
        let mut s = Shake {
            start,
            hold: 5,
            held,
            ..shake()
        };
        s.step(&inputs()).unwrap();
        assert_eq!(s.hold, want, "{start} {held}");
    }
}

#[test]
fn the_countdown_then_the_second_flag() {
    let mut s = Shake {
        flags: 3,
        count: 1,
        ..shake()
    };
    let out = s.step(&inputs()).unwrap();
    assert_eq!((s.count, s.flags, out.clear_floats), (0, 3, false));
    let out = s.step(&inputs()).unwrap();
    assert_eq!((s.flags, out.clear_floats), (2, true));
}

#[test]
fn a_mapped_user_fades_and_counts_down() {
    let mut s = shake();
    s.users[0] = ShakeUser {
        block: [9, 0, 0, 0],
        hold: 1,
        timers: [2, 0, i16::MIN],
        fade: [0, 10, 200, 31],
        bits: 0xff,
        byte89: 5,
    };
    let out = s.step(&inputs()).unwrap();
    let u = &s.users[0];
    assert_eq!(u.fade, [0, 0, 169, 0]);
    assert_eq!((u.bits, u.byte89), (0xf8, 5u8.wrapping_sub(31)));
    assert_eq!(u.timers, [1, 0, i16::MIN]);
    assert_eq!((u.hold, u.block), (0, [0; 4]));
    assert!(out.clear_rows[0] && !out.clear_rows[1]);
}

#[test]
fn an_unmapped_user_is_reset() {
    let mut s = shake();
    s.users[1].block[3] = 9;
    s.users[1].fade = [1; 4];
    let out = s.step(&inputs()).unwrap();
    assert_eq!(s.users[1], ShakeUser::default());
    assert_eq!(out.reset_users, [false, true, true, true]);
}

#[test]
fn a_zero_divisor_is_the_guests_divide_error() {
    let mut s = shake();
    assert_eq!(
        s.step(&ShakeInputs {
            ticks: 0,
            ..inputs()
        }),
        Err(ZeroDivisor)
    );
}

fn playback(unit: u32, flags: u16) -> Playback {
    Playback {
        unit,
        frames: 5,
        flags,
        version: 1,
        ..Playback::default()
    }
}

fn pool() -> Playbacks {
    Playbacks {
        pool: Pool::new(8, 0x6270),
    }
}

#[test]
fn a_playing_entry_decodes_one_frame_and_stays_playing() {
    let mut p = pool();
    let h = p.pool.alloc(playback(0xe001_0001, 0)).unwrap();
    assert_eq!(p.plan(h, true), Some(Plan::Playing));
    assert_eq!(p.begin_frame(h), Some(1));
    p.count_read(h);
    p.end_frame(h, 1);
    let e = p.pool.get(h).unwrap();
    assert_eq!((e.frames, e.read, e.flags & 1), (4, 1, 0));
    p.end_frame(h, 0);
    assert_eq!(p.pool.get(h).unwrap().flags & 1, 1, "no frame: done");
}

#[test]
fn a_done_entry_names_its_end_steps_and_is_freed() {
    let mut p = pool();
    let a = p.pool.alloc(playback(0xe001_0001, 0)).unwrap();
    let _b = p.pool.alloc(playback(0xe001_0001, 1)).unwrap();
    let c = p
        .pool
        .alloc(playback(0xe001_0001, 1 | 4 | 8 | 0x10))
        .unwrap();
    assert_eq!(p.plan(c, true), Some(Plan::Done));
    assert!(p.unit_flag(c) && p.deletes_unit(c) && p.hovers_unit(c));
    assert!(!p.unit_flag(a) && !p.deletes_unit(a));
    p.free(c);
    assert_eq!(p.pool.high_water(), 2);
    assert_eq!(p.plan(c, true), None, "the handle is stale");
}

#[test]
fn a_gone_unit_is_freed_and_the_walk_is_in_slot_order() {
    let mut p = pool();
    let a = p.pool.alloc(playback(1, 0)).unwrap();
    let b = p.pool.alloc(playback(2, 0)).unwrap();
    let c = p.pool.alloc(playback(3, 0)).unwrap();
    p.free(b);
    assert_eq!(p.plan(a, false), Some(Plan::Gone));
    assert_eq!(p.next_live(-1), Some(a));
    assert_eq!(p.next_live(0), Some(c));
    assert_eq!(p.next_live(2), None);
}

fn state() -> ScreenState {
    let mut s = ScreenState {
        shake: Shake {
            start: 7,
            hold: 3,
            flags: 3,
            ..Shake::default()
        },
        playbacks: pool(),
    };
    s.shake.users[2].fade = [1, 2, 3, 4];
    s.shake.users[2].block = [1, 2, 3, 4];
    s.playbacks.pool.alloc(playback(9, 1)).unwrap();
    let b = s.playbacks.pool.alloc(playback(10, 0)).unwrap();
    s.playbacks.pool.alloc(playback(11, 0)).unwrap();
    s.playbacks.pool.free(b).unwrap();
    s
}

#[test]
fn the_section_round_trips_with_free_slots_in_place() {
    let s = state();
    let bytes = s.encode();
    let back = ScreenState::decode(VERSION, &bytes).unwrap();
    assert_eq!(back.encode(), bytes);
    assert_eq!(back.shake, s.shake);
    assert_eq!(back.playbacks.pool.high_water(), 3);
    assert_eq!(back.playbacks.pool.len(), 2);
}

#[test]
fn another_version_and_trailing_bytes_are_refused_by_name() {
    let bytes = state().encode();
    assert!(matches!(
        ScreenState::decode(VERSION + 1, &bytes),
        Err(RestoreError::SectionVersion { kind: KIND, .. })
    ));
    let mut long = bytes;
    long.push(0);
    assert!(matches!(
        ScreenState::decode(VERSION, &long),
        Err(RestoreError::Trailing { kind: KIND })
    ));
}

#[test]
fn the_world_saves_the_screen_state_and_restores_it_into_the_shared_copy() {
    let a = Shared::default();
    *lock(&a) = state();
    let mut world = World::new(1);
    world.attach(Box::new(ScreenStore(Arc::clone(&a)))).unwrap();
    let saved = world.save();
    let hash = world.sim_hash();
    let b = Shared::default();
    let mut other = World::new(1);
    other.attach(Box::new(ScreenStore(Arc::clone(&b)))).unwrap();
    other.restore_into(&saved).unwrap();
    assert_eq!(lock(&b).encode(), lock(&a).encode());
    assert_eq!(other.sim_hash(), hash);
}
