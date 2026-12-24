//! Run an invented scenario on the Rust VM and through the owner's lifted
//! map initializer and scheduler. The test supplies the same clock and AI
//! query value to both engines. All guest evaluators and their callees run.
use guest_layout::datum::{DatumArray, layout};
use guest_layout::{GuestMemory, points};
use engine::{hs_pool, hs_syntax};
use hs::{Catalog, Scenario};
use hs::fixture::Tables;
use hs::vm::mock::{Policy, RecordingEngine};
use hs::vm::{Cell, HsType, Native, ThreadState, Vm, VmImage};
use ir::interp::{Cpu, FlatMemory};
use lifted::Original;
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;
use std::collections::BTreeMap;

mod builtins;
mod dispose;

// Owned fixture addresses in the test interpreter's flat RAM.
const ARENA: u32 = 0x0090_0000;
const SCENARIO: u32 = ARENA + 0x1000;
/// Up to 320 thread records.
const THREADS: u32 = ARENA + 0x3000;
/// The global cells.
const GLOBALS: u32 = ARENA + 0x64000;
/// The syntax node pool's header and bitmap.
const NODES: u32 = ARENA + 0x94000;
const LISTS: u32 = ARENA + 0x98000;
const LIST_NODES: u32 = ARENA + 0x99000;
const TIME: u32 = ARENA + 0x9a000;
const GAME: u32 = ARENA + 0x9b000;
const AI: u32 = ARENA + 0x9d000;
const STACK: u32 = ARENA + 0x9ff00;
/// The empty world both sides share: the pools a lifted evaluator reaches
/// an object or an AI handle through, each valid with nothing in it
/// ([`World`]).
const WORLD: u32 = ARENA + 0xa0000;
// Reserve the full squad and squad-group capacities used by ai_pools.
// Map scripts can index their rows directly even when no datum is live.
const SQUAD_POOL: u32 = WORLD + 0x10000;
const SQUAD_GROUP_POOL: u32 = WORLD + 0x1d000;
/// The scenario's tables, as long as they are.
const TABLES: u32 = WORLD + 0x1f000;

// Guest research points: map-loaded guard, object-list cleanup at tick end,
// AI query and its source byte, cast-table initializer, indirect dispatch.
const SCENARIO_INDEX: u32 = 0x0046_86c0;
const OBJECT_LISTS: u32 = 0x004f_55d8;
const AI_QUERY: u32 = 0x002a_4d40;
const AI_GLOBALS: u32 = 0x004f_55d0;
const CASTS_INITIALIZE: u32 = 0x0020_a1a0;
const STRING_FIXUP: u32 = 0x002a_09c0;
const DISPATCH_BUILTIN: u32 = 0x0020_995b;
const DISPATCH_SCRIPT: u32 = 0x0020_996b;

/// The empty world's pools: the guest pointer that names each, where it
/// sits in the world region, how many records it holds and their size. An
/// evaluator that looks an object or an AI handle up finds a valid array
/// with no datum in it, as in a map nobody has placed anything on.
const POOLS: [(u32, u32, i32, i32); 5] = [
    // Objects (`0x004e0300`).
    (0x004e_0300, WORLD, 64, 12),
    // AI actors, squads, squad groups and the links from an actor to its
    // objects.
    (0x004f_55f0, WORLD + 0x1000, 8, 0x888),
    (0x0051_e9d8, SQUAD_POOL, 335, 0x98),
    (0x0051_e9dc, SQUAD_GROUP_POOL, 100, 0x38),
    (0x0050_44c8, WORLD + 0x8000, 8, 0x34),
];
/// The object-name table (`0x004de2d0`): every name unplaced.
const NAMES: (u32, u32) = (0x004d_e2d0, WORLD + 0xa000);

