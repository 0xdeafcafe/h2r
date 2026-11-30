//! The sim rig: game ticks in a test process, with no window, renderer,
//! audio, kernel or image build (docs/apps/boot/sim-rig.md).
//!
//! A [`Rig`] is a [`runtime::Runtime`] over a fixture's guest RAM with the
//! played game's feature plan installed on it. Guest code runs on the IR
//! interpreter (`lifted::Original`, lifted from the XBE as it is reached);
//! every Rust body the plan installs runs as it does in the game, the tick
//! driver included. The fixture is a machine snapshot (`state.save`): the
//! rig reads only its guest layout, its RAM and its feature sections, so
//! any build's snapshot loads ([`Fixture`]).
//!
//! A frame is the main loop's pieces that feed and run the tick
//! (`0x0012b450`, docs/extensions/game/high-framerate.md, "In the guest"): the input
//! poll `0x00124950` and the remap `0x00217c40` (the rig answers the XAPI
//! pad calls from [`Pad`]), the player-control preparation `0x001870a0`
//! and `GAME_TICK`. The frame timing, the network and the render are not
//! run.
//!
//! What it cannot run stops by name ([`RigError::Stopped`]): a kernel
//! call (there is no kernel), a guest address the plan's fixture does not
//! map, an instruction the interpreter does not take.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ir::interp::{self, Flow};
use runtime::guest::{GuestLayout, Mapping, Permissions};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, Runner, Runtime, TransferAbi};

/// `XInputGetState(handle, state)`, stdcall.
const XINPUT_GET_STATE: u32 = xapi::register::addr::XINPUT_GET_STATE;
/// `XInputSetState(handle, feedback)`, stdcall: the rumble.
const XINPUT_SET_STATE: u32 = xapi::register::addr::XINPUT_SET_STATE;
/// `XGetDeviceChanges(type, insertions, removals)`, stdcall.
const XGET_DEVICE_CHANGES: u32 = xapi::register::addr::XGET_DEVICE_CHANGES;
/// The main loop's input poll and remap, no arguments.
const INPUT_POLL: u32 = 0x0012_4950;
const INPUT_REMAP: u32 = 0x0021_7c40;
/// The player-control preparation `(dt: f32, ticks)`, `ret 8`.
const PLAYER_CONTROL: u32 = 0x0018_70a0;
/// One game tick at 30 Hz, the frame time the preparation takes.
const TICK_SECONDS: f32 = 1.0 / 30.0;

/// The rig's own guest pages: its stack and the block `fs` points at.
const STACK_BYTES: u32 = 0x0004_0000;
const THREAD_BYTES: u32 = 0x1000;
/// Where the rig looks for its pages: user space above the image.
const OWN_PAGES: std::ops::Range<u32> = 0x0100_0000..0x7fff_0000;
/// The guest thread id the rig's context runs as.
const THREAD: u32 = 1;
/// Transfers one guest call may take (a tick is a few million).
const MAX_TRANSFERS: u64 = 2_000_000_000;
/// Interpreted instructions in one segment before the rig gives up on it.
const MAX_STEPS: u64 = 50_000_000;

#[derive(Debug, thiserror::Error)]
pub enum RigError {
    #[error("no XBE: set H2_XBE or put default.xbe in disc/")]
    NoXbe,
    #[error("fixture {path}: {why}", path = .0.display(), why = .1)]
    Fixture(PathBuf, String),
    #[error("the feature plan: {0}")]
    Plan(String),
    /// The fixture's feature pages are not where this build's plan puts
    /// them: the snapshot was saved by a plan with other features or
    /// switches, so the guest's pointers into the arena would be wrong.
    #[error("the fixture was saved by another feature plan: {0}")]
    PlanMismatch(String),
    #[error("guest memory: {0}")]
    Memory(String),
    /// A guest call did not come back: what stopped it, by name.
    #[error("{call} stopped: {why}")]
    Stopped { call: String, why: String },
}

/// A machine snapshot read for the rig: the guest's mappings and physical
/// RAM, and each feature's section by id. The build key is not checked.
pub struct Fixture {
    pub path: PathBuf,
    pub header: snapshot::Header,
    pub layout: GuestLayout,
    pub ram: Vec<u8>,
    pub sections: Vec<(String, Vec<u8>)>,
    /// The saved game's allocation table; `None` when the snapshot was
    /// saved before it was recorded.
    pub allocs: Option<Vec<snapshot::features::AllocRecord>>,
}

