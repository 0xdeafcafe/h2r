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
use wasmgen_abi::{self as abi, fastmem, frame, transfer};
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

/// A Rust handler of this host (what the runtime's overrides and kernel
/// exports are): it runs on the CPU and the context and returns the
/// transfer the runner goes on with. The runner ([`Wasm::run`]) and the
/// host-call thunk (`h2w_thunk_v1`) both run it for its address.
pub type HostFn = fn(&mut CpuAbi, &mut Ctx) -> TransferAbi;

/// A host function that adds `0x11` to EAX and returns as `ret` does: the
/// return address popped, a `RETURN` to it.
pub fn host_add(cpu: &mut CpuAbi, ctx: &mut Ctx) -> TransferAbi {
    cpu.gpr[0] = cpu.gpr[0].wrapping_add(0x11);
    let esp = cpu.gpr[4];
    let ret = ctx.mem.read_u32(esp).expect("the return address");
    cpu.gpr[4] = esp + 4;
    cpu.eip = ret;
    TransferAbi::new(RETURN, RETURN_TARGET, ret)
}

/// With a fast-memory view ([`Wasm::with_view`]): the view
/// (`FastAccess`), the `MemoryShared` it names, guest RAM (physical 0)
/// and the page table, as the runtime lays them out on wasm32
/// (`wasmgen_abi::fastmem`).
pub const VIEW: u32 = 0x5000;
pub const SHARED: u32 = 0x6000;
pub const RAM: u32 = 0x1_0000;
pub const PAGES: u32 = 0x10_0000;
/// The memory a view needs: the page table's 2^20 entries end it.
const VIEW_MEMORY_PAGES: u64 = ((PAGES + (1 << 20) * fastmem::PAGE_SIZE) >> 16) as u64;

#[repr(C, align(16))]
struct HostFrame([u8; frame::SIZE as usize]);

pub struct Host {
    memory: Option<Memory>,
    frame: Box<HostFrame>,
    pub ctx: Box<Ctx>,
    strings: Vec<String>,
    /// A view is in the frame: guest RAM is the test host's memory
    /// ([`Ctx::mem`], `MEM_BASE` at physical 0), copied into the linear
    /// memory around every call so the in-place accesses and the
    /// helpers see the same bytes.
    view: bool,
    /// Accesses the module made in place, settled from the view.
    pub fast_accesses: u64,
    /// The Rust handlers, by address ([`HostFn`]).
    hosts: HashMap<u32, HostFn>,
    /// Function and interior entries to handler index, for the thunk.
    entries: HashMap<u32, u32>,
    /// `h2w_call`, for the thunk to run a generated handler.
    call: Option<TypedFunc<(i32, i32, i32, i32), i32>>,
    /// The thunk's floor (`runtime::direct`): the frames below it are an
    /// enclosing thunk's caller's.
    floor: u32,
    /// Host-call thunk calls, and the frames a thunk handed past.
    pub thunks: usize,
    pub thunk_handed: usize,
}

