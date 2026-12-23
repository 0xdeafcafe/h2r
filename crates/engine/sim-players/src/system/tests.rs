use std::convert::Infallible;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::{ObjectRecord, ObjectTable};
use sim_world::{Handle, Rng};

use super::after::{self, AfterSeams};
use super::before::{self, BeforeSeams};
use super::entry::{Entry, apply_flags};
use super::{Env, Stores, SwitchRecord, leaves};
use crate::{Player, PlayersState};

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn add_player(ps: &mut PlayersState, f: impl FnOnce(&mut Player)) -> Handle {
    let mut r = Player::default();
    r.set_u32(0x2c, u32::MAX);
    r.set_u32(0x30, u32::MAX);
    r.set_u16(0x28, 0xffff);
    f(&mut r);
    ps.alloc(r).unwrap()
}

fn add_object(t: &mut ObjectTable, f: impl FnOnce(&mut Vec<u8>)) -> Handle {
    let mut body = vec![0u8; 0x400];
    body[0x14..0x18].copy_from_slice(&u32::MAX.to_le_bytes());
    f(&mut body);
    t.alloc(ObjectRecord {
        flags: 1,
        kind: 0,
        cluster: 0,
        body_size: 0x400,
        body_addr: 0x1000,
        body,
    })
    .unwrap()
}

/// A valid entry: no buttons, the neutral seat bytes, kind 0.
fn valid_entry() -> Entry {
    let mut e = Entry::default();
    e.set_u8(0x20, 0xff);
    e.set_u8(0x21, 0xff);
    e.set_u16(0x22, 0xffff);
    e.set_u16(0x24, 0xffff);
    e
}

#[test]
fn fistp_rounds_half_to_even_and_indefinite_out_of_range() {
    assert_eq!(
        [0.5, 1.5, 2.5, -0.5, -1.5].map(leaves::fistp),
        [0, 2, 2, 0, -2]
    );
    assert_eq!(leaves::fistp(f32::NAN), i32::MIN);
    assert_eq!(leaves::fistp(3.0e9), i32::MIN);
    assert_eq!(leaves::fistp(-2147483648.0), i32::MIN);
    assert_eq!(leaves::respawn_timer(5, 30), 150);
}

#[test]
fn the_pick_draws_the_world_stream_only_for_two_or_more() {
    let mut rng = Rng::new(1);
    assert_eq!(leaves::pick(&mut rng, 1), 0);
    assert_eq!(rng.state(), 1);
    let next = 1u32.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    assert_eq!(leaves::pick(&mut rng, 3), (next >> 16) % 3);
    assert_eq!(rng.state(), next);
}

#[test]
fn entry_applies_checks_floats_bytes_and_kind() {
    let (max, min) = (1.0, -1.0);
    assert!(valid_entry().applies(max, min));
    // The zero entry has equal seat bytes.
    assert!(!Entry::default().applies(max, min));
    let mut e = valid_entry();
    e.set_u32(0x14, f32::NAN.to_bits());
    assert!(!e.applies(max, min));
    let mut e = valid_entry();
    e.set_u32(0xc, 2.0f32.to_bits());
    assert!(!e.applies(max, min));
    let mut e = valid_entry();
    e.set_u8(0x1d, 2);
    assert!(!e.applies(max, min));
    let mut e = valid_entry();
    e.set_u16(0x28, 9);
    assert!(!e.applies(max, min));
    // A kind other than 0 wants its target; an active look wants `+0x34`.
    let mut e = valid_entry();
    e.set_u16(0x28, 1);
    e.set_u32(0x2c, u32::MAX);
    assert!(!e.applies(max, min));
    e.set_u32(0x2c, 5);
    assert!(e.applies(max, min));
    let mut e = valid_entry();
    e.set_u32(0x50, 0.5f32.to_bits());
    e.set_u32(0x34, u32::MAX);
    assert!(!e.applies(max, min));
    e.set_u32(0x34, 3);
    assert!(e.applies(max, min));
}