impl Fixture {
    /// Where fixture `name` lives: `H2_SIM_RIG_FIXTURES`, else `sim-rig/`
    /// beside the XBE (`H2_XBE`), else the checkout's `disc/sim-rig/`.
    pub fn path(name: &str) -> PathBuf {
        let dir = std::env::var_os("H2_SIM_RIG_FIXTURES").map(PathBuf::from).unwrap_or_else(|| {
            lifted::image::xbe_path()
                .and_then(|x| x.parent().map(|p| p.join("sim-rig")))
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/sim-rig"))
        });
        dir.join(format!("{name}.h2snap"))
    }

    /// Fixture `name`, or `None` (with a note on stderr) when its file is
    /// not there, so a disc-tier test skips on a machine without it.
    pub fn find(name: &str) -> Option<Result<Fixture, RigError>> {
        let path = Self::path(name);
        if !path.is_file() {
            eprintln!(
                "SKIPPED: no sim rig fixture {} (save one with `h2 agent state save {name}` and copy it there; docs/apps/boot/sim-rig.md)",
                path.display()
            );
            return None;
        }
        Some(Self::read(&path))
    }

    pub fn read(path: &Path) -> Result<Fixture, RigError> {
        let bad = |e: String| RigError::Fixture(path.to_owned(), e);
        let bytes = std::fs::read(path).map_err(|e| bad(e.to_string()))?;
        let header = snapshot::read_header(&bytes).map_err(|e| bad(e.to_string()))?;
        // Any build's snapshot: the rig takes RAM and sections, never the
        // kernel or the devices the build key guards.
        let snap = snapshot::Snapshot::open(&bytes, &header.build).map_err(|e| bad(e.to_string()))?;
        let layout = snapshot::guest::load_layout(&snap).map_err(|e| bad(e.to_string()))?;
        let ram = snapshot::guest::standalone_ram(&snap).map_err(|e| bad(e.to_string()))?;
        let sections = snapshot::features::load_features(&snap).map_err(|e| bad(e.to_string()))?;
        let allocs = snapshot::features::load_allocs(&snap).map_err(|e| bad(e.to_string()))?;
        Ok(Fixture { path: path.to_owned(), header, layout, ram, sections, allocs })
    }
}

/// Controller port 0 as the rig's `XInputGetState` answers it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    /// `XINPUT_GAMEPAD.wButtons`: the d-pad, start, back and the stick clicks.
    pub buttons: u16,
    /// A, B, X, Y, black, white, left and right trigger, 0 to 255.
    pub analog: [u8; 8],
    /// Left stick, -1 to 1 (up is +y).
    pub left: [f32; 2],
    /// Right stick, -1 to 1.
    pub right: [f32; 2],
}

impl Pad {
    /// The left stick held forward, nothing else.
    pub fn forward() -> Pad {
        Pad { left: [0.0, 1.0], ..Pad::default() }
    }

    /// The 22-byte `XINPUT_STATE` with packet number `packet`.
    fn report(&self, packet: u32) -> [u8; 0x16] {
        let axis = |v: f32| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes();
        let mut out = [0u8; 0x16];
        out[0..4].copy_from_slice(&packet.to_le_bytes());
        out[4..6].copy_from_slice(&self.buttons.to_le_bytes());
        out[6..14].copy_from_slice(&self.analog);
        out[14..16].copy_from_slice(&axis(self.left[0]));
        out[16..18].copy_from_slice(&axis(self.left[1]));
        out[18..20].copy_from_slice(&axis(self.right[0]));
        out[20..22].copy_from_slice(&axis(self.right[1]));
        out
    }
}

/// What the rig's XInput answers, shared with its overrides.
#[derive(Default)]
struct PadState {
    pad: Pad,
    packet: u32,
}

/// The local player's unit after a tick, as the rig's checks read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub unit: u32,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    /// A biped's flag bit 0 ([`guest_layout::Biped::FLAGS`]): airborne.
    pub airborne: Option<bool>,
}

/// Guest code on the IR interpreter, over the runtime's memory.
struct Interp {
    code: Mutex<lifted::Original>,
    /// Address ranges of the XBE's executable sections.
    text: Vec<std::ops::Range<u32>>,
    /// The last thing the interpreter could not do.
    why: Arc<Mutex<Option<String>>>,
}

