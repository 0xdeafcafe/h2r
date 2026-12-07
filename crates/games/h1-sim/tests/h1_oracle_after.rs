//! Oracle level 4, slice 15 (docs/games/h1/physics.md, "Oracle"): the
//! after stages of `0x4c980` (`h1_sim::biped::after`), Halo 1's against
//! the port, tick by tick and bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_after)'`
//!
//! Each case scripts the biped's words, writes them to both sides, calls
//! one routine on the interpreter and the port's function, and compares
//! every word of the biped (with the words slice 15 adds: the action
//! ticks, the settle counter, the ragdoll bytes, the probe tick), the
//! requests, the local random's seed (`0x2e3648`) and what each side asked
//! of the host, in order. The host's routines are answered on the
//! interpreter and recorded: the effects `0x4af60`, the ragdoll pass
//! `0x4dec0`, the AI's probe `0x49170` (no hit) and reaction `0x46c00`,
//! the removal `0x8dc60`.

#[allow(dead_code)]
mod oracle;

use h1_map::H1Map;
use h1_sim::biped::{self, Biped, Definition, Requests, Stages, after};
use h1_sim::world::World;
use oracle::biped::{self as scene, BipedScene, REQUESTS};
use oracle::rig::{self, Hook, say};
use oracle::{HANDLE, OBJECT};

const LIMP: u32 = 0x0004_a9f0;
const AIRBORNE: u32 = 0x0004_8e10;
const ACTION: u32 = 0x0004_b410;
const SETTLE: u32 = 0x0004_b3a0;
const FOOTSTEPS: u32 = 0x0004_b000;
const ACTOR_FALL: u32 = 0x0004_9280;
const OUT_OF_WORLD: u32 = 0x0004_93e0;
/// The host's routines the stages call.
const EFFECT: u32 = 0x0004_af60;
const RAGDOLL: u32 = 0x0004_dec0;
const PROBE: u32 = 0x0004_9170;
const AI_FALL: u32 = 0x0004_6c00;
const REMOVE: u32 = 0x0008_dc60;
/// The local random's seed cell.
const SEED: u32 = 0x002e_3648;
/// The game time block's cell (`+0x0c` the tick) and a block for it.
const TIME_CELL: u32 = 0x002f_8ca0;
const TIME: u32 = 0x0200_b000;
/// The cells `0x493e0` and `0x4b410` read.
const KILL_CELL: u32 = 0x002f_9110;
const QUIET_CELL: u32 = 0x002f_9138;
const QUIET: u32 = 0x0200_b100;

/// The words slice 15 adds to the frame, by object offset.
const ACTION_TICKS: u32 = 0x428;
const PROBE_TIME: u32 = 0x450;
const SETTLE_TICKS: u32 = 0x45b;
const MELEE: u32 = 0x45d;
const RAGDOLL_BYTES: u32 = 0x47c;
const LOCATION: u32 = 0x4c;
const ANIMATION: u32 = 0x80;

/// The port's host: what the stages asked, in order.
#[derive(Default)]
struct Rec(Vec<String>);

impl Stages for Rec {
    fn seated(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Ok(())
    }
    fn physics(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests, _: &mut dyn World) -> Result<(), &'static str> {
        Ok(())
    }
    fn after(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Ok(())
    }
    fn animation(&mut self, _: &mut Biped, _: &Requests) -> Result<bool, &'static str> {
        Ok(false)
    }
    fn actor_jump(&mut self, _: u32, _: f32, _: bool, _: &mut [f32; 3]) {}
    fn jump_effect(&mut self, _: u16) {}
    fn contact_effect(&mut self, effect: u16, contact: u16) {
        self.0.push(format!("effect {effect} {contact}"));
    }
    fn ragdoll(&mut self, _: &Biped) {
        self.0.push("ragdoll".into());
    }
    fn melee_start(&mut self, _: &Biped) -> Option<[u8; 2]> {
        None
    }
    fn melee_strike(&mut self, _: &Biped) {}
    fn actor_fall(&mut self, _: &Biped, _: u32) {
        self.0.push("actor fall".into());
    }
    fn remove(&mut self, _: &Biped) {
        self.0.push("remove".into());
    }
    fn vehicle_callout(&mut self, _: &Biped, _: u32) {}
    fn exit_seat(&mut self, _: &Biped) {}
    fn eject(&mut self, _: &Biped) {}
}