#[test]
fn the_neutral_entry_keeps_words_4_and_8() {
    let mut e = valid_entry();
    e.0 = [0x55; super::ENTRY_SIZE];
    e.neutral();
    assert_eq!((e.u32_at(4), e.u32_at(8)), (0x5555_5555, 0x5555_5555));
    assert_eq!(
        (e.u32_at(0), e.u16_at(0x1e), e.u8_at(0x20), e.u32_at(0x30)),
        (0, 0xffff, 0xff, u32::MAX)
    );
    assert_eq!((e.u8_at(0x1c), e.u32_at(0x40)), (0, 0));
}

#[test]
fn entry_flags_edge_and_latch_follow_the_buttons() {
    let mut ps = PlayersState::default();
    let h = add_player(&mut ps, |_| {});
    let mut e = valid_entry();
    e.set_u32(0, 0x14);
    e.set_u8(0x1c, 1);
    let p = ps.players.get_mut(h).unwrap();
    p.set_u32(0x38, 0x4);
    apply_flags(p, &mut e);
    // `0x4` was held last tick, `0x10` is new; the held mask keeps `0x14 & 0x16100074`.
    assert_eq!(e.u32_at(0), 0x10);
    assert_eq!(p.u32_at(0x38), 0x14);
    // Bit 0 newly down: bit 2 of the flags, the latch's bit 0.
    assert_eq!(e.u8_at(0x1c) & 0xc, 4);
    assert_eq!(p.u8_at(0x3c) & 1, 1);
    // Released next tick: bit 3 set, the latch clears.
    let mut e2 = valid_entry();
    apply_flags(p, &mut e2);
    assert_eq!(e2.u8_at(0x1c) & 0xc, 8);
    assert_eq!(p.u8_at(0x3c) & 1, 0);
}

#[test]
fn the_coop_trio_reads_the_engine_and_starts_once() {
    let mut env = Env {
        mode: 1,
        coop: true,
        difficulty: 1,
        ..Env::default()
    };
    assert!(leaves::coop_game(&env));
    assert!(leaves::coop_respawns(&env));
    env.difficulty = 3;
    assert!(!leaves::coop_respawns(&env));
    env.difficulty = 0;
    env.no_coop_respawn = true;
    assert!(!leaves::coop_respawns(&env));
    assert!(leaves::coop_respawns(&Env {
        mode: 2,
        no_coop_respawn: true,
        ..Env::default()
    }));
    assert!(!leaves::coop_game(&Env {
        mode: 2,
        coop: true,
        ..Env::default()
    }));
    let mut g = vec![0u8; 0x130];
    leaves::coop_start(&mut g, &env);
    assert_eq!((g[0x9e], g[0x9f]), (1, 0));
    assert_eq!(i32::from_le_bytes(g[0xa0..0xa4].try_into().unwrap()), 90);
    g[0xa0] = 7;
    leaves::coop_start(&mut g, &env);
    assert_eq!(g[0xa0], 7);
}

#[test]
fn spectate_stamps_then_times_out() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(1);
    let target = add_player(&mut ps, |p| p.set_u8(0xc4, 1));
    let me = add_player(&mut ps, |p| p.set_u32(0x1b0, target.raw()));
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    let mut env = Env {
        rate: 2,
        tick: 100,
        ..Env::default()
    };
    assert_eq!(leaves::spectate(&mut st, &env, me), Some(target.raw()));
    let p = st.player(me).unwrap();
    assert_eq!((p.u16_at(2) & 0x1000, p.u32_at(0x190)), (0x1000, 100));
    env.tick = 119;
    assert_eq!(leaves::spectate(&mut st, &env, me), Some(target.raw()));
    env.tick = 120;
    assert_eq!(leaves::spectate(&mut st, &env, me), None);
    assert_eq!(st.player(me).unwrap().u32_at(0x190), 100);
    // A target that is gone clears the bit and the stamp.
    st.player_mut(me).unwrap().set_u32(0x1b0, 0x1234_5678);
    st.player_mut(me).unwrap().set_u8(3, 0x10);
    assert_eq!(leaves::spectate(&mut st, &env, me), None);
    let p = st.player(me).unwrap();
    assert_eq!((p.u8_at(3), p.u32_at(0x190)), (0, 0));
}

