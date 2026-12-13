//! Mixed-mode fallback: when generated code stops on an instruction the
//! lifter does not implement, interpret from there (the IR interpreter for
//! everything the lifter lowers, [`crate::x87`] for x87) until control
//! reaches an address the generated module can enter again, then hand
//! back an ordinary transfer.
//!
//! Every generated entry is registered with the runtime as itself; the
//! runtime hands each STOP a generated handler returns to [`recover`]
//! (`Dispatch::set_stop_recovery`), which runs the fallback on an
//! unsupported-instruction STOP. An unresolved entry can also reach the
//! interpreter if the image's unread jump tables contain that target.
//!
//! Until 2026-11 every entry went through one fallback trampoline, which
//! kept the runtime's direct calls from matching; it was removed once
//! registry dispatch had replaced it.
//!
//! The lifter lowers x87 itself now (docs/recompiler/float.md), so this is a safety
//! net, not the design: it keeps a boot or trace running through any
//! instruction the lifter still rejects instead of stopping dead. It is
//! slow, and interpreted transcendentals are not bit-exact.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use iced_x86::{Decoder, DecoderOptions};
use ir::interp::{self, Flow};
use runtime::{CpuAbi, ExecCtx, TransferAbi, abi};

struct Tables {
    entries: HashSet<u32>,
    resumes: HashSet<u32>,
}

/// Registry routes for owners whose bodies were left out of a slim module.
/// Pairs are (selector, owner), with a separate table for each route.
#[derive(Clone, Copy)]
pub struct ColdRoutes<'a> {
    pub entries: &'a [[u32; 2]],
    pub resumes: &'a [[u32; 2]],
}

pub fn register_cold(
    dispatch: &mut runtime::Dispatch,
    routes: ColdRoutes<'_>,
    interpret: fn(&mut CpuAbi, &mut ExecCtx, u32, u32) -> TransferAbi,
) -> Result<(), runtime::dispatch::RegistrationError> {
    for &[pc, owner] in routes.entries {
        dispatch.register_generated_rust(pc, move |cpu, ctx, selector| {
            Ok(interpret(cpu, ctx, owner, selector))
        })?;
    }
    for &[pc, owner] in routes.resumes {
        dispatch.register_resume(pc, owner, pc)?;
    }
    Ok(())
}

static TABLES: OnceLock<Tables> = OnceLock::new();
/// The module's left-out code (docs/recompiler/emit/lift-pruning.md, "Boot
/// safety"): the interpreter stops there instead of decoding it from
/// guest memory.
static PRUNED: OnceLock<runtime::pruned::Pruned> = OnceLock::new();

/// Hand the interpreter the module's pruned table; once per process, as
/// [`init_with_cold`].
pub fn set_pruned(pruned: runtime::pruned::Pruned) {
    let _ = PRUNED.set(pruned);
}
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static XBE: OnceLock<&'static [u8]> = OnceLock::new();

/// Counters for the report.
#[derive(Default, Debug, Clone)]
pub struct Stats {
    pub fallbacks: u64,
    pub interpreted: u64,
    pub x87: u64,
    pub x87_mnemonics: std::collections::BTreeMap<String, u64>,
    pub first: Vec<(u32, String)>,
    /// Each address the interpreter was entered at (the STOP's), at most
    /// [`MAX_SITES`] of them: for the agent's `profile.fallbacks`.
    pub by_site: std::collections::BTreeMap<u32, Site>,
    /// Coverage misses, keyed by (owner, selector) without the safety net's site cap.
    pub cold: std::collections::BTreeMap<(u32, u32), u64>,
}

/// One fallback entry address: how often, how much it interpreted, and
/// the function it is in (the nearest analysed function start at or
/// below it).
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    pub function: Option<u32>,
    pub hits: u64,
    pub interpreted: u64,
    pub x87: u64,
}

/// [`Stats::by_site`] keeps at most this many addresses (later ones are
/// counted in the totals only).
pub const MAX_SITES: usize = 4096;

impl Stats {
    fn add_site(&mut self, at: u32, function: Option<u32>, steps: u64, x87: u64) {
        let full = self.by_site.len() >= MAX_SITES;
        let site = match self.by_site.get_mut(&at) {
            Some(s) => s,
            None if full => return,
            None => self.by_site.entry(at).or_insert(Site { function, ..Site::default() }),
        };
        site.hits += 1;
        site.interpreted += steps;
        site.x87 += x87;
    }

    /// The `top` sites by instructions interpreted, then hits, as JSON.
    pub fn sites_json(&self, top: usize) -> serde_json::Value {
        let mut sites: Vec<(&u32, &Site)> = self.by_site.iter().collect();
        sites.sort_by(|a, b| (b.1.interpreted, b.1.hits, a.0).cmp(&(a.1.interpreted, a.1.hits, b.0)));
        let list: Vec<serde_json::Value> = sites
            .iter()
            .take(top)
            .map(|(at, s)| {
                serde_json::json!({
                    "at": format!("{at:#x}"),
                    "function": s.function.map(|f| format!("{f:#x}")),
                    "hits": s.hits,
                    "interpreted": s.interpreted,
                    "x87": s.x87,
                })
            })
            .collect();
        serde_json::json!({
            "fallbacks": self.fallbacks,
            "cold_entries": self.cold.values().sum::<u64>(),
            "cold_sites": self.cold.len(),
            "interpreted": self.interpreted,
            "x87": self.x87,
            "x87_mnemonics": self.x87_mnemonics,
            "sites": self.by_site.len(),
            "sites_full": self.by_site.len() >= MAX_SITES,
            "top": list,
        })
    }
}