fn tables(catalog: &Catalog) -> Tables {
    let builtin = |native| {
        catalog
            .functions()
            .iter()
            .position(|f| Native::at(f.evaluate()) == Some(native))
            .unwrap() as u16
    };
    let ai_query = catalog
        .functions()
        .iter()
        .position(|f| f.evaluate() == AI_QUERY)
        .unwrap() as u16;
    let boolean = HsType::BOOLEAN.0;
    let void = HsType::VOID.0;
    let mut t = Tables::new();
    let yes = t.value(boolean, 1);
    let initial = t.call(builtin(Native::Not), "not", boolean, &[yes]);
    t.global_definition("sample", boolean, initial);
    let initial = t.global(0, "sample", boolean);
    t.global_definition("captured", boolean, initial);

    // Slot 0 sleeps inside begin, then wakes slot 1 in the same update.
    let duration = t.value(HsType::SHORT.0, 2);
    let sleep = t.call(builtin(Native::Sleep), "sleep", void, &[duration]);
    let target = t.literal(HsType::SCRIPT.0, "capture", 1);
    let wake = t.call(builtin(Native::Wake), "wake", void, &[target]);
    let root = t.call(builtin(Native::Begin), "begin", void, &[sleep, wake]);
    t.script("driver", 0, void, root);

    let dst = t.global(1, "captured", boolean);
    let src = t.global(0, "sample", boolean);
    let capture = t.call(builtin(Native::Set), "set", void, &[dst, src]);
    t.script("capture", 1, void, capture);

    // The continuous thread calls a static script containing a real
    // engine-facing query nested inside a fixed-signature boolean builtin.
    let dst = t.global(0, "sample", boolean);
    let value = t.script_call(3, "sense", boolean, &[]);
    let sample = t.call(builtin(Native::Set), "set", void, &[dst, value]);
    t.script("sampling", 2, void, sample);
    let read = t.call(ai_query, "read_ai", boolean, &[]);
    let sense = t.call(builtin(Native::Not), "not", boolean, &[read]);
    t.script("sense", 3, boolean, sense);
    t
}

#[derive(Default)]
struct Trace {
    builtins: BTreeMap<u16, u64>,
    dispatches: u64,
    thread_executions: u64,
    engine_calls: Vec<(i32, u16)>,
}

struct Oracle {
    code: Original,
    ram: FlatMemory,
    trace: Trace,
    /// Interpreter steps one guest call may take.
    budget: u64,
    /// Where a lifted builtin faulted on this empty world, once.
    faulted: Option<u32>,
    /// The named panic of a retail builtin with no Rust body
    /// (`engine::hs_runtime`, "hs builtin gap"), on the production side: the
    /// lifted side has the evaluator, the Rust side stops there.
    gap: Option<String>,
    /// A fault is a pool the empty world lacks, not a harness error (the
    /// disc test).
    faults_allowed: bool,
    /// The x87 control word each guest call starts on.
    x87_control: u16,
}