fn rd32(b: &[u8], at: u32) -> u32 {
    u32::from_le_bytes(b[at as usize..at as usize + 4].try_into().unwrap())
}
fn wr32(b: &mut [u8], at: u32, v: u32) {
    b[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
}
fn rd64(b: &[u8], at: u32) -> u64 {
    u64::from_le_bytes(b[at as usize..at as usize + 8].try_into().unwrap())
}
fn wr64(b: &mut [u8], at: u32, v: u64) {
    b[at as usize..at as usize + 8].copy_from_slice(&v.to_le_bytes());
}

impl Host {
    /// The runtime's `access_budget`.
    fn budget(&self) -> u64 {
        self.ctx.slice.filter(|&l| l > 0).unwrap_or(u64::MAX)
    }
    /// The runtime's `sync_accesses`: charge what the view counted, as
    /// the test host's `spend` charges a helper call.
    fn settle(&mut self, bytes: &mut [u8]) {
        let n = rd64(bytes, VIEW + fastmem::VIEW_ACCESSES);
        wr64(bytes, VIEW + fastmem::VIEW_ACCESSES, 0);
        self.fast_accesses += n;
        let ctx = &mut self.ctx;
        ctx.charged += n;
        if let Some(left) = ctx.slice.filter(|&l| l > 0 && n > 0) {
            if n >= left {
                ctx.slice = Some(0);
                ctx.preempt.fetch_or(1, std::sync::atomic::Ordering::Relaxed);
            } else {
                ctx.slice = Some(left - n);
            }
        }
    }
    /// Generated code stops: the host takes RAM and the count.
    fn leave_code(&mut self, bytes: &mut [u8]) {
        if !self.view {
            return;
        }
        self.settle(bytes);
        let n = self.ctx.mem.bytes.len();
        self.ctx.mem.bytes.copy_from_slice(&bytes[RAM as usize..RAM as usize + n]);
    }
    /// The bits the test host's slice set on its own preempt word (a
    /// helper or a host function spent the slice), onto the module's.
    fn sync_word(&mut self, bytes: &mut [u8]) {
        let w = self.ctx.preempt.swap(0, std::sync::atomic::Ordering::Relaxed);
        if w != 0 {
            wr32(bytes, PREEMPT, rd32(bytes, PREEMPT) | w);
        }
    }
    /// Generated code goes on: RAM and the budget back into the memory.
    fn enter_code(&mut self, bytes: &mut [u8]) {
        self.sync_word(bytes);
        if !self.view {
            return;
        }
        let n = self.ctx.mem.bytes.len();
        bytes[RAM as usize..RAM as usize + n].copy_from_slice(&self.ctx.mem.bytes);
        wr64(bytes, VIEW + fastmem::VIEW_BUDGET, self.budget());
    }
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
    /// The runner's trips in the last [`Wasm::run`]: every transfer it
    /// routed, to a generated handler or a host function.
    pub trips: usize,
    /// Take the runtime's preemption at the runner's safe points: when
    /// the preempt word has a bit but `IRQ_QUEUED`, record the transfer
    /// the run would stop with and the CPU there in [`Wasm::stops`], clear
    /// the word and the slice, and go on with it, as a resume does.
    pub preempt_stops: bool,
    pub stops: Vec<(TransferAbi, CpuAbi)>,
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

thread_local! {
    static SSE_CALLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times a module on this thread has called the SSE helper
/// import (`ir::interp::sse_helper`).
#[allow(dead_code)]
pub fn sse_helper_calls() -> u64 {
    SSE_CALLS.with(|c| c.get())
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
            abi::SSE => {
                SSE_CALLS.with(|c| c.set(c.get() + 1));
                ir::interp::sse_helper(p(a[0]).cast(), u(1), p(a[2]), p(a[3]))
            }
            n => panic!("no host for import {n}"),
        }) as u64
    }
}

impl Wasm {
    /// Instantiate `bytes` (a `wasmgen` module) with this host's imports.
    pub fn new(bytes: &[u8]) -> Wasm {
        Self::instantiate(bytes, None)
    }

    /// [`Wasm::new`] with a fast-memory view in every frame: the guest's
    /// `[base, base + len)` (whole pages) at physical 0 of [`RAM`], every
    /// page readable and writable in the table, nothing watched, no
    /// budget. Each context set later must hold that memory.
    pub fn with_view(bytes: &[u8], base: u32, len: u32) -> Wasm {
        Self::instantiate(bytes, Some((base, len)))
    }