pub static STATS: Mutex<Option<Stats>> = Mutex::new(None);


struct State {
    lifter: lift::Lifter<'static>,
    functions: Vec<u32>,
    cache: HashMap<u32, ir::IrInsn>,
    cold: ColdBody,
}

/// A slim host runs one guest thread at a time. Keep the body of the
/// executing owner; re-lift an evicted owner on its next call or resume.
#[derive(Default)]
struct ColdBody {
    owner: Option<u32>,
    insns: rustc_hash::FxHashMap<u32, ir::IrInsn>,
}

impl ColdBody {
    fn select(&mut self, owner: u32, lift: impl FnOnce() -> rustc_hash::FxHashMap<u32, ir::IrInsn>) {
        if self.owner != Some(owner) {
            // Release a large preceding body before lifting the next one.
            self.insns = Default::default();
            self.insns = lift();
            self.owner = Some(owner);
        }
    }
}

/// Whether an unsupported-instruction STOP from generated code is
/// interpreted (a boot stopgap). Off until [`set_recovery`]: `--no-stopgaps`
/// leaves the STOP as the module reported it.
static RECOVERY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn the interpreter's recovery from generated-code STOPs on or off.
pub fn set_recovery(on: bool) {
    RECOVERY.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Set by the first [`init`]; never cleared.
static CLAIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Remember the image for lazy lifting; build the selector tables.
///
/// The tables, image and interpreter are process-wide, so one process
/// loads one generated module: a second call is refused before anything
/// is registered. Every resume's owner must be one of `entries`.
pub fn init(xbe_bytes: &[u8], entries: &[u32], resumes: &[(u32, u32, u32)]) -> Result<(), String> {
    init_with_cold(xbe_bytes, entries, resumes, None)
}

pub fn init_with_cold(
    xbe_bytes: &[u8],
    entries: &[u32],
    resumes: &[(u32, u32, u32)],
    cold: Option<ColdRoutes<'_>>,
) -> Result<(), String> {
    if CLAIMED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Err("the boot fallback serves one generated module per process; a second load was refused".into());
    }
    let owners: HashSet<u32> = entries.iter().copied().collect();
    if let Some(&(_, owner, _)) = resumes.iter().find(|r| !owners.contains(&r.1)) {
        return Err(format!("resume owner {owner:#x} is not an entry"));
    }
    let mut tables = Tables {
        entries: owners,
        resumes: resumes.iter().map(|r| r.0).collect(),
    };
    if let Some(cold) = cold {
        tables.entries.extend(cold.entries.iter().map(|r| r[0]));
        tables.resumes.extend(cold.resumes.iter().map(|r| r[0]));
    }
    // CLAIMED guarantees these are unset.
    let set = XBE.set(Box::leak(xbe_bytes.to_vec().into_boxed_slice())).is_ok() && TABLES.set(tables).is_ok();
    assert!(set, "fallback tables set outside init");
    *STATS.lock().unwrap() = Some(Stats::default());
    Ok(())
}

/// The analysed function start at or below `addr`, as `profile.fallbacks`
/// names a site's function; `None` before the analysis is built (this
/// never builds it).
pub fn function_at(addr: u32) -> Option<u32> {
    let st = STATE.get()?.lock().unwrap_or_else(|e| e.into_inner());
    let i = st.functions.partition_point(|&e| e <= addr);
    i.checked_sub(1).map(|i| st.functions[i])
}

fn state() -> &'static Mutex<State> {
    if let Some(s) = STATE.get() {
        return s;
    }
    let t = timeline::host_clock::Instant::now();
    let s = build_state();
    let waited = t.elapsed().as_secs_f64();
    if waited > 0.1 {
        eprintln!("fallback: waited {waited:.1}s for the interpreter's analysis");
    }
    s
}

const ANALYSIS_THREAD: &str = "fallback-analysis";

fn build_state() -> &'static Mutex<State> {
    STATE.get_or_init(|| {
        let bytes = *XBE.get().unwrap();
        let t = timeline::host_clock::Instant::now();
        let x: &'static xbe::Xbe<'static> = Box::leak(Box::new(xbe::Xbe::parse(bytes).unwrap()));
        let unread_on = UNREAD_ENABLED.load(std::sync::atomic::Ordering::SeqCst);
        // The lifting view of the analysis (exposed entries and unread
        // targets in, claim tables out), written on the first run and
        // mapped read-only after it: boot decodes no discovery result and
        // reads no image bytes for it. When the unread set must still be
        // produced for `unread()` the cold path below runs instead.
        let lift_path = lift_cache_path(bytes, unread_on);
        let mapped = (!unread_on || UNREAD.get().is_some())
            .then(|| lift_path.as_deref().and_then(read_lift_cache))
            .flatten();
        let (analysis, cached) = match mapped {
            Some(a) => (a, true),
            None => {
                let (a, cached) = derive_lift_analysis(bytes, x, unread_on);
                if let Some(p) = lift_path.as_deref() {
                    write_lift_cache(p, &a);
                }
                (a, cached)
            }
        };
        let a: &'static analyze::Analysis = Box::leak(Box::new(analysis));
        let lifter = lift::Lifter::new(a, x).unwrap();
        let functions = a.functions.keys().copied().collect();
        if crate::log::verbose() {
            let source = if cached { "analysis cache hit" } else { "image analysed" };
            let targets = UNREAD.get().map_or(0, |u| u.all.len());
            eprintln!(
                "fallback: interpreter safety net ready ({source} in {:.1}s, {targets} unread jump-table targets)",
                t.elapsed().as_secs_f64()
            );
        }
        Mutex::new(State { lifter, functions, cache: HashMap::new(), cold: ColdBody::default() })
    })
}

