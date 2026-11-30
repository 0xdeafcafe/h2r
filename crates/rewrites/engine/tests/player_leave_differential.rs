//! A player leaving against the lifted original on the IR interpreter over
//! the image's RAM: `0x152df0` (with `0x14cad0` inline) as
//! `sim_players::leaving::leave`, and the engine's notice `0x157de0` as
//! `sim_players::leaving::engine_notice`, over seeded players, globals,
//! objects and engine blocks. The callees below them are stubbed and logged
//! on both sides (the control bind, the block refresh, the target walk `baeb0`, the entity update `b58c0`, the unit
//! release `cbf60`, the user view release `13ac42`, the peer update `69580`;
//! the rescan `152340` runs for real; for the notice, the engine hook `158140`, its slot
//! `+0x1c`, the event post `19eb30` and the flush `196470`). Compared: the
//! calls in order with their arguments, the globals block, every player
//! datum and the objects' bodies and header flags after. The delete mark
//! `b7360` and its parent walk run for real, over objects linked by `+0x14`.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use guest_layout::RecordImage;
use ir::interp::{Cpu, FlatMemory, Flow, Memory};
use lifted::Code;
use sim_players::leaving::{self, Seams};
use sim_objects::{ObjectRecord, ObjectTable};
use sim_players::membership;
use sim_players::{GLOBALS_SIZE, PLAYER_CAPACITY, PLAYER_SIZE, Globals, PlayerGlobals, Player, PlayersState};
use sim_world::Pool;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const GLOBALS_PTR: u32 = 0x004e_8c20;
const ARRAY_PTR: u32 = 0x004e_8c24;
const NETWORK_PTR: u32 = 0x004e_6948;
const OBJECTS_PTR: u32 = 0x004e_0300;
const TIME_PTR: u32 = 0x0051_0c54;
const ENGINE_GLOBALS_PTR: u32 = 0x004e_9ae8;
const ENGINES: u32 = 0x0055_e4d0;
const PEER_ON: u32 = 0x004c_f770;
const PEER_OFF: u32 = 0x004c_f77b;
const PEER_COOKIE: u32 = 0x004c_f77c;
const G: u32 = 0x0078_1000;
const ARRAY: u32 = 0x0078_1400;
const BITMAP: u32 = 0x0078_1800;
const NETWORK: u32 = 0x0078_1900;
const DATA: u32 = 0x0078_2000;
const OBJTAB: u32 = 0x0078_3000;
const OBJHDR: u32 = 0x0078_3100;
const TIME: u32 = 0x0078_3300;
const ENGINE_GLOBALS: u32 = 0x0078_3400;
const ENGINE_OBJECT: u32 = 0x0078_6000;
const VTABLE: u32 = 0x0078_6100;
const SLOT: u32 = 0x0078_6200;
const BODIES: u32 = 0x0078_8000;
const BODY: usize = 0x200;
const ENGINE_INDEX: u32 = 3;

const BIND: u32 = 0x0018_72d0;
const REFRESH: u32 = 0x0016_82bf;
const TARGETS: u32 = 0x000b_aeb0;
const ENTITY: u32 = 0x000b_58c0;
const RELEASE: u32 = 0x000c_bf60;
const USER: u32 = 0x0013_ac42;
const FORGET: u32 = 0x0006_9580;
const NOTICE: u32 = 0x0015_7de0;
const HOOK: u32 = 0x0015_8140;
const EVENT: u32 = 0x0019_eb30;
const FLUSH: u32 = 0x0019_6470;
const LEAVE: u32 = 0x0015_2df0;
const JUGGERNAUT: u32 = 0x0019_21f0;
const JUGGERNAUT_PTR: u32 = 0x0051_0c9c;
const JUGGERNAUT_BLOCK: u32 = 0x0078_1a00;

struct Seed(u64);