impl Oracle {
    fn new(image: &Image, scenario: &Scenario) -> Self {
        let tables = scenario.table_bytes();
        let total: usize = tables.iter().map(|t| t.2.len().next_multiple_of(4)).sum();
        let mut arena = guest_layout::FlatMemory::new(ARENA, (TABLES - ARENA) as usize + total + 0x1000);
        arena.write(ARENA, b"hs fixture\0").unwrap();
        let external = hs_pool::EXTERNALS as i32;
        let (threads, cells) = hs_pool::capacities(scenario.globals().len() as u32).expect("the globals fit");
        for (addr, count, width) in [
            (THREADS, threads as i32, 0x418),
            (GLOBALS, cells as i32, 8),
            (LISTS, 64, 12),
            (LIST_NODES, 64, 16),
        ] {
            let pool = DatumArray::at(addr);
            pool.initialize_contiguous(&mut arena, ARENA, count, width, 0, 0)
                .unwrap();
            pool.make_valid(&mut arena).unwrap();
        }
        for _ in 0..external {
            DatumArray::at(GLOBALS)
                .new_datum(&mut arena)
                .unwrap()
                .unwrap();
        }
        // The header, its five table descriptors pointing at the tables
        // laid out from TABLES on.
        let mut header = vec![0u8; 0x240];
        let mut cursor = TABLES;
        for (field, stride, bytes) in &tables {
            let count = bytes.len() / stride;
            let address = if count == 0 { 0 } else { cursor };
            header[*field..*field + 4].copy_from_slice(&(count as u32).to_le_bytes());
            header[*field + 4..*field + 8].copy_from_slice(&address.to_le_bytes());
            arena.write(cursor, bytes).unwrap();
            cursor += bytes.len().next_multiple_of(4) as u32;
        }
        arena.write(SCENARIO, &header).unwrap();
        let nodes = DatumArray::at(NODES);
        let count = arena.u32(SCENARIO + 0x238).unwrap() as i32;
        let data = arena.u32(SCENARIO + 0x23c).unwrap();
        nodes
            .initialize(
                &mut arena,
                ARENA,
                count,
                hs::Node::SIZE as i32,
                0,
                0,
                NODES + layout::HEADER_SIZE,
            )
            .unwrap();
        nodes.attach(&mut arena, count, data).unwrap();
        for (_, at, count, width) in POOLS {
            let pool = DatumArray::at(at);
            pool.initialize_contiguous(&mut arena, ARENA, count, width, 0, 0).unwrap();
            pool.make_valid(&mut arena).unwrap();
            // The group walk at 0x204db0 follows +4 down to NONE. A
            // zero-filled empty row would send it back to group zero.
            let links: &[u32] = match at {
                SQUAD_POOL => &[0x68, 0x74], // first actor, next squad
                SQUAD_GROUP_POOL => &[4, 8, 0xc, 0x10], // child, squad, sibling, parent
                _ => continue,
            };
            for i in 0..count {
                let row = pool.element_addr(&arena, i).unwrap();
                for &offset in links {
                    arena.set_u32(row + offset, u32::MAX).unwrap();
                }
            }
        }
        arena.write(NAMES.1, &[0xff; 0x280 * 4]).unwrap();
        // No first actor in the whole chain.
        arena.set_u32(AI + 0x14, u32::MAX).unwrap();
        arena.set_u16(TIME + 2, 30).unwrap();
        arena.set_u8(GAME + 0x1120, 1).unwrap();

        let mut ram = image.ram.clone();
        assert!(ram.load(ARENA, &arena.bytes));
        for (addr, value) in [
            (SCENARIO_INDEX, 0),
            (points::SCENARIO.base, SCENARIO),
            (points::GAME_TIME.base, TIME),
            (points::GAME_GLOBALS.base, GAME),
            (hs_pool::THREADS, THREADS),
            (hs_pool::GLOBALS, GLOBALS),
            (hs_syntax::NODES, NODES),
            (OBJECT_LISTS, LISTS),
            (engine::hs_object_lists::NODES, LIST_NODES),
            (AI_GLOBALS, AI),
            (NAMES.0, NAMES.1),
        ]
        .into_iter()
        .chain(POOLS.map(|(pointer, at, ..)| (pointer, at)))
        {
            assert!(ram.load(addr, &value.to_le_bytes()));
        }
        Self {
            code: image.original(),
            ram,
            trace: Trace::default(),
            budget: 100_000,
            faulted: None,
            gap: None,
            faults_allowed: false,
            x87_control: Cpu::default().x87.control,
        }
    }

    fn call(&mut self, entry: u32) {
        self.call_with(entry, &[]);
    }

    /// `entry` with stdcall `args` (the callee pops them).
    fn call_with(&mut self, entry: u32, args: &[u32]) {
        self.call_with_registers(entry, args, 0, 0);
    }