/// The scene with the cells the stages read.
fn scene(image: &'static rig::H1Image, map: &H1Map, name: &str) -> (BipedScene, Definition) {
    let (tag, def) = scene::definition(map, name);
    let mut s = BipedScene::new(image, map, tag, 0x027f);
    let m = &mut s.machine.mem;
    m.put_u32(TIME_CELL, TIME);
    m.put_u32(QUIET_CELL, QUIET);
    m.put(QUIET + 9, &[0]);
    m.put_u32(KILL_CELL, 0);
    (s, def)
}

/// Writes the slice 15 words of `b` (the rest through [`BipedScene::put`]).
fn put(s: &mut BipedScene, b: &Biped) {
    s.put(b);
    let f = &b.frame;
    let m = &mut s.machine.mem;
    m.put(OBJECT + ACTION_TICKS, &f.action_ticks);
    m.put_u32(OBJECT + PROBE_TIME, f.probe_time);
    m.put(OBJECT + SETTLE_TICKS, &[f.settle_ticks]);
    m.put(OBJECT + MELEE, &f.melee);
    m.put(OBJECT + RAGDOLL_BYTES, &f.ragdoll);
    let flags = m.u32(OBJECT + biped::at::OBJECT_FLAGS) & !(1 << 21);
    m.put_u32(OBJECT + biped::at::OBJECT_FLAGS, flags | (u32::from(f.outside) << 21));
    m.put(OBJECT + LOCATION, &0u16.to_le_bytes());
    // No animation: `0x4b000` plays no footstep.
    m.put(OBJECT + ANIMATION, &u16::MAX.to_le_bytes());
    m.put_u32(TIME + 0x0c, f.game_time);
    m.put_u32(SEED, f.local_seed);
}

/// Every word the interpreter holds, the slice 15 words with them; the
/// frame's words neither the rig nor the routines hold are the port's.
fn get(s: &mut BipedScene, port: &Biped) -> Biped {
    let g = s.get();
    let mut b = *port;
    b.state = g.state;
    let (f, o) = (&mut b.frame, &g.frame);
    f.position = o.position;
    f.velocity = o.velocity;
    f.forward = o.forward;
    f.up = o.up;
    f.angular = o.angular;
    f.desired_facing = o.desired_facing;
    f.throttle = o.throttle;
    f.at_rest = o.at_rest;
    f.rest_ticks = o.rest_ticks;
    f.limp = o.limp;
    f.parented = o.parented;
    f.actors = o.actors;
    f.unit_flags = o.unit_flags;
    f.control_flags = o.control_flags;
    f.player = o.player;
    f.animation_turn = o.animation_turn;
    f.animation_state = o.animation_state;
    f.stun = o.stun;
    let m = &mut s.machine.mem;
    let mut two = [0u8; 2];
    m.read_into(OBJECT + ACTION_TICKS, &mut two);
    b.frame.action_ticks = two;
    b.frame.probe_time = m.u32(OBJECT + PROBE_TIME);
    let mut one = [0u8];
    m.read_into(OBJECT + SETTLE_TICKS, &mut one);
    b.frame.settle_ticks = one[0];
    m.read_into(OBJECT + MELEE, &mut two);
    b.frame.melee = two;
    m.read_into(OBJECT + RAGDOLL_BYTES, &mut two);
    b.frame.ragdoll = two;
    b.frame.local_seed = m.u32(SEED);
    b
}

/// Runs `entry` on the interpreter with the requests `r` and the host
/// answered; what it asked, and the requests it left.
fn call(s: &mut BipedScene, entry: u32, args: &[u32], regs: &[(usize, u32)], r: Requests) -> (Vec<String>, Requests) {
    s.machine.mem.put(REQUESTS, &r);
    let mut asked = Vec::new();
    let res = s.machine.call(entry, args, regs, &mut |pc, cpu, mem| match pc {
        EFFECT => {
            let esp = cpu.gpr[4];
            asked.push(format!("effect {} {}", mem.u32(esp + 4) as u16, mem.u32(esp + 8) as u16));
            Hook::Answer { eax: 0, pop: 8, st0: None }
        }
        RAGDOLL => {
            asked.push("ragdoll".into());
            Hook::Answer { eax: 0, pop: 4, st0: None }
        }
        PROBE => Hook::Answer { eax: u32::MAX, pop: 8, st0: None },
        AI_FALL => {
            asked.push("actor fall".into());
            Hook::Answer { eax: 0, pop: 4, st0: None }
        }
        REMOVE => {
            asked.push("remove".into());
            Hook::Answer { eax: 0, pop: 0, st0: None }
        }
        _ => Hook::Run,
    });
    if let Err(e) = res {
        panic!("{entry:#x} on the interpreter: {e}");
    }
    let mut out = [0u8; 2];
    s.machine.mem.read_into(REQUESTS, &mut out);
    (asked, out)
}