impl Interp {
    fn holds(&self, pc: u32) -> bool {
        self.text.iter().any(|r| r.contains(&pc))
    }

    /// From `pc` to the next call, return or tail jump: the transfer the
    /// runtime dispatches next (an override, or this again).
    fn run(&self, cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
        cpu.eip = pc;
        let rt = Arc::clone(ctx.runtime());
        let mut icpu = to_interp(cpu);
        icpu.tsc = rt.read_tsc();
        let outcome = {
            let mut guard = rt.memory();
            let mut mem = GuestMem(&mut guard, None);
            let mut code = self.code.lock().unwrap_or_else(|e| e.into_inner());
            let mut steps = 0u64;
            loop {
                steps += 1;
                if steps > MAX_STEPS {
                    break Err(Stop::Why(format!("{MAX_STEPS} instructions with no call or return, at {:#x}", icpu.eip)));
                }
                let at = icpu.eip;
                let Some(insn) = lifted::Code::insn(&mut *code, at) else {
                    break Err(Stop::Why(format!("no lifted instruction at {at:#x}")));
                };
                if insn.is_supported() {
                    match interp::step(&mut icpu, &mut mem, insn) {
                        Ok(Flow::Call { target, continuation }) => break Ok(TransferAbi::call(target, continuation)),
                        Ok(Flow::Return { target }) => break Ok(TransferAbi::ret(target)),
                        Ok(Flow::Jump { target, tail: true }) => break Ok(TransferAbi::jump(target)),
                        Ok(flow) => icpu.eip = flow.target(),
                        Err(interp::Exit::Memory { pc, .. }) => match mem.1.take() {
                            Some(f) => break Err(Stop::Fault(pc, f)),
                            None => break Err(Stop::Why(format!("memory fault at {pc:#x}"))),
                        },
                        Err(e) => break Err(Stop::Why(format!("interpreter: {e:x?}"))),
                    }
                    continue;
                }
                // The few instructions the lifter does not lower: decode
                // them from guest memory, as the boot's fallback does.
                let (mnemonic, detail) = insn.unsupported().unwrap_or(("?", "?"));
                let (mnemonic, detail) = (mnemonic.to_owned(), detail.to_owned());
                let mut bytes = [0u8; 15];
                let n = (0..15u32).take_while(|&i| mem.0.read_bytes(at + i, &mut bytes[i as usize..=i as usize], 1).is_ok()).count();
                let ins = iced_x86::Decoder::with_ip(32, &bytes[..n], at as u64, iced_x86::DecoderOptions::NONE).decode();
                let r = if detail.starts_with("x87") {
                    recomp::x87::exec(&mut icpu, &mut mem, &ins)
                } else if detail.starts_with("sse") {
                    recomp::sse::exec(&mut icpu, &mut mem, &ins)
                } else {
                    break Err(Stop::Why(format!("unsupported instruction at {at:#x}: {mnemonic} ({detail})")));
                };
                match r {
                    Ok(next) => icpu.eip = next,
                    Err(_) => break Err(Stop::Why(format!("{mnemonic} at {at:#x} ({detail}) faulted or is not emulated"))),
                }
            }
        };
        // The memory guard is released: the fault and the stop record take
        // the context's own locks.
        from_interp(&icpu, cpu);
        match outcome {
            Ok(t) => Ok(t),
            Err(Stop::Fault(pc, f)) => Ok(ctx.fault(pc, f)),
            Err(Stop::Why(why)) => {
                *self.why.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.clone());
                Ok(TransferAbi::stop(recomp::shim::record_ctx(ctx, cpu.eip, why)))
            }
        }
    }
}

/// Why a segment ended short.
enum Stop {
    /// A guest access faulted: the runtime raises it.
    Fault(u32, GuestFault),
    /// Something the rig cannot run, by name.
    Why(String),
}

/// The runtime's guest as the interpreter's memory; the last fault kept.
struct GuestMem<'a>(&'a mut Guest, Option<GuestFault>);

impl interp::Memory for GuestMem<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), interp::MemFault> {
        self.0.read_bytes(addr, buf, 1).map_err(|f| {
            self.1 = Some(f);
            interp::MemFault { addr, write: false }
        })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), interp::MemFault> {
        self.0.write_bytes(addr, data, 1).map_err(|f| {
            self.1 = Some(f);
            interp::MemFault { addr, write: true }
        })
    }
}