impl State {
    fn cold_insn(&mut self, owner: u32, pc: u32) -> Option<&ir::IrInsn> {
        // Overlapping owners can disagree about which edges leave the
        // function. Use the same owner as the full module's registry.
        self.cold.select(owner, || {
            self.lifter.lift(owner).into_iter()
                .flat_map(|func| func.blocks.into_values())
                .flat_map(|block| block.insns)
                .map(|insn| (insn.pc, insn))
                .collect()
        });
        // The interpreter's discovery adds proven unread jump-table
        // targets. A published resume can be inside one of those new
        // functions, outside its original owner's widened CFG.
        let tables = TABLES.get().unwrap();
        if !self.cold.insns.contains_key(&pc)
            && UNREAD_ENABLED.load(std::sync::atomic::Ordering::SeqCst)
            && (tables.resumes.contains(&pc) || tables.entries.contains(&pc))
        {
            return self.insn(pc);
        }
        self.cold.insns.get(&pc)
    }

    fn insn(&mut self, pc: u32) -> Option<&ir::IrInsn> {
        if !self.cache.contains_key(&pc) {
            // Lift the nearest functions at or below pc until one holds it.
            let i = self.functions.partition_point(|&e| e <= pc);
            for &e in self.functions[..i].iter().rev().take(64) {
                let Some(f) = self.lifter.lift(e) else { continue };
                let has = f.blocks.values().any(|b| b.insns.iter().any(|x| x.pc == pc));
                for insn in f.blocks.into_values().flat_map(|b| b.insns) {
                    self.cache.entry(insn.pc).or_insert(insn);
                }
                if has {
                    break;
                }
            }
        }
        self.cache.get(&pc)
    }
}

fn to_interp(c: &CpuAbi) -> interp::Cpu {
    interp::Cpu {
        gpr: [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        eip: c.eip,
        eflags: c.eflags,
        flags_valid: c.eflags_defined,
        fs_base: c.fs_base,
        xmm: c.xmm.map(u128::from_le_bytes),
        x87: interp::X87 {
            st: c.x87.st,
            control: c.x87.control,
            status: c.x87.status,
            tag: c.x87.tag,
            opcode: c.x87.opcode,
            instruction_pointer: c.x87.instruction_pointer,
            data_pointer: c.x87.data_pointer,
            instruction_selector: c.x87.instruction_selector,
            data_selector: c.x87.data_selector,
        },
        mxcsr: c.mxcsr,
        tsc: 0,
    }
}

fn from_interp(i: &interp::Cpu, c: &mut CpuAbi) {
    [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi] = i.gpr;
    c.eip = i.eip;
    c.eflags = i.eflags | 2;
    c.eflags_defined = i.flags_valid;
    c.fs_base = i.fs_base;
    c.xmm = i.xmm.map(|x| x.to_le_bytes());
    let x = &i.x87;
    c.x87.st = x.st;
    c.x87.control = x.control;
    c.x87.status = x.status;
    c.x87.tag = x.tag;
    c.x87.opcode = x.opcode;
    c.x87.instruction_pointer = x.instruction_pointer;
    c.x87.data_pointer = x.data_pointer;
    c.x87.instruction_selector = x.instruction_selector;
    c.x87.data_selector = x.data_selector;
    c.mxcsr = i.mxcsr;
}

struct GuestMem<'a>(&'a mut runtime::Guest, Option<runtime::GuestFault>, u64);

impl interp::Memory for GuestMem<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), interp::MemFault> {
        self.2 += 1;
        self.0.read_bytes(addr, buf, 1).map_err(|f| {
            self.1 = Some(f);
            interp::MemFault { addr, write: false }
        })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), interp::MemFault> {
        self.2 += 1;
        self.0.write_bytes(addr, data, 1).map_err(|f| {
            self.1 = Some(f);
            interp::MemFault { addr, write: true }
        })
    }
}

impl crate::x87::Mem for GuestMem<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.2 += 1;
        self.0.read_bytes(addr, buf, 1).map_err(|f| {
            self.1 = Some(f);
            addr
        })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.2 += 1;
        self.0.write_bytes(addr, data, 1).map_err(|f| {
            self.1 = Some(f);
            addr
        })
    }
}

fn resume_jump(target: u32) -> TransferAbi {
    let mut t = TransferAbi::jump(target);
    t.route = abi::RESUME;
    t
}

const MAX_STEPS: u64 = 50_000_000;

/// The interpreter counted `reads` rdtsc values up from a seed it took
/// from the runtime; read the runtime counter until it is past all of
/// them. Each runtime read moves at least `TSC_MIN_STEP`, so this is
/// about `reads / 64` reads, and none when there were no interpreted reads
/// past the seed's own step.
fn publish_tsc(reads: u64, mut read: impl FnMut() -> u64) {
    if reads < runtime::tsc::TSC_MIN_STEP {
        return;
    }
    let target = read().wrapping_add(reads);
    while read() < target {}
}

/// Interpret from `cpu.eip`.
fn run(cpu: &mut CpuAbi, ctx: &mut ExecCtx) -> TransferAbi {
    run_from(cpu, ctx, None)
}

pub fn interpret_cold(cpu: &mut CpuAbi, ctx: &mut ExecCtx, owner: u32, selector: u32) -> TransferAbi {
    {
        let mut stats = STATS.lock().unwrap();
        let hits = stats.get_or_insert_default().cold.entry((owner, selector)).or_default();
        *hits += 1;
        if hits.is_power_of_two() {
            eprintln!("fallback: slim host h2fn_{owner:08x} at {selector:#010x}, hits={hits}");
        }
    }
    cpu.eip = selector;
    ctx.measure(runtime::perf::Scope::Fallback, |ctx| run_from(cpu, ctx, Some(owner)))
}

