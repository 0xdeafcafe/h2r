//! The harness: every case against the lifted function it ports
//! (docs/engine/sim-ai/ai-port-plan.md, "Rules for every lane" 8).
//!
//! One case starts both sides from the same typed seed. The oracle side scatters the seed into
//! a clone of the image's RAM (the guest's arrays laid out above the image by
//! [`sim_ai::Ai::lay_out`]), runs the lifted function on the IR interpreter and imports the
//! stores back. The port side runs the entry's typed function over the seed, and every call it
//! leaves the AI answers on the same lifted image: [`LiftedHost`] scatters the stores, runs the
//! callee and imports them, as `sim-bridge`'s `GuestHost` does over the running game.
//!
//! `Cmp::Ret`, `Cmp::Mem` and `Cmp::Rng` compare by name; every other `Cmp` except `Objects`
//! compares the whole AI store's retail bytes ([`sim_ai::Ai::encode`], stricter than the name,
//! and the sight cache and the recorded animation, which the guest import does not mirror, must
//! be empty in the seed). The object table is laid out above the image as the sim-objects
//! differentials lay it (`lay_objects`: the array header behind `global::OBJECTS`, the headers,
//! the bitmap, and each seeded body at an address of its own), scattered with
//! `ObjectTable::scatter`, and read back with `ObjectTable::import` after the oracle and after
//! every callout; `Cmp::Objects` compares the two tables' canonical bytes. A seeded
//! `Fixture::tags` is written to the guest's memory by `AiTags::write_guest` (the inverse of
//! `AiTags::load`), so the lifted side reads the tags the port reads. A case whose function has no `Entry` (no thunk to call by address) is counted
//! and skipped. Needs the base XBE (`H2_XBE`): without it the test returns at once.

use std::future::Future;
use std::task::{Context, Poll, Waker};

use guest_layout::{Fault, Mem, MemMut};
use ir::interp::{Cpu, FlatMemory};
use lifted::code::{Code, Original, step};
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;
use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE, RAW_BYTES};
use sim_ai::entry::{Args, Entry, MEMS, Ret, Slot};
use sim_ai::x::{Host, HostFuture, Stores};
use sim_ai::{Ai, AiCx, Nav};
use sim_game::GameState;
use sim_players::PlayersState;
use sim_objects::ObjectTable;
use sim_world::{Rng, Tick};

use crate::all_cases;

mod incursion;

/// Where the entry's stack starts: the return address, then the arguments.
const STACK: u32 = 0x0070_0800;
/// Where pointer blocks go, below the stack.
const BLOCKS: u32 = STACK - 0x1000;
/// An argument word of this high half and a slot below it stands for the guest pointer to that
/// record of the prop reference array: the retail functions that take the record, not its handle.
pub const PROP_REF_RECORD: u32 = 0xfeed_0000;
/// The structure tag pointer written by AiTags::write_guest for sound queries.
pub const SOUND_BSP: u32 = 0xfeec_0000;
/// Where the entry's own pointer blocks go (a callout's blocks reuse [`BLOCKS`]).
const ENTRY_BLOCKS: u32 = STACK - 0x1800;
/// The tick rate both sides run at.
const TICK_RATE: u32 = 30;
/// `[0x4e6948]`, the pointer to the engine globals.
const ENGINE_GLOBALS: u32 = 0x004e_6948;
const STEPS: u32 = 2_000_000;
/// The room the laid-out arrays and the stream's word take above the image.
const HEAP_BYTES: usize = 0x60_0000;
/// The object memory pool's region (`[4de2ec]`, `+0x2c`), and the global that names its header.
const OBJECT_POOL_BYTES: u32 = 0x4_0000;
const OBJECT_POOL: u32 = 0x004d_e2ec;
/// A guest object header's size (`ObjectHeader::SIZE`).
const OBJECT_STRIDE: u32 = 12;

/// The image's RAM as guest memory.
struct Ram<'a>(&'a mut FlatMemory);

impl Ram<'_> {
    fn span(&self, addr: u32, len: usize) -> Option<std::ops::Range<usize>> {
        let off = addr.checked_sub(self.0.base)? as usize;
        let end = off.checked_add(len)?;
        (end <= self.0.bytes.len()).then_some(off..end)
    }

    fn word(&self, at: u32) -> u32 {
        let mut b = [0u8; 4];
        self.read_bytes(at, &mut b).unwrap_or_else(|e| panic!("read {at:#x}: {e:?}"));
        u32::from_le_bytes(b)
    }
}