impl Seed {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

fn put(mem: &mut FlatMemory, at: u32, bytes: &[u8]) {
    assert!(mem.load(at, bytes), "{at:#x}");
}

fn bytes(mem: &mut FlatMemory, at: u32, len: usize) -> Vec<u8> {
    let mut b = vec![0; len];
    mem.read(at, &mut b).expect("bytes");
    b
}

/// One logged callee: its register and stack arguments.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    Bind { user: i32, unit: u32 },
    Refresh { unit: u32, user: i32, mode: u32 },
    Targets,
    Entity { entity: u32, flags: u32 },
    Release { unit: u32, flag: u32 },
    User { user: i32 },
    Forget { player: u32, cookie: u32 },
    Notice { player: u32 },
    Hook,
    Slot { player: u32 },
    Event { kind: u32, player: u32, team: i32 },
    Flush,
}

/// The seeded scene.
struct Scene {
    globals: Vec<u8>,
    datums: Vec<Vec<u8>>,
    live: Vec<bool>,
    bodies: Vec<Vec<u8>>,
    /// Each object's header flags (`+2`).
    flags: Vec<u8>,
    entities: Vec<u32>,
    engine_type: u8,
    net_flag: bool,
    loaded: bool,
    tick: u32,
    peer: Option<u32>,
}

fn scene(seed: &mut Seed) -> Scene {
    let user = |seed: &mut Seed| -> i16 { [-1, 0, 1, 2, 3][seed.next() as usize % 5] };
    let mut globals = vec![0u8; GLOBALS_SIZE];
    for b in &mut globals {
        *b = seed.next() as u8;
    }
    let mut datums = Vec::new();
    let mut live = Vec::new();
    for i in 0..16usize {
        let mut d = vec![0u8; PLAYER_SIZE as usize];
        for b in &mut d[2..] {
            *b = seed.next() as u8;
        }
        d[0..2].copy_from_slice(&(0x8001 + i as u16).to_le_bytes());
        // A unit in a slot of the objects table, or none.
        let unit: u32 = if seed.next() % 4 == 0 { u32::MAX } else { (0x8001 + (seed.next() % 16)) << 16 | seed.next() % 16 };
        d[0x2c..0x30].copy_from_slice(&unit.to_le_bytes());
        d[0x28..0x2a].copy_from_slice(&(user(seed) as u16).to_le_bytes());
        let ctl = |seed: &mut Seed| -> i32 { [-1, 0, 1, 2, 3][seed.next() as usize % 5] };
        d[0x24..0x28].copy_from_slice(&ctl(seed).to_le_bytes());
        live.push(i == 15 || seed.next() % 3 != 0);
        datums.push(d);
    }
    let mut bodies = Vec::new();
    for _ in 0..16 {
        let mut b = vec![0u8; BODY];
        for x in &mut b {
            *x = seed.next() as u8;
        }
        if seed.next() % 3 == 0 {
            b[0xd4..0xd8].copy_from_slice(&u32::MAX.to_le_bytes());
        }
        // The parent link (`+0x14`): none, or a later slot (no cycle: `b7360`
        // has no bound of its own).
        let at = bodies.len() as u32;
        let up = if at == 15 || seed.next() % 2 == 0 { u32::MAX } else { at + 1 + seed.next() % (15 - at) };
        let parent = if up == u32::MAX { up } else { (0x8001 + up) << 16 | up };
        b[0x14..0x18].copy_from_slice(&parent.to_le_bytes());
        bodies.push(b);
    }
    let flags = (0..16).map(|_| seed.next() as u8).collect();
    let entities = (0..16).map(|_| if seed.next() % 3 == 0 { u32::MAX } else { seed.next() }).collect();
    Scene {
        globals,
        datums,
        live,
        bodies,
        flags,
        entities,
        engine_type: [2, 3, 4][seed.next() as usize % 3],
        net_flag: seed.next() % 2 == 0,
        loaded: seed.next() % 4 != 0,
        tick: seed.next(),
        peer: (seed.next() % 2 == 0).then(|| seed.next()),
    }
}