fn run_from(cpu: &mut CpuAbi, ctx: &mut ExecCtx, owner: Option<u32>) -> TransferAbi {
    let tables = TABLES.get().unwrap();
    let mut st = state().lock().unwrap();
    let rt = Arc::clone(ctx.runtime());
    let mut icpu = to_interp(cpu);
    // rdtsc in the interpreter counts up from here; seed it from the
    // runtime's guest TSC (kernel clock) before taking the memory lock.
    let seed = rt.read_tsc();
    icpu.tsc = seed;
    let mut steps = 0u64;
    let (mut x87n, mut mn): (u64, HashMap<String, u64>) = (0, HashMap::new());
    let mut memory_fault = None;
    let mut exception = false;
    // A step into left-out code: (target, the PC that went there, owner).
    let mut pruned: Option<(u32, u32, runtime::pruned::Hit)> = None;
    let mut prev = cpu.eip;
    let result = {
        let mut guard = rt.memory();
        let mut mem = GuestMem(&mut guard, None, 0);
        let outcome = loop {
            let pc = icpu.eip;
            if owner.is_some() {
                ctx.charge_accesses(std::mem::take(&mut mem.2));
            } else if steps > 0 {
                if tables.resumes.contains(&pc) {
                    break Ok(resume_jump(pc));
                }
                if tables.entries.contains(&pc) {
                    break Ok(TransferAbi::jump(pc));
                }
            }
            // Left-out code a path Rust does not cover still reaches: a
            // named gap, logged once per caller and target, and the
            // interpreter runs the original from the XBE. `H2_GAPS=panic`
            // stops there as before (docs/recompiler/emit/lift-pruning.md, "Boot
            // safety").
            if let Some(hit) = PRUNED.get().and_then(|p| p.at(pc)) {
                if logging::gap::panics() {
                    pruned = Some((pc, prev, hit));
                    break Err(format!("fallback: {pc:#x} was left out of the lift"));
                }
                // Each entry into a range, not each step inside it.
                if steps == 0 || !PRUNED.get().is_some_and(|p| p.at(prev).is_some()) {
                    runtime::pruned::count_hit();
                    let from = if steps == 0 { "a call or jump" } else { "lifted code" };
                    logging::error_once!(target: "gap", key: pc,
                        "pruned code hit at {pc:#x} from {from} (replaced entry {:#x} `{}`); interpreting the original",
                        hit.root, hit.point);
                }
            }
            prev = pc;
            if steps >= MAX_STEPS {
                break Err(format!("fallback step limit at {pc:#x}"));
            }
            steps += 1;
            let insn = match owner {
                Some(owner) => st.cold_insn(owner, pc),
                None => st.insn(pc),
            };
            let Some(insn) = insn else {
                break Err(format!("fallback: no lifted instruction at {pc:#x}"));
            };
            if insn.is_supported() {
                match interp::step(&mut icpu, &mut mem, insn) {
                    Ok(Flow::Call { target, continuation }) => break Ok(TransferAbi::call(target, continuation)),
                    Ok(Flow::Return { target }) => break Ok(TransferAbi::ret(target)),
                    Ok(Flow::Jump { target, tail: true }) => break Ok(TransferAbi::jump(target)),
                    Ok(flow) => {
                        if owner.is_some() {
                            let tail = match (&insn.control, flow) {
                                (ir::Control::Branch { taken, fallthrough, .. }, Flow::Branch { taken: side, .. }) =>
                                    if side { taken.tail } else { fallthrough.tail },
                                (ir::Control::Switch { cases, .. }, Flow::Switch { case, .. }) => cases[case].tail,
                                _ => false,
                            };
                            let dest = flow.target();
                            if tail {
                                break Ok(TransferAbi::jump(dest));
                            }
                            if tables.resumes.contains(&dest) && ctx.preempt_pending() != 0 {
                                break Ok(resume_jump(dest));
                            }
                        }
                        continue;
                    }
                    Err(interp::Exit::Memory { pc, .. }) => {
                        memory_fault = mem.1.take();
                        break Err(format!("memory fault at {pc:#x}: {memory_fault:x?}"));
                    }
                    Err(interp::Exit::Fault { pc, fault, next }) if owner.is_some() => {
                        exception = true;
                        let saved = next.unwrap_or(pc);
                        break Err(format!("fallback: {fault:?} at {pc:#x} (saved eip {saved:#x})"));
                    }
                    Err(interp::Exit::UnknownTarget { pc, target }) if unread_allowed(pc, target) => {
                        icpu.eip = target;
                        if owner.is_some() {
                            let transfer = if !tables.entries.contains(&target) && tables.resumes.contains(&target) {
                                resume_jump(target)
                            } else {
                                TransferAbi::jump(target)
                            };
                            break Ok(transfer);
                        }
                        continue;
                    }
                    Err(e) => break Err(format!("fallback stop: {e:x?}")),
                }
            }
            // Not lowered: decode it ourselves.
            let mut code = [0u8; 15];
            let n = (0..15).take_while(|&i| mem.0.read_bytes(pc + i, &mut code[i as usize..i as usize + 1], 1).is_ok()).count();
            let mut d = Decoder::with_ip(32, &code[..n], pc as u64, DecoderOptions::NONE);
            let ins = d.decode();
            let (m, detail) = insn.unsupported().unwrap_or(("?", "?"));
            let r = if detail.starts_with("x87") {
                crate::x87::exec(&mut icpu, &mut mem, &ins)
            } else if detail.starts_with("sse") {
                crate::sse::exec(&mut icpu, &mut mem, &ins)
            } else {
                break Err(format!("unsupported instruction at {pc:#x}: {m} ({detail}) in the fallback"));
            };
            match r {
                Ok(next) => {
                    x87n += 1;
                    *mn.entry(format!("{:?}", ins.mnemonic())).or_default() += 1;
                    icpu.eip = next;
                }
                Err(crate::x87::Error::Memory(a)) => {
                    memory_fault = mem.1.take();
                    break Err(format!("x87 memory fault at {pc:#x} addr {a:#x}: {memory_fault:x?}"));
                }
                Err(crate::x87::Error::Unsupported(s)) => break Err(format!("at {pc:#x}: {s}")),
            }
        };
        if owner.is_some() {
            ctx.charge_accesses(mem.2);
        }
        outcome
    };
    let function = owner.or_else(|| {
        let i = st.functions.partition_point(|&e| e <= cpu.eip);
        i.checked_sub(1).map(|i| st.functions[i])
    });
    drop(st);
    // Hand the interpreted reads back (the memory lock is released, so the
    // clock may be read): the next generated rdtsc must not repeat or go
    // back on a value the interpreter returned.
    publish_tsc(icpu.tsc.wrapping_sub(seed), || rt.read_tsc());
    {
        let mut s = STATS.lock().unwrap();
        let s = s.get_or_insert_default();
        s.fallbacks += 1;
        s.interpreted += steps;
        s.x87 += x87n;
        s.add_site(cpu.eip, function, steps, x87n);
        for (k, v) in mn {
            *s.x87_mnemonics.entry(k).or_default() += v;
        }
        if s.first.len() < 40 && s.first.iter().all(|f| f.0 != cpu.eip) {
            s.first.push((cpu.eip, String::new()));
        }
    }
    from_interp(&icpu, cpu);
    match result {
        Ok(t) => t,
        Err(msg) => {
            if let Some((target, caller, hit)) = pruned {
                runtime::pruned::count_hit();
                return TransferAbi::stop(ctx.emit(runtime::Event::Pruned {
                    caller,
                    target,
                    root: hit.root,
                    point: hit.point,
                }));
            }
            if owner.is_some() && let Some(fault) = memory_fault {
                return ctx.fault(cpu.eip, fault);
            }
            let id = crate::shim::record_ctx(ctx, cpu.eip, msg);
            if owner.is_some() && exception {
                TransferAbi::fault(id)
            } else {
                TransferAbi::stop(id)
            }
        }
    }
}