/// One routine of the after stages and the port's function for it.
#[derive(Clone, Copy)]
enum Routine {
    Limp,
    Airborne,
    Action,
    Settle,
    Footsteps,
    ActorFall,
    OutOfWorld,
}

fn step(s: &mut BipedScene, def: &Definition, which: Routine, port: &mut Biped, r: &mut Requests) -> Vec<String> {
    let mut rec = Rec::default();
    let r0 = *r;
    let (asked, out) = match which {
        Routine::Limp => {
            after::limp(port, def, r, &mut rec);
            call(s, LIMP, &[], &[(0, HANDLE), (7, REQUESTS)], r0)
        }
        Routine::Airborne => {
            after::airborne(port, def, r);
            call(s, AIRBORNE, &[REQUESTS], &[(7, HANDLE)], r0)
        }
        Routine::Action => {
            after::action(port, &biped::Globals::default(), r, &mut rec);
            call(s, ACTION, &[REQUESTS], &[(0, HANDLE)], r0)
        }
        Routine::Settle => {
            after::settle(port, &mut rec);
            call(s, SETTLE, &[REQUESTS], &[(0, HANDLE)], r0)
        }
        Routine::Footsteps => {
            after::footsteps(port, &mut rec);
            call(s, FOOTSTEPS, &[], &[(0, HANDLE)], r0)
        }
        Routine::ActorFall => {
            after::actor_fall(port, def, &mut rec);
            call(s, ACTOR_FALL, &[HANDLE], &[], r0)
        }
        Routine::OutOfWorld => {
            after::out_of_world(port, &biped::Globals::default(), &mut rec);
            call(s, OUT_OF_WORLD, &[], &[(1, HANDLE)], r0)
        }
    };
    assert_eq!(out, *r, "the requests differ");
    assert_eq!(asked, rec.0, "the host was asked differently");
    asked
}

/// A case: a routine run `ticks` times on a scripted biped. The port's
/// biped is written to the interpreter before each tick (the requests
/// too), so each tick compares one call.
fn run(image: &'static rig::H1Image, map: &H1Map, name: &str, which: Routine, start: Biped, ticks: usize, script: &dyn Fn(usize, &mut Biped)) {
    let (mut s, def) = scene(image, map, name);
    let mut port = start;
    let mut asked = 0usize;
    for tick in 0..ticks {
        script(tick, &mut port);
        let mut r: Requests = [0x7f, (tick % 2) as u8];
        put(&mut s, &port);
        // The interpreter runs on the written words, the port on its own.
        asked += step(&mut s, &def, which, &mut port, &mut r).len();
        let oracle = get(&mut s, &port);
        assert_eq!(oracle, port, "{name}: tick {tick}: the words differ\noracle {oracle:?}\nport   {port:?}");
    }
    say(format!("{name}: {ticks} ticks bit for bit; the host asked {asked} times; {} interpreter steps", s.machine.steps));
}

fn standing() -> Biped {
    let mut b = Biped { frame: biped::Frame::default(), state: h1_sim::state::BipedState::default() };
    b.frame.animation_state = 1;
    b
}

const CYBORG: &str = "characters\\cyborg\\cyborg";

/// The first disc `bipd` whose flags hold `bit`, on the maps tried.
fn with_flag(image: &'static rig::H1Image, bit: u32) -> Option<(H1Map, String)> {
    for m in ["a10", "a30", "b30", "c10", "c40", "d20", "d40"] {
        let map = oracle::tags::open_map(image, m);
        let names: Vec<String> = map.tags().iter().filter(|t| t.group == oracle::tags::group(b"bipd")).map(|t| t.name.clone()).collect();
        if let Some(n) = names.into_iter().find(|n| scene::definition(&map, n).1.flags & bit != 0) {
            return Some((map, n));
        }
    }
    None
}

