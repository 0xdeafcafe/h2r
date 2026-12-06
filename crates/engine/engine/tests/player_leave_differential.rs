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
//! The engine hook `158140` (with `196780` and `161e60`, `b58c0` stubbed) is
//! `leaves::engine_hook`, compared on the words, the team flags and the team
//! rows it writes; the event show `19eb30` (with `19de80`, `19df10` and the
//! iterator `19f240`, `19e890` stubbed) is `event_walk::plan` over a
//! random announcements table, compared on the announcements it makes. The
//! unit release `cbf60` (the weapon release `10ccc0`, the record write
//! `15e300` and the seat walk `cc810` run for real; the seat-claim notice
//! `1bbdf0` stubbed) is `leaving::release_unit` over seeded tag definitions,
//! seat arrays and engine records, compared on the objects' bodies, the
//! record words and the notices.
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
const BODY: usize = 0x360;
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
const ANNOUNCE: u32 = 0x0019_e890;
const LEAVE: u32 = 0x0015_2df0;
const JUGGERNAUT: u32 = 0x0019_21f0;
const JUGGERNAUT_PTR: u32 = 0x0051_0c9c;
const JUGGERNAUT_BLOCK: u32 = 0x0078_1a00;
/// `0x1bbdf0`, the seat-claim notice below the release `0xcbf60`: the one
/// callee the release's test stubs.
const SEAT_NOTICE: u32 = 0x001b_bdf0;
/// The tag cache `[0x4e3b44]` names (16-byte entries, `+8` the definition)
/// and its definitions (`+0xbc` the flags, `+0x1cc` the seat array).
const TAG_CACHE: u32 = 0x0079_5000;
const TAG_DEFS: u32 = 0x0079_6000;
const TAG_COUNT: u32 = 4;
/// Each definition's seats, `0xb0` apart (`+0` the flags, `+0x3e` the next).
const SEAT_ARRAYS: u32 = 0x0079_8000;
const SEATS_PER_DEF: u32 = 4;
/// The engine globals' records `0x15e300` walks (`+0xc1c`, count `+0xc18`).
const RECORDS: u32 = ENGINE_GLOBALS + 0xc1c;
const RECORD_WORDS: usize = 0x30;

thread_local! {
    /// Run `0xbaeb0` for real in [`lifted`].
    static REAL_WALK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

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
    Announce { player: u32, row: u32, event: u32 },
    SeatNotice { unit: u32, old: u32 },
}