/// What the boot does with a STOP a generated handler returns: with
/// recovery on, an unknown switch target its site's table holds is taken
/// and a lifter-unsupported instruction is interpreted, both by [`run`];
/// any other STOP (or recovery off) is returned as it is. The runtime calls
/// this for every generated STOP ([`runtime::Dispatch::set_stop_recovery`],
/// installed by [`install_stop_recovery`]), so the handlers themselves are
/// registered directly and run with no wrapper.
pub fn recover(cpu: &mut CpuAbi, ctx: &mut ExecCtx, t: TransferAbi) -> TransferAbi {
    recover_if(RECOVERY.load(std::sync::atomic::Ordering::SeqCst), cpu, ctx, t)
}

fn recover_if(on: bool, cpu: &mut CpuAbi, ctx: &mut ExecCtx, t: TransferAbi) -> TransferAbi {
    if t.kind != abi::STOP || !on {
        return t;
    }
    if let Some(target) = crate::shim::take_unknown_switch(ctx.thread_id, cpu.eip)
        && unread_allowed(cpu.eip, target)
    {
        // A switch generated with too few cases: take the jump.
        cpu.eip = target;
        return run(cpu, ctx);
    }
    if !crate::shim::is_unsupported(ctx.thread_id, cpu.eip) {
        return t;
    }
    run(cpu, ctx)
}

/// Have the runtime pass every generated STOP to [`recover`].
pub fn install_stop_recovery(rt: &runtime::Runtime) {
    rt.edit_dispatch(|d| d.set_stop_recovery(recover));
}

/// Jump-table targets the analyzer did not read; see [`unread_targets`].
pub struct Unread {
    /// `jmp` site to the targets its table holds.
    pub by_site: HashMap<u32, Vec<u32>>,
    /// Every target, sorted.
    pub all: Vec<u32>,
}

static UNREAD: OnceLock<Unread> = OnceLock::new();
/// Set by [`start_analysis`] (the stopgap) before the interpreter's analysis
/// is built.
static UNREAD_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The table of a `jmp [index*4+disp32]` (FF /4, SIB scale 4, no base).
fn table_of(code: &[u8]) -> Option<u32> {
    (code.len() >= 7 && code[0] == 0xff && code[1] == 0x24 && code[2] & 0xc7 == 0x85)
        .then(|| u32::from_le_bytes(code[3..7].try_into().unwrap()))
}