fn load(mem: &mut FlatMemory, s: &Scene) {
    put(mem, GLOBALS_PTR, &G.to_le_bytes());
    put(mem, ARRAY_PTR, &ARRAY.to_le_bytes());
    put(mem, NETWORK_PTR, &NETWORK.to_le_bytes());
    put(mem, NETWORK + 0xc, &[s.engine_type]);
    put(mem, NETWORK + 0x184, &[u8::from(s.net_flag) | 0x10]);
    put(mem, G, &s.globals);
    put(mem, ARRAY + 0x24, &PLAYER_SIZE.to_le_bytes());
    put(mem, ARRAY + 0x38, &16u32.to_le_bytes());
    put(mem, ARRAY + 0x44, &DATA.to_le_bytes());
    put(mem, ARRAY + 0x48, &BITMAP.to_le_bytes());
    let word = s.live.iter().enumerate().fold(0u32, |w, (i, l)| w | u32::from(*l) << i);
    put(mem, BITMAP, &word.to_le_bytes());
    for (i, d) in s.datums.iter().enumerate() {
        put(mem, DATA + PLAYER_SIZE * i as u32, d);
    }
    // The objects table: headers 12 bytes each, the body address at +8.
    put(mem, OBJECTS_PTR, &OBJTAB.to_le_bytes());
    put(mem, OBJTAB + 0x44, &OBJHDR.to_le_bytes());
    for (i, b) in s.bodies.iter().enumerate() {
        let at = BODIES + (BODY * i) as u32;
        put(mem, OBJHDR + 12 * i as u32 + 8, &at.to_le_bytes());
        put(mem, OBJHDR + 12 * i as u32 + 2, &[s.flags[i]]);
        put(mem, at, b);
    }
    put(mem, TIME_PTR, &TIME.to_le_bytes());
    put(mem, TIME + 8, &s.tick.to_le_bytes());
    put(mem, PEER_ON, &[u8::from(s.peer.is_some())]);
    put(mem, PEER_OFF, &[0]);
    put(mem, PEER_COOKIE, &s.peer.unwrap_or(0).to_le_bytes());
    // The engine: its globals, the table entry and the object whose slot
    // `+0x1c` is the stubbed function.
    put(mem, ENGINE_GLOBALS_PTR, &ENGINE_GLOBALS.to_le_bytes());
    put(mem, ENGINE_GLOBALS + 0xc14, &ENGINE_INDEX.to_le_bytes());
    for (i, e) in s.entities.iter().enumerate() {
        put(mem, ENGINE_GLOBALS + 0x2c + 4 * i as u32, &e.to_le_bytes());
    }
    let entry = if s.loaded { ENGINE_OBJECT } else { 0 };
    put(mem, ENGINES + 4 * ENGINE_INDEX, &entry.to_le_bytes());
    put(mem, ENGINE_OBJECT, &VTABLE.to_le_bytes());
    put(mem, VTABLE + 0x1c, &SLOT.to_le_bytes());
}

fn state(s: &Scene) -> PlayersState {
    let parts = s
        .datums
        .iter()
        .zip(&s.live)
        .map(|(d, live)| if *live { (u16::from_le_bytes([d[0], d[1]]), Some(Player::from_retail(d))) } else { (0, None) })
        .collect();
    let mut st = PlayersState::default();
    st.players = Pool::from_parts(PLAYER_CAPACITY, 0x9000, 0, parts).expect("a pool");
    st.globals = Globals { addr: G, record: PlayerGlobals::from_retail(&s.globals) };
    st
}