    /// Some evaluator leaves take their inputs in eax and ecx.
    fn call_with_registers(&mut self, entry: u32, args: &[u32], eax: u32, ecx: u32) {
        let mut cpu = Cpu {
            eip: entry,
            ..Cpu::default()
        };
        cpu.x87.control = self.x87_control;
        cpu.gpr[0] = eax;
        cpu.gpr[1] = ecx;
        cpu.gpr[4] = STACK;
        assert!(self.ram.load(STACK, &HARNESS_EXIT.to_le_bytes()));
        for (i, a) in args.iter().enumerate() {
            assert!(self.ram.load(STACK + 4 + 4 * i as u32, &a.to_le_bytes()));
        }
        // A long call can revisit a loop with different counters. Only
        // diagnose a cycle if the entire guest state repeats.
        let mut checkpoint: Option<(Cpu, Vec<u8>)> = None;
        for step in 0..self.budget {
            if step >= 1 << 20 {
                if let Some((saved, bytes)) = &checkpoint {
                    assert!(saved.eip != cpu.eip || saved != &cpu || *bytes != self.ram.bytes,
                        "guest entry {entry:#x} repeats at {:#x}, registers {:x?}", cpu.eip, cpu.gpr);
                }
                if step.is_power_of_two() {
                    eprintln!("guest entry {entry:#x}, step {step}, pc {:#x}, registers {:x?}", cpu.eip, cpu.gpr);
                    checkpoint = Some((cpu.clone(), self.ram.bytes.clone()));
                }
            }
            match cpu.eip {
                HARNESS_EXIT => {
                    assert_eq!(cpu.gpr[4], STACK + 4 + 4 * args.len() as u32);
                    return;
                }
                pc if pc == points::HS_THREAD_EXECUTE.base => self.trace.thread_executions += 1,
                DISPATCH_BUILTIN => {
                    self.trace.dispatches += 1;
                    let sp = cpu.gpr[4];
                    if self.ram.read_u32(sp + 8).unwrap() as u8 != 0 {
                        let index = self.ram.read_u32(sp).unwrap() as u16;
                        *self.trace.builtins.entry(index).or_default() += 1;
                    }
                }
                DISPATCH_SCRIPT => self.trace.dispatches += 1,
                AI_QUERY => {
                    let tick = self.ram.read_u32(TIME + 8).unwrap() as i32;
                    let index = self.ram.read_u32(cpu.gpr[4] + 4).unwrap() as u16;
                    self.trace.engine_calls.push((tick, index));
                }
                _ => {}
            }
            if let Err(e) = lifted::code::step_original(&mut self.code, &mut cpu, &mut self.ram) {
                assert!(self.faults_allowed, "guest entry {entry:#x} faulted at {:#x}: {e:?}", cpu.eip);
                self.faulted = Some(cpu.eip);
                return;
            }
        }
        panic!(
            "guest entry {entry:#x} exceeded step budget at {:#x}",
            cpu.eip
        );
    }

    fn compare(&self, vm: &Vm<'_>, engine: &RecordingEngine) {
        let calls: Vec<_> = engine.log.iter().map(|c| (c.tick, c.index)).collect();
        self.compare_calls(vm, engine.time, &calls);
    }

    fn compare_calls(&self, vm: &Vm<'_>, time: i32, calls: &[(i32, u16)]) {
        let word = |a| self.ram.read_u32(a).unwrap();
        let threads = word(THREADS + layout::DATA);
        assert_eq!(
            word(THREADS + layout::ACTIVE_COUNT) as usize,
            vm.threads().count()
        );
        for (slot, thread) in vm.threads() {
            let record = threads + slot as u32 * 0x418;
            let header = word(record);
            assert_eq!(header as u16, thread.salt(), "slot {slot} salt");
            assert_eq!((header >> 16) as u8, 0, "slot {slot} script category");
            assert_eq!(Some(word(record + 4) as u16), thread.script());
            let wake = word(record + 8) as i32;
            let state = match wake {
                -1 => ThreadState::Finished,
                -2 => ThreadState::Dormant,
                w if w >= 0 => ThreadState::Waiting(w),
                w => ThreadState::Suspended(w),
            };
            assert_eq!(state, thread.state(), "slot {slot} at tick {time}");
            let root = record + 0x18;
            let mut frame = word(record + 0x10);
            let mut depth = 0;
            while frame != root {
                assert!(frame > root && frame < record + 0x418);
                let parent = word(frame);
                assert!(parent < frame);
                frame = parent;
                depth += 1;
            }
            assert_eq!(depth, thread.depth(), "slot {slot} live frames");
        }
        let cells = word(GLOBALS + layout::DATA) + hs_pool::EXTERNALS * 8;
        for index in 0..vm.scenario().globals().len() {
            let mut bits = word(cells + index as u32 * 8 + 4);
            if vm.scenario().globals()[index].value_type() == HsType::STRING.0 {
                // The guest holds the address of the text, the VM its offset.
                let strings = word(SCENARIO + 0x1b4);
                bits = bits.wrapping_sub(strings);
            }
            assert_eq!(
                Some(Cell(bits)),
                vm.global(index),
                "global {index} `{}` (type {}) at tick {time}",
                vm.scenario().globals()[index].name().unwrap_or("?"),
                vm.scenario().globals()[index].value_type(),
            );
        }
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        assert_eq!(self.trace.builtins, vm.stats().builtins);
        assert_eq!(self.trace.dispatches, vm.stats().dispatches);
        assert_eq!(self.trace.thread_executions, vm.stats().thread_executions);
        assert_eq!(self.trace.engine_calls, calls);
    }
}