/// Jump-table targets the analyzer emitted no case for: every switch it
/// found unguarded (`SwitchKind::Unbounded`) has its table read from the
/// image until an entry is neither zero nor code in the site's section,
/// skipping zeros. Up to 256 entries. Analyze now reads every table this
/// finds on the retail image (the CRT copy's masked and negative-index
/// tables since bceed11; the long null runs of `0x336f0`, `0x33980` and
/// `0x22dcd9` since it skips up to 16 nulls in a table after its own
/// code), pinned by `analyze`'s `xbe_pins`, so this is a net for a table
/// read short, not a fix in use.
///
/// Owner: analyze (`jump_table`).
pub fn unread_targets(xbe_bytes: &[u8], analysis: &analyze::Analysis) -> Unread {
    let mut by_site = HashMap::new();
    if let Ok(x) = xbe::Xbe::parse(xbe_bytes) {
        for (&site, kind) in &analysis.switches {
            if *kind != analyze::SwitchKind::Unbounded {
                continue;
            }
            let (Some(sec), Ok(code)) = (x.section_containing(site), x.bytes_at(site, 7)) else { continue };
            let Some(table) = table_of(code) else { continue };
            let mut targets = Vec::new();
            for k in 0..256u32 {
                let Ok(v) = x.read_u32(table.wrapping_add(4 * k)) else { break };
                if v == 0 {
                    continue;
                }
                if !sec.contains(v) {
                    break;
                }
                targets.push(v);
            }
            by_site.insert(site, targets);
        }
    }
    let all = by_site.values().flatten().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    Unread { by_site, all }
}

/// The current image's unread targets. Only a transfer that needs the
/// safety net waits for discovery when the cache is cold.
fn unread() -> Option<&'static Unread> {
    if UNREAD.get().is_none() && UNREAD_ENABLED.load(std::sync::atomic::Ordering::SeqCst) {
        let _ = state();
    }
    UNREAD.get()
}

/// Whether the switch at `site` may continue at `target` (a target its
/// table holds; never an arbitrary address).
fn unread_allowed(site: u32, target: u32) -> bool {
    unread()
        .and_then(|u| u.by_site.get(&site))
        .is_some_and(|targets| targets.contains(&target))
}

/// Start interpreter discovery off the boot path. A cached unread-target
/// set can resolve a transfer right away. On a cold start the runner only
/// asks for the set on an unresolved entry, and generated switch STOPs
/// still check their own tables before interpreting.
pub fn start_analysis(rt: &runtime::Runtime) {
    configure_analysis(rt, true)
}

/// Install the same discovery and interpretation routes in both profiles.
/// A light host leaves the full image analysis unallocated until an actual
/// miss. A cached target set can still rule out an unknown entry at once.
pub fn configure_analysis(rt: &runtime::Runtime, prewarm: bool) {
    UNREAD_ENABLED.store(true, std::sync::atomic::Ordering::SeqCst);
    let bytes = *XBE.get().unwrap();
    let path = unread_cache_path(bytes);
    if let Some(p) = path.as_deref()
        && let Some(u) = read_unread_cache(p)
    {
        if crate::log::verbose() {
            eprintln!("fallback: unread jump-table targets from {}", p.display());
        }
        let _ = UNREAD.set(u);
    }
    rt.edit_dispatch(|d| {
        d.set_entry_fallback(
            |addr| {
                let tables = TABLES.get().unwrap();
                // Unread jump-table targets, and left-out code (a named gap,
                // interpreted; the runner only sends it here when gaps do
                // not panic).
                !tables.resumes.contains(&addr)
                    && (unread().is_some_and(|u| u.all.binary_search(&addr).is_ok())
                        || PRUNED.get().is_some_and(|p| p.at(addr).is_some()))
            },
            |cpu, ctx, addr| {
                cpu.eip = addr;
                Ok(run(cpu, ctx))
            },
        );
    });
    if !prewarm {
        return;
    }
    if let Err(e) = std::thread::Builder::new().name(ANALYSIS_THREAD.into()).spawn(|| {
        let _ = build_state();
    }) {
        eprintln!("fallback: could not start interpreter analysis thread: {e}");
    }
}

/// The boot's cache directory (`H2_BOOT_CACHE`, or `$TMPDIR/h2boot-cache`),
/// or `None` for `H2_BOOT_CACHE=off`. Holds the unread-target sets and
/// the cached analyses ([`crate::analysis_cache`]).
pub fn boot_cache_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(paths) = crate::ANDROID_PATHS.get() {
        return Some(paths.boot_cache.clone());
    }
    match std::env::var_os("H2_BOOT_CACHE") {
        Some(d) if d == "off" => None,
        Some(d) => Some(std::path::PathBuf::from(d)),
        None => Some(std::env::temp_dir().join("h2boot-cache")),
    }
}

/// The analysis the lazy lifter reads, derived from the image: discovery
/// (cached), the retail entries exposed, the unread jump-table targets
/// added as entries when `unread_on`, then the claim tables dropped (the
/// lifter reads functions, jump tables and tail sites, not the per-byte
/// claims, about 5 bytes per code byte). Sets [`UNREAD`] when `unread_on`.
fn derive_lift_analysis(bytes: &[u8], x: &xbe::Xbe, unread_on: bool) -> (analyze::Analysis, bool) {
    // The build left this image's analysis in the cache, if it ran
    // since the analyzer last changed.
    let (mut analysis, cached) =
        crate::analyze_cached(x, crate::analysis_cache(bytes).as_deref()).unwrap();
    // The interpreter's own copy: with the stopgap, unread jump-table
    // targets become entries so the lazy lifter can reach them.
    let unread = unread_on.then(|| {
        UNREAD.get_or_init(|| {
            let targets = unread_targets(bytes, &analysis);
            if let Some(path) = unread_cache_path(bytes) {
                write_unread_cache(&path, &targets);
            }
            targets
        })
    });
    for &addr in unread.map_or(&[][..], |u| u.all.as_slice()) {
        analysis.functions.entry(addr).or_insert(analyze::Function {
            start: addr,
            source: analyze::Source::CodeRef,
            section: ".text".into(),
            returns: true,
        });
    }
    analysis.release_claims();
    (analysis, cached)
}