impl Mem for Ram<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let r = self.span(addr, buf.len()).ok_or(Fault { addr, len: buf.len() as _, write: false })?;
        buf.copy_from_slice(&self.0.bytes[r]);
        Ok(())
    }
}

impl MemMut for Ram<'_> {
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), Fault> {
        let r = self.span(addr, data.len()).ok_or(Fault { addr, len: data.len() as _, write: true })?;
        self.0.bytes[r].copy_from_slice(data);
        Ok(())
    }
}

fn bump(heap: &mut u32, len: u32) -> u32 {
    let at = heap.next_multiple_of(16);
    *heap = at + len;
    at
}

/// Lays the object table out as the guest holds it and scatters `table` into it: the array
/// header (`global::OBJECTS` points at it; capacity `+0x20`, element size `+0x24`, data `+0x44`,
/// bitmap `+0x48`), the headers, the bitmap, and a body address for each seeded body that has
/// none. `table` is then the import of what was written, so it carries the array's data address
/// (the owner words of the pool's blocks are offsets into it) and agrees with the guest.
fn lay_objects(m: &mut Ram<'_>, heap: &mut u32, table: &mut ObjectTable) {
    let cap = table.capacity();
    let header = bump(heap, 0x4c);
    let data = bump(heap, cap * OBJECT_STRIDE);
    let bitmap = bump(heap, cap.div_ceil(32) * 4);
    let put = |m: &mut Ram<'_>, at: u32, v: u32| m.write_bytes(at, &v.to_le_bytes()).expect("the object array");
    put(m, header + 0x20, cap);
    put(m, header + 0x24, OBJECT_STRIDE);
    m.write_bytes(header + 0x29, &[1]).expect("the object array");
    put(m, header + 0x2c, 0x6440_7440);
    put(m, header + 0x44, data);
    put(m, header + 0x48, bitmap);
    put(m, guest_layout::global::OBJECTS.base, header);
    // The object memory pool (`18e1f0`'s header, `memory_pool.md`): empty, its region right behind
    // the header, gap filling on (`18e2b0` tries the first gap, then the head, then the tail), so a
    // callee that allocates an object body (`18e2b0`) runs; `ObjectTable::import` reads it back
    // with the blocks the guest placed.
    let pool = bump(heap, 0x40);
    let region = bump(heap, OBJECT_POOL_BYTES);
    put(m, pool + 0x28, region);
    put(m, pool + 0x2c, OBJECT_POOL_BYTES);
    put(m, pool + 0x30, OBJECT_POOL_BYTES);
    m.write_bytes(pool + 0x3d, &[1]).expect("the object pool");
    put(m, OBJECT_POOL, pool);
    let live: Vec<_> = table.iter().map(|(h, _)| h).collect();
    for h in live {
        let len = match table.get(h) {
            Some(r) if r.body_addr == 0 && !r.body.is_empty() => r.body.len() as u32,
            _ => continue,
        };
        let at = bump(heap, len);
        table.get_mut(h).expect("live").body_addr = at;
    }
    table.scatter(m).expect("scatter the objects");
    *table = ObjectTable::import(&*m).unwrap_or_else(|e| panic!("import the objects: {e:?}")).expect("the object array");
}

/// The lifted image the callees and the oracle run on.
struct Lifted {
    code: Original,
    ram: FlatMemory,
    heap: u32,
}