#[test]
fn lifted_map_init_and_ticks_match_the_vm_on_invented_scripts() {
    let Some(image) = Image::get() else { return };
    let catalog = Catalog::from_xbe(image.xbe).unwrap();
    let vm_image = VmImage::from_xbe(image.xbe, &catalog).unwrap();
    let tables = tables(&catalog);
    let scenario = tables.scenario();
    scenario.validate(&catalog).unwrap();
    let mut vm = Vm::new(&scenario, &catalog, &vm_image);
    let mut engine = RecordingEngine::new(Policy::Neutral);
    engine.keep = 16;
    let mut guest = Oracle::new(image, &scenario);

    guest.call(CASTS_INITIALIZE);
    guest.call(points::HS_NEW_MAP.base);
    vm.initialize(&mut engine).unwrap();
    guest.compare(&vm, &engine);
    for tick in 0_i32..5 {
        engine.time = tick;
        // At the wake tick, slot 1 observes the previous tick's value of
        // sample because it executes before the continuous thread.
        let enabled = tick % 2 == 0;
        engine.policy = if enabled {
            Policy::Truthy
        } else {
            Policy::Neutral
        };
        assert!(guest.ram.load(TIME + 8, &tick.to_le_bytes()));
        assert!(guest.ram.load(AI, &[enabled as u8]));
        guest.call(points::SCRIPT_UPDATE.base);
        vm.update(&mut engine);
        guest.compare(&vm, &engine);
        assert_eq!(vm.global(0), Some(Cell::from_bool(!enabled)));
        assert_eq!(vm.global(1), Some(Cell::from_bool(tick >= 2)));
    }
    assert_eq!(engine.log.len(), 5);
}

/// The game's adapter shape: every engine-facing call parks the pass.
struct Parks<'e>(&'e mut RecordingEngine);
impl hs::vm::Engine for Parks<'_> {
    fn game_time(&self) -> i32 {
        self.0.time
    }
    fn random_seed(&mut self) -> &mut u32 {
        hs::vm::Engine::random_seed(self.0)
    }
    fn call(&mut self, _: hs::vm::EngineCall<'_>) -> Result<Cell, hs::vm::EngineError> {
        Err(hs::vm::EngineError::Pending)
    }
    fn object_type(&mut self, o: u32) -> Option<u8> {
        self.0.object_type(o)
    }
    fn object_from_name(&mut self, n: i16) -> u32 {
        self.0.object_from_name(n)
    }
    fn object_list_new(&mut self, o: &[u32]) -> u32 {
        self.0.object_list_new(o)
    }
    fn object_list_from_ai(&mut self, a: u32) -> u32 {
        self.0.object_list_from_ai(a)
    }
}

/// Finish a parked pass: mirror the threads into `adapter`'s pool, lay
/// out each pending call there and run its lifted evaluator.
fn drive(vm: &mut Vm<'_>, e: &mut RecordingEngine, adapter: &mut Oracle, mut pass: hs::vm::Pass) {
    use engine::hs_guest;
    while pass == hs::vm::Pass::Pending {
        let call = vm.pending().unwrap().clone();
        let mut mem = Shim::new(&mut adapter.ram);
        hs_guest::mirror(&mut mem, vm).unwrap();
        let guest = hs_guest::provision(&mut mem, &call, 0, 0, &[]).unwrap();
        adapter.call_with(guest.target, &guest.args);
        let answer = hs_guest::answer(&Shim::new(&mut adapter.ram), &call).unwrap();
        pass = vm.resume(&mut Parks(e), answer).unwrap();
    }
    hs_guest::mirror(&mut Shim::new(&mut adapter.ram), vm).unwrap();
}