impl recomp::x87::Mem for GuestMem<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.0.read_bytes(addr, buf, 1).map_err(|f| {
            self.1 = Some(f);
            addr
        })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.0.write_bytes(addr, data, 1).map_err(|f| {
            self.1 = Some(f);
            addr
        })
    }
}

/// The interpreter's registers from the runtime's.
fn to_interp(c: &CpuAbi) -> interp::Cpu {
    lifted::cpu::to_interp(c)
}

/// The runtime's registers from the interpreter's, keeping the ABI header.
fn from_interp(i: &interp::Cpu, c: &mut CpuAbi) {
    let n = lifted::cpu::from_interp(i);
    [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi] = [n.eax, n.ecx, n.edx, n.ebx, n.esp, n.ebp, n.esi, n.edi];
    c.eip = n.eip;
    c.eflags = n.eflags | 2;
    c.eflags_defined = n.eflags_defined;
    c.fs_base = n.fs_base;
    c.xmm = n.xmm;
    c.x87 = n.x87;
    c.mxcsr = n.mxcsr;
}

/// Read-only guest memory for the `guest_layout` views.
struct View<'a>(&'a Guest);

impl guest_layout::Mem for View<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::Fault> {
        self.0
            .read_bytes(addr, buf, 1)
            .map_err(|_| guest_layout::Fault { addr, len: buf.len() as u32, write: false })
    }
}

/// The played game's tick on a fixture, in this process.
pub struct Rig {
    pub rt: Arc<Runtime>,
    pub plan: hooks::Plan,
    pub fixture: Fixture,
    interp: Arc<Interp>,
    pad: Arc<Mutex<PadState>>,
    stack_top: u32,
    fs_base: u32,
    ticks: u64,
}

impl Rig {
    /// The rig on fixture `name` with the plan of the game that saved the fixture, or `None`
    /// when there is no XBE or no fixture (the test skips).
    pub fn find(name: &str) -> Option<Result<Rig, RigError>> {
        lifted::image::xbe_path()?;
        let fixture = Fixture::find(name)?;
        Some(fixture.and_then(Rig::new))
    }