impl Lifted {
    /// A fresh clone of the image with `ai` laid out above it, the stream's word made and the
    /// seed scattered.
    fn seeded(image: &Image, f: &mut Fixture) -> Self {
        let (ai, rng, tags) = (&mut f.ai, &f.rng, &f.tags);
        let mut ram = image.ram.clone();
        let mut heap = ram.base + ram.bytes.len() as u32;
        let end = (ram.bytes.len() + HEAP_BYTES).max((RAW_BASE - ram.base + RAW_BYTES) as usize);
        assert!(heap + HEAP_BYTES as u32 <= RAW_BASE, "the harness's heap reaches the cases' guest blocks");
        ram.bytes.resize(end, 0);
        let mut m = Ram(&mut ram);
        ai.lay_out(&mut m, &mut heap).expect("lay out the AI's arrays");
        tags.write_guest(&mut m, &mut heap).expect("write the tags");
        lay_objects(&mut m, &mut heap, &mut f.objects);
        // The game time (`[0x510c54]`): the rate (`+2`), the tick length (`+4`) and the tick (`+8`),
        // as the port's `Tick::new(0, TICK_RATE)` holds them. An unseeded image has a zero rate, and the
        // tick conversions (`201c80`, `perception`) divide by it.
        let time = heap.next_multiple_of(16);
        heap = time + 16;
        let mut block = [0u8; 16];
        block[2..4].copy_from_slice(&(TICK_RATE as u16).to_le_bytes());
        block[4..8].copy_from_slice(&(1.0 / TICK_RATE as f32).to_le_bytes());
        m.write_bytes(time, &block).expect("the game time block");
        m.write_bytes(guest_layout::points::GAME_TIME.base, &time.to_le_bytes()).expect("the game time pointer");
        // The engine globals (`[0x4e6948]`): the mode word at `+8`; the client byte at `+0xc`
        // stays clear (the port's `Env::client` is false).
        let engine = heap.next_multiple_of(16);
        heap = engine + 16;
        m.write_bytes(engine + 8, &f.engine_mode.to_le_bytes()).expect("the engine mode");
        m.write_bytes(ENGINE_GLOBALS, &engine.to_le_bytes()).expect("the engine pointer");
        let word = heap.next_multiple_of(16);
        m.write_bytes(guest_layout::points::RANDOM_SEEDS.base, &word.to_le_bytes()).expect("the seeds pointer");
        for (at, bytes) in &f.raw {
            m.write_bytes(*at, bytes).unwrap_or_else(|e| panic!("seed the guest block at {at:#x}: {e:?}"));
        }
        let mut l = Self { code: image.original(), ram, heap: word + 4 };
        l.put(ai, rng);
        l
    }

    /// The stores into the image's memory.
    fn put(&mut self, ai: &mut Ai, rng: &Rng) {
        let mut m = Ram(&mut self.ram);
        ai.mark_all_dirty();
        ai.scatter(&mut m).expect("scatter the AI");
        let word = m.word(guest_layout::points::RANDOM_SEEDS.base);
        m.write_bytes(word, &rng.state().to_le_bytes()).expect("the seed word");
    }

    /// The objects out of the image's memory.
    fn objects(&mut self) -> ObjectTable {
        let m = Ram(&mut self.ram);
        ObjectTable::import(&m).unwrap_or_else(|e| panic!("import the objects: {e:?}")).expect("the object array")
    }

    /// The stores out of the image's memory.
    fn take(&mut self, ai: &mut Ai, rng: &mut Rng) {
        let m = Ram(&mut self.ram);
        ai.import(&m).unwrap_or_else(|e| panic!("import the AI: {e:?}"));
        let word = m.word(guest_layout::points::RANDOM_SEEDS.base);
        *rng = Rng::new(m.word(word));
    }

    /// Writes `args`' pointer blocks from `base` and returns the arguments with the pointers in
    /// their slots (and no blocks), and where each block is.
    fn place(&mut self, args: &Args, base: u32) -> (Args, [u32; MEMS]) {
        let mut out = Args { mem: Default::default(), ..args.clone() };
        // A word `PROP_REF_RECORD | slot` is the guest pointer to that prop reference record.
        let header = Ram(&mut self.ram).word(sim_ai::guest::at::PROP_REFS);
        let data = Ram(&mut self.ram).word(header + 0x44);
        for w in out.regs.iter_mut().chain(out.stack.iter_mut()) {
            if *w >> 16 == PROP_REF_RECORD >> 16 {
                *w = data + (*w & 0xffff) * 0x3c;
            } else if *w == SOUND_BSP {
                *w = Ram(&mut self.ram).word(sim_collision::layout::ACTIVE_STRUCTURE);
                assert_ne!(*w, 0, "missing structure for a sound query");
            }
        }
        let mut at = [0u32; MEMS];
        let mut next = base;
        for (i, m) in args.mem.iter().enumerate() {
            let Some(m) = m else { continue };
            at[i] = next;
            next += (m.words.len() as u32 * 4).next_multiple_of(16);
            let bytes: Vec<u8> = m.words.iter().flat_map(|w| w.to_le_bytes()).collect();
            assert!(self.ram.load(at[i], &bytes), "pointer block outside the image's RAM");
            match m.at {
                Slot::Reg(r) => out.regs[r as usize] = at[i],
                Slot::Stack(s) => out.stack[usize::from(s)] = at[i],
            }
        }
        (out, at)
    }

