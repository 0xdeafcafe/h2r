//! A host for the wasm tier's modules, for tests: wasmi runs the module
//! against one linear memory holding a frame and a context, and every
//! import is emit's test-host callback or the `x87` crate's helper, so the
//! guest memory, events, accounting and atomics are the C tier's test
//! host's (`emit::host`). Pointer arguments into the frame are redirected
//! to a host copy of it, synchronised around each call.

#![allow(dead_code)]

use std::collections::HashMap;
use std::ffi::CString;

use emit::host::{CALLBACKS, CpuAbi, Ctx, ENTRY, FAULT, HARNESS_EXIT, HostEvent, JUMP, RESUME, RETURN, RETURN_TARGET, STOP, TransferAbi};
use wasmgen_abi::{self as abi, frame, transfer};
use wasmi::{Engine, FuncType, Linker, Memory, MemoryType, Module, Store, TypedFunc, Val, ValType};

/// Where the test places the frame, the context and its preempt word.
pub const FRAME: u32 = 0x1000;
pub const CTX: u32 = 0x2000;
pub const PREEMPT: u32 = 0x2010;
/// The context's direct-call block (`wasmgen_abi::direct`), when on, and
/// its entry table.
pub const DIRECT: u32 = 0x3000;
pub const LIVE: u32 = 0x4000;
/// What the entry table holds for an overridden entry.
pub const THUNK: u32 = 0xdead;

#[repr(C, align(16))]
struct HostFrame([u8; frame::SIZE as usize]);

pub struct Host {
    memory: Option<Memory>,
    frame: Box<HostFrame>,
    pub ctx: Box<Ctx>,
    strings: Vec<String>,
}

pub struct Wasm {
    pub store: Store<Host>,
    memory: Memory,
    call: TypedFunc<(i32, i32, i32, i32), i32>,
    pub entries: HashMap<u32, u32>,
    pub resumes: HashMap<u32, (u32, u32)>,
    pub registry: abi::Registry,
    /// Direct calls are on: after each handler call, [`Wasm::run`] does
    /// what the runner's `direct_end` does with the frames a hand-up left
    /// (counts them, drops them).
    direct: bool,
    /// Frames handed up so far.
    pub handed: usize,
}

/// The direct-call block as a test reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectView {
    pub budget: u64,
    pub depth: u32,
    /// `frames[..depth]`: kind, target, resume, slot.
    pub frames: Vec<[u32; 4]>,
}

/// # Safety
/// `p` points at a live `T`'s bytes.
unsafe fn bytes_of<T>(p: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((p as *const T).cast::<u8>(), size_of::<T>()) }
}

fn ty(t: abi::Ty) -> ValType {
    match t {
        abi::Ty::I32 => ValType::I32,
        abi::Ty::I64 => ValType::I64,
    }
}