    fn instantiate(bytes: &[u8], view: Option<(u32, u32)>) -> Wasm {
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
            view: view.is_some(),
            fast_accesses: 0,
            hosts: HashMap::new(),
            entries: registry.entries.iter().map(|&(a, _, i)| (a, i)).collect(),
            call: None,
            floor: 0,
            thunks: 0,
            thunk_handed: 0,
        };
        let mut store = Store::new(&engine, host);
        let pages = if view.is_some() { VIEW_MEMORY_PAGES } else { 1 };
        let memory = Memory::new(&mut store, MemoryType::new(pages as u32, None)).unwrap();
        store.data_mut().memory = Some(memory);
        let mut linker = Linker::<Host>::new(&engine);
        linker.define(abi::IMPORT_MODULE, abi::MEMORY, memory).unwrap();
        for imp in &abi::IMPORTS {
            let ft = FuncType::new(imp.params.iter().map(|t| ty(*t)), imp.result.iter().map(|t| ty(*t)));
            if imp.name == abi::THUNK {
                linker
                    .func_new(abi::IMPORT_MODULE, imp.name, ft, |mut caller, args, results| {
                        let target = args[2].i32().unwrap() as u32;
                        results[0] = Val::I32(thunk(&mut caller, target) as i32);
                        Ok(())
                    })
                    .unwrap();
                continue;
            }
            let name = imp.name;
            let params = imp.params;
            let result = imp.result;
            linker
                .func_new(abi::IMPORT_MODULE, name, ft, move |mut caller, args, results| {
                    let mem = caller.data().memory.unwrap();
                    let (bytes, host) = mem.data_and_store_mut(&mut caller);
                    host.leave_code(bytes);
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
                    host.enter_code(bytes);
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
        store.data_mut().call = Some(call);
        let version = instance.get_typed_func::<(), i32>(&store, abi::EXPORT_VERSION).unwrap();
        assert_eq!(version.call(&mut store, ()).unwrap() as u32, abi::VERSION);
        // The context's first word points at the preempt word, which is 0.
        let m = memory.data_mut(&mut store);
        m[CTX as usize..CTX as usize + 4].copy_from_slice(&PREEMPT.to_le_bytes());
        m[PREEMPT as usize..PREEMPT as usize + 4].copy_from_slice(&0u32.to_le_bytes());
        if let Some((base, len)) = view {
            assert!(base % 4096 == 0 && len % 4096 == 0 && RAM + len <= PAGES);
            wr32(m, FRAME + frame::VIEW, VIEW);
            wr32(m, VIEW + fastmem::VIEW_MEMORY, SHARED);
            wr64(m, VIEW + fastmem::VIEW_BUDGET, u64::MAX);
            wr32(m, VIEW + fastmem::VIEW_PREEMPT, PREEMPT);
            wr32(m, SHARED + fastmem::PAGES, PAGES);
            wr32(m, SHARED + fastmem::RAM, RAM);
            wr32(m, SHARED + fastmem::DIRTY_LO, fastmem::DIRTY_WORDS);
            for k in 0..len / 4096 {
                let e = PAGES + ((base >> 12) + k) * fastmem::PAGE_SIZE;
                wr32(m, e + fastmem::PAGE_PHYSICAL, k * 4096);
                wr32(m, e + fastmem::PAGE_PERMISSIONS, fastmem::READ | fastmem::WRITE);
            }
        }
        let entries = registry.entries.iter().map(|&(a, _, i)| (a, i)).collect();
        let resumes = registry.resumes.iter().map(|&(pc, i, s)| (pc, (i, s))).collect();
        Wasm { store, memory, call, entries, resumes, registry, direct: false, handed: 0, trips: 0, preempt_stops: false, stops: Vec::new() }
    }

    /// Make `f` the Rust handler at `addr`: the runner and the thunk run it
    /// for a transfer there, before any generated entry.
    pub fn set_host(&mut self, addr: u32, f: HostFn) {
        self.store.data_mut().hosts.insert(addr, f);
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
        self.store.data_mut().fast_accesses = 0;
    }

    /// The preempt word the handlers see.
    pub fn preempt(&self) -> u32 {
        rd32(self.memory.data(&self.store), PREEMPT)
    }

    /// Accesses made in place so far, and the helpers' charged ones.
    pub fn counts(&mut self) -> (u64, u64) {
        let fast = self.store.data().fast_accesses;
        (fast, self.ctx().charged - fast)
    }

    pub fn reset_counts(&mut self) {
        self.store.data_mut().fast_accesses = 0;
        self.ctx().charged = 0;
    }

    /// Guest page `page`'s table entry: physical address, permission bits.
    pub fn set_page(&mut self, page: u32, physical: u32, permissions: u32) {
        let m = self.memory.data_mut(&mut self.store);
        let e = PAGES + page * fastmem::PAGE_SIZE;
        wr32(m, e + fastmem::PAGE_PHYSICAL, physical);
        wr32(m, e + fastmem::PAGE_PERMISSIONS, permissions);
    }

    pub fn set_watching(&mut self, on: bool) {
        let m = self.memory.data_mut(&mut self.store);
        wr32(m, SHARED + fastmem::WATCHING, on as u32);
    }

    /// The dirty bitmap's words, and its `lo..hi`.
    pub fn dirty(&self) -> (Vec<u64>, u32, u32) {
        let m = self.memory.data(&self.store);
        let words = (0..fastmem::DIRTY_WORDS).map(|w| rd64(m, SHARED + fastmem::DIRTY + 8 * w)).collect();
        (words, rd32(m, SHARED + fastmem::DIRTY_LO), rd32(m, SHARED + fastmem::DIRTY_HI))
    }

    /// Drain the dirty bitmap, as a runtime guard does.
    pub fn clear_dirty(&mut self) {
        let m = self.memory.data_mut(&mut self.store);
        for w in 0..fastmem::DIRTY_WORDS {
            wr64(m, SHARED + fastmem::DIRTY + 8 * w, 0);
        }
        wr32(m, SHARED + fastmem::DIRTY_LO, fastmem::DIRTY_WORDS);
        wr32(m, SHARED + fastmem::DIRTY_HI, 0);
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
        self.trips = 0;
        self.stops.clear();
        while calls < max {
            if matches!(t.kind, FAULT | STOP) || (t.kind == RETURN && t.target_pc == HARNESS_EXIT) {
                break;
            }
            let (bytes, host) = self.memory.data_and_store_mut(&mut self.store);
            host.sync_word(bytes);
            if self.preempt_stops && self.preempt() & !abi::IRQ_QUEUED != 0 {
                let c = self.read_cpu();
                self.stops.push((t, c));
                self.set_preempt(0);
                self.ctx().slice = None;
            }
            let target = t.target_pc;
            if t.route == ENTRY
                && let Some(f) = self.store.data().hosts.get(&target).copied()
            {
                let mut c = self.read_cpu();
                c.eip = target;
                t = f(&mut c, &mut self.store.data_mut().ctx);
                self.write_cpu(&c);
                self.trips += 1;
                continue;
            }
            let resolved = match t.route {
                ENTRY => self.entries.get(&target).map(|i| (*i, target)),
                RESUME | RETURN_TARGET => self.resumes.get(&target).copied(),
                _ => None,
            };
            let Some((index, selector)) = resolved else { break };
            let m = self.memory.data_mut(&mut self.store);
            let eip = (FRAME + abi::cpu::EIP) as usize;
            m[eip..eip + 4].copy_from_slice(&target.to_le_bytes());
            let (bytes, host) = self.memory.data_and_store_mut(&mut self.store);
            host.enter_code(bytes);
            let kind = self
                .call
                .call(&mut self.store, (index as i32, FRAME as i32, CTX as i32, selector as i32))
                .unwrap_or_else(|e| panic!("handler {index} at {selector:#x} trapped: {e}"));
            let (bytes, host) = self.memory.data_and_store_mut(&mut self.store);
            host.leave_code(bytes);
            t = self.read_transfer();
            assert_eq!(kind as u32, t.kind, "the result is the transfer's kind");
            assert_eq!((t.abi_version, t.struct_size), (abi::H2ABI_VERSION, transfer::SIZE));
            calls += 1;
            self.trips += 1;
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

/// `h2w_thunk_v1` on this host, as `runtime::direct`'s host call does it:
/// the transfer the caller recorded as its top frame, routed once as the
/// runner would after a safe point with nothing to do (a host function,
/// else the generated handler, run on the caller's frame; a target this
/// host cannot resolve is handed up as it is, as the runner would stop
/// with it); then the frames above the floor stay in the block only when
/// a caller among them will take the result inline (the `direct_back`
/// test), else they are handed past.
fn thunk(caller: &mut wasmi::Caller<'_, Host>, target: u32) -> u32 {
    use abi::direct as d;
    let mem = caller.data().memory.unwrap();
    {
        let (bytes, host) = mem.data_and_store_mut(&mut *caller);
        host.leave_code(bytes);
        host.thunks += 1;
    }
    let (depth, top) = {
        let b = mem.data(&*caller);
        let depth = rd32(b, DIRECT + d::DEPTH);
        assert!(depth > caller.data().floor, "the thunk's caller recorded its frame");
        let at = DIRECT + d::FRAMES + d::FRAME_SIZE * (depth - 1);
        (depth, [rd32(b, at), rd32(b, at + 4), rd32(b, at + 8), rd32(b, at + 12)])
    };
    assert_eq!(top[1], target, "the top frame is the thunk's transfer");
    let transfer = if top[0] == abi::transfer::CALL {
        let mut t = TransferAbi::new(abi::transfer::CALL, ENTRY, target);
        t.resume_pc = top[2];
        t
    } else {
        TransferAbi::new(JUMP, ENTRY, target)
    };
    let floor = std::mem::replace(&mut caller.data_mut().floor, depth);
    let read_cpu = |b: &[u8]| unsafe { std::ptr::read_unaligned(b[FRAME as usize..].as_ptr().cast::<CpuAbi>()) };
    let out = if let Some(f) = caller.data().hosts.get(&target).copied() {
        let (bytes, host) = mem.data_and_store_mut(&mut *caller);
        let mut c = read_cpu(bytes);
        c.eip = target;
        let t = f(&mut c, &mut host.ctx);
        // SAFETY: CpuAbi is plain old data.
        bytes[FRAME as usize..FRAME as usize + size_of::<CpuAbi>()].copy_from_slice(unsafe { bytes_of(&c) });
        t
    } else if let Some(&index) = caller.data().entries.get(&target) {
        let call = caller.data().call.expect("h2w_call");
        {
            let (bytes, host) = mem.data_and_store_mut(&mut *caller);
            let eip = (FRAME + abi::cpu::EIP) as usize;
            bytes[eip..eip + 4].copy_from_slice(&target.to_le_bytes());
            host.enter_code(bytes);
        }
        call.call(&mut *caller, (index as i32, FRAME as i32, CTX as i32, target as i32))
            .unwrap_or_else(|e| panic!("handler {index} at {target:#x} trapped under the thunk: {e}"));
        let (bytes, host) = mem.data_and_store_mut(&mut *caller);
        host.leave_code(bytes);
        let at = (FRAME + frame::TRANSFER) as usize;
        // SAFETY: as in Wasm::read_transfer.
        unsafe { std::ptr::read_unaligned(bytes[at..].as_ptr().cast::<TransferAbi>()) }
    } else {
        transfer
    };
    let (bytes, host) = mem.data_and_store_mut(&mut *caller);
    let esp = read_cpu(bytes).gpr[4];
    let budget = rd64(bytes, DIRECT + d::BUDGET);
    let word = rd32(bytes, PREEMPT);
    let caught = budget != 0
        && word == 0
        && out.kind == RETURN
        && out.route == RETURN_TARGET
        && out.event_id == 0
        && (floor..depth).any(|i| {
            let at = DIRECT + d::FRAMES + d::FRAME_SIZE * i;
            rd32(bytes, at) == abi::transfer::CALL && rd32(bytes, at + 8) == out.target_pc && esp > rd32(bytes, at + 12)
        });
    if caught {
        wr32(bytes, DIRECT + d::DEPTH, depth);
    } else {
        host.thunk_handed += (depth - floor) as usize;
        wr32(bytes, DIRECT + d::DEPTH, floor);
    }
    host.floor = floor;
    let at = (FRAME + frame::TRANSFER) as usize;
    // SAFETY: TransferAbi is plain old data.
    bytes[at..at + size_of::<TransferAbi>()].copy_from_slice(unsafe { bytes_of(&out) });
    host.enter_code(bytes);
    out.kind
}