    /// The blocks `place` wrote, as the callee left them.
    fn read_back(&self, args: &mut Args, at: &[u32; MEMS]) {
        for (i, m) in args.mem.iter_mut().enumerate() {
            let Some(m) = m else { continue };
            let len = m.words.len() * 4;
            let from = (at[i] - self.ram.base) as usize;
            for (w, c) in m.words.iter_mut().zip(self.ram.bytes[from..from + len].chunks_exact(4)) {
                *w = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            }
        }
    }

    /// Runs the lifted function at `addr` with `args`, its pointer blocks read back into `args`.
    fn run(&mut self, addr: u32, args: &mut Args) -> Ret {
        // The game normally constructs the arena before 25c170. Supply
        // its allocate(size) slot only. The original creates the array
        // headers, bitmaps and pointers and chooses all three capacities.
        const ALLOCATE: u32 = 0xfffe_0010;
        if addr == 0x25c170 {
            let manager = bump(&mut self.heap, 8);
            let mut m = Ram(&mut self.ram);
            m.write_bytes(0x0051_0c2c, &manager.to_le_bytes()).expect("arena");
            m.write_bytes(manager, &(manager + 4).to_le_bytes()).expect("vtable");
            m.write_bytes(manager + 4, &ALLOCATE.to_le_bytes()).expect("allocate slot");
        }
        let (put, at) = self.place(args, BLOCKS);
        let (regs, stack) = (put.regs, put.stack);
        assert!(self.ram.load(STACK, &HARNESS_EXIT.to_le_bytes()));
        for (i, a) in stack.iter().enumerate() {
            assert!(self.ram.load(STACK + 4 + 4 * i as u32, &a.to_le_bytes()));
        }
        self.code.prime(addr);
        let mut cpu = Cpu { eip: addr, ..Cpu::default() };
        // The game thread's x87 control word, as sim-bridge's lifted_diff sets it.
        cpu.x87.control = 0x027f;
        // eax, ecx, edx, ebx, esp, ebp, esi, edi; `Args::regs` is eax, ecx, edx, ebx, esi, edi, ebp.
        cpu.gpr = [regs[0], regs[1], regs[2], regs[3], STACK, regs[6], regs[4], regs[5]];
        cpu.xmm[0] = u128::from(args.xmm0);
        let mut steps = 0;
        while cpu.eip != HARNESS_EXIT {
            steps += 1;
            if steps >= STEPS {
                // The stack's words, return addresses among them: where the loop was entered from.
                let sp = cpu.gpr[4];
                let words: Vec<String> = (0..64).map(|i| format!("{:x}", Ram(&mut self.ram).word(sp + 4 * i))).collect();
                panic!("the lifted body at {addr:#x} ran past {STEPS} steps at {:#x}; stack {words:?}", cpu.eip);
            }
            if addr == 0x25c170 && cpu.eip == ALLOCATE {
                let sp = cpu.gpr[4];
                let m = Ram(&mut self.ram);
                let size = m.word(sp + 4);
                assert!(size > 0 && size <= RAW_BASE - self.heap.next_multiple_of(16));
                cpu.gpr[0] = bump(&mut self.heap, size);
                cpu.eip = m.word(sp);
                cpu.gpr[4] += 8;
                continue;
            }
            step(&mut self.code, &mut cpu, &mut self.ram).unwrap_or_else(|e| panic!("the lifted body at {addr:#x}: {e}"));
        }
        self.read_back(args, &at);
        assert_eq!(
            cpu.x87.tag, 0xffff,
            "the callee at {addr:#x} left a float on the x87 stack; the harness reads xmm0 only"
        );
        Ret { eax: cpu.gpr[0], float: f32::from_bits(cpu.xmm[0] as u32) }
    }
}

/// The port side's host: every callee runs on the lifted image.
struct LiftedHost {
    l: Lifted,
    /// The addresses called out to, in order.
    calls: Vec<u32>,
}

impl Host for LiftedHost {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, st: Stores<'a>) -> HostFuture<'a> {
        Box::pin(async move {
            self.calls.push(addr);
            if st.objects.is_dirty() {
                st.objects.scatter(&mut Ram(&mut self.l.ram)).expect("scatter the objects");
                st.objects.clear_dirty();
            }
            self.l.put(st.ai, st.rng);
            let r = self.l.run(addr, args);
            self.l.take(st.ai, st.rng);
            *st.objects = self.l.objects();
            r
        })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        Ram(&mut self.l.ram).read_bytes(addr, out).unwrap_or_else(|e| panic!("read {addr:#x}: {e:?}"));
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        Ram(&mut self.l.ram).write_bytes(addr, bytes).unwrap_or_else(|e| panic!("write {addr:#x}: {e:?}"));
    }
}

