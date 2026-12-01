//! The browser's boot on the host: the retail XBE lifted with `wasmgen`
//! (as the page's lifter does, with the image's exposed entries), the
//! module run through wasmi, its imports served by the web runtime's own
//! helpers against `WebMachine`'s runtime, and the machine stepped as the
//! page steps it. Ignored by default; reads the disc from `H2_ISO` (default
//! `disc/halo2.iso` at the checkout's root). Nothing derived from the disc
//! is kept.
//!
//! ```sh
//! H2_ISO=/path/to/halo2.iso cargo xtask test -p web-runtime -- --ignored --nocapture retail_boot
//! ```
//!
//! With `--features draw` the run also draws: the page's renderer on a
//! headless device (`prepare_draw`), through boot's render install.
//!
//! `H2_WEB_STEPS` (default 600, ten logical seconds at 60 Hz) and
//! `H2_WEB_SECS` (default 600) bound the run. It prints the lift (time,
//! module size, stubbed owners), then a line every 60 steps and the end:
//! the step outcome and detail (the stop's event: the unsupported
//! instruction, the stubbed owner, the fault), handler calls, import calls
//! by name and the first stubbed owner entered; after a stop, each thread's
//! EIP, ESP and the return addresses on its stack. The numbers go in
//! docs/lifter/notes/ with the commit and machine.
//!
//! The module's linear memory holds only the frame and the context block:
//! guest memory is the runtime's, reached through the read, write and
//! atomic imports, so the host serves those with the runtime's helpers on
//! a host copy of the frame, synchronised around each import call, and the
//! runtime's `ExecCtx` for the context pointer.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use runtime::{CpuAbi, ExecCtx, ExecCtxOpaque, TransferAbi};
use wasmgen_abi::{self as abi, frame};
use wasmi::{Engine, FuncType, Linker, Memory, MemoryType, Module, Store, TypedFunc, Val, ValType};
use web_runtime::clock::ManualClock;
use web_runtime::disc::DiscSource;
use web_runtime::frame::StepOutcome;
use web_runtime::lifted::{Frame, Handlers, Lifted};
use web_runtime::machine::WebMachine;
use web_runtime::options::Options;

/// Where the frame, the context block and its preempt word sit in the
/// module's memory.
const FRAME: u32 = 0x1000;
const CTX: u32 = 0x2000;
const PREEMPT: u32 = 0x2010;

/// The disc image as a file.
struct FileDisc {
    file: std::fs::File,
    size: u64,
}

impl FileDisc {
    fn open(path: &Path) -> io::Result<Self> {
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        Ok(Self { file, size })
    }
}

impl DiscSource for FileDisc {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read(buf)
    }
}

fn iso() -> PathBuf {
    std::env::var_os("H2_ISO")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"))
}

