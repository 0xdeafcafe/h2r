//! The player set's membership against the lifted original on the IR
//! interpreter over the image's RAM: `0x14f190`, `0x14f270`, `0x14c880` and
//! `0x14c630` as `sim_players::membership`, over seeded players, globals and
//! arguments. The callees below them are stubbed and logged on both sides:
//! the control bind `0x1872d0`, the block refresh `0x1682bf` and the player
//! removal `0x152df0`. Compared: the calls in order with their arguments, the
//! globals block and every player datum after.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use guest_layout::RecordImage;
use ir::interp::{Cpu, FlatMemory, Flow, Memory};
use lifted::Code;
use sim_players::membership::{self, Seams};
use sim_players::{GLOBALS_SIZE, PLAYER_CAPACITY, PLAYER_SIZE, Globals, PlayerGlobals, Player, PlayersState};
use sim_world::Pool;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const GLOBALS_PTR: u32 = 0x004e_8c20;
const ARRAY_PTR: u32 = 0x004e_8c24;
const NETWORK_PTR: u32 = 0x004e_6948;
const G: u32 = 0x0078_1000;
const ARRAY: u32 = 0x0078_1400;
const BITMAP: u32 = 0x0078_1800;
const NETWORK: u32 = 0x0078_1900;
const MAC: u32 = 0x0078_1a00;
const DATA: u32 = 0x0078_2000;
const BIND: u32 = 0x0018_72d0;
const REFRESH: u32 = 0x0016_82bf;
const REMOVE: u32 = 0x0015_2df0;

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
    Remove { player: u32 },
}

/// The seeded scene: the players array, the globals and the engine mode.
struct Scene {
    globals: Vec<u8>,
    datums: Vec<Vec<u8>>,
    live: Vec<bool>,
    mode: u32,
}