fn entry_of(addr: u32) -> Option<Entry> {
    if addr == 0xbaf80 {
        use sim_ai::entry::{Reg, RetKind, Sig};
        return Some(Entry::new(addr, Sig::new(&[Reg::Ecx], 0, RetKind::Eax), |cx, args| {
            Box::pin(async move {
                Ret::eax(sim_ai::x::obj::object_get_ultimate_parent(cx, sim_world::Handle::from_raw(args.ecx())).await)
            })
        }));
    }
    if addr == 0xb9fc0 {
        use sim_ai::entry::{Reg, RetKind, Sig};
        return Some(Entry::new(addr, Sig::new(&[Reg::Eax, Reg::Esi, Reg::Edi], 0, RetKind::None), |cx, args| {
            Box::pin(async move {
                let mut forward = (args.esi() != 0).then_some([0.; 3]);
                let mut up = (args.edi() != 0).then_some([0.; 3]);
                sim_ai::x::obj::object_get_orientation(cx, args.eax(), forward.as_mut(), up.as_mut()).await;
                for (at, axis) in [(args.esi(), forward), (args.edi(), up)] {
                    if let Some(axis) = axis {
                        for (i, v) in axis.into_iter().enumerate() {
                            cx.set_mem_u32(at + 4 * i as u32, v.to_bits());
                        }
                    }
                }
                Ret::none()
            })
        }));
    }
    // These AI helpers run under native callers without installing a hook.
    if let Some(entry) = crate::actor_helpers::actor_entries(addr)
        .or_else(|| crate::path::refs::path_entries(addr))
        .or_else(|| crate::path::build2::attractor_entries(addr))
    {
        return Some(entry);
    }
    if addr == 0x1df950 {
        use sim_ai::entry::{Reg, RetKind, Sig};
        return Some(Entry::new(addr, Sig::new(&[Reg::Edi, Reg::Ebx], 0, RetKind::None), |cx, args| {
            Box::pin(async move {
                sim_ai::x::ai::game_allegiance_provoke(cx, args.edi() as i16, args.ebx() as i16).await;
                Ret::none()
            })
        }));
    }
    if addr == 0x25ccd0 {
        use sim_ai::entry::{Reg, RetKind, Sig};
        return Some(Entry::new(addr, Sig::new(&[Reg::Edx], 3, RetKind::Al), |cx, args| {
            Box::pin(async move {
                assert_eq!(args.edx(), 0, "the clump caller supplies no eye");
                let at = args.stack(0);
                let mut obs = [0; sim_ai::l2::OBS_LEN];
                cx.mem_read(at, &mut obs);
                let refreshed = sim_ai::perception::prop_state_refresh(cx, None, &mut obs, args.stack(1), args.stack(2) as i16).await;
                cx.mem_write(at, &obs);
                Ret::al(refreshed)
            })
        }));
    }
    // This inner helper runs through its callers in the game. Exercise the
    // independent source and destination arguments directly in the oracle.
    if addr == 0x25d020 {
        use sim_ai::entry::{RetKind, Sig};
        return Some(Entry::new(addr, Sig::new(&[], 6, RetKind::Al), |cx, args| {
            Box::pin(async move {
                Ret::al(sim_ai::perception::prop_perceive(
                    cx, sim_world::Handle::from_raw(args.stack(0)), args.stack(1),
                    args.stack(2) as i16, args.stack(3), args.stack(5),
                ).await)
            })
        }));
    }
    // `1caa10` runs only under its AI callers in the game: the root vehicle of `esi`.
    if addr == 0x1caa10 {
        use sim_ai::entry::{Reg, RetKind, Sig};
        return Some(Entry::new(addr, Sig::new(&[Reg::Esi], 0, RetKind::Eax), |cx, args| {
            Box::pin(async move { Ret::eax(sim_ai::top_tail::ai_get_root_vehicle(cx, args.esi())) })
        }));
    }
    // `1e28b0` and `1c9e10` have no hook: the lifted ones run in the game, and `1c9e10` jumps to `1e28b0` with `edi` and
    // `xmm0` as its caller left them. The oracle calls the ports with the registers: the actor or object in `eax`, the
    // direction's address in `edi` (read only when the stun passes its limit) and the amount in `xmm0`.
    if addr == 0x1e28b0 || addr == 0x1c9e10 {
        use sim_ai::entry::{Reg, RetKind, Sig};
        let sig = Sig::new(&[Reg::Eax, Reg::Edi], 0, RetKind::None);
        return Some(if addr == 0x1e28b0 {
            Entry::new(addr, sig, |cx, args| {
                Box::pin(async move {
                    let amount = f32::from_bits(args.xmm0);
                    sim_ai::actor_helpers::actor_handle_stun_at(cx, sim_world::Handle::from_raw(args.eax()), args.edi(), amount);
                    Ret::none()
                })
            })
        } else {
            Entry::new(addr, sig, |cx, args| {
                Box::pin(async move {
                    sim_ai::top::ai_handle_stun(cx, args.eax(), args.edi(), f32::from_bits(args.xmm0));
                    Ret::none()
                })
            })
        });
    }
    // `b9dd0` is reached through `x::obj::object_get_origin`, which reads the AI's own table or calls the guest: the object
    // in `eax`, the position written at `esi`.
    if addr == 0xb9dd0 {
        use sim_ai::entry::{Reg, RetKind, Sig};
        return Some(Entry::new(addr, Sig::new(&[Reg::Eax, Reg::Esi], 0, RetKind::None), |cx, args| {
            Box::pin(async move {
                let at = sim_ai::x::obj::object_get_origin(cx, args.eax()).await;
                for (i, v) in at.iter().enumerate() {
                    cx.set_mem_u32(args.esi() + 4 * i as u32, v.to_bits());
                }
                Ret::none()
            })
        }));
    }
    // The dialogue pattern's matchers run only under its entry (`20c440`) in the game. The
    // pattern weight is stack 2's pointer (null for none): read before the call and written
    // back after, so `Cmp::Mem` compares it with the block the lifted function scaled.
    {
        use sim_ai::dialogue;
        use sim_ai::entry::{Reg, RetKind, Sig};
        match addr {
            0x20bb70 => {
                return Some(Entry::new(addr, Sig::new(&[Reg::Ecx], 0, RetKind::Al), |cx, args| {
                    Box::pin(async move { Ret::al(dialogue::is_turret(cx, args.ecx())) })
                }));
            }
            0x20bbb0 => {
                return Some(Entry::new(addr, Sig::new(&[], 3, RetKind::Al), |cx, args| {
                    Box::pin(async move {
                        let at = args.stack(2);
                        let mut weight = (at != 0).then(|| f32::from_bits(cx.mem_u32(at)));
                        let hit = dialogue::matches_object_type(cx, args.stack(0) as u16, args.stack(1), weight.as_mut()).await;
                        if let Some(w) = weight {
                            cx.set_mem_u32(at, w.to_bits());
                        }
                        Ret::al(hit)
                    })
                }));
            }
            0x20c2f0 => {
                return Some(Entry::new(addr, Sig::new(&[], 3, RetKind::Al), |cx, args| {
                    Box::pin(async move {
                        let at = args.stack(2);
                        let mut weight = (at != 0).then(|| f32::from_bits(cx.mem_u32(at)));
                        let hit = dialogue::matches_ai_type_name(cx, args.stack(0), args.stack(1), weight.as_mut()).await;
                        if let Some(w) = weight {
                            cx.set_mem_u32(at, w.to_bits());
                        }
                        Ret::al(hit)
                    })
                }));
            }
            _ => {}
        }
    }
    sim_ai::all_entries().into_iter().flat_map(|(_, e)| e.iter()).find(|e| e.addr == addr).copied()
}