/// The lifted function at `entry` run to its return with the stack
/// arguments `args` and the register `esi`, its callees stubbed.
fn lifted(mem: &mut FlatMemory, entry: u32, args: &[u32], esi: u32) -> Vec<Call> {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    put(mem, STACK, &EXIT.to_le_bytes());
    for (i, a) in args.iter().enumerate() {
        put(mem, STACK + 4 + 4 * i as u32, &a.to_le_bytes());
    }
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.gpr[6] = esi;
    cpu.x87.control = 0x027f;
    let mut calls = Vec::new();
    let stubs = [BIND, REFRESH, TARGETS, ENTITY, RELEASE, USER, FORGET, NOTICE, HOOK, SLOT, EVENT, FLUSH];
    for _ in 0..200_000 {
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return calls,
            Flow::Call { target, .. } if stubs.contains(&target) => {
                let sp = cpu.gpr[4];
                let arg = |n: u32| mem.read_u32(sp + 4 + 4 * n).unwrap();
                let (eax, ecx, edx, esi, edi) = (cpu.gpr[0], cpu.gpr[1], cpu.gpr[2], cpu.gpr[6], cpu.gpr[7]);
                let cleanup = match target {
                    BIND => {
                        calls.push(Call::Bind { user: eax as i32, unit: ecx });
                        0
                    }
                    REFRESH => {
                        calls.push(Call::Refresh { unit: eax, user: arg(0) as i32, mode: arg(1) });
                        8
                    }
                    TARGETS => {
                        // The walk's first answer is no object: it ends.
                        calls.push(Call::Targets);
                        cpu.gpr[0] = 0;
                        4
                    }
                    ENTITY => {
                        calls.push(Call::Entity { entity: arg(0), flags: arg(1) });
                        8
                    }
                    RELEASE => {
                        calls.push(Call::Release { unit: arg(0), flag: arg(1) });
                        8
                    }
                    USER => {
                        calls.push(Call::User { user: edx as i32 });
                        0
                    }
                    FORGET => {
                        calls.push(Call::Forget { player: eax, cookie: ecx });
                        0
                    }
                    NOTICE => {
                        calls.push(Call::Notice { player: esi });
                        0
                    }
                    HOOK => {
                        calls.push(Call::Hook);
                        0
                    }
                    SLOT => {
                        calls.push(Call::Slot { player: arg(0) });
                        4
                    }
                    EVENT => {
                        let at = |o: u32| mem.read_u32(edi + o).unwrap();
                        calls.push(Call::Event { kind: at(4), player: at(0xc), team: at(0x10) as i32 });
                        0
                    }
                    _ => {
                        calls.push(Call::Flush);
                        0
                    }
                };
                let back = mem.read_u32(sp).unwrap();
                cpu.gpr[4] = sp + 4 + cleanup;
                cpu.eip = back;
            }
            _ => {}
        }
        if cpu.eip == EXIT {
            return calls;
        }
    }
    panic!("{entry:#x} did not return");
}

/// `leaving::Seams`, logging; `notice` is the one call `157de0` when
/// `whole` is set, else the port's own.
struct Log {
    calls: Vec<Call>,
    objects: ObjectTable,
    s: Scene,
    whole: bool,
}

impl membership::Seams for Log {
    type Error = ();
    async fn bind(&mut self, _: &mut PlayersState, user: i32, unit: u32) -> Result<(), ()> {
        self.calls.push(Call::Bind { user, unit });
        Ok(())
    }
    async fn refresh(&mut self, _: &mut PlayersState, unit: u32, user: i32, mode: u32) -> Result<(), ()> {
        self.calls.push(Call::Refresh { unit, user, mode });
        Ok(())
    }
    fn engine_mode(&mut self) -> Result<u32, ()> {
        unreachable!("the leaving reads no engine mode")
    }
    async fn remove_player(&mut self, _: &mut PlayersState, _: u32) -> Result<(), ()> {
        unreachable!("the leaving removes no other player")
    }
}