    /// The rig over `fixture`: RAM restored, the feature plan of the game
    /// that saved it (its recorded switches and plan inputs) built and
    /// installed, every feature section loaded.
    pub fn new(fixture: Fixture) -> Result<Rig, RigError> {
        let image = lifted::image::Image::get().ok_or(RigError::NoXbe)?;
        let text = image
            .xbe
            .sections
            .iter()
            .filter(|s| s.flags.executable())
            .map(|s| s.va..s.va + s.vsize)
            .collect();
        let why = Arc::new(Mutex::new(None));
        let interp = Arc::new(Interp { code: Mutex::new(image.original()), text, why: Arc::clone(&why) });
        let mut dispatch = Dispatch::default();
        {
            let (matches, run) = (Arc::clone(&interp), Arc::clone(&interp));
            dispatch.set_entry_fallback(move |pc| matches.holds(pc), move |cpu, ctx, pc| run.run(cpu, ctx, pc));
        }
        let rt = Runtime::new(Guest::new(), dispatch);

        // 1. RAM with only the executable's code mapped, so the plan maps
        //    all its own pages (the arena and the regions features map
        //    elsewhere); the code the plan's checks read is in place.
        let code: Vec<Mapping> = fixture
            .layout
            .mappings
            .iter()
            .cloned()
            .filter(|m| interp.text.iter().any(|t| m.virtual_start < t.end && t.start < m.virtual_start.saturating_add(m.len)))
            .collect();
        restore(&rt, &fixture, code)?;

        // 2. The plan, over this runtime. Each hooked address gets the
        //    interpreter as its original, and each hook's resume site a
        //    resume, as the generated module would give them.
        // The plan the fixture's game built: its recorded plan inputs, not
        // this process's environment.
        let inputs = crate::plan_inputs::PlanInputs::from_build_key(&fixture.header.build.switches)
            .map_err(|e| RigError::PlanMismatch(format!("{}: {e}", fixture.path.display())))?;
        let pins = pins_of(&fixture.allocs, &fixture.path)?;
        let plan = crate::registration::rig_registry(&rt, &inputs, Some(pins.clone()))
            .map_err(RigError::Plan)?
            .build(&hooks::Base)
            .map_err(|c| RigError::Plan(format!("{} conflicts: {c:?}", c.len())))?;
        rt.edit_dispatch(|d| {
            for chain in plan.chains.values() {
                let run = Arc::clone(&interp);
                let _ = d.register_generated_rust(chain.addr, move |cpu, ctx, at| run.run(cpu, ctx, at));
            }
            for chain in plan.chains.values() {
                for hook in chain.hooks() {
                    let (resume, generated) = hook.continuation_sites();
                    for &site in resume.iter().chain(generated) {
                        let _ = d.register_resume(site, chain.addr, site);
                    }
                }
            }
        });
        // The allocations were pinned to the game's. A UI feature's
        // allocations follow host data (display modes, strings), so one the
        // game made and this plan did not, or the reverse, is named here and
        // the rig goes on: the first keeps the fixture's bytes, the second
        // gets fresh pages past the recorded ones.
        if let Some(problems) = layout_problems(&pins, &plan.allocs) {
            eprintln!("sim rig: layout differs from the game's: {problems}");
        }
        let installed = plan.install(&rt).map_err(|e| RigError::Plan(format!("{e:?}")))?;
        for note in &installed.notes {
            eprintln!("sim rig: plan: {note}");
        }

        // 3. The whole fixture, the arena's bytes included, over the pages the
        //    plan mapped at the game's addresses.
        // The fixture's mappings win where they overlap a mapping the plan
        // made outside the arena (the same place, the fixture's pages, which
        // hold its bytes); a plan mapping the fixture lacks stays.
        let mut all = fixture.layout.mappings.clone();
        for m in rt.memory().mappings() {
            let end = m.virtual_start.saturating_add(m.len);
            let held = fixture.layout.mappings.iter().any(|f| m.virtual_start < f.virtual_start.saturating_add(f.len) && f.virtual_start < end);
            if !held {
                all.push(m.clone());
            }
        }
        all.sort_by_key(|m| m.virtual_start);
        restore(&rt, &fixture, all)?;

        // 3b. The stores the game sizes from the map's arrays at load (the
        //     objects, lights and effects tables) read the restored arena
        //     first, as the game's map load did, so their sections decode
        //     at the map's capacities.
        {
            let g = rt.memory();
            let m: &dyn guest_layout::memory::GuestMemory = &*g;
            sim_bridge::world::import_objects(m, &sim_bridge::world::objects());
        }

        // 4. Each section feature of this plan takes its saved bytes; a
        //    feature the fixture's plan had and this one has not is left.
        for f in &plan.snapshot {
            let hooks::SnapshotPolicy::Section(section) = &f.policy else { continue };
            let Some((_, bytes)) = fixture.sections.iter().find(|(id, _)| id == f.id) else {
                return Err(RigError::PlanMismatch(format!("the fixture has no section for feature {}", f.id)));
            };
            (section.load)(bytes.as_slice(), rt.as_ref()).map_err(|e| RigError::Plan(format!("feature {}: {e}", f.id)))?;
        }

        // 5. The rig's own pages and the pad.
        let (stack_top, fs_base) = {
            let mut g = rt.memory();
            let stack = free_range(&g, STACK_BYTES + THREAD_BYTES)?;
            g.map_zeroed(stack, STACK_BYTES + THREAD_BYTES, Permissions::RW)
                .map_err(|e| RigError::Memory(format!("the rig's stack at {stack:#x}: {e}")))?;
            let thread = stack + STACK_BYTES;
            // `fs:[0]`, the exception-handler chain: empty.
            g.set_u32(thread, u32::MAX).map_err(|e| RigError::Memory(format!("{e:?}")))?;
            (stack + STACK_BYTES - 0x100, thread)
        };
        let pad = Arc::new(Mutex::new(PadState::default()));
        install_pad(&rt, &pad);
        Ok(Rig { rt, plan, fixture, interp, pad, stack_top, fs_base, ticks: 0 })
    }

    /// What the rig's `XInputGetState` answers from now on.
    pub fn set_pad(&mut self, pad: Pad) {
        let mut s = self.pad.lock().unwrap_or_else(|e| e.into_inner());
        if s.pad != pad {
            s.pad = pad;
            s.packet = s.packet.wrapping_add(1);
        }
    }