/// Drives a future that never suspends (the lifted host answers at once).
fn drive<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Runs one case; false when its function has no entry.
fn run_case(image: &Image, module: &str, c: &Case, original_failures: &mut Vec<String>) -> bool {
    run_case_calls(image, module, c, original_failures).is_some()
}

/// Runs one case; the addresses the port called out to, in order, or `None` when its function has no entry.
fn run_case_calls(image: &Image, module: &str, c: &Case, original_failures: &mut Vec<String>) -> Option<Vec<u32>> {
    // The Rust property getters return values. Compare those with the bytes
    // behind retail's pointer instead of manufacturing a guest address.
    let lookup = matches!(c.addr, 0x1e4f90 | 0x1e5240 | 0x1e5450);
    let entry = entry_of(c.addr);
    if !lookup && entry.is_none() {
        return None;
    }
    let name = format!("{module}: {:?} ({:#x})", c.name, c.addr);
    // A gap can panic before the result assertions that name the case.
    struct Context<'a>(&'a str);
    impl Drop for Context<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!("differential case: {}", self.0);
            }
        }
    }
    let _context = Context(&name);
    let seeded = || {
        let mut f = Fixture::new();
        (c.seed)(&mut f);
        f
    };
    // The oracle.
    let mut f = seeded();
    // The stream as the seed leaves it, before the lifted function runs.
    let seed_stream = f.rng.state();
    let mut o = Lifted::seeded(image, &mut f);
    let mut oargs = c.args.clone();
    let arena = o.heap;
    let oret = o.run(c.addr, &mut oargs);
    if c.addr == 0x25c170 {
        // Pool::new includes data_make_valid. The game separates allocation
        // from validation, which seeds the salt from the array name. Check
        // the newly allocated headers before running that lifted step.
        use sim_ai::entry::Reg;
        use sim_ai::guest::at;
        for field in [at::PROPS, at::PROP_REFS, at::TRACKS] {
            let m = Ram(&mut o.ram);
            let header = m.word(field);
            assert!((arena..o.heap).contains(&header), "{name}: missing new array");
            assert_eq!(m.word(header + 0x38), 0, "{name}: occupied new array");
            o.run(0x16b790, &mut Args::none().with_reg(Reg::Eax, header));
        }
    }
    let (mut oai, mut orng) = (Ai::new(), Rng::new(0));
    o.take(&mut oai, &mut orng);
    // What the lifted original itself left, before the port is compared with it: a speaker case
    // that expects a speaker must have the original append one (both sides appending nothing
    // would pass the comparison and prove nothing). Only the dialogue module's `20c440` cases.
    let speaker_case = crate::dialogue::is_speaker_case(module, c);
    if speaker_case {
        crate::dialogue::check_original(c, &oargs, orng.state() != seed_stream, original_failures);
    }
    let oobjects = o.objects();

    // The port.
    let mut f = seeded();
    let mut host = LiftedHost { l: Lifted::seeded(image, &mut f), calls: Vec::new() };
    let players = PlayersState::default();
    let mut game = GameState::default();
    game.inputs.engine = Some(sim_game::engine::Env { mode: f.engine_mode, ..Default::default() });
    // The pair tables the guest holds at `[0x4f55ec]` (a seeded raw block), in the game store the port reads.
    if speaker_case {
        crate::dialogue::seed_game(&f, &mut game);
    }
    let nav = Nav::default();
    let mut pargs = c.args.clone();
    let (put, at) = host.l.place(&pargs, ENTRY_BLOCKS);
    let (entry, pret) = {
        let mut cx = AiCx {
            ai: &mut f.ai,
            objects: &mut f.objects,
            players: &players,
            game: &game,
            rng: &mut f.rng,
            tick: Tick::new(0, TICK_RATE),
            tags: &f.tags,
            nav: &nav,
            host: &mut host,
        };
        if lookup {
            assert!(matches!(c.compare, [Cmp::Ret]));
            crate::actor_tail::check_lookup(&mut cx, c.addr, &put, oret.eax);
            return Some(host.calls);
        }
        let entry = entry.expect("checked before the lifted run");
        (entry, drive((entry.call)(&mut cx, &put)))
    };
    host.l.read_back(&mut pargs, &at);
    for cmp in c.compare {
        match cmp {
            Cmp::Ret => {
                // Compare every bit of the declared return. For example, 249d60
                // returns a distance in xmm0 and can leave a cluster index in eax.
                use sim_ai::entry::RetKind;
                let bits = |r: &Ret| match entry.sig.ret {
                    RetKind::Float => r.float.to_bits(),
                    RetKind::Al => r.eax & 0xff,
                    // The reference frame is returned in AX. Higher bits are scratch.
                    RetKind::Eax if c.addr == 0x210310 => r.eax & 0xffff,
                    RetKind::Eax => r.eax,
                    RetKind::None => panic!("{name}: asked for the return of a void function"),
                };
                assert_eq!(bits(&pret), bits(&oret), "{name}: the return");
            }
            Cmp::Mem => assert_eq!(pargs.mem, oargs.mem, "{name}: the pointer blocks"),
            Cmp::Raw => {
                for (at, bytes) in &f.raw {
                    let (mut a, mut b) = (vec![0u8; bytes.len()], vec![0u8; bytes.len()]);
                    Ram(&mut o.ram).read_bytes(*at, &mut a).expect("the oracle's guest block");
                    Ram(&mut host.l.ram).read_bytes(*at, &mut b).expect("the port's guest block");
                    for &(m_at, m_len) in &f.raw_masks {
                        for k in m_at..m_at + m_len {
                            if let Some(i) = k.checked_sub(*at).filter(|&i| (i as usize) < a.len()) {
                                a[i as usize] = 0;
                                b[i as usize] = 0;
                            }
                        }
                    }
                    if let Some(i) = (0..a.len()).find(|&i| a[i] != b[i]) {
                        panic!(
                            "{name}: the guest block at {at:#x} differs at +{i:#x}: oracle {:02x?} port {:02x?}",
                            &a[i.saturating_sub(4)..(i + 12).min(a.len())],
                            &b[i.saturating_sub(4)..(i + 12).min(b.len())]
                        );
                    }
                }
            }
            Cmp::Rng => assert_eq!(f.rng.state(), orng.state(), "{name}: the stream"),
            Cmp::Objects => assert_eq!(f.objects.encode(), oobjects.encode(), "{name}: the object table"),
            Cmp::Valid => assert_eq!(f.ai.valid_flags(), oai.valid_flags(), "{name}: the arrays' valid bytes"),
            _ => assert_eq!(f.ai.encode(), oai.encode(), "{name}: the AI's store ({cmp:?}; compared whole)"),
        }
    }
    Some(host.calls)
}