#[test]
fn the_vm_with_lifted_evaluators_behind_the_adapter_matches_the_lifted_scheduler() {
    let Some(image) = Image::get() else { return };
    let catalog = Catalog::from_xbe(image.xbe).unwrap();
    let vm_image = VmImage::from_xbe(image.xbe, &catalog).unwrap();
    let tables = tables(&catalog);
    let scenario = tables.scenario();
    scenario.validate(&catalog).unwrap();
    let mut vm = Vm::new(&scenario, &catalog, &vm_image);
    let mut engine = RecordingEngine::new(Policy::Neutral);
    let mut guest = Oracle::new(image, &scenario);
    // The adapter's guest: the same map, but no lifted scheduler runs on it.
    let mut adapter = Oracle::new(image, &scenario);

    guest.call(CASTS_INITIALIZE);
    adapter.call(CASTS_INITIALIZE);
    guest.call(points::HS_NEW_MAP.base);
    let pass = vm.initialize(&mut Parks(&mut engine)).unwrap();
    drive(&mut vm, &mut engine, &mut adapter, pass);
    guest.compare_calls(&vm, 0, &adapter.trace.engine_calls);
    same_records(&guest, &adapter, &vm);
    for tick in 0_i32..12 {
        engine.time = tick;
        let enabled = tick % 3 != 1;
        for o in [&mut guest, &mut adapter] {
            assert!(o.ram.load(TIME + 8, &tick.to_le_bytes()));
            assert!(o.ram.load(AI, &[enabled as u8]));
        }
        guest.call(points::SCRIPT_UPDATE.base);
        let pass = vm.update(&mut Parks(&mut engine));
        drive(&mut vm, &mut engine, &mut adapter, pass);
        guest.compare_calls(&vm, tick, &adapter.trace.engine_calls);
        same_records(&guest, &adapter, &vm);
        assert_eq!(vm.global(0), Some(Cell::from_bool(!enabled)), "the evaluator's value at tick {tick}");
    }
    assert_eq!(adapter.trace.engine_calls.len(), 12, "one lifted AI query per tick");
}

/// The adapter's mirrored records hold the lifted scheduler's header words.
fn same_records(guest: &Oracle, adapter: &Oracle, vm: &Vm<'_>) {
    let word = |o: &Oracle, a| o.ram.read_u32(a).unwrap();
    let (a, b) = (word(guest, THREADS + layout::DATA), word(adapter, THREADS + layout::DATA));
    for (slot, _) in vm.threads() {
        for field in [0, 4, 8, 0xc] {
            let at = slot as u32 * 0x418 + field;
            assert_eq!(word(adapter, b + at), word(guest, a + at), "slot {slot} word +{field:#x}");
        }
    }
}

/// The interpreter's RAM as guest memory, for the adapter's writes.
struct Shim<'m>(std::cell::RefCell<&'m mut FlatMemory>);
impl<'m> Shim<'m> {
    fn new(ram: &'m mut FlatMemory) -> Self {
        Self(std::cell::RefCell::new(ram))
    }
}
impl GuestMemory for Shim<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::MemFault> {
        ir::interp::Memory::read(&mut **self.0.borrow_mut(), addr, buf)
            .map_err(|_| guest_layout::MemFault { addr, len: buf.len() as u32, write: false })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::MemFault> {
        ir::interp::Memory::write(&mut **self.0.borrow_mut(), addr, data)
            .map_err(|_| guest_layout::MemFault { addr, len: data.len() as u32, write: true })
    }
}