    /// Ticks run since the rig was made.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// One frame: the input poll and remap, the player control, one tick.
    pub fn frame(&mut self) -> Result<(), RigError> {
        self.call("the input poll 0x124950", INPUT_POLL, CpuAbi::default(), &[], 0)?;
        self.call("the input remap 0x217c40", INPUT_REMAP, CpuAbi::default(), &[], 0)?;
        self.call("the player control 0x1870a0", PLAYER_CONTROL, CpuAbi::default(), &[TICK_SECONDS.to_bits(), 1], 8)?;
        self.tick()
    }

    /// `n` frames.
    pub fn frames(&mut self, n: u32) -> Result<(), RigError> {
        for _ in 0..n {
            self.frame()?;
        }
        Ok(())
    }

    /// `GAME_TICK` alone: the tick driver and everything the plan hangs on it.
    pub fn tick(&mut self) -> Result<(), RigError> {
        let at = guest_layout::points::GAME_TICK.base;
        self.call("GAME_TICK 0x137fe0", at, CpuAbi::default(), &[], 0)?;
        self.ticks += 1;
        Ok(())
    }

    /// Calls the guest function at `entry` with `args` on the stack, from
    /// the rig's own stack, to its return; `pop` is what it pops.
    pub fn call(&mut self, name: &str, entry: u32, regs: CpuAbi, args: &[u32], pop: u32) -> Result<CpuAbi, RigError> {
        let esp = self.stack_top - 4 * (args.len() as u32 + 1);
        {
            let mut g = self.rt.memory();
            let mut put = |at: u32, v: u32| g.set_u32(at, v).map_err(|e| RigError::Memory(format!("the rig's stack: {e:?}")));
            put(esp, runtime::exec::HARNESS_EXIT)?;
            for (i, &a) in args.iter().enumerate() {
                put(esp + 4 + 4 * i as u32, a)?;
            }
        }
        let mut cpu = CpuAbi { esp, fs_base: self.fs_base, ..regs };
        cpu.x87.control = 0x027f;
        cpu.mxcsr = 0x1f80;
        let mut ctx = ExecCtx::new(Arc::clone(&self.rt), THREAD);
        let t = Runner { max_transfers: MAX_TRANSFERS }.run(&mut cpu, &mut ctx, entry);
        match ctx.event(t.event_id) {
            Some(Event::HarnessExit) if cpu.esp == esp + 4 + pop => Ok(cpu),
            Some(Event::HarnessExit) => Err(RigError::Stopped {
                call: name.to_owned(),
                why: format!("returned with esp {:#x}, not {:#x}", cpu.esp, esp + 4 + pop),
            }),
            ev => {
                let mut why = crate::describe(ev, THREAD);
                if let Some(more) = self.interp.why.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    why = format!("{why}: {more}");
                }
                Err(RigError::Stopped { call: name.to_owned(), why: format!("{why} at eip {:#x}", cpu.eip) })
            }
        }
    }

    /// Local user `user`'s unit: its position, velocity and, for a biped,
    /// whether it is airborne. `None` with no player or no unit.
    pub fn local_unit(&self, user: u32) -> Result<Option<Body>, RigError> {
        let g = self.rt.memory();
        let m = View(&g);
        let fault = |f: guest_layout::Fault| RigError::Memory(format!("reading the player: {f:?}"));
        let Some(player) = sim_state::local_player(&m, user).map_err(fault)? else { return Ok(None) };
        let unit = player.unit(&m).map_err(fault)?;
        if unit.is_none() {
            return Ok(None);
        }
        let Some(view) = sim_state::object(&m, sim_state::ObjectId(unit.raw())).map_err(fault)? else { return Ok(None) };
        let position = view.transform().map_err(fault)?.position;
        let velocity = view.velocity().map_err(fault)?;
        let airborne = match view.kind().map_err(fault)? {
            Some(sim_state::ObjectKind::Biped) => {
                Some(guest_layout::Biped::at(view.body().addr).flags(&m).map_err(fault)? & 1 != 0)
            }
            _ => None,
        };
        Ok(Some(Body { unit: unit.raw(), position, velocity, airborne }))
    }
}