#[test]
fn cases_match_the_lifted_original() {
    let Some(image) = Image::get() else { return };
    let (mut ran, mut skipped) = (0, 0);
    // The speaker cases whose original did not do what the seed says, reported together at the end.
    let mut original_failures = Vec::new();
    let only = std::env::var("H2_CASE_MODULE").ok();
    for (module, cases) in all_cases() {
        if only.as_deref().is_some_and(|o| !module.starts_with(o)) {
            continue;
        }
        for c in &cases {
            // `H2_CASE_ADDR=25d610,25d970`: only the cases of these functions.
            if std::env::var("H2_CASE_ADDR").is_ok_and(|v| !v.split(',').any(|a| u32::from_str_radix(a.trim().trim_start_matches("0x"), 16) == Ok(c.addr))) {
                continue;
            }
            if run_case(image, module, c, &mut original_failures) {
                ran += 1;
            } else {
                skipped += 1;
            }
        }
    }
    eprintln!("sim-ai differential: {ran} cases against the lifted original, {skipped} without an entry");
    crate::dialogue::report_original_failures(&original_failures);
}

/// A typed object read makes no callout. A fallback calls the original exactly once.
fn compare_object_reads(cases: Vec<(Case, bool)>) {
    let Some(image) = Image::get() else { return };
    let mut original_failures = Vec::new();
    assert!(!cases.is_empty());
    for (c, typed) in cases {
        let calls = run_case_calls(image, "x::obj", &c, &mut original_failures).expect("object read entry");
        let expected = if typed { &[][..] } else { std::slice::from_ref(&c.addr) };
        assert_eq!(calls, expected, "{:?}: the callouts the port made", c.name);
    }
}