/// Where the lifting view of the analysis is kept: the boot cache
/// directory, keyed on the image, discovery's sources, the registered
/// retail entries (exposure), whether unread targets are in, and their
/// source hash. `None` when caching is off or `H2_TRACE` is set.
fn lift_cache_path(xbe: &[u8], unread_on: bool) -> Option<std::path::PathBuf> {
    if std::env::var_os("H2_TRACE").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    Some(boot_cache_dir()?.join(format!(
        "lift-{:016x}-{:x}-{}-{:016x}-{}{}.h2a",
        fnv64(xbe),
        xbe.len(),
        env!("ANALYSIS_SOURCE_HASH"),
        crate::render_entries::entries_hash(),
        env!("UNREAD_SOURCE_HASH"),
        if unread_on { "-u" } else { "" },
    )))
}

/// The lifting analysis from its cache file, read through a read-only
/// mapping off wasm (the file is replaced whole, never written in place);
/// the mapping is dropped once the maps are decoded.
fn read_lift_cache(path: &std::path::Path) -> Option<analyze::Analysis> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let file = std::fs::File::open(path).ok()?;
        // SAFETY: the file is published by an atomic rename and never
        // modified in place; the mapping lives only for this decode.
        let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
        analyze::Analysis::decode(&map)
    }
    #[cfg(target_arch = "wasm32")]
    {
        analyze::Analysis::decode(&std::fs::read(path).ok()?)
    }
}

/// Best effort: a failed write only costs the next boot the derivation.
fn write_lift_cache(path: &std::path::Path, analysis: &analyze::Analysis) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = emit::output::replace(path, &analysis.encode());
}

/// Where the unread-target set for this image is cached: `H2_BOOT_CACHE`
/// or `$TMPDIR/h2boot-cache`, keyed on the XBE bytes and on the analyze
/// and fallback sources (`build.rs`). `H2_BOOT_CACHE=off` disables it.
fn unread_cache_path(xbe: &[u8]) -> Option<std::path::PathBuf> {
    Some(boot_cache_dir()?.join(format!("unread-{:016x}-{}.txt", fnv64(xbe), env!("UNREAD_SOURCE_HASH"))))
}

pub fn fnv64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// One line per site: `site target target ...`, hex.
fn read_unread_cache(path: &std::path::Path) -> Option<Unread> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut by_site = HashMap::new();
    for line in text.lines() {
        let mut words = line.split_whitespace().map(|w| u32::from_str_radix(w, 16));
        let site = words.next()?.ok()?;
        let targets = words.collect::<Result<Vec<u32>, _>>().ok()?;
        by_site.insert(site, targets);
    }
    let all = by_site.values().flatten().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    Some(Unread { by_site, all })
}

fn write_unread_cache(path: &std::path::Path, u: &Unread) {
    let mut sites: Vec<_> = u.by_site.iter().collect();
    sites.sort();
    let text: String = sites
        .into_iter()
        .map(|(site, t)| std::iter::once(*site).chain(t.iter().copied()).map(|v| format!("{v:x}")).collect::<Vec<_>>().join(" ") + "\n")
        .collect();
    let ok = path.parent().is_some_and(|d| {
        std::fs::create_dir_all(d)
            .and_then(|()| emit::output::replace(path, text.as_bytes()))
            .is_ok()
    });
    if !ok {
        crate::log::note(&format!("fallback: could not cache unread targets at {}", path.display()));
    }
}

/// Interpret from `cpu.eip` (for overrides and tests).
pub fn interpret(cpu: &mut CpuAbi, ctx: &mut ExecCtx) -> TransferAbi {
    run(cpu, ctx)
}