/// Replaces the rig's guest with the fixture's RAM and `mappings`; the
/// reservations, claims and code guards stay the rig's own (it has none).
fn restore(rt: &Runtime, fixture: &Fixture, mappings: Vec<Mapping>) -> Result<(), RigError> {
    let mut g = rt.memory();
    let mine = g.layout();
    let layout = GuestLayout {
        mappings,
        next_physical: fixture.layout.next_physical.max(mine.next_physical),
        next_id: fixture.layout.next_id.max(mine.next_id).max(1),
        reservations: mine.reservations,
        claims: mine.claims,
        code: mine.code,
    };
    g.restore(&layout, &fixture.ram).map_err(|e| RigError::Memory(format!("restoring the fixture: {e}")))
}

/// A page-aligned virtual range of `len` bytes no mapping touches.
fn free_range(g: &Guest, len: u32) -> Result<u32, RigError> {
    let mut at = OWN_PAGES.start;
    for m in g.mappings() {
        let end = m.virtual_start as u64 + m.len as u64;
        if (m.virtual_start as u64) >= at as u64 + len as u64 {
            break;
        }
        if end > at as u64 {
            at = (end as u32).next_multiple_of(0x1000);
        }
    }
    if at as u64 + len as u64 > OWN_PAGES.end as u64 {
        return Err(RigError::Memory(format!("no free {len:#x} bytes for the rig's stack")));
    }
    Ok(at)
}