/// Call import `name` with `args` (pointers already redirected); its result.
///
/// # Safety
/// Pointers are into the host frame or the context, as the ABI passes them.
unsafe fn dispatch(name: &str, a: &[u64], p: &dyn Fn(u64) -> *mut u8, strings: &[String]) -> u64 {
    use x87::abi::ffi::*;
    let c = &CALLBACKS;
    let u = |i: usize| a[i] as u32;
    let x = |i: usize| p(a[i]).cast::<x87::abi::X87Abi>();
    unsafe {
        (match name {
            "h2abi_v1_read" => (c.read)(p(a[0]).cast(), u(1), u(2), u(3), u(4), p(a[5])),
            "h2abi_v1_write" => (c.write)(p(a[0]).cast(), u(1), u(2), u(3), u(4), p(a[5])),
            "h2shim_v1_event" => (c.event)(p(a[0]).cast(), u(1), u(2), u(3), u(4)),
            abi::UNSUPPORTED => {
                let id = u(2) as usize;
                let m = CString::new(strings[id].clone()).unwrap();
                let d = CString::new(strings[id + 1].clone()).unwrap();
                (c.unsupported)(p(a[0]).cast(), u(1), m.as_ptr(), d.as_ptr())
            }
            "h2shim_v1_rdtsc" => return (c.rdtsc)(p(a[0]).cast(), u(1)),
            "h2abi_v1_atomic_rmw" => {
                (c.rmw)(p(a[0]).cast(), p(a[1]).cast(), u(2), u(3), u(4), u(5), u(6), p(a[7]).cast())
            }
            "h2abi_v1_xchg" => (c.xchg)(p(a[0]).cast(), p(a[1]).cast(), u(2), u(3), u(4), u(5), p(a[6]).cast()),
            "h2abi_v1_cmpxchg" => (c.cmpxchg)(p(a[0]).cast(), p(a[1]).cast(), u(2), u(3), u(4), u(5), p(a[6]).cast()),
            "h2x87_v1_ld_f32" => h2x87_v1_ld_f32(x(0), u(1)),
            "h2x87_v1_ld_f64" => h2x87_v1_ld_f64(x(0), a[1]),
            "h2x87_v1_ld_f80" => h2x87_v1_ld_f80(x(0), p(a[1])),
            "h2x87_v1_ld_i16" => h2x87_v1_ld_i16(x(0), u(1) as i16),
            "h2x87_v1_ld_i32" => h2x87_v1_ld_i32(x(0), u(1) as i32),
            "h2x87_v1_ld_i64" => h2x87_v1_ld_i64(x(0), a[1] as i64),
            "h2x87_v1_ld_bcd" => h2x87_v1_ld_bcd(x(0), p(a[1])),
            "h2x87_v1_ld_const" => h2x87_v1_ld_const(x(0), u(1)),
            "h2x87_v1_ld_st" => h2x87_v1_ld_st(x(0), u(1)),
            "h2x87_v1_st_f32" => h2x87_v1_st_f32(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_st_f64" => h2x87_v1_st_f64(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_st_f80" => h2x87_v1_st_f80(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_st_i16" => h2x87_v1_st_i16(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_st_i32" => h2x87_v1_st_i32(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_st_i64" => h2x87_v1_st_i64(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_st_bcd" => h2x87_v1_st_bcd(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_st_i32_trunc" => h2x87_v1_st_i32_trunc(x(0), u(1), p(a[2]).cast(), p(a[3]).cast()),
            "h2x87_v1_store_commit" => h2x87_v1_store_commit(x(0), u(1) as u16, u(2)),
            "h2x87_v1_st_st" => h2x87_v1_st_st(x(0), u(1), u(2)),
            "h2x87_v1_ftol2" => h2x87_v1_ftol2(x(0), p(a[1]).cast()),
            "h2x87_v1_arith" => h2x87_v1_arith(x(0), u(1), u(2), u(3), a[4]),
            "h2x87_v1_unary" => h2x87_v1_unary(x(0), u(1)),
            "h2x87_v1_cmp" => h2x87_v1_cmp(x(0), u(1), u(2), a[3], u(4), u(5)),
            "h2x87_v1_xam" => h2x87_v1_xam(x(0)),
            "h2x87_v1_xch" => h2x87_v1_xch(x(0), u(1)),
            "h2x87_v1_free" => h2x87_v1_free(x(0), u(1), u(2)),
            "h2x87_v1_adj_top" => h2x87_v1_adj_top(x(0), u(1) as i32),
            "h2x87_v1_cmov" => h2x87_v1_cmov(x(0), u(1), u(2)),
            "h2x87_v1_ldcw" => h2x87_v1_ldcw(x(0), u(1) as u16),
            "h2x87_v1_wait" => h2x87_v1_wait(x(0)),
            "h2x87_v1_clex" => h2x87_v1_clex(x(0)),
            "h2x87_v1_init" => h2x87_v1_init(x(0)),
            "h2x87_v1_save_image" => h2x87_v1_save_image(x(0), u(1), p(a[2])),
            "h2x87_v1_save_commit" => h2x87_v1_save_commit(x(0), u(1)),
            "h2x87_v1_load_env" => h2x87_v1_load_env(x(0), u(1), p(a[2])),
            abi::SSE => ir::interp::sse_helper(p(a[0]).cast(), u(1), p(a[2]), p(a[3])),
            n => panic!("no host for import {n}"),
        }) as u64
    }
}

impl Wasm {
    /// Instantiate `bytes` (a `wasmgen` module) with this host's imports.
    pub fn new(bytes: &[u8]) -> Wasm {
        let engine = Engine::default();
        let module = Module::new(&engine, bytes).unwrap_or_else(|e| panic!("wasmi rejects the module: {e}"));
        let registry = module
            .custom_sections()
            .find(|s| s.name() == abi::SECTION_REGISTRY)
            .map(|s| abi::Registry::decode(s.data()).unwrap())
            .expect("registry section");
        let strings = module
            .custom_sections()
            .find(|s| s.name() == abi::SECTION_STRINGS)
            .map(|s| abi::decode_strings(s.data()).unwrap())
            .expect("strings section");
        let host = Host {
            memory: None,
            frame: Box::new(HostFrame([0; frame::SIZE as usize])),
            ctx: Box::new(Ctx::new(ir::interp::FlatMemory::new(0, 0))),
            strings,
        };
        let mut store = Store::new(&engine, host);
        let memory = Memory::new(&mut store, MemoryType::new(1, None)).unwrap();
        store.data_mut().memory = Some(memory);
        let mut linker = Linker::<Host>::new(&engine);
        linker.define(abi::IMPORT_MODULE, abi::MEMORY, memory).unwrap();
        for imp in &abi::IMPORTS {
            let ft = FuncType::new(imp.params.iter().map(|t| ty(*t)), imp.result.iter().map(|t| ty(*t)));
            let name = imp.name;
            let params = imp.params;
            let result = imp.result;
            linker
                .func_new(abi::IMPORT_MODULE, name, ft, move |mut caller, args, results| {
                    let mem = caller.data().memory.unwrap();
                    let (bytes, host) = mem.data_and_store_mut(&mut caller);
                    let (f, n) = (FRAME as usize, frame::SIZE as usize);
                    host.frame.0.copy_from_slice(&bytes[f..f + n]);
                    let base = host.frame.0.as_mut_ptr();
                    let ctx = (&mut *host.ctx as *mut Ctx).cast::<u8>();
                    let a: Vec<u64> = args
                        .iter()
                        .zip(params)
                        .map(|(v, t)| match t {
                            abi::Ty::I32 => v.i32().unwrap() as u32 as u64,
                            abi::Ty::I64 => v.i64().unwrap() as u64,
                        })
                        .collect();
                    let p = |v: u64| -> *mut u8 {
                        let v = v as u32;
                        if v == CTX {
                            return ctx;
                        }
                        assert!((FRAME..FRAME + n as u32).contains(&v), "{name}: pointer {v:#x} outside the frame");
                        // SAFETY: inside the host frame.
                        unsafe { base.add((v - FRAME) as usize) }
                    };
                    // SAFETY: the pointers are the frame's or the context's.
                    let r = unsafe { dispatch(name, &a, &p, &host.strings) };
                    bytes[f..f + n].copy_from_slice(&host.frame.0);
                    if let Some(t) = result {
                        results[0] = match t {
                            abi::Ty::I32 => Val::I32(r as u32 as i32),
                            abi::Ty::I64 => Val::I64(r as i64),
                        };
                    }
                    Ok(())
                })
                .unwrap();
        }
        let instance = linker.instantiate_and_start(&mut store, &module).unwrap_or_else(|e| panic!("instantiate: {e}"));
        let call = instance.get_typed_func::<(i32, i32, i32, i32), i32>(&store, abi::EXPORT_CALL).unwrap();
        let version = instance.get_typed_func::<(), i32>(&store, abi::EXPORT_VERSION).unwrap();
        assert_eq!(version.call(&mut store, ()).unwrap() as u32, abi::VERSION);
        // The context's first word points at the preempt word, which is 0.
        let m = memory.data_mut(&mut store);
        m[CTX as usize..CTX as usize + 4].copy_from_slice(&PREEMPT.to_le_bytes());
        m[PREEMPT as usize..PREEMPT as usize + 4].copy_from_slice(&0u32.to_le_bytes());
        let entries = registry.entries.iter().map(|&(a, _, i)| (a, i)).collect();
        let resumes = registry.resumes.iter().map(|&(pc, i, s)| (pc, (i, s))).collect();
        Wasm { store, memory, call, entries, resumes, registry, direct: false, handed: 0 }
    }

    /// The entry index of function entry `addr` (its row plus one).
    pub fn entry_index(&self, addr: u32) -> u32 {
        self.registry.entries.iter().position(|e| e.0 == addr).expect("an entry row") as u32 + 1
    }

    /// Turn direct calls on: the context's second word points at a block
    /// whose entry table holds `live(entry index)` for each row, with
    /// `budget` transfers and nesting cap `cap`.
    pub fn enable_direct(&mut self, budget: u64, cap: u32, live: impl Fn(u32) -> u32) {
        use abi::direct as d;
        let rows = self.registry.entries.len() as u32;
        let m = self.memory.data_mut(&mut self.store);
        let put = |m: &mut [u8], at: u32, v: u32| m[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
        m[DIRECT as usize..(DIRECT + d::SIZE) as usize].fill(0);
        put(m, DIRECT + d::LIVE, LIVE);
        put(m, DIRECT + d::THUNK, THUNK);
        m[(DIRECT + d::BUDGET) as usize..(DIRECT + d::BUDGET) as usize + 8].copy_from_slice(&budget.to_le_bytes());
        put(m, DIRECT + d::CAP, cap);
        put(m, LIVE, 0);
        for i in 1..=rows {
            put(m, LIVE + 4 * i, live(i));
        }
        put(m, CTX + abi::ctx::DIRECT, DIRECT);
        self.direct = true;
        self.handed = 0;
    }

    /// Turn direct calls off: the context's second word is 0.
    pub fn disable_direct(&mut self) {
        let m = self.memory.data_mut(&mut self.store);
        m[(CTX + abi::ctx::DIRECT) as usize..(CTX + abi::ctx::DIRECT) as usize + 4].fill(0);
        self.direct = false;
    }

    /// Keep direct calls on but leave the frames a hand-up left in the
    /// block, for a test to read.
    pub fn disable_direct_bookkeeping(&mut self) {
        self.direct = false;
    }

    pub fn direct_view(&self) -> DirectView {
        use abi::direct as d;
        let m = self.memory.data(&self.store);
        let word = |at: u32| u32::from_le_bytes(m[at as usize..at as usize + 4].try_into().unwrap());
        let at = (DIRECT + d::BUDGET) as usize;
        let budget = u64::from_le_bytes(m[at..at + 8].try_into().unwrap());
        let depth = word(DIRECT + d::DEPTH);
        let frames = (0..depth.min(d::MAX_DEPTH))
            .map(|i| std::array::from_fn(|k| word(DIRECT + d::FRAMES + d::FRAME_SIZE * i + 4 * k as u32)))
            .collect();
        DirectView { budget, depth, frames }
    }

    pub fn ctx(&mut self) -> &mut Ctx {
        &mut self.store.data_mut().ctx
    }

    /// Set the preempt word the loop headers poll.
    pub fn set_preempt(&mut self, v: u32) {
        let m = self.memory.data_mut(&mut self.store);
        m[PREEMPT as usize..PREEMPT as usize + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Replace the context (a fresh run's memory and counters).
    pub fn set_ctx(&mut self, ctx: Ctx) {
        *self.store.data_mut().ctx = ctx;
    }

    fn write_cpu(&mut self, cpu: &CpuAbi) {
        let m = self.memory.data_mut(&mut self.store);
        // SAFETY: CpuAbi is plain old data.
        m[FRAME as usize..FRAME as usize + size_of::<CpuAbi>()].copy_from_slice(unsafe { bytes_of(cpu) });
    }

    fn read_cpu(&self) -> CpuAbi {
        let m = self.memory.data(&self.store);
        // SAFETY: CpuAbi is plain old data, any bit pattern valid.
        unsafe { std::ptr::read_unaligned(m[FRAME as usize..].as_ptr().cast::<CpuAbi>()) }
    }

    fn read_transfer(&self) -> TransferAbi {
        let m = self.memory.data(&self.store);
        let at = (FRAME + frame::TRANSFER) as usize;
        // SAFETY: as in read_cpu.
        unsafe { std::ptr::read_unaligned(m[at..].as_ptr().cast::<TransferAbi>()) }
    }

    /// Run transfers from `start` as `emit::host::Generated::run` does:
    /// until one this host can't resolve, a fault or stop, a return to
    /// [`HARNESS_EXIT`], or `max` handler calls.
    pub fn run(&mut self, cpu: &mut CpuAbi, start: TransferAbi, max: usize) -> (TransferAbi, usize) {
        let mut t = start;
        self.write_cpu(cpu);
        let mut calls = 0;
        while calls < max {
            if matches!(t.kind, FAULT | STOP) || (t.kind == RETURN && t.target_pc == HARNESS_EXIT) {
                break;
            }
            let target = t.target_pc;
            let resolved = match t.route {
                ENTRY => self.entries.get(&target).map(|i| (*i, target)),
                RESUME | RETURN_TARGET => self.resumes.get(&target).copied(),
                _ => None,
            };
            let Some((index, selector)) = resolved else { break };
            let m = self.memory.data_mut(&mut self.store);
            let eip = (FRAME + abi::cpu::EIP) as usize;
            m[eip..eip + 4].copy_from_slice(&target.to_le_bytes());
            let kind = self
                .call
                .call(&mut self.store, (index as i32, FRAME as i32, CTX as i32, selector as i32))
                .unwrap_or_else(|e| panic!("handler {index} at {selector:#x} trapped: {e}"));
            t = self.read_transfer();
            assert_eq!(kind as u32, t.kind, "the result is the transfer's kind");
            assert_eq!((t.abi_version, t.struct_size), (abi::H2ABI_VERSION, transfer::SIZE));
            calls += 1;
            if self.direct {
                let depth = (DIRECT + abi::direct::DEPTH) as usize;
                let m = self.memory.data_mut(&mut self.store);
                self.handed += u32::from_le_bytes(m[depth..depth + 4].try_into().unwrap()) as usize;
                m[depth..depth + 4].fill(0);
            }
        }
        *cpu = self.read_cpu();
        (t, calls)
    }

    /// The event a transfer names, from the context.
    pub fn event(&mut self, id: u32) -> Option<HostEvent> {
        self.ctx().event(id).cloned()
    }

    /// One run from `entry`.
    pub fn run_entry(&mut self, entry: u32, cpu: &mut CpuAbi) -> TransferAbi {
        self.run(cpu, TransferAbi::new(JUMP, ENTRY, entry), 100_000).0
    }
}