/// The interpreter's RAM as the entry's memory, owned for one entry.
struct Ram(FlatMemory);
impl GuestMemory for Ram {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::MemFault> {
        let fault = || guest_layout::MemFault { addr, len: buf.len() as u32, write: false };
        let from = addr.checked_sub(self.0.base).ok_or_else(fault)? as usize;
        let bytes = self.0.bytes.get(from..from + buf.len()).ok_or_else(fault)?;
        buf.copy_from_slice(bytes);
        Ok(())
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::MemFault> {
        ir::interp::Memory::write(&mut self.0, addr, data)
            .map_err(|_| guest_layout::MemFault { addr, len: data.len() as u32, write: true })
    }
}

/// Run the production entry `f` on `o`: its memory is `o`'s RAM and each
/// guest call it makes runs on the lifted original there.
fn run_entry(o: &mut Oracle, f: impl Fn(guest_layout::entry::Cx) -> guest_layout::entry::EntryFuture) {
    use guest_layout::entry::{Cx, Regs, Step, poll, resume};
    let mem = std::sync::Arc::new(std::sync::Mutex::new(Ram(std::mem::replace(&mut o.ram, FlatMemory::new(0, 0)))));
    let regs = Regs { esp: STACK, ..Regs::default() };
    let cx = Cx::new(std::sync::Arc::clone(&mem), regs);
    let mut fut = f(cx.clone());
    loop {
        let step = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| poll(&mut fut, &cx)));
        let step = match step {
            Ok(step) => step,
            Err(payload) => {
                let message = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|m| (*m).to_owned()));
                match message {
                    Some(message) if message.starts_with("hs builtin gap") => {
                        o.gap = Some(message);
                        break;
                    }
                    _ => std::panic::resume_unwind(payload),
                }
            }
        };
        match step {
            Step::Done(r) => {
                // A ported body that faults ends the entry with the access
                // that failed; the lifted side records the instruction. Both
                // set `faulted`, and the caller compares the two.
                if let Err(e) = r {
                    assert!(o.faults_allowed, "the entry faulted: {e:?}");
                    o.faulted = Some(match e {
                        guest_layout::entry::EntryError::Fault(f) => f.addr,
                        _ => 0,
                    });
                }
                break;
            }
            Step::Call(call) => {
                let mut g = mem.lock().unwrap();
                std::mem::swap(&mut g.0, &mut o.ram);
                o.call_with(call.target, &call.args);
                std::mem::swap(&mut g.0, &mut o.ram);
                drop(g);
                if o.faulted.is_some() {
                    break;
                }
                resume(&cx, Regs::default());
            }
        }
    }
    drop(fut);
    drop(cx);
    // A named panic unwinds through the memory lock, which poisons it.
    o.ram = std::sync::Arc::try_unwrap(mem)
        .ok()
        .expect("the entry kept no memory")
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .0;
}