impl Seams for Log {
    fn tick(&mut self) -> Result<u32, ()> {
        Ok(self.s.tick)
    }
    fn engine_type(&mut self) -> Result<u8, ()> {
        Ok(self.s.engine_type)
    }
    fn delete_unit(&mut self, unit: u32) -> Result<(), ()> {
        leaving::mark_unit_deleted(&mut self.objects, unit);
        Ok(())
    }
    fn clear_targets(&mut self, _: u32) -> Result<(), ()> {
        self.calls.push(Call::Targets);
        Ok(())
    }
    fn detach_fields(&mut self, unit: u32, player: u32) -> Result<u32, ()> {
        Ok(leaving::unit_detach_fields(&mut self.objects, unit, player))
    }
    fn entity_event(&mut self, entity: u32, flags: u32) -> Result<(), ()> {
        self.calls.push(Call::Entity { entity, flags });
        Ok(())
    }
    fn release_unit(&mut self, unit: u32, flag: u32) -> Result<(), ()> {
        self.calls.push(Call::Release { unit, flag });
        Ok(())
    }
    fn user_released(&mut self, user: i32) -> Result<(), ()> {
        self.calls.push(Call::User { user });
        Ok(())
    }
    fn peer_cookie(&mut self) -> Result<Option<u32>, ()> {
        Ok(self.s.peer)
    }
    fn forget_peer(&mut self, player: u32, cookie: u32) -> Result<(), ()> {
        self.calls.push(Call::Forget { player, cookie });
        Ok(())
    }
    fn notice(&mut self, players: &PlayersState, player: u32) -> Result<(), ()> {
        if self.whole {
            self.calls.push(Call::Notice { player });
            Ok(())
        } else {
            leaving::engine_notice(players, self, player)
        }
    }
    fn engine_loaded(&mut self) -> Result<bool, ()> {
        Ok(self.s.loaded)
    }
    fn engine_net_flag(&mut self) -> Result<bool, ()> {
        Ok(self.s.net_flag)
    }
    fn notice_hook(&mut self) -> Result<(), ()> {
        self.calls.push(Call::Hook);
        Ok(())
    }
    fn engine_slot_leave(&mut self, _: &PlayersState, player: u32) -> Result<(), ()> {
        self.calls.push(Call::Slot { player });
        Ok(())
    }
    fn post_event(&mut self, kind: u32, player: u32, team: i32) -> Result<(), ()> {
        self.calls.push(Call::Event { kind, player, team });
        Ok(())
    }
    fn flush_events(&mut self) -> Result<(), ()> {
        self.calls.push(Call::Flush);
        Ok(())
    }
    fn entity_of(&mut self, index: i32) -> Result<u32, ()> {
        Ok(self.s.entities[index as usize])
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// The state's globals, datums and the objects' bodies against the guest's.
fn compare(mem: &mut FlatMemory, st: &PlayersState, log: &Log, case: usize, what: &str) {
    assert_eq!(st.globals.record.bytes.to_vec(), bytes(mem, G, GLOBALS_SIZE), "{what} case {case}: the globals");
    for (h, p) in st.players.iter() {
        let at = DATA + PLAYER_SIZE * u32::from(h.index());
        assert_eq!(p.bytes[2..], bytes(mem, at, PLAYER_SIZE as usize)[2..], "{what} case {case}: player {}", h.index());
    }
    for i in 0..16u16 {
        let o = log.objects.at_slot_of(u32::from(i)).expect("a live object").1;
        assert_eq!(o.body, bytes(mem, BODIES + (BODY * usize::from(i)) as u32, BODY), "{what} case {case}: object body {i}");
        assert_eq!(o.flags, bytes(mem, OBJHDR + 12 * u32::from(i) + 2, 1)[0], "{what} case {case}: object header flags {i}");
    }
}

fn log_of(s: Scene, whole: bool) -> Log {
    let mut objects = ObjectTable::new(16, 0x626f);
    for (body, flags) in s.bodies.iter().zip(&s.flags) {
        objects.alloc(ObjectRecord { flags: *flags, body_size: BODY as u16, body: body.clone(), ..Default::default() }).expect("a slot");
    }
    Log { calls: Vec::new(), objects, s, whole }
}

#[test]
fn player_leaving_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x51ee_70f0_cafe_d00d);
    let (mut seen, mut with_unit, mut with_user, mut walked, mut forgot, mut chained) = (0, 0, 0, 0, 0, 0);
    for case in 0..400 {
        let s = scene(&mut seed);
        let mut mem = base.clone();
        load(&mut mem, &s);
        let mut st = state(&s);
        let handles = st.players.handles();
        let h = handles[seed.next() as usize % handles.len()].raw();
        let unit = st.players.get(st.players.handle_at(h as u16).unwrap()).unwrap().unit();
        let user = st.players.get(st.players.handle_at(h as u16).unwrap()).unwrap().local_user();
        let mut log = log_of(s, true);
        let before: Vec<u8> = (0..16).map(|i| log.objects.at_slot_of(i).unwrap().1.flags).collect();
        block_on(leaving::leave(&mut st, &mut log, h)).unwrap();
        let want = lifted(&mut mem, LEAVE, &[h], 0);
        assert_eq!(log.calls, want, "leave case {case}: the callee calls");
        compare(&mut mem, &st, &log, case, "leave");
        let marked = (0..16u32).filter(|i| log.objects.at_slot_of(*i).unwrap().1.flags != before[*i as usize]).count();
        chained += usize::from(marked > 1);
        seen += 1;
        with_unit += usize::from(unit != u32::MAX);
        with_user += usize::from(user != -1);
        walked += usize::from(want.contains(&Call::Targets));
        forgot += want.iter().filter(|c| matches!(c, Call::Forget { .. })).count();
    }
    assert_eq!(seen, 400);
    assert!(with_unit > 200 && with_user > 100, "the cases reach the detach ({with_unit}, {with_user})");
    assert!(chained > 20, "the cases mark a parent walk ({chained})");
    assert!(walked > 50 && forgot > 50, "the cases reach the walk and the peer update ({walked}, {forgot})");
}