/// Seams that log the call and answer from a script.
#[derive(Default)]
struct Log {
    calls: Vec<String>,
    spawn_ok: Vec<bool>,
    /// The unit `user_entry` and `reply_c` each leave in the player's `+0x2c`.
    next_units: Vec<u32>,
    /// The units `reply_c` and `reply_d` were handed.
    reply_units: Vec<u32>,
    /// The jetpack cheat the seams answer, and the entry flags (`+0`)
    /// `reply_c` and `reply_d` were handed.
    jetpack: bool,
    reply_flags: Vec<u32>,
}

impl Log {
    fn note(&mut self, s: impl Into<String>) {
        self.calls.push(s.into());
    }

    /// The next scripted unit, when there is one, into the player's `+0x2c`.
    fn change_unit(&mut self, st: &mut Stores<'_>, p: Handle) {
        if self.next_units.is_empty() {
            return;
        }
        let unit = self.next_units.remove(0);
        if let Some(player) = st.player_mut(p) {
            player.set_u32(0x2c, unit);
        }
    }
}

impl BeforeSeams for Log {
    type Error = Infallible;

    fn jetpack(&self) -> bool {
        self.jetpack
    }

    async fn prologue(&mut self, _: &mut Stores<'_>) -> Result<(), Infallible> {
        self.note("prologue");
        Ok(())
    }
    async fn spawn_ok(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<bool, Infallible> {
        self.note(format!("spawn_ok {}", p.index()));
        Ok(if self.spawn_ok.is_empty() {
            true
        } else {
            self.spawn_ok.remove(0)
        })
    }
    async fn respawn_a(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<(), Infallible> {
        self.note(format!("respawn_a {}", p.index()));
        Ok(())
    }
    async fn spawn_at(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<(), Infallible> {
        self.note(format!("spawn_at {}", p.index()));
        Ok(())
    }
    async fn spawn_done(&mut self, _: &mut Stores<'_>) -> Result<(), Infallible> {
        self.note("spawn_done");
        Ok(())
    }
    async fn coop_walk(&mut self, _: &mut Stores<'_>) -> Result<(), Infallible> {
        self.note("coop_walk");
        Ok(())
    }
    async fn display_test(&mut self, _: &mut Stores<'_>) -> Result<bool, Infallible> {
        self.note("display_test");
        Ok(false)
    }
    async fn hud_flags(&mut self, _: &mut Stores<'_>) -> Result<(), Infallible> {
        self.note("hud_flags");
        Ok(())
    }
    async fn no_body(&mut self, _: &mut Stores<'_>, unit: u32) -> Result<(), Infallible> {
        self.note(format!("no_body {unit:#x}"));
        Ok(())
    }
    async fn user_entry(
        &mut self,
        st: &mut Stores<'_>,
        p: Handle,
        _: &mut Entry,
    ) -> Result<(), Infallible> {
        self.note(format!("user_entry {}", p.index()));
        self.change_unit(st, p);
        Ok(())
    }
    async fn reply_c(
        &mut self,
        st: &mut Stores<'_>,
        p: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> Result<(), Infallible> {
        self.note(format!("reply_c {}", p.index()));
        self.reply_units.push(unit);
        self.reply_flags.push(entry.u32_at(0));
        self.change_unit(st, p);
        Ok(())
    }
    async fn reply_d(
        &mut self,
        _: &mut Stores<'_>,
        p: Handle,
        unit: u32,
        entry: &mut Entry,
    ) -> Result<(), Infallible> {
        self.note(format!("reply_d {}", p.index()));
        self.reply_units.push(unit);
        self.reply_flags.push(entry.u32_at(0));
        Ok(())
    }
    async fn may_mark(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<bool, Infallible> {
        self.note(format!("may_mark {}", p.index()));
        Ok(true)
    }
    async fn mark(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<(), Infallible> {
        self.note(format!("mark {}", p.index()));
        Ok(())
    }
    async fn client_mark(
        &mut self,
        _: &mut Stores<'_>,
        p: Handle,
        found: u32,
    ) -> Result<(), Infallible> {
        self.note(format!("client_mark {} {found:#x}", p.index()));
        Ok(())
    }
    async fn local_mark(&mut self, _: &mut Stores<'_>, found: u32) -> Result<(), Infallible> {
        self.note(format!("local_mark {found:#x}"));
        Ok(())
    }
}

impl AfterSeams for Log {
    type Error = Infallible;

    async fn controls(
        &mut self,
        _: &mut Stores<'_>,
        unit: u32,
        control: u32,
    ) -> Result<(), Infallible> {
        self.note(format!("controls {unit:#x} {control:#x}"));
        Ok(())
    }
    async fn holds(&mut self, _: &mut Stores<'_>, unit: u32) -> Result<bool, Infallible> {
        self.note(format!("holds {unit:#x}"));
        Ok(true)
    }
    async fn death_reply(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<(), Infallible> {
        self.note(format!("death_reply {}", p.index()));
        Ok(())
    }
    async fn fade(&mut self, _: &mut Stores<'_>, slot: u32, amount: f32) -> Result<(), Infallible> {
        self.note(format!("fade {slot:#x} {amount:.3}"));
        Ok(())
    }
    async fn entity_flags(
        &mut self,
        _: &mut Stores<'_>,
        index: u32,
        flags: u32,
    ) -> Result<(), Infallible> {
        self.note(format!("entity_flags {index} {flags:#x}"));
        Ok(())
    }
    async fn clear_slot_record(&mut self, _: &mut Stores<'_>, slot: u32) -> Result<(), Infallible> {
        self.note(format!("clear_slot_record {slot}"));
        Ok(())
    }
    async fn timers(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<(), Infallible> {
        self.note(format!("timers {}", p.index()));
        Ok(())
    }
    async fn inside(&mut self, _: &mut Stores<'_>, id: u32, unit: u32) -> Result<bool, Infallible> {
        self.note(format!("inside {id:#x} {unit:#x}"));
        Ok(id == 0xffff_fffe)
    }
    async fn switch(&mut self, _: &mut Stores<'_>, word: u16) -> Result<(), Infallible> {
        self.note(format!("switch {word:#x}"));
        Ok(())
    }
    async fn step(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<(), Infallible> {
        self.note(format!("step {}", p.index()));
        Ok(())
    }
    async fn slot_step(&mut self, _: &mut Stores<'_>, p: Handle) -> Result<(), Infallible> {
        self.note(format!("slot_step {}", p.index()));
        Ok(())
    }
}

#[test]
fn before_picks_among_waiting_players_with_one_draw_each() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let waiting = |p: &mut Player| p.set_u16(2, 1);
    add_player(&mut ps, waiting);
    add_player(&mut ps, waiting);
    let env = Env {
        mode: 2,
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    let next = 7u32.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    let first = ((next >> 16) % 2) as usize;
    let order = [first, 1 - first];
    // Step 1 asks both, step 2 draws once (two left), then none is left to draw for.
    let mut want = vec![
        "prologue".to_string(),
        "spawn_ok 0".into(),
        "spawn_ok 1".into(),
    ];
    for i in order {
        want.extend([
            format!("spawn_ok {i}"),
            format!("spawn_at {i}"),
            "spawn_done".to_string(),
        ]);
    }
    want.push("coop_walk".into());
    assert_eq!(log.calls, want);
    assert_eq!(rng.state(), next);
}

#[test]
fn before_sets_the_respawn_timer_of_a_player_who_cannot_spawn_yet() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let h = add_player(&mut ps, |p| p.set_u16(2, 1 | 8));
    let env = Env {
        mode: 2,
        respawn_delay: 5,
        rate: 30,
        ..Env::default()
    };
    let mut log = Log {
        spawn_ok: vec![true, false],
        ..Log::default()
    };
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(
        log.calls,
        ["prologue", "spawn_ok 0", "spawn_ok 0", "coop_walk"]
    );
    assert_eq!(st.player(h).unwrap().u32_at(0x164), 150);
    assert_eq!(rng.state(), 7);
}

#[test]
fn before_a_client_never_spawns_and_campaign_starts_the_coop_respawn() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    add_player(&mut ps, |p| p.set_u16(2, 1));
    let env = Env {
        mode: 2,
        machine: 4,
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(log.calls, ["prologue", "respawn_a 0", "coop_walk"]);
    let env = Env {
        mode: 1,
        coop: true,
        rate: 30,
        ..Env::default()
    };
    let mut log = Log::default();
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(log.calls, ["prologue", "coop_walk"]);
    assert_eq!(st.globals()[0x9e], 1);
}

#[test]
fn before_copies_the_parents_team_to_the_player() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let top = add_object(&mut objects, |b| {
        b[0x2c..0x2e].copy_from_slice(&5u16.to_le_bytes())
    });
    let unit = add_object(&mut objects, |b| {
        b[0x14..0x18].copy_from_slice(&top.raw().to_le_bytes())
    });
    let h = add_player(&mut ps, |p| p.set_u32(0x2c, unit.raw()));
    let none = add_player(&mut ps, |p| p.set_u32(0x30, top.raw()));
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(before::run(&mut st, &Env::default(), &mut Log::default())).unwrap();
    assert_eq!(st.player(h).unwrap().u16_at(0x2a), 5);
    assert_eq!(st.player(none).unwrap().u16_at(0x2a), 5);
}

fn entries_for(slot: usize, e: Entry) -> Vec<Entry> {
    let mut v = vec![Entry::default(); super::ENTRIES];
    v[slot] = e;
    v
}

#[test]
fn before_the_unit_path_applies_the_entry_then_hands_it_to_the_guest() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let unit = add_object(&mut objects, |b| b[0x134] = 1);
    let h = add_player(&mut ps, |p| p.set_u32(0x2c, unit.raw()));
    let mut e = valid_entry();
    e.set_u8(0x1d, 1);
    e.set_u32(0, 0x4);
    let env = Env {
        mask: 1,
        entries: entries_for(0, e),
        display_shown: true,
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(
        log.calls,
        [
            "prologue",
            "coop_walk",
            "hud_flags",
            "user_entry 0",
            "reply_c 0",
            "reply_d 0"
        ]
    );
    assert_eq!(st.player(h).unwrap().u32_at(0x38), 0x4);
    // `[G+6]` set: an unowned body is reported and nothing else runs.
    st.globals_mut()[6] = 1;
    st.object_mut(unit.raw()).unwrap().body[0x12c..0x130].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut log = Log::default();
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(
        log.calls,
        [
            "prologue",
            "coop_walk",
            "hud_flags",
            format!("no_body {:#x}", unit.raw()).as_str()
        ]
    );
    assert!(st.touched.contains(&unit));
}

/// Retail reloads the player's unit (`P+0x2c`) for `14f820` (`14d7cd`) and
/// again for `1505f0` (`14d7dc`): each takes the unit the call before it
/// left, not the one the path started with.
#[test]
fn before_the_unit_path_reads_the_unit_again_for_each_reply() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let unit = add_object(&mut objects, |b| b[0x134] = 1);
    let h = add_player(&mut ps, |p| p.set_u32(0x2c, unit.raw()));
    let env = Env { mask: 1, entries: entries_for(0, valid_entry()), ..Env::default() };
    let mut log = Log { next_units: vec![0xe300_0007, u32::MAX], ..Log::default() };
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(log.calls, ["prologue", "coop_walk", "user_entry 0", "reply_c 0", "reply_d 0"]);
    assert_eq!(log.reply_units, [0xe300_0007, u32::MAX]);
    assert_eq!(st.player(h).unwrap().u32_at(0x2c), u32::MAX);
}

/// The jetpack cheat on a unit path: the held pair (LT's grenade bit 26, RT's
/// fire bit 16) becomes thrust before `14f6f0` makes bit 26 a press, so no
/// reader sees a throw or a shot; a unit in a seat, or the cheat off, keeps
/// retail's flags.
#[test]
fn before_the_jetpack_turns_both_triggers_into_thrust_before_any_reader() {
    // One tick of the entry with flags `held`: what the replies were handed
    // and the player's held flags (`+0x38`) after.
    let run = |jetpack: bool, parent: u32| {
        let mut ps = PlayersState::default();
        let mut objects = ObjectTable::default();
        let mut rng = Rng::new(7);
        let unit = add_object(&mut objects, |b| {
            b[0x134] = 1;
            b[0x14..0x18].copy_from_slice(&parent.to_le_bytes());
        });
        let h = add_player(&mut ps, |p| p.set_u32(0x2c, unit.raw()));
        let mut e = valid_entry();
        e.set_u32(0, 0x0421_0040);
        let env = Env { mask: 1, entries: entries_for(0, e), ..Env::default() };
        let mut log = Log { jetpack, ..Log::default() };
        let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
        block_on(before::run(&mut st, &env, &mut log)).unwrap();
        (log.reply_flags, st.player(h).unwrap().u32_at(0x38))
    };
    assert_eq!(run(true, u32::MAX), (vec![0x440, 0x440], 0x40), "thrust, and nothing of LT held");
    assert_eq!(run(true, 0xe300_0001), (vec![0x0421_0040; 2], 0x0400_0040), "in a seat");
    assert_eq!(run(false, u32::MAX), (vec![0x0421_0040; 2], 0x0400_0040), "off: retail");
}

#[test]
fn flag_unit_marks_the_unit_and_every_parent_and_stops_at_a_marked_unit() {
    let mut objects = ObjectTable::default();
    let (mut ps, mut rng) = (PlayersState::default(), Rng::new(7));
    let top = add_object(&mut objects, |_| {});
    let mid = add_object(&mut objects, |b| b[0x14..0x18].copy_from_slice(&top.raw().to_le_bytes()));
    let unit = add_object(&mut objects, |b| b[0x14..0x18].copy_from_slice(&mid.raw().to_le_bytes()));
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    leaves::flag_unit(&mut st, unit.raw());
    for h in [top, mid, unit] {
        assert_eq!(st.object(h.raw()).unwrap().flags, 3);
    }
    // A marked unit ends it at once: its parent's flag is left as set.
    st.object_mut(top.raw()).unwrap().flags = 1;
    leaves::flag_unit(&mut st, unit.raw());
    assert_eq!(st.object(top.raw()).unwrap().flags, 1);
    // None and a slot with no object are left.
    leaves::flag_unit(&mut st, u32::MAX);
}

#[test]
fn before_the_no_unit_path_marks_a_spectated_player_once() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let target = add_player(&mut ps, |p| p.set_u8(0xc4, 1));
    let me = add_player(&mut ps, |p| {
        p.set_u32(0x1b0, target.raw());
        p.set_u16(0x28, 0);
        p.set_u16(2, 0x400);
    });
    let mut e = valid_entry();
    e.set_u8(0x1c, 2);
    let env = Env {
        mask: 2,
        entries: entries_for(1, e),
        rate: 30,
        tick: 5,
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    let found = format!("{:#x}", target.raw());
    assert_eq!(
        log.calls,
        [
            "prologue",
            "coop_walk",
            "may_mark 1",
            "mark 1",
            format!("local_mark {found}").as_str()
        ]
    );
    // Bit 9 is set, then the request (bit 10, byte 3 bit 2) is consumed.
    assert_eq!(st.player(me).unwrap().u16_at(2) & 0x600, 0x200);
    // A client sends the mark instead.
    let env = Env { machine: 4, ..env };
    st.player_mut(me).unwrap().set_u16(2, 0x400);
    let mut log = Log::default();
    block_on(before::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(log.calls[4], format!("client_mark 1 {found}"));
    // Without the entry's bit 1 the player's bit 9 clears and bit 10 sets.
    let mut e = valid_entry();
    e.set_u8(0x1c, 0);
    let env = Env {
        entries: entries_for(1, e),
        ..env
    };
    st.player_mut(me).unwrap().set_u16(2, 0x200);
    block_on(before::run(&mut st, &env, &mut Log::default())).unwrap();
    assert_eq!(st.player(me).unwrap().u16_at(2) & 0x600, 0x400);
}

#[test]
fn after_the_counters_run_without_a_unit() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let h = add_player(&mut ps, |p| {
        p.set_u8(0x3e, 9);
        p.set_u8(0x3f, 3);
        p.set_u8(0x40, 0xff);
        p.set_u32(0x16c, 2);
        p.set_u16(0x180, 1);
        p.set_u8(3, 8);
    });
    let env = Env::default();
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    let p = st.player(h).unwrap();
    assert_eq!((p.u8_at(0x3e), p.u8_at(0x3f), p.u8_at(0x40)), (0, 2, 0xff));
    assert_eq!((p.u32_at(0x16c), p.u16_at(0x180), p.u8_at(3)), (1, 0, 0));
    assert_eq!(log.calls, ["entity_flags 0 0x100", "step 0"]);
    // The timer's last tick reports the entity and clears the slot's record.
    st.player_mut(h).unwrap().set_u16(0x28, 3);
    let mut log = Log::default();
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(
        log.calls,
        [
            "entity_flags 0 0x8",
            "clear_slot_record 3",
            "step 0",
            "slot_step 0"
        ]
    );
}

#[test]
fn after_a_held_unit_counts_up_and_sets_the_flag_past_the_limit() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let unit = add_object(&mut objects, |_| {});
    let h = add_player(&mut ps, |p| {
        p.set_u32(0x2c, unit.raw());
        p.set_u8(0x3e, 1);
        p.set_u8(3, 0x20);
    });
    // Rate 2: the limit is `fistp(1.0)` = 1, so a count of 2 flags the unit.
    let env = Env {
        rate: 2,
        tick: 1,
        session_control: 0x77,
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    let u = format!("{:#x}", unit.raw());
    assert_eq!(
        log.calls,
        [
            format!("controls {u} 0x77"),
            format!("holds {u}"),
            "timers 0".into(),
            "step 0".into()
        ]
    );
    assert_eq!(st.player(h).unwrap().u8_at(0x3e), 2);
    assert_eq!(st.player(h).unwrap().u8_at(3) & 0x20, 0);
    assert_eq!(st.object(unit.raw()).unwrap().body[0x10a] & 0x20, 0x20);
    assert!(st.touched.contains(&unit));
    // `b7360` marked the unit's header.
    assert_eq!(st.object(unit.raw()).unwrap().flags, 3);
}

#[test]
fn after_the_death_timer_replies_once_then_clears_the_bit_off_a_client() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let unit = add_object(&mut objects, |_| {});
    let h = add_player(&mut ps, |p| {
        p.set_u32(0x2c, unit.raw());
        p.set_u8(2, 4);
        p.set_u16(0x28, 1);
        p.set_u32(0x16c, 2);
    });
    // One second a tick: the count 3 makes `x` 3.0, the reply and the end of the fade.
    let env = Env {
        tick: 1,
        tick_seconds: 1.0,
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(
        log.calls,
        [
            "death_reply 0",
            "clear_slot_record 1",
            "timers 0",
            "step 0",
            "slot_step 0"
        ]
    );
    assert_eq!(st.player(h).unwrap().u8_at(2) & 4, 0);
    // A client sends no reply and keeps the bit.
    st.player_mut(h).unwrap().set_u8(2, 4);
    st.player_mut(h).unwrap().set_u32(0x16c, 2);
    let env = Env { machine: 4, ..env };
    let mut log = Log::default();
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    assert!(!log.calls.iter().any(|c| c.starts_with("death_reply")));
    assert!(log.calls.iter().any(|c| c == "clear_slot_record 1"));
    assert_eq!(st.player(h).unwrap().u8_at(2) & 4, 4);
    // Under 3.0 the slot fades by a third of the progress.
    st.player_mut(h).unwrap().set_u32(0x16c, 1);
    let mut log = Log::default();
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    assert!(log.calls.iter().any(|c| c == "fade 0x1 0.667"));
}

#[test]
fn after_a_unit_inside_a_volume_marks_the_pending_switch_and_ages_it() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let unit = add_object(&mut objects, |_| {});
    let h = add_player(&mut ps, |p| p.set_u32(0x2c, unit.raw()));
    let env = Env {
        tick: 1,
        record_kind: 4,
        switch_records: vec![
            SwitchRecord {
                id: 1,
                kind: 4,
                word: 0x11,
            },
            SwitchRecord {
                id: 0xfffe,
                kind: 4,
                word: 0x22,
            },
            SwitchRecord {
                id: 0xfffe,
                kind: 5,
                word: 0x33,
            },
        ],
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    let u = format!("{:#x}", unit.raw());
    assert_eq!(
        log.calls,
        [
            "timers 0".to_string(),
            format!("inside 0x1 {u}"),
            format!("inside 0xfffffffe {u}"),
            "switch 0x22".into(),
            "step 0".into()
        ]
    );
    let g = st.globals().to_vec();
    // Record 1, aged once by the phase's last step.
    assert_eq!(u16::from_le_bytes([g[0xa4], g[0xa5]]), 1);
    assert_eq!(u16::from_le_bytes([g[0xa6], g[0xa7]]), 1);
    assert_eq!(
        u32::from_le_bytes(g[0xa8..0xac].try_into().unwrap()),
        h.raw()
    );
    // The age passes 12 and the record clears.
    for _ in 0..12 {
        block_on(after::run(&mut st, &Env::default(), &mut Log::default())).unwrap();
    }
    let g = st.globals();
    assert_eq!(
        u32::from_le_bytes(g[0xa8..0xac].try_into().unwrap()),
        u32::MAX
    );
    assert_eq!(u16::from_le_bytes([g[0xa6], g[0xa7]]), 0);
}

#[test]
fn a_parent_with_bit_18_stops_the_switch_walk() {
    let mut ps = PlayersState::default();
    let mut objects = ObjectTable::default();
    let mut rng = Rng::new(7);
    let top = add_object(&mut objects, |b| {
        b[4..8].copy_from_slice(&(1u32 << 0x12).to_le_bytes())
    });
    let unit = add_object(&mut objects, |b| {
        b[0x14..0x18].copy_from_slice(&top.raw().to_le_bytes())
    });
    add_player(&mut ps, |p| p.set_u32(0x2c, unit.raw()));
    let env = Env {
        tick: 1,
        record_kind: 4,
        switch_records: vec![SwitchRecord {
            id: 0xfffe,
            kind: 4,
            word: 1,
        }],
        ..Env::default()
    };
    let mut log = Log::default();
    let mut st = Stores::new(&mut ps, &mut objects, &mut rng);
    block_on(after::run(&mut st, &env, &mut log)).unwrap();
    assert_eq!(log.calls, ["timers 0", "step 0"]);
}

#[test]
fn the_held_count_and_counters_are_retails() {
    assert_eq!(after::held_count(0, 0, 0, true), 1);
    assert_eq!(after::held_count(1, 0, 0, true), 0);
    assert_eq!(after::held_count(1, 0, 5, true), 6);
    assert_eq!(after::held_count(1, 0, 0xfe, true), 0xfe);
    assert_eq!(after::held_count(0, 0, 5, false), 0);
    assert_eq!(after::held_limit(30), 15);
    assert_eq!(after::count_down(0xff), 0xff);
    assert_eq!(after::count_down(0), 0);
    assert_eq!(after::count_down(3), 2);
}