/// Every map on the disc: the lifted map initialiser and scheduler against
/// the production entries (`engine::hs_runtime::initialize`,
/// `engine::hs_update::run`) on a second copy of the guest, for map
/// initialisation and `H2_HS_TICKS` updates (default 60); `H2_HS_MAP` is a comma-separated list of path parts. Each lifted
/// evaluator runs on the same guest memory on both sides, which holds an
/// empty world ([`POOLS`]): valid object and AI pools with nothing placed.
///
/// `H2_HS_REPORT` names a file that gets one line per map.
///
/// ```sh
/// H2_DISC=disc/halo2.iso H2_XBE=disc/default.xbe cargo xtask test -p sim-bridge --disc --no-ledger
/// ```
#[test]
#[ignore = "needs H2_DISC pointing at your own disc image, and H2_XBE"]
fn the_production_entries_match_the_lifted_scheduler_on_every_disc_map() {
    use std::{fs::File, io::BufReader};
    let Some(image) = Image::get() else { return };
    let path = std::env::var_os("H2_DISC").expect("set H2_DISC to your disc image");
    let ticks: i32 = std::env::var("H2_HS_TICKS").ok().map_or(60, |t| t.parse().expect("a tick count"));
    let only = std::env::var("H2_HS_MAP").ok();
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&path).unwrap())).unwrap();
    let mut catalog = Catalog::from_xbe(image.xbe).unwrap();
    let mut scenarios = Vec::new();
    for e in iso
        .entries()
        .unwrap()
        .iter()
        .filter(|e| !e.is_dir && e.path.ends_with(".map"))
        .filter(|e| only.as_ref().is_none_or(|m| m.split(',').any(|m| e.path.contains(m))))
    {
        let base = iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
        let mut map = map::Map::from_region(BufReader::new(File::open(&path).unwrap()), base, e.size.into()).unwrap();
        let s = Scenario::read(&mut map).unwrap();
        catalog.observe(&s).unwrap();
        scenarios.push((e.path.clone(), s));
    }
    let vm_image = VmImage::from_xbe(image.xbe, &catalog).unwrap();
    // The runtime reads its own tables from the guest; the same image.
    assert!(!scenarios.is_empty(), "no maps on the disc");
    let (mut matched, mut stopped_early, mut gaps) = (0, 0, 0);
    let mut report = Vec::new();
    for (path, scenario) in &scenarios {
        eprintln!("checking {path}");
        let _ = &vm_image;
        let mut guest = Oracle::new(image, scenario);
        let mut adapter = Oracle::new(image, scenario);
        guest.budget = 2_000_000_000;
        adapter.budget = guest.budget;
        guest.faults_allowed = true;
        adapter.faults_allowed = true;
        guest.call(CASTS_INITIALIZE);
        adapter.call(CASTS_INITIALIZE);
        // The load fixup (`0x20a750` calls it): string nodes get addresses.
        guest.call(STRING_FIXUP);
        adapter.call(STRING_FIXUP);
        guest.call(points::HS_NEW_MAP.base);
        run_entry(&mut adapter, |cx| {
            Box::pin(async move {
                engine::hs_runtime::initialize(&cx, 0x100).await?;
                Ok(guest_layout::entry::Ret::new(0, 0))
            })
        });
        let check = |guest: &Oracle, adapter: &Oracle, time: i32| {
            engine::hs_runtime::inspect(|vm| {
                guest.compare_calls(vm, time, &adapter.trace.engine_calls);
                same_records(guest, adapter, vm);
            })
            .unwrap_or_else(|| panic!("{path}: the runtime holds no scripts at tick {time}"));
        };
        let mut gap = adapter.gap.take();
        assert_eq!(guest.faulted.is_some(), adapter.faulted.is_some(), "{path}: map initialisation");
        let mut stopped = guest.faulted.map(|at| (0, at));
        if stopped.is_none() && gap.is_none() {
            check(&guest, &adapter, -1);
        }
        for tick in 0..ticks {
            if gap.is_some() || stopped.is_some() {
                break;
            }
            let enabled = tick % 3 != 1;
            for o in [&mut guest, &mut adapter] {
                assert!(o.ram.load(TIME + 8, &tick.to_le_bytes()));
                assert!(o.ram.load(AI, &[enabled as u8]));
            }
            guest.call(points::SCRIPT_UPDATE.base);
            run_entry(&mut adapter, |cx| {
                Box::pin(async move {
                    engine::hs_update::run(&cx, 0x100).await?;
                    Ok(guest_layout::entry::Ret::new(0, 0))
                })
            });
            gap = adapter.gap.take();
            if gap.is_some() {
                println!("{path}: tick {tick}: {}", gap.as_deref().unwrap_or_default());
                break;
            }
            assert_eq!(guest.faulted.is_some(), adapter.faulted.is_some(), "{path}: tick {tick}");
            if let Some(at) = guest.faulted {
                stopped = Some((tick, at));
                break;
            }
            check(&guest, &adapter, tick);
        }
        if gap.is_none() {
            assert!(engine::hs_runtime::take_faults().is_empty(), "{path}: a script faulted");
        }
        if gap.is_some() {
            gaps += 1;
        } else if stopped.is_some() {
            stopped_early += 1;
        } else {
            matched += 1;
        }
        let (globals, scripts) = (scenario.globals().len(), scenario.scripts().len());
        let line = match stopped {
            _ if gap.is_some() => format!(
                "{path}: {globals} globals, {scripts} scripts, stopped before the comparison at a builtin gap: {}",
                gap.as_deref().unwrap_or_default()
            ),
            None => format!("{path}: {globals} globals, {scripts} scripts, initialisation and {ticks} ticks match"),
            Some((tick, at)) => format!(
                "{path}: {globals} globals, {scripts} scripts, initialisation and {tick} ticks match; both stopped in a lifted evaluator that reaches past the empty world, at {at:#x}"
            ),
        };
        println!("{line}");
        report.push(line);
        if let Some(file) = std::env::var_os("H2_HS_REPORT") {
            std::fs::write(file, report.join("\n") + "\n").unwrap();
        }
    }
    println!("{matched} maps match through {ticks} ticks, {stopped_early} stopped early, {gaps} builtin gaps");
}