#[test]
fn engine_notice_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x0b5e_55ed_1ea5_e000);
    let (mut posted, mut hooked) = (0, 0);
    for case in 0..400 {
        let s = scene(&mut seed);
        let mut mem = base.clone();
        load(&mut mem, &s);
        let st = state(&s);
        let handles = st.players.handles();
        let h = handles[seed.next() as usize % handles.len()].raw();
        let mut log = log_of(s, false);
        leaving::engine_notice(&st, &mut log, h).unwrap();
        // `157de0` takes the player in `esi`, no stack argument.
        let want = lifted(&mut mem, NOTICE, &[], h);
        assert_eq!(log.calls, want, "notice case {case}: the callee calls");
        posted += want.iter().filter(|c| matches!(c, Call::Event { .. })).count();
        hooked += usize::from(want.contains(&Call::Hook));
    }
    assert!(posted > 100 && hooked > 20, "the cases reach the post and the hook ({posted}, {hooked})");
}

/// Juggernaut's slot `+0x1c` (`0x1921f0` with the teams' rebuild `0x192b20`)
/// as `leaving::juggernaut_leave` and the entity update the slot makes:
/// the roles and teams words, and the one `b58c0` call.
#[test]
fn juggernaut_leave_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x1a66_e12a_07d0_5eed);
    let (mut changed, mut teamed, mut updated) = (0, 0, 0);
    for case in 0..400 {
        let s = scene(&mut seed);
        let roles = seed.next() as u16;
        let teams = seed.next() as u16;
        let entity = if seed.next() % 3 == 0 { u32::MAX } else { seed.next() };
        let mut mem = base.clone();
        load(&mut mem, &s);
        put(&mut mem, JUGGERNAUT_PTR, &JUGGERNAUT_BLOCK.to_le_bytes());
        put(&mut mem, JUGGERNAUT_BLOCK, &roles.to_le_bytes());
        put(&mut mem, JUGGERNAUT_BLOCK + 2, &teams.to_le_bytes());
        put(&mut mem, ENGINE_GLOBALS + 0x24, &entity.to_le_bytes());
        let st = state(&s);
        let handles = st.players.handles();
        let h = handles[seed.next() as usize % handles.len()].raw();
        let (want_roles, want_teams, mut want_calls) = if s.engine_type == 4 {
            (roles, teams, Vec::new())
        } else {
            let (r, t) = leaving::juggernaut_leave(&st, roles, h);
            let calls = if s.loaded && entity != u32::MAX { vec![Call::Entity { entity, flags: 0x20 }] } else { Vec::new() };
            (r, t, calls)
        };
        let calls = lifted(&mut mem, JUGGERNAUT, &[h], 0);
        assert_eq!(calls, std::mem::take(&mut want_calls), "juggernaut case {case}: the entity update");
        assert_eq!(bytes(&mut mem, JUGGERNAUT_BLOCK, 4), [want_roles.to_le_bytes(), want_teams.to_le_bytes()].concat(), "juggernaut case {case}: the roles and teams");
        changed += usize::from(want_roles != roles);
        teamed += usize::from(want_teams != 0);
        updated += calls.len();
    }
    assert!(changed > 50 && teamed > 50 && updated > 50, "the cases reach the clear, the teams and the update ({changed}, {teamed}, {updated})");
}