/// The seeded scene.
struct Scene {
    globals: Vec<u8>,
    datums: Vec<Vec<u8>>,
    live: Vec<bool>,
    bodies: Vec<Vec<u8>>,
    /// Each object's header flags (`+2`) and type (`+3`).
    flags: Vec<u8>,
    kinds: Vec<u8>,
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
    let kinds = (0..16).map(|_| [0u8, 1, 2, 3, 32][seed.next() as usize % 5]).collect();
    let entities = (0..16).map(|_| if seed.next() % 3 == 0 { u32::MAX } else { seed.next() }).collect();
    Scene {
        globals,
        datums,
        live,
        bodies,
        flags,
        kinds,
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
    put(mem, OBJTAB + 0x38, &16u32.to_le_bytes());
    put(mem, OBJTAB + 0x44, &OBJHDR.to_le_bytes());
    for (i, b) in s.bodies.iter().enumerate() {
        let at = BODIES + (BODY * i) as u32;
        put(mem, OBJHDR + 12 * i as u32 + 8, &at.to_le_bytes());
        put(mem, OBJHDR + 12 * i as u32, &(0x8001 + i as u16).to_le_bytes());
        put(mem, OBJHDR + 12 * i as u32 + 2, &[s.flags[i], s.kinds[i]]);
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
    lifted_stubs(mem, entry, args, esi, 0, &CALLEES)
}

/// [`lifted`] with `edi` too (the event `19eb30` takes there).
fn lifted_edi(mem: &mut FlatMemory, entry: u32, args: &[u32], esi: u32, edi: u32) -> Vec<Call> {
    lifted_stubs(mem, entry, args, esi, edi, &CALLEES)
}

/// The callees every leave-side test stubs.
const CALLEES: [u32; 13] =
    [BIND, REFRESH, TARGETS, ENTITY, RELEASE, USER, FORGET, NOTICE, HOOK, SLOT, EVENT, FLUSH, ANNOUNCE];

/// The lifted function with the callees to stub named: the release's test
/// runs everything below `0xcbf60` for real but the notice `1bbdf0`.
fn lifted_stubs(
    mem: &mut FlatMemory,
    entry: u32,
    args: &[u32],
    esi: u32,
    edi: u32,
    stubs: &[u32],
) -> Vec<Call> {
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
    cpu.gpr[7] = edi;
    cpu.x87.control = 0x027f;
    let mut calls = Vec::new();
    for _ in 0..200_000 {
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return calls,
            Flow::Call { target, .. } if stubs.contains(&target) && !(target == TARGETS && REAL_WALK.get()) => {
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
                    ANNOUNCE => {
                        calls.push(Call::Announce { player: eax, row: ecx, event: arg(0) });
                        4
                    }
                    SEAT_NOTICE => {
                        // `1bbdf0` takes the unit in `eax` and the seat it
                        // held in `edx`, cdecl.
                        calls.push(Call::SeatNotice { unit: eax, old: edx });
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
    /// The target walk runs for real (on the lifted side too).
    walk: bool,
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
    fn clear_targets(&mut self, player: u32) -> Result<(), ()> {
        if self.walk {
            leaving::clear_targets(&mut self.objects, player);
        } else {
            self.calls.push(Call::Targets);
        }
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
    fn notice_hook(&mut self, _: &PlayersState) -> Result<(), ()> {
        self.calls.push(Call::Hook);
        Ok(())
    }
    fn engine_slot_leave(&mut self, _: &PlayersState, player: u32) -> Result<(), ()> {
        self.calls.push(Call::Slot { player });
        Ok(())
    }
    fn post_event(&mut self, _: &PlayersState, kind: u32, player: u32, team: i32) -> Result<(), ()> {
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
    for ((body, flags), kind) in s.bodies.iter().zip(&s.flags).zip(&s.kinds) {
        objects.alloc(ObjectRecord { flags: *flags, kind: *kind, body_size: BODY as u16, body: body.clone(), ..Default::default() }).expect("a slot");
    }
    Log { calls: Vec::new(), objects, s, whole, walk: false }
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

/// Guest memory over the interpreter's RAM, for the Rust ports that read it.
struct View<'a>(&'a mut FlatMemory);

impl guest_layout::memory::GuestMemory for View<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
        let at = addr as usize;
        match self.0.bytes.get(at..at + buf.len()) {
            Some(s) => {
                buf.copy_from_slice(s);
                Ok(())
            }
            None => Err(guest_layout::memory::MemFault { addr, len: buf.len() as u32, write: false }),
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
        let at = addr as usize;
        match self.0.bytes.get_mut(at..at + data.len()) {
            Some(s) => {
                s.copy_from_slice(data);
                Ok(())
            }
            None => Err(guest_layout::memory::MemFault { addr, len: data.len() as u32, write: true }),
        }
    }
}

const NOTICES_SHOWN: u32 = 0x0051_0ca0;
const NOTICES_QUIET: u32 = 0x0051_0ca1;
const FLAGS_QUIET: u32 = 0x0051_0cb1;
const TEAM_FLAGS: u32 = 0x0051_1a74;
const TEAM_ROWS: u32 = 0x0051_5694;
const TEAM_COUNTS: u32 = 0x0046_ddc8;

/// The engine hook `158140` (with the team flags `196780` and the team test
/// `161e60` run for real, the entity queue `b58c0` logged) as
/// `leaves::engine_hook`: the two team words, the 16 flags, the 8 team rows
/// and the entity queue calls.
#[test]
fn engine_hook_matches_lifted() {
    use engine::game_seam::leaves;
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x4001_4a11_beef_f00d);
    let (mut unchanged, mut queued, mut flagged, mut counted) = (0, 0, 0, 0);
    for case in 0..600 {
        let mut s = scene(&mut seed);
        // Every team byte one of -1 and 0 to 3, so the words repeat.
        for d in &mut s.datums {
            d[0xc0] = [0xff, 0, 1, 2, 3][seed.next() as usize % 5];
        }
        let mut mem = base.clone();
        load(&mut mem, &s);
        let st = state(&s);
        let players: Vec<(i8, bool)> = st.players.iter().map(|(_, p)| (p.team(), p.u8_at(2) & 2 != 0)).collect();
        let (mut now, mut ever) = (0u16, 0u16);
        for &(team, leaving) in &players {
            if team != -1 {
                ever |= 1 << team;
                now |= u16::from(!leaving) << team;
            }
        }
        // The words as they would be (a quarter of the cases) or random.
        let (listed, had) = if seed.next() % 4 == 0 { (now, ever) } else { (seed.next() as u16 & 0xf, seed.next() as u16 & 0xf) };
        put(&mut mem, ENGINE_GLOBALS + 0xc, &listed.to_le_bytes());
        put(&mut mem, ENGINE_GLOBALS + 0xe, &had.to_le_bytes());
        let entity = if seed.next() % 3 == 0 { u32::MAX } else { seed.next() };
        put(&mut mem, ENGINE_GLOBALS + 0x24, &entity.to_le_bytes());
        put(&mut mem, NOTICES_SHOWN, &[(seed.next() % 4 != 0) as u8]);
        put(&mut mem, NOTICES_QUIET, &[(seed.next() % 4 == 0) as u8]);
        put(&mut mem, FLAGS_QUIET, &[(seed.next() % 4 == 0) as u8]);
        for i in 0..16 {
            put(&mut mem, TEAM_FLAGS + 0x18 * i, &[(seed.next() % 3 == 0) as u8]);
        }
        for i in 0..8 {
            put(&mut mem, TEAM_ROWS + 0x5a * i, &(seed.next() as u16).to_le_bytes());
        }
        put(&mut mem, TEAM_COUNTS, &((seed.next() % 4) as u16).to_le_bytes());
        put(&mut mem, TEAM_COUNTS + 2, &((seed.next() % 3) as u16).to_le_bytes());
        let mut rust = mem.clone();
        let (flags_before, rows_before) = (bytes(&mut mem, TEAM_FLAGS, 0x180), bytes(&mut mem, TEAM_ROWS, 0x2d0));
        let mut got = Vec::new();
        leaves::engine_hook_with(&mut View(&mut rust), &players, &mut |_, e| {
            got.push(Call::Entity { entity: e, flags: 1 });
            Ok(())
        })
        .unwrap();
        let want = lifted(&mut mem, HOOK, &[], 0);
        assert_eq!(got, want, "hook case {case}: the entity queue");
        for (what, at, len) in [("the words", ENGINE_GLOBALS + 0xc, 4), ("the flags", TEAM_FLAGS, 0x180), ("the rows", TEAM_ROWS, 0x2d0)] {
            assert_eq!(bytes(&mut rust, at, len), bytes(&mut mem, at, len), "hook case {case}: {what}");
        }
        unchanged += usize::from(listed == now && had == ever);
        queued += want.len();
        flagged += usize::from(bytes(&mut mem, TEAM_FLAGS, 0x180) != flags_before);
        counted += usize::from(bytes(&mut mem, TEAM_ROWS, 0x2d0) != rows_before);
    }
    assert!(unchanged > 50 && queued > 50 && flagged > 50 && counted > 50, "the cases reach the hook's branches ({unchanged}, {queued}, {flagged}, {counted})");
}

const SETTINGS_PTR: u32 = 0x004e_034c;
const TAGS_PTR: u32 = 0x004e_3b44;
const SETTINGS_REC: u32 = 0x0079_0000;
const TAG_TABLE: u32 = 0x0079_1000;
const TAG_DEF: u32 = 0x0079_2000;
const TAG_BODY: u32 = 0x0079_2100;
const ROWS: u32 = 0x0079_3000;
const EVT: u32 = 0x0079_4000;

/// The event show `19eb30` as `event_walk::plan` over the players: for a
/// random event and a random announcements block, the announcements it
/// makes (player, row) and the local user word each player is read with.
#[test]
fn event_show_matches_lifted() {
    use engine::game_seam::event_walk::{self, PlayersWorld, World};
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x19eb_3000_0000_0001);
    let (mut named, mut walked, mut announced) = (0, 0, 0);
    for case in 0..600 {
        let mut s = scene(&mut seed);
        for d in &mut s.datums {
            d[0xc0] = [0xff, 0, 1, 2, 3][seed.next() as usize % 5];
        }
        let mut mem = base.clone();
        load(&mut mem, &s);
        let st = state(&s);
        // The announcements table: the settings' tag 1, whose definition's
        // block for the event's type holds up to 5 rows.
        const TYPES: [(u32, u32); 9] = [(0, 0x98), (1, 0xa0), (2, 0xa8), (3, 0xb0), (4, 0xb8), (6, 0xc8), (8, 0xd8), (9, 0xe0), (10, 0xe8)];
        let (ty, off) = TYPES[seed.next() as usize % TYPES.len()];
        put(&mut mem, SETTINGS_PTR, &SETTINGS_REC.to_le_bytes());
        put(&mut mem, SETTINGS_REC + 0x16c, &1u32.to_le_bytes());
        put(&mut mem, TAGS_PTR, &TAG_TABLE.to_le_bytes());
        put(&mut mem, TAG_TABLE + 0x18, &TAG_DEF.to_le_bytes());
        put(&mut mem, TAG_DEF + 0xc, &TAG_BODY.to_le_bytes());
        let count = seed.next() % 6;
        put(&mut mem, TAG_BODY + off, &count.to_le_bytes());
        put(&mut mem, TAG_BODY + off + 4, &ROWS.to_le_bytes());
        for i in 0..count {
            let at = ROWS + 0xa8 * i;
            let word = |seed: &mut Seed, n: u32| (seed.next() % n) as u16;
            put(&mut mem, at + 4, &word(&mut seed, 3).to_le_bytes());
            put(&mut mem, at + 6, &word(&mut seed, 5).to_le_bytes());
            put(&mut mem, at + 0x10, &word(&mut seed, 6).to_le_bytes());
            put(&mut mem, at + 0x12, &word(&mut seed, 6).to_le_bytes());
        }
        // The event: type, kind, the player it names (or all), the players
        // and teams of its subjects.
        let handle = |seed: &mut Seed| -> u32 {
            if seed.next() % 3 == 0 {
                u32::MAX
            } else {
                let i = seed.next() % 16;
                (0x8001 + i) << 16 | i
            }
        };
        let team = |seed: &mut Seed| -> u32 { [u32::MAX, 0, 1, 2, 3][seed.next() as usize % 5] };
        let event: [u32; 9] = [
            ty,
            seed.next() % 3,
            if seed.next() % 3 == 0 { u32::MAX } else { handle(&mut seed) },
            handle(&mut seed),
            team(&mut seed),
            handle(&mut seed),
            team(&mut seed),
            0,
            0xffff,
        ];
        for (i, w) in event.iter().enumerate() {
            put(&mut mem, EVT + 4 * i as u32, &w.to_le_bytes());
        }
        let mut rust = mem.clone();
        let view = View(&mut rust);
        let world = PlayersWorld { m: &view, players: &st };
        let plan = event_walk::plan(&world, &event).unwrap();
        let got: Vec<Call> = plan.iter().map(|a| Call::Announce { player: a.player, row: a.row, event: EVT }).collect();
        // `19eb30` takes the event in `edi`.
        let want = lifted_edi(&mut mem, EVENT, &[], 0, EVT);
        assert_eq!(got, want, "show case {case}: the announcements");
        // `19e890`'s early exits, from the quiet byte and the local user.
        for a in &plan {
            let seat = world.seat(a.player).unwrap().expect("a slot");
            let local = i16::from_le_bytes([mem.bytes[(DATA + PLAYER_SIZE * (a.player & 0xffff) + 0x28) as usize], mem.bytes[(DATA + PLAYER_SIZE * (a.player & 0xffff) + 0x29) as usize]]);
            assert_eq!(seat.local, local, "show case {case}: the local user");
        }
        named += usize::from(event[2] != u32::MAX);
        walked += usize::from(event[2] == u32::MAX);
        announced += got.len();
    }
    assert!(named > 100 && walked > 100 && announced > 100, "the cases reach both walks and the rows ({named}, {walked}, {announced})");
}

/// The target walk `0xbaeb0` of a distributed client's leaving, run for real
/// in `152df0`, as `leaving::clear_targets`: every object's body after.
#[test]
fn target_walk_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x0ba3_eb0f_7a46_e75d);
    let (mut cleared, mut skipped) = (0, 0);
    REAL_WALK.set(true);
    for case in 0..400 {
        let mut s = scene(&mut seed);
        s.engine_type = 4;
        let mut mem = base.clone();
        // Some bodies hold the leaving player as their target.
        let st0 = state(&s);
        let handles = st0.players.handles();
        let h = handles[seed.next() as usize % handles.len()].raw();
        for b in &mut s.bodies {
            let held = match seed.next() % 3 {
                0 => h,
                1 => handles[seed.next() as usize % handles.len()].raw(),
                _ => seed.next(),
            };
            b[0x2a8..0x2ac].copy_from_slice(&held.to_le_bytes());
        }
        load(&mut mem, &s);
        let mut st = state(&s);
        let mut log = log_of(s, true);
        log.walk = true;
        let before: Vec<u32> = (0..16).map(|i| u32::from_le_bytes(log.objects.at_slot_of(i).unwrap().1.body[0x2a8..0x2ac].try_into().unwrap())).collect();
        block_on(leaving::leave(&mut st, &mut log, h)).unwrap();
        let want = lifted(&mut mem, LEAVE, &[h], 0);
        assert_eq!(log.calls, want, "walk case {case}: the callee calls");
        compare(&mut mem, &st, &log, case, "walk");
        let after: Vec<u32> = (0..16).map(|i| u32::from_le_bytes(log.objects.at_slot_of(i).unwrap().1.body[0x2a8..0x2ac].try_into().unwrap())).collect();
        cleared += before.iter().zip(&after).filter(|(b, a)| b != a).count();
        skipped += before.iter().zip(&after).filter(|(b, a)| b == a).count();
    }
    REAL_WALK.set(false);
    assert!(cleared > 200 && skipped > 200, "the cases clear and keep targets ({cleared}, {skipped})");
}

/// The unit release `0xcbf60` as `leaving::release_unit`, run for real on
/// both sides (the weapon release `10ccc0` with the record write `15e300`
/// and the seat walk `cc810` included; only the seat-claim notice `1bbdf0`
/// is stubbed on the lifted side and logged on the port's): the objects'
/// bodies after, the engine's record words and the notices in order.
///
/// Every link and index the walk follows is seeded to name a live slot, one
/// of the four tag definitions or none, so the lifted walk and the port
/// read the same bytes: the sibling and child links point at later slots
/// (no cycle; `cc810` has no bound of its own), every body names a seeded
/// tag and seat, and the engine's records hold the one weapon handle the
/// bodies carry.
#[test]
fn unit_release_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x0cbf_6000_cc81_0ccc);
    let (mut noticed, mut claimed, mut mounted, mut released, mut recorded) = (0, 0, 0, 0, 0);
    for case in 0..400 {
        let mut s = scene(&mut seed);
        let wslot = seed.next() % 16;
        let weapon = (0x8001 + wslot) << 16 | wslot;
        for (i, b) in s.bodies.iter_mut().enumerate() {
            let i = i as u32;
            // The tag the body names, and the child links: none or a later
            // slot, so no list or recursion cycles.
            b[0..2].copy_from_slice(&((seed.next() % TAG_COUNT) as u16).to_le_bytes());
            let link = |seed: &mut Seed| -> u32 {
                if i == 15 || seed.next() % 2 == 0 {
                    u32::MAX
                } else {
                    let up = i + 1 + seed.next() % (15 - i);
                    (0x8001 + up) << 16 | up
                }
            };
            b[0xc..0x10].copy_from_slice(&link(&mut seed).to_le_bytes());
            b[0x10..0x14].copy_from_slice(&link(&mut seed).to_le_bytes());
            // The object the held test reads, the seat the child takes, the
            // index into the body's own arrays and the body's type.
            let p = seed.next() % 16;
            b[0x154..0x158].copy_from_slice(&((0x8001 + p) << 16 | p).to_le_bytes());
            let seat =
                if seed.next() % 3 == 0 { 0xffffu16 } else { (seed.next() % SEATS_PER_DEF) as u16 };
            b[0x1fc..0x1fe].copy_from_slice(&seat.to_le_bytes());
            b[0x346..0x348].copy_from_slice(&((0x200 + seed.next() % 8) as u16).to_le_bytes());
            b[0xaa] = [0, 1, 2, 3, 32][seed.next() as usize % 5];
            // The four weapons: none, or the one handle the records hold.
            for w in 0..4usize {
                let held = if seed.next() % 3 == 0 { u32::MAX } else { weapon };
                b[0x218 + 4 * w..0x21c + 4 * w].copy_from_slice(&held.to_le_bytes());
            }
            // The unseated words: sometimes all -1, so the flag decides.
            if seed.next() % 4 == 0 {
                b[0x12c..0x130].copy_from_slice(&u32::MAX.to_le_bytes());
            }
            if seed.next() % 4 == 0 {
                b[0x130..0x134].copy_from_slice(&u32::MAX.to_le_bytes());
            }
            if seed.next() % 4 == 0 {
                b[0x13c..0x140].copy_from_slice(&u32::MAX.to_le_bytes());
            }
        }
        let mut mem = base.clone();
        load(&mut mem, &s);
        put(&mut mem, TAGS_PTR, &TAG_CACHE.to_le_bytes());
        for t in 0..TAG_COUNT {
            let def = TAG_DEFS + 0x200 * t;
            put(&mut mem, TAG_CACHE + 16 * t + 8, &def.to_le_bytes());
            put(&mut mem, def + 0xbc, &seed.next().to_le_bytes());
            put(&mut mem, def + 0x1cc, &(SEAT_ARRAYS + 0x400 * t).to_le_bytes());
            for r in 0..SEATS_PER_DEF {
                let at = SEAT_ARRAYS + 0x400 * t + 0xb0 * r;
                put(&mut mem, at, &seed.next().to_le_bytes());
                let next =
                    if seed.next() % 3 == 0 { 0xffffu16 } else { (seed.next() % SEATS_PER_DEF) as u16 };
                put(&mut mem, at + 0x3e, &next.to_le_bytes());
            }
        }
        let count = 1 + seed.next() % 3;
        put(&mut mem, ENGINE_GLOBALS + 0xc18, &count.to_le_bytes());
        for r in 0..count {
            let at = RECORDS + 0x10 * r;
            put(&mut mem, at, &weapon.to_le_bytes());
            let object = if seed.next() % 4 == 0 {
                u32::MAX
            } else {
                let o = seed.next() % 16;
                (0x8001 + o) << 16 | o
            };
            put(&mut mem, at + 8, &object.to_le_bytes());
        }
        let slot = seed.next() % 16;
        let unit = (0x8001 + slot) << 16 | slot;
        let flag = u32::from(seed.next() % 2 != 0);
        let mut objects = ObjectTable::new(16, 0x626f);
        for ((body, flags), kind) in s.bodies.iter().zip(&s.flags).zip(&s.kinds) {
            objects
                .alloc(ObjectRecord {
                    flags: *flags,
                    kind: *kind,
                    body_size: BODY as u16,
                    body: body.clone(),
                    ..Default::default()
                })
                .expect("a slot");
        }
        let before: Vec<[u32; 3]> = (0..16)
            .map(|i| {
                let b = &objects.at_slot_of(i).unwrap().1.body;
                [
                    u32::from_le_bytes(b[0x248..0x24c].try_into().unwrap()),
                    u32::from_le_bytes(b[0x24c..0x250].try_into().unwrap()),
                    u32::from_le_bytes(b[0x12c..0x130].try_into().unwrap()),
                ]
            })
            .collect();
        let records_before = bytes(&mut mem, RECORDS, RECORD_WORDS);
        let mut rust = mem.clone();
        let mut notices = Vec::new();
        {
            let mut view = View(&mut rust);
            leaving::release_unit(&mut objects, &mut view, unit, flag, &mut |unit, old| {
                notices.push((unit, old));
                Ok(())
            })
            .unwrap();
        }
        let want = lifted_stubs(&mut mem, RELEASE, &[unit, flag], 0, 0, &[SEAT_NOTICE]);
        let want_notices: Vec<(u32, u32)> = want
            .iter()
            .filter_map(|c| match c { Call::SeatNotice { unit, old } => Some((*unit, *old)), _ => None })
            .collect();
        assert_eq!(notices, want_notices, "release case {case}: the seat-claim notices");
        for i in 0..16u16 {
            let o = objects.at_slot_of(u32::from(i)).unwrap().1;
            assert_eq!(
                o.body,
                bytes(&mut mem, BODIES + (BODY * usize::from(i)) as u32, BODY),
                "release case {case}: object body {i}"
            );
        }
        assert_eq!(
            bytes(&mut rust, RECORDS, RECORD_WORDS),
            bytes(&mut mem, RECORDS, RECORD_WORDS),
            "release case {case}: the engine records"
        );
        let after: Vec<[u32; 3]> = (0..16)
            .map(|i| {
                let b = &objects.at_slot_of(i).unwrap().1.body;
                [
                    u32::from_le_bytes(b[0x248..0x24c].try_into().unwrap()),
                    u32::from_le_bytes(b[0x24c..0x250].try_into().unwrap()),
                    u32::from_le_bytes(b[0x12c..0x130].try_into().unwrap()),
                ]
            })
            .collect();
        claimed += before.iter().zip(&after).filter(|(b, a)| b[0] != a[0]).count();
        mounted += before.iter().zip(&after).filter(|(b, a)| b[1] != a[1]).count();
        released += before.iter().zip(&after).filter(|(b, a)| b[2] != a[2]).count();
        recorded += usize::from(records_before != bytes(&mut mem, RECORDS, RECORD_WORDS));
        noticed += want_notices.len();
    }
    assert!(
        claimed > 100 && mounted > 100 && released > 20 && noticed > 50 && recorded > 20,
        "the cases claim seats and mounts, release weapons, notice and record ({claimed}, {mounted}, {released}, {noticed}, {recorded})"
    );
}