/// A long fall: the airborne request after three ticks, and for a `bipd`
/// that tumbles (flag bit 8) the kick through the local random and the
/// turn `0x47f40`, upright and tipped over.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_after_airborne_tumbles() {
    let Some(image) = rig::image() else { return };
    let (map, name) = with_flag(image, after::tag_flag::TUMBLES).unwrap_or_else(|| {
        say("no disc bipd tumbles: the cyborg's fall only".into());
        (oracle::tags::open_map(image, "a10"), CYBORG.to_string())
    });
    let mut start = standing();
    start.state.flags = biped::flag::AIRBORNE;
    start.frame.local_seed = 0x1234_5678;
    let script = |t: usize, b: &mut Biped| {
        b.state.airborne_ticks = (t % 12) as u8;
        b.frame.animation_turn = match t % 9 {
            0 => 0x27,
            1 => 0x14,
            2 => 0x1f,
            _ => 0,
        };
        if t % 15 == 7 {
            b.frame.up = [0.6, 0.0, 0.8];
            b.frame.forward = [0.8, 0.0, -0.6];
        }
    };
    run(image, &map, &name, Routine::Airborne, start, 120, &script);
}

/// A limp cyborg lying, then falling (the tumble on the turn byte 0x18),
/// and its ragdoll pass while the counter is short.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_after_limp() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let mut start = standing();
    start.frame.limp = true;
    start.frame.angular = [0.02, -0.01, 0.03];
    let script = |t: usize, b: &mut Biped| {
        b.state.airborne_ticks = (t % 6) as u8;
        b.frame.animation_turn = if t % 4 == 1 { after::TUMBLING } else { 0 };
        b.state.flags = if t >= 40 { after::RAGDOLL } else { 0 };
        b.frame.ragdoll = [(t % 5) as u8, 3];
    };
    run(image, &map, CYBORG, Routine::Limp, start, 60, &script);
}

/// An action counted to its length, its effect on the second tick, the
/// request for action 1.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_after_action() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let script = |t: usize, b: &mut Biped| {
        if t % 8 == 0 {
            b.state.action = ((t / 8) % 3) as u16;
            b.frame.action_ticks = [0, (t / 8 % 4) as u8 + 1];
        }
    };
    run(image, &map, CYBORG, Routine::Action, standing(), 64, &script);
}

/// The settle effect while moving, after three ticks.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_after_settle() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let script = |t: usize, b: &mut Biped| {
        b.state.state_ticks = (t % 6) as u8;
        b.frame.velocity = [0.002 * t as f32, 0.0, -0.01];
    };
    run(image, &map, CYBORG, Routine::Settle, standing(), 40, &script);
}

/// The settle counter through the turn modes (no animation: no footstep).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_after_footsteps() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let script = |t: usize, b: &mut Biped| {
        b.state.turn_mode = [1, 0, 0, 0, 0, 2, 0][t % 7];
        b.frame.animation_turn = (t % 9) as i8;
        b.frame.throttle = [0.3 * (t % 3) as f32, 0.0, 0.0];
    };
    run(image, &map, CYBORG, Routine::Footsteps, standing(), 42, &script);
}

/// An actor long in the air: the probe at most every fifteen ticks.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_after_actor_fall() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let mut start = standing();
    start.frame.actors[0] = 0xe000_0001;
    let script = |t: usize, b: &mut Biped| {
        b.frame.game_time = 1000 + t as u32;
        b.state.airborne_ticks = (25 + t % 10) as u8;
        b.frame.animation_turn = if t % 11 == 4 { 0x1d } else { 0 };
    };
    run(image, &map, CYBORG, Routine::ActorFall, start, 60, &script);
}

/// A biped outside the structure removed below z -2000.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_after_out_of_world() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let script = |t: usize, b: &mut Biped| {
        b.frame.outside = t % 2 == 0;
        b.frame.position[2] = -1990.0 - t as f32;
    };
    run(image, &map, CYBORG, Routine::OutOfWorld, standing(), 20, &script);
}