/// The XAPI pad calls the input poll makes, answered from `pad`: one pad on
/// port 0 (the fixture's open handles stay as they are), no device
/// changes, rumble ignored.
fn install_pad(rt: &Runtime, pad: &Arc<Mutex<PadState>>) {
    let pad = Arc::clone(pad);
    rt.edit_dispatch(|d| {
        d.register_override(XINPUT_GET_STATE, "sim rig: XInputGetState", move |cpu, ctx, _| {
            let report = {
                let s = pad.lock().unwrap_or_else(|e| e.into_inner());
                s.pad.report(s.packet)
            };
            let mut m = ctx.memory();
            let out = m.u32(cpu.esp + 8)?;
            m.write(out, report)?;
            cpu.eax = 0;
            m.ret(cpu, 8)
        });
        d.register_override(XINPUT_SET_STATE, "sim rig: XInputSetState", |cpu, ctx, _| {
            cpu.eax = 0;
            ctx.memory().ret(cpu, 8)
        });
        d.register_override(XGET_DEVICE_CHANGES, "sim rig: XGetDeviceChanges", |cpu, ctx, _| {
            let mut m = ctx.memory();
            let (inserted, removed) = (m.u32(cpu.esp + 8)?, m.u32(cpu.esp + 12)?);
            m.set_u32(inserted, 0)?;
            m.set_u32(removed, 0)?;
            cpu.eax = 0;
            m.ret(cpu, 12)
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pad_report_is_xinput_state() {
        let r = Pad { buttons: 0x10, analog: [255, 0, 0, 0, 0, 0, 0, 128], left: [-1.0, 1.0], right: [0.0, 0.5] }.report(7);
        assert_eq!(&r[0..4], &7u32.to_le_bytes());
        assert_eq!(&r[4..6], &0x10u16.to_le_bytes());
        assert_eq!(r[6], 255);
        assert_eq!(r[13], 128);
        assert_eq!(i16::from_le_bytes([r[14], r[15]]), -32767);
        assert_eq!(i16::from_le_bytes([r[16], r[17]]), 32767);
        assert_eq!(i16::from_le_bytes([r[20], r[21]]), 16383);
    }

    #[test]
    fn a_free_range_skips_the_mappings_in_its_way() {
        let mut g = Guest::new();
        g.map_zeroed(0x0100_0000, 0x2000, Permissions::RW).unwrap();
        g.map_zeroed(0x0100_3000, 0x1000, Permissions::RW).unwrap();
        assert_eq!(free_range(&g, 0x1000).unwrap(), 0x0100_2000);
        assert_eq!(free_range(&g, 0x2000).unwrap(), 0x0100_4000);
    }

    fn record(feature: &str, ordinal: u32, addr: u32, len: u32) -> snapshot::features::AllocRecord {
        snapshot::features::AllocRecord {
            feature: feature.into(),
            presentation_only: false,
            ordinal,
            addr,
            len,
            perms: Permissions::RW.bits(),
        }
    }

    fn alloc(feature: &'static str, addr: u32, len: u32) -> hooks::Alloc {
        hooks::Alloc { feature, addr, len, perms: Permissions::RW, presentation_only: false }
    }

    #[test]
    fn recorded_allocations_become_pins() {
        let pins = pins_of(&Some(vec![record("a", 1, 0xa0cb_b000, 0x5000)]), Path::new("f.h2snap")).unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!((pins[0].feature.as_str(), pins[0].ordinal, pins[0].addr, pins[0].len), ("a", 1, 0xa0cb_b000, 0x5000));
        assert_eq!(pins[0].perms, Permissions::RW);
        let none = pins_of(&None, Path::new("f.h2snap")).unwrap_err().to_string();
        assert!(none.contains("records no allocation table") && none.contains("save it again"), "{none}");
        let bad = record("a", 0, 0xa0cb_b000, 8);
        let bad = snapshot::features::AllocRecord { perms: 0xff, ..bad };
        assert!(pins_of(&Some(vec![bad]), Path::new("f.h2snap")).unwrap_err().to_string().contains("feature a"));
    }

    #[test]
    fn a_layout_that_differs_names_the_feature() {
        let pins = pins_of(&Some(vec![record("skulls-mp-screen", 0, 0xa0cb_b000, 0x5000), record("b", 0, 0xa0cc_0000, 8)]), Path::new("f")).unwrap();
        let same = [alloc("skulls-mp-screen", 0xa0cb_b000, 0x5000), alloc("b", 0xa0cc_0000, 8)];
        assert_eq!(layout_problems(&pins, &same), None);
        let missing = layout_problems(&pins, &same[..1]).unwrap();
        assert!(missing.contains("feature b lacks an allocation (0x8 bytes at 0xa0cc0000)"), "{missing}");
        let extra = [same[0], same[1], alloc("b", 0xa0cc_1000, 8)];
        assert!(layout_problems(&pins, &extra).unwrap().contains("feature b has an allocation (0x8 bytes"));
    }
}

/// The saved game's allocation table as pins for this build's plan, or a
/// refusal for a snapshot that recorded none.
fn pins_of(allocs: &Option<Vec<snapshot::features::AllocRecord>>, path: &Path) -> Result<Vec<hooks::arena::Pin>, RigError> {
    let Some(allocs) = allocs else {
        return Err(RigError::PlanMismatch(format!(
            "{}: the fixture records no allocation table: it was saved by an older build; save it again",
            path.display()
        )));
    };
    allocs
        .iter()
        .map(|a| {
            let perms = Permissions::from_bits(a.perms)
                .ok_or_else(|| RigError::PlanMismatch(format!("feature {}: allocation #{} has protection bits {:#x}", a.feature, a.ordinal, a.perms)))?;
            Ok(hooks::arena::Pin {
                feature: a.feature.clone(),
                presentation_only: a.presentation_only,
                ordinal: a.ordinal,
                addr: a.addr,
                len: a.len,
                perms,
            })
        })
        .collect()
}

/// What differs between the saved game's allocations and the plan built
/// over them, each difference naming its feature (`hooks::arena::pin_differences`);
/// `None` when the plan has exactly the game's allocations.
fn layout_problems(pins: &[hooks::arena::Pin], ours: &[hooks::Alloc]) -> Option<String> {
    let diff = hooks::arena::pin_differences(pins, ours);
    (!diff.is_empty()).then(|| diff.join("; "))
}

/// The on features this plan and the fixture's game differ by, from the
/// build key's `; features a,b,...` list.
fn feature_diff(plan: &hooks::Plan, key: &str) -> String {
    let theirs: std::collections::BTreeSet<&str> = key
        .split_once("; features ")
        .map(|(_, rest)| rest.split(';').next().unwrap_or(""))
        .unwrap_or("")
        .split(',')
        .filter(|s| !s.is_empty())
        .collect();
    let ours: std::collections::BTreeSet<&str> = plan.features.iter().filter(|f| f.off.is_none()).map(|f| f.id).collect();
    let only_ours: Vec<_> = ours.difference(&theirs).collect();
    let only_theirs: Vec<_> = theirs.difference(&ours).collect();
    format!("features only in this plan {only_ours:?}, only in the fixture's {only_theirs:?}")
}