pub fn log_cold_summary(stats: &Stats) {
    for (&(owner, selector), &hits) in &stats.cold {
        eprintln!("fallback: slim host summary h2fn_{owner:08x} at {selector:#010x}, hits={hits}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::Event;

    #[test]
    fn slim_cache_retains_one_owner_and_relifts_an_evicted_resume() {
        // The same PC can belong to overlapping owners with different IR.
        let pc = 0x10020;
        let mut cache = ColdBody::default();
        let mut lifts = 0;
        for (owner, len) in [(1, 2), (1, 2), (2, 4), (1, 2)] {
            cache.select(owner, || {
                lifts += 1;
                let insn = ir::IrInsn { pc, len, atomic: None, stmts: vec![], control: ir::Control::Next };
                [(pc, insn)].into_iter().collect()
            });
            assert_eq!(cache.insns.len(), 1);
            assert_eq!(cache.insns[&pc].len, len);
        }
        assert_eq!(lifts, 3);
    }

    #[test]
    fn cold_entries_and_resumes_preserve_the_dispatch_route() {
        fn interpret(cpu: &mut CpuAbi, _: &mut ExecCtx, owner: u32, selector: u32) -> TransferAbi {
            cpu.eax = owner;
            cpu.ebx = selector;
            TransferAbi::stop(0)
        }

        let cold = 0x10000;
        let label = cold + 0x20;
        let hot = cold + 0x100;
        let missing = cold + 0x200;
        let mut d = runtime::Dispatch::default();
        register_cold(
            &mut d,
            ColdRoutes { entries: &[[cold, cold], [label, cold]], resumes: &[[label, cold]] },
            interpret,
        ).unwrap();
        d.register_generated_rust(hot, |cpu, _, _| {
            cpu.eax = 1;
            Ok(TransferAbi::stop(0))
        }).unwrap();
        d.register_override(label, "lobby HLE", |cpu, _, _| {
            cpu.eax = 2;
            Ok(TransferAbi::stop(0))
        });
        let mut guest = runtime::Guest::new();
        guest.map_zeroed(cold, 0x1000, runtime::guest::Permissions::RX).unwrap();
        let rt = runtime::Runtime::new(guest, d);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let r = runtime::Runner { max_transfers: 1 };
        for (transfer, registers) in [
            (TransferAbi::jump(cold), (cold, cold)),
            (TransferAbi::ret(label), (cold, label)),
            (TransferAbi::resume(label), (cold, label)),
            (TransferAbi::jump(label), (2, 0)),
            (TransferAbi::jump(hot), (1, 0)),
        ] {
            let mut cpu = CpuAbi::default();
            let t = r.run_from(&mut cpu, &mut ctx, transfer);
            assert_eq!((t.kind, t.event_id), (abi::STOP, 0));
            assert_eq!((cpu.eax, cpu.ebx), registers);
        }
        let mut cpu = CpuAbi::default();
        let t = rt.resolve_original(label).unwrap().invoke(&mut cpu, &mut ctx, label);
        assert_eq!((t.kind, cpu.eax, cpu.ebx), (abi::STOP, cold, label));
        let t = r.run(&mut cpu, &mut ctx, missing);
        assert!(matches!(ctx.event(t.event_id), Some(Event::UnsupportedTarget { target, .. }) if *target == missing));
    }

    /// `profile.fallbacks`: sites by instructions interpreted, with their
    /// function; past the cap only the totals move.
    #[test]
    fn fallback_sites_rank_by_interpreted() {
        let mut s = Stats::default();
        s.add_site(0x2000, Some(0x1f00), 10, 0);
        s.add_site(0x3000, None, 400, 7);
        s.add_site(0x2000, Some(0x1f00), 10, 0);
        let v = s.sites_json(1);
        assert_eq!(v["sites"], 2);
        assert_eq!(v["top"].as_array().unwrap().len(), 1);
        assert_eq!(v["top"][0]["at"], "0x3000");
        assert_eq!(v["top"][0]["function"], serde_json::Value::Null);
        let v = s.sites_json(5);
        assert_eq!(v["top"][1]["hits"], 2);
        assert_eq!(v["top"][1]["function"], "0x1f00");
        for i in 0..MAX_SITES as u32 {
            s.add_site(0x10_0000 + i, None, 1, 0);
        }
        assert_eq!(s.by_site.len(), MAX_SITES);
        s.add_site(0x2000, Some(0x1f00), 10, 0);
        assert_eq!(s.by_site[&0x2000].hits, 3, "kept sites still count");
        assert!(s.sites_json(1)["sites_full"].as_bool().unwrap());
    }

    /// The process-wide tables, once: entries 0x1000 and 0x3000.
    fn tables() -> &'static Tables {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| init(&[], &[0x1000, 0x3000], &[]).unwrap());
        TABLES.get().unwrap()
    }

    #[test]
    fn recovery_leaves_every_other_stop_as_it_is() {
        let rt = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        // A thread id no other test uses: the shim's tables are global.
        let mut ctx = ExecCtx::new(rt, 0x7e57);
        let mut cpu = CpuAbi { eip: 0x5000, ..Default::default() };
        // A STOP that is not the lifter's, and a FAULT.
        let id = crate::shim::record_ctx(&mut ctx, 0x5000, "guest exception/stop 8 hlt".into());
        for t in [TransferAbi::stop(id), TransferAbi::fault(id)] {
            let back = recover_if(true, &mut cpu, &mut ctx, t);
            assert_eq!((back.kind, back.event_id, cpu.eip), (t.kind, id, 0x5000));
        }
        // An unknown switch target no table allows is not taken.
        crate::shim::note_unknown_switch(0x7e57, 0x5000, 0x6000);
        let back = recover_if(true, &mut cpu, &mut ctx, TransferAbi::stop(id));
        assert_eq!((back.kind, cpu.eip), (abi::STOP, 0x5000));
        assert_eq!(crate::shim::take_unknown_switch(0x7e57, 0x5000), None, "consumed");
        // Recovery off: even the lifter's own STOP stays.
        let id = crate::shim::record_ctx(&mut ctx, 0x5000, "unsupported instruction at 0x5000: x (y)".into());
        let back = recover_if(false, &mut cpu, &mut ctx, TransferAbi::stop(id));
        assert_eq!((back.kind, back.event_id), (abi::STOP, id));
    }

    #[test]
    fn unread_cache_round_trips() {
        let dir = std::env::temp_dir().join(format!("h2boot-unread-test-{}", std::process::id()));
        let path = dir.join("u.txt");
        let u = Unread { by_site: HashMap::from([(0x320b00, vec![0x320b5c, 0x32092c]), (0x336f0, vec![])]), all: vec![] };
        write_unread_cache(&path, &u);
        let back = read_unread_cache(&path).unwrap();
        assert_eq!(back.by_site, u.by_site);
        assert_eq!(back.all, vec![0x32092c, 0x320b5c]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interpreted_tsc_reads_are_published() {
        // Runtime counter at 1000, stepping by 64; the interpreter used 300.
        let mut last = 1000u64;
        let mut read = || {
            last += runtime::tsc::TSC_MIN_STEP;
            last
        };
        publish_tsc(300, &mut read);
        assert!(read() > 1000 + 300);
        let mut n = 0;
        publish_tsc(10, || {
            n += 1;
            0
        });
        assert_eq!(n, 0, "fewer reads than one step need nothing");
    }

    #[test]
    fn a_second_module_is_refused() {
        let t = tables();
        assert!(init(&[], &[0x2000], &[]).is_err());
        assert!(t.entries.contains(&0x1000) && !t.entries.contains(&0x2000));
    }
}