fn scene(seed: &mut Seed) -> Scene {
    let user = |seed: &mut Seed| -> i16 { [-1, 0, 1, 2, 3][seed.next() as usize % 5] };
    let mut globals = vec![0u8; GLOBALS_SIZE];
    for b in &mut globals {
        *b = seed.next() as u8;
    }
    let set32 = |g: &mut [u8], at: usize, v: u32| g[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for i in 0..4 {
        set32(&mut globals, 0xc + 4 * i, 0xffff_ffff);
        set32(&mut globals, 0x1c + 4 * i, 0xffff_ffff);
    }
    // The machines: sixteen ids from a small set so some repeat or move.
    let mask = seed.next() & 0xffff;
    set32(&mut globals, 0x2c, mask);
    for i in 0..16 {
        let id = (seed.next() % 6) as u8 + 1;
        globals[0x30 + 6 * i..0x36 + 6 * i].copy_from_slice(&[id, 0, 0, 0, 0, i as u8 % 2]);
    }
    globals[0x90] = (seed.next() % 3 != 0) as u8;
    let host = (seed.next() % 6) as u8 + 1;
    globals[0x91..0x97].copy_from_slice(&[host, 0, 0, 0, 0, seed.next() as u8 % 2]);
    let slot = if seed.next() % 3 == 0 { -1 } else { (seed.next() % 16) as i32 };
    set32(&mut globals, 0x98, slot as u32);
    let mut datums = Vec::new();
    let mut live = Vec::new();
    for i in 0..16usize {
        let mut d = vec![0u8; PLAYER_SIZE as usize];
        for b in &mut d[2..] {
            *b = seed.next() as u8;
        }
        d[0..2].copy_from_slice(&(0x8001 + i as u16).to_le_bytes());
        let machine: u16 = if seed.next() % 4 == 0 { 0xffff } else { (seed.next() % 16) as u16 };
        d[0x1a..0x1c].copy_from_slice(&machine.to_le_bytes());
        d[0x1c..0x1e].copy_from_slice(&(user(seed) as u16).to_le_bytes());
        d[0x28..0x2a].copy_from_slice(&(user(seed) as u16).to_le_bytes());
        let ctl = |seed: &mut Seed| -> i32 { [-1, 0, 1, 2, 3][seed.next() as usize % 5] };
        d[0x20..0x24].copy_from_slice(&ctl(seed).to_le_bytes());
        d[0x24..0x28].copy_from_slice(&ctl(seed).to_le_bytes());
        live.push(i == 15 || seed.next() % 3 != 0);
        datums.push(d);
    }
    Scene { globals, datums, live, mode: [2, 3, 4][seed.next() as usize % 3] }
}

fn load(mem: &mut FlatMemory, s: &Scene) {
    put(mem, GLOBALS_PTR, &G.to_le_bytes());
    put(mem, ARRAY_PTR, &ARRAY.to_le_bytes());
    put(mem, NETWORK_PTR, &NETWORK.to_le_bytes());
    put(mem, NETWORK + 8, &s.mode.to_le_bytes());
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
/// arguments `args`, its three callees stubbed.
fn lifted(mem: &mut FlatMemory, entry: u32, args: &[u32]) -> Vec<Call> {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    put(mem, STACK, &EXIT.to_le_bytes());
    for (i, a) in args.iter().enumerate() {
        put(mem, STACK + 4 + 4 * i as u32, &a.to_le_bytes());
    }
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.x87.control = 0x027f;
    let mut calls = Vec::new();
    for _ in 0..200_000 {
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return calls,
            Flow::Call { target, .. } if [BIND, REFRESH, REMOVE].contains(&target) => {
                let sp = cpu.gpr[4];
                let arg = |n: u32| mem.read_u32(sp + 4 + 4 * n).unwrap();
                let cleanup = match target {
                    BIND => {
                        calls.push(Call::Bind { user: cpu.gpr[0] as i32, unit: cpu.gpr[1] });
                        0
                    }
                    REFRESH => {
                        calls.push(Call::Refresh { unit: cpu.gpr[0], user: arg(0) as i32, mode: arg(1) });
                        8
                    }
                    _ => {
                        calls.push(Call::Remove { player: arg(0) });
                        4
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

/// `membership::Seams`, logging.
struct Log {
    calls: Vec<Call>,
    mode: u32,
}

impl Seams for Log {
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
        Ok(self.mode)
    }
    async fn remove_player(&mut self, _: &mut PlayersState, player: u32) -> Result<(), ()> {
        self.calls.push(Call::Remove { player });
        Ok(())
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

/// The state's globals and datums against the guest's after the call.
fn compare(mem: &mut FlatMemory, st: &PlayersState, case: usize, what: &str) {
    assert_eq!(st.globals.record.bytes.to_vec(), bytes(mem, G, GLOBALS_SIZE), "{what} case {case}: the globals");
    for (h, p) in st.players.iter() {
        let at = DATA + PLAYER_SIZE * u32::from(h.index());
        assert_eq!(p.bytes[2..], bytes(mem, at, PLAYER_SIZE as usize)[2..], "{what} case {case}: player {}", h.index());
    }
}

#[test]
fn player_set_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    let mut seed = Seed(0x9a1e_5e7c_0ffe_e123);
    let (mut ran, mut calls_seen, mut removed) = (0, 0, 0);
    for case in 0..400 {
        let s = scene(&mut seed);
        let mut mem = base.clone();
        load(&mut mem, &s);
        let mut st = state(&s);
        let mut log = Log { calls: Vec::new(), mode: s.mode };
        let handles = st.players.handles();
        let h = handles[seed.next() as usize % handles.len()].raw();
        let user = [-1, 0, 1, 2, 3][seed.next() as usize % 5];
        let (entry, args, name): (u32, Vec<u32>, &str);
        match case % 4 {
            0 => {
                (entry, args, name) = (0x0014_f190, vec![h, user as u32], "set_user");
                block_on(membership::set_user(&mut st, &mut log, h, user)).unwrap();
            }
            1 => {
                (entry, args, name) = (0x0014_f270, vec![h, user as u32], "set_controller");
                membership::set_controller(&mut st, h, user);
            }
            2 => {
                // A host that is one of the machines, a stranger, or none.
                let mac = match seed.next() % 3 {
                    0 => None,
                    1 => Some([(seed.next() % 6) as u8 + 1, 0, 0, 0, 0, (seed.next() % 2) as u8]),
                    _ => Some([9, 9, 9, 9, 9, 9]),
                };
                put(&mut mem, MAC, &mac.unwrap_or([0; 6]));
                (entry, args, name) = (0x0014_c880, vec![if mac.is_some() { MAC } else { 0 }], "set_host");
                block_on(membership::set_host(&mut st, &mut log, mac)).unwrap();
            }
            _ => {
                let mut machines = [0u8; 0x60];
                for i in 0..16 {
                    machines[6 * i..6 * i + 6].copy_from_slice(&[(seed.next() % 6) as u8 + 1, 0, 0, 0, 0, (seed.next() % 2) as u8]);
                }
                // Usually keep the old machines, some moved.
                if seed.next() % 2 == 0 {
                    machines[..0x60].copy_from_slice(&s.globals[0x30..0x90]);
                    machines.rotate_left(6 * (seed.next() as usize % 4));
                }
                let mask = seed.next() & 0xffff;
                put(&mut mem, MAC, &machines);
                (entry, args, name) = (0x0014_c630, vec![mask, MAC], "set_change");
                block_on(membership::set_change(&mut st, &mut log, mask, &machines)).unwrap();
            }
        }
        let want = lifted(&mut mem, entry, &args);
        assert_eq!(log.calls, want, "{name} case {case}: the callee calls");
        compare(&mut mem, &st, case, name);
        ran += 1;
        calls_seen += want.len();
        removed += want.iter().filter(|c| matches!(c, Call::Remove { .. })).count();
    }
    assert_eq!(ran, 400);
    assert!(calls_seen > 400, "the cases reach the callees ({calls_seen})");
    assert!(removed > 20, "the cases remove players ({removed})");
}