fn number(v: Result<String, std::env::VarError>, default: u64) -> u64 {
    v.ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// The store's data: the host copy of the frame, the context of the
/// handler running (an `ExecCtx` address, 0 between calls) and counts.
struct Host {
    memory: Option<Memory>,
    frame: Box<Frame>,
    ctx: usize,
    imports: Vec<u64>,
}

fn ty(t: abi::Ty) -> ValType {
    match t {
        abi::Ty::I32 => ValType::I32,
        abi::Ty::I64 => ValType::I64,
    }
}

/// Call the runtime's helper for import `name` with `a` (pointers already
/// redirected by `p`); its result.
///
/// # Safety
/// Pointers are into the host frame or are the context, as the contract
/// passes them; the context is the live, exclusive `ExecCtx`.
unsafe fn dispatch(name: &str, a: &[u64], p: &dyn Fn(u64) -> *mut u8) -> u64 {
    use runtime::ffi;
    use x87::abi::ffi::*;
    let u = |i: usize| a[i] as u32;
    let x = |i: usize| p(a[i]).cast::<x87::abi::X87Abi>();
    let c = |i: usize| p(a[i]).cast::<ExecCtxOpaque>();
    unsafe {
        (match name {
            "h2abi_v1_read" => ffi::h2abi_v1_read(c(0), u(1), u(2), u(3), u(4), p(a[5])),
            "h2abi_v1_write" => ffi::h2abi_v1_write(c(0), u(1), u(2), u(3), u(4), p(a[5])),
            "h2shim_v1_event" => runtime::generated::h2shim_v1_event(c(0), u(1), u(2), u(3), u(4)),
            abi::UNSUPPORTED => web_runtime::lifted::h2w_unsupported_v1(c(0), u(1), u(2)),
            "h2shim_v1_rdtsc" => return runtime::generated::h2shim_v1_rdtsc(c(0), u(1)),
            "h2abi_v1_atomic_rmw" => {
                ffi::h2abi_v1_atomic_rmw(p(a[0]).cast(), c(1), u(2), u(3), u(4), u(5), u(6), p(a[7]).cast())
            }
            "h2abi_v1_xchg" => ffi::h2abi_v1_xchg(p(a[0]).cast(), c(1), u(2), u(3), u(4), u(5), p(a[6]).cast()),
            "h2abi_v1_cmpxchg" => ffi::h2abi_v1_cmpxchg(p(a[0]).cast(), c(1), u(2), u(3), u(4), u(5), p(a[6]).cast()),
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

/// The lifted module in wasmi, as the runtime's [`Handlers`].
struct Wasm {
    store: Store<Host>,
    memory: Memory,
    call: TypedFunc<(i32, i32, i32, i32), i32>,
    calls: u64,
    /// Owners lowered as stubs, by table index, and the first one entered.
    stubbed: BTreeMap<u32, u32>,
    first_stub: Option<(u32, u32)>,
}

struct WasmHandlers(Mutex<Wasm>);

/// The context's preempt word, as generated code loads it.
fn preempt_word(ctx: &ExecCtx) -> u32 {
    ctx.leave_word()
}

impl Wasm {
    fn new(bytes: &[u8], stubbed: BTreeMap<u32, u32>) -> Wasm {
        let engine = Engine::default();
        let module = Module::new(&engine, bytes).unwrap_or_else(|e| panic!("wasmi rejects the module: {e}"));
        let host = Host { memory: None, frame: Box::default(), ctx: 0, imports: vec![0; abi::IMPORTS.len()] };
        let mut store = Store::new(&engine, host);
        let memory = Memory::new(&mut store, MemoryType::new(1, None)).unwrap();
        store.data_mut().memory = Some(memory);
        let mut linker = Linker::<Host>::new(&engine);
        linker.define(abi::IMPORT_MODULE, abi::MEMORY, memory).unwrap();
        for (slot, imp) in abi::IMPORTS.iter().enumerate() {
            let ft = FuncType::new(imp.params.iter().map(|t| ty(*t)), imp.result.iter().map(|t| ty(*t)));
            let (name, params, result) = (imp.name, imp.params, imp.result);
            linker
                .func_new(abi::IMPORT_MODULE, name, ft, move |mut caller, args, results| {
                    let mem = caller.data().memory.expect("memory");
                    let (bytes, host) = mem.data_and_store_mut(&mut caller);
                    host.imports[slot] += 1;
                    let (f, n) = (FRAME as usize, frame::SIZE as usize);
                    host.frame.0.copy_from_slice(&bytes[f..f + n]);
                    let base = host.frame.0.as_mut_ptr();
                    let ctx = host.ctx as *mut u8;
                    if ctx.is_null() {
                        return Err(wasmi::Error::new(format!("{name}: called outside a handler")));
                    }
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
                    // SAFETY: the pointers are the frame's or the live context.
                    let r = unsafe { dispatch(name, &a, &p) };
                    bytes[f..f + n].copy_from_slice(&host.frame.0);
                    // SAFETY: the live context of the handler running.
                    let word = preempt_word(unsafe { &*(host.ctx as *const ExecCtx) });
                    let w = PREEMPT as usize;
                    bytes[w..w + 4].copy_from_slice(&word.to_le_bytes());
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
        let m = memory.data_mut(&mut store);
        m[CTX as usize..CTX as usize + 4].copy_from_slice(&PREEMPT.to_le_bytes());
        Wasm { store, memory, call, calls: 0, stubbed, first_stub: None }
    }
}

impl Handlers for WasmHandlers {
    fn call(&self, index: u32, cpu: &mut CpuAbi, ctx: &mut ExecCtx, start: u32) -> TransferAbi {
        let mut w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let w = &mut *w;
        w.calls += 1;
        if w.first_stub.is_none()
            && let Some(&owner) = w.stubbed.get(&index)
        {
            w.first_stub = Some((owner, start));
        }
        let word = preempt_word(ctx);
        let mut frame = Frame::default();
        frame.put_cpu(cpu);
        {
            let m = w.memory.data_mut(&mut w.store);
            let f = FRAME as usize;
            m[f..f + frame.0.len()].copy_from_slice(&frame.0);
            let p = PREEMPT as usize;
            m[p..p + 4].copy_from_slice(&word.to_le_bytes());
        }
        let exec = std::ptr::from_mut(ctx);
        w.store.data_mut().ctx = exec as usize;
        let ran = w.call.call(&mut w.store, (index as i32, FRAME as i32, CTX as i32, start as i32));
        w.store.data_mut().ctx = 0;
        {
            let m = w.memory.data(&w.store);
            let f = FRAME as usize;
            let n = frame.0.len();
            frame.0.copy_from_slice(&m[f..f + n]);
        }
        // SAFETY: the context the runtime lent this call; nothing else
        // holds it now.
        let ctx = unsafe { &mut *exec };
        match ran {
            Ok(_) => {
                *cpu = frame.cpu();
                frame.transfer()
            }
            Err(e) => {
                let detail = std::ffi::CString::new(format!("handler {index} from {start:#010x} trapped: {e}").replace('\0', " ")).unwrap();
                let mnemonic = std::ffi::CString::new("wasm trap").unwrap();
                // SAFETY: the live context; both strings are terminated.
                let id = unsafe {
                    runtime::generated::h2shim_v1_unsupported(
                        std::ptr::from_mut(ctx).cast(),
                        start,
                        mnemonic.as_ptr(),
                        detail.as_ptr(),
                    )
                };
                TransferAbi::stop(id)
            }
        }
    }
}

/// After a stop, each thread's EIP and ESP and the words on its stack that
/// follow a call (`call rel32`, or `call r/m32` of 2, 3, 6 or 7 bytes): its
/// likely return addresses, innermost first, the stop's call chain.
fn print_threads(web: &WebMachine) {
    let mem = web.runtime().memory();
    let byte = |a: u32| mem.u8(a).ok();
    let after_call = |ret: u32| {
        byte(ret.wrapping_sub(5)) == Some(0xe8)
            || [2u32, 3, 6, 7].iter().any(|&k| {
                byte(ret.wrapping_sub(k)) == Some(0xff)
                    && byte(ret.wrapping_sub(k - 1)).is_some_and(|m| (m >> 3) & 7 == 2)
            })
    };
    for t in web.machine().threads() {
        let rets: Vec<String> = (0..512u32)
            .filter_map(|i| mem.u32(t.cpu.esp.wrapping_add(i * 4)).ok())
            .filter(|&w| w >= 0x1_0000 && after_call(w))
            .take(16)
            .map(|w| format!("{w:#x}"))
            .collect();
        eprintln!(
            "  thread {}: eip {:#010x} esp {:#010x}; return addresses on its stack: {}",
            t.id,
            t.cpu.eip,
            t.cpu.esp,
            rets.join(" ")
        );
    }
}

/// With feature `draw`, the page's renderer on a headless device: the
/// same `services::draw` path the page takes (`prepare` before
/// `WebMachine::init`, `take` after), so the run installs boot's
/// `render_glue::install_game` and its glue and runs the page's whole plan,
/// the frame step and the world layers included. Natively the frame
/// owner's thread draws each sealed frame into an offscreen sink at the
/// guest's 640x480, as boot's `H2_BOOT_GFX` headless renderer does.
#[cfg(feature = "draw")]
fn prepare_draw() {
    let ctx = gfx::GfxContext::headless().unwrap_or_else(|e| panic!("draw: no headless GPU: {e}"));
    let size = (640, 480);
    let presenter = gfx::Presenter::sink(&ctx, size, Box::new(|_, _, _, _| {}));
    web_runtime::services::draw::prepare(ctx, presenter, size, native_render::RenderOptions::default());
}

#[test]
#[ignore = "boots the retail image through wasmi; needs H2_ISO"]
fn retail_boot() {
    logging::init();
    let path = iso();
    let Ok(disc) = FileDisc::open(&path) else {
        eprintln!("SKIPPED retail_boot: no disc at {} (set H2_ISO)", path.display());
        return;
    };
    let xbe = web_runtime::storage::open_disc(disc)
        .and_then(|mut d| web_runtime::storage::read_file(&mut d, "default.xbe"))
        .unwrap_or_else(|e| panic!("{e}"));

    let opts = wasmgen::LiftOptions {
        module: wasmgen::Options { lenient: true, ..Default::default() },
        expose: guest_layout::points::image_entries().collect(),
        on_stage: None,
    };
    let t = Instant::now();
    let (out, r) = wasmgen::lift_xbe(&xbe, &opts).unwrap_or_else(|e| panic!("{e}"));
    let lift = t.elapsed().as_secs_f64();
    let mut why: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, w) in &out.stubbed {
        *why.entry(w.as_str()).or_default() += 1;
    }
    eprintln!(
        "lift: {} functions, {} lifted, {} owners in {lift:.1}s (analyse {:.1}s, lift {:.1}s, plan {:.1}s, \
         lower+encode {:.1}s); module {:.1} MB, {} entries, {} resumes; {} stubbed",
        r.functions,
        r.lifted,
        r.owners,
        r.analyze_secs,
        r.lift_secs,
        r.plan_secs,
        r.lower_secs,
        out.bytes.len() as f64 / 1e6,
        out.registry.entries.len(),
        out.registry.resumes.len(),
        out.stubbed.len(),
    );
    for (w, n) in &why {
        eprintln!("  stubbed {n:6}: {w}");
    }

    let lifted = Lifted::from_module(&out.bytes).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(lifted.registry, out.registry);
    let index: BTreeMap<u32, u32> =
        out.registry.owners.iter().enumerate().map(|(i, &o)| (o, i as u32)).collect();
    let stubbed = out.stubbed.iter().filter_map(|(o, _)| index.get(o).map(|&i| (i, *o))).collect();
    let t = Instant::now();
    let wasm = Wasm::new(&out.bytes, stubbed);
    eprintln!("wasmi: module validated and instantiated in {:.1}s", t.elapsed().as_secs_f64());
    drop(out);
    let handlers = Arc::new(WasmHandlers(Mutex::new(wasm)));

    let disc = FileDisc::open(&path).unwrap();
    // A fixed epoch (2026-01-01), so runs compare.
    let options = Options { epoch_100ns: Some(134_116_992_000_000_000), ..Options::default() };
    #[cfg(feature = "draw")]
    prepare_draw();
    let t = Instant::now();
    let mut web = WebMachine::init(disc, &lifted, handlers.clone(), &options, Box::new(ManualClock::new(0, 0)), None)
        .unwrap_or_else(|e| panic!("init: {e}"));
    eprintln!("init: {:.1}s", t.elapsed().as_secs_f64());
    #[cfg(feature = "draw")]
    web.set_presenter(Box::new(web_runtime::services::draw::take().expect("draw: attach installed no renderer")));

    web.runtime().record_trip_targets(true);
    let max_steps = number(std::env::var("H2_WEB_STEPS"), 600);
    let max_secs = number(std::env::var("H2_WEB_SECS"), 600) as f64;
    let t = Instant::now();
    let mut last = None;
    let mut presented = 0;
    for step in 0..max_steps {
        let report = web.step();
        if report.outcome == (StepOutcome::Frame { presented: true }) {
            presented += 1;
            if presented == 1 {
                eprintln!("first present at step {step}, ticks {}", report.logical_ticks);
            }
        }
        let calls = handlers.0.lock().unwrap().calls;
        if step % 60 == 0 || !report.outcome.runnable() {
            eprintln!(
                "step {step}: {:?} slices {} ticks {} frames {} handler calls {calls} ({:.1}s)",
                report.outcome,
                report.slices,
                report.logical_ticks,
                report.frames,
                t.elapsed().as_secs_f64()
            );
        }
        let done = !report.outcome.runnable();
        last = Some((step, report));
        if done || t.elapsed().as_secs_f64() > max_secs {
            break;
        }
    }
    let w = handlers.0.lock().unwrap();
    let (step, report) = last.expect("at least one step");
    eprintln!(
        "end: step {step}, {:?}, ticks {}, presents {presented}, handler calls {}, {:.1}s\n  detail: {}",
        report.outcome,
        report.logical_ticks,
        w.calls,
        t.elapsed().as_secs_f64(),
        report.detail
    );
    // The runner's trips by kind (runtime::trips), and the busiest targets.
    let trips = web.runtime().trips();
    let line: Vec<String> =
        runtime::trips::NAMES.iter().zip(trips).filter(|(_, n)| *n != 0).map(|(name, n)| format!("{name} {n}")).collect();
    eprintln!("  trips: {}", line.join(", "));
    for (trip, target, n) in web.runtime().trip_targets(25) {
        eprintln!("  trip {n:10} {} {target:#010x}", trip.name());
    }
    if let Some((owner, start)) = w.first_stub {
        eprintln!("  first stubbed owner entered: {owner:#010x} at {start:#010x}");
    }
    if report.outcome == StepOutcome::Stopped {
        print_threads(&web);
    }
    let mut by: Vec<(u64, &str)> = w.store.data().imports.iter().zip(&abi::IMPORTS).map(|(&n, i)| (n, i.name)).collect();
    by.sort_by(|a, b| b.cmp(a));
    for (n, name) in by.iter().filter(|(n, _)| *n > 0) {
        eprintln!("  import {n:12} {name}");
    }
    assert!(w.calls > 0, "no handler ran");
}