#[test]
fn origin_matches_the_lifted_original() {
    compare_object_reads(crate::obj_origin::cases());
}

#[test]
fn basis_matches_the_lifted_original() {
    compare_object_reads(crate::obj_origin::basis_cases());
}

#[test]
fn ultimate_parent_matches_the_lifted_original() {
    compare_object_reads(crate::obj_origin::parent_cases());
}

/// The seat walks are Rust (`sim_ai::seats`): the last-man matcher's and the vehicle search's cases run the lifted
/// `c8b80`, `c8a40` and `c8f60` nested under the oracle over a seeded seat chain, and the port side calls none of
/// them out.
#[test]
fn the_seat_cases_call_no_seat_walk() {
    let Some(image) = Image::get() else { return };
    let mut original_failures = Vec::new();
    let cases: Vec<Case> = crate::dialogue::cases()
        .into_iter()
        .filter(|c| (c.addr == 0x20bbb0 && c.name.contains("last man")) || (c.addr == 0x20c440 && c.name.contains("vehicle search")))
        .collect();
    assert!(cases.len() >= 10, "the seat cases: {}", cases.len());
    for c in &cases {
        let calls = run_case_calls(image, "dialogue", c, &mut original_failures).unwrap_or_else(|| panic!("{:?}: no entry", c.name));
        assert!(!calls.iter().any(|a| [0xc8a40, 0xc8b80, 0xc8f60].contains(a)), "{:?}: the port called a seat walk: {calls:x?}", c.name);
    }
    crate::dialogue::report_original_failures(&original_failures);
}
