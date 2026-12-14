//! Entry I's collector callbacks. The walk yields a terminal at its actual
//! interpreter depth. That depth selects the guest stack scratch passed to
//! the filter, collection and child. [`CollectorCast::next`] describes each
//! call; [`CollectorCast::run`] answers every one in Rust
//! ([`super::callbacks`]), by the address its vtable slot resolves to.
use super::{Program, X87_FREE, callbacks, prepare, vec4};
use crate::bsp::Read;
use crate::glue::Memory;
use sim_collision::layout::{self, mopp_ray as l};
use sim_collision::mopp::ray::{Constants, Event, Precision, Raised, RayWalk};
use crate::preflight::CollisionMemory;
use sim_collision::live_faces;
use sim_collision::{Bail, CollisionWorld, GuestRead, LiveEvent, data_bail};
use sim_havok::structure::POLYGON_RADIUS;
use guest_layout::entry::GuestCall;
use runtime::CpuAbi;
use sim_collision::mopp::{Source, Tree};
use sim_core::det;
use std::sync::Arc;

const VM_LEN: usize = 0x68;
const VM_INPUT: u32 = 0x20;
const VM_FILTER: u32 = 0x44;
const VM_HIT: u32 = 0x50;
const VM_OUTPUT: u32 = 0x58;
const VM_PARENT: u32 = 0x60;

pub(super) struct Setup {
    vm: u32,
    code: u32,
    bytes: [u8; VM_LEN],
    revision: u64,
    tree: Arc<Tree>,
    constants: Constants,
}

impl Setup {
    pub(super) fn read(
        m: &impl GuestRead,
        vm: u32,
        code: u32,
        input: u32,
        parent: u32,
        collection: u32,
        collector: u32,
        inverse_scale: u32,
        revision: u64,
        tree: Arc<Tree>,
        constants: Constants,
    ) -> Result<Self, Bail> {
        let fraction = m.u32(collector.wrapping_add(l::COLLECTOR_FRACTION))?;
        let mut bytes = [0; VM_LEN];
        m.read(vm, &mut bytes)?;
        m.read(input, &mut bytes[0x20..0x48])?;
        bytes[VM_HIT as usize] = 0;
        for (off, value) in [
            (l::CODE, code),
            (l::INVERSE_SCALE, inverse_scale),
            (l::FRACTION, fraction),
            (VM_OUTPUT, 0),
            (l::COLLECTOR, collector),
            (VM_PARENT, parent),
            (l::COLLECTION, collection),
        ] {
            bytes[off as usize..off as usize + 4].copy_from_slice(&value.to_le_bytes());
        }
        Ok(Self {
            vm,
            code,
            bytes,
            revision,
            tree,
            constants,
        })
    }

    fn check_code(&mut self, g: &mut impl CollisionMemory) -> Result<(), Bail> {
        // The revision is the write watch's: it moves for any write to a
        // page under the code, and the code shares its page with data the
        // callbacks write every ray. Retail reads the code in place, so
        // only a change to the bytes the walk decoded matters: compare
        // them when the revision moved.
        let now = g.mopp_revision(self.code)?;
        if now != self.revision {
            let (_, source) = Source::read(&Read(&*g, (0, 0)), self.code)?;
            if source != *self.tree.source() {
                return Err(data_bail(
                    "collector walk inputs",
                    format_args!("mopp code {:#010x} bytes changed (revision {} became {now})", self.code, self.revision),
                ));
            }
            self.revision = now;
        }
        Ok(())
    }

    // The walk owns the bytecode, original ray, reciprocal and floating
    // constants. A callback is free to modify any of them. A trial whose
    // inputs changed cannot use the pre-callback walk for the remainder.
    fn check_walk_inputs(&mut self, g: &mut impl CollisionMemory) -> Result<(), Bail> {
        self.check_code(g)?;
        let m = Read(&*g, (0, 0));
        let mut code_and_inverse = [0; 8];
        let mut endpoints = [0; 0x20];
        m.read(self.vm.wrapping_add(l::CODE), &mut code_and_inverse)?;
        m.read(self.vm.wrapping_add(VM_INPUT), &mut endpoints)?;
        let changed = if code_and_inverse[..] != self.bytes[0x10..0x18] {
            Some("vm code or inverse scale")
        } else if endpoints[..] != self.bytes[0x20..0x40] {
            Some("vm ray endpoints")
        } else if m.u32(layout::ONE)? != self.constants.one {
            Some("constant one")
        } else if m.u32(layout::ZERO)? != self.constants.zero {
            Some("constant zero")
        } else if vec4(&m, l::UNIT)? != self.constants.unit {
            Some("unit vector")
        } else {
            None
        };
        if let Some(what) = changed {
            return Err(data_bail(
                "collector walk inputs",
                format_args!("{what} changed under a callback (vm {:#010x})", self.vm),
            ));
        }
        Ok(())
    }

    fn write(&self, g: &mut impl CollisionMemory) -> Result<(), Bail> {
        let ranges = [0x10..0x18, 0x20..0x48, 0x50..0x51, 0x54..0x68];
        for r in &ranges {
            if !g.writable(self.vm.wrapping_add(r.start as u32), r.len() as u32) {
                return Err(Bail::Fault);
            }
        }
        for r in ranges {
            g.write_bytes(self.vm.wrapping_add(r.start as u32), &self.bytes[r], 1)
                .map_err(|_| Bail::Fault)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Terminal {
    key: u32,
    /// The float interpreter's ESP below its locals and saved registers.
    sp: u32,
}

enum Resume {
    Walk,
    Filter(Terminal),
    Child(Terminal),
    /// The child's cast is running, for the terminal key.
    Ray(u32),
}

/// Entry I in Rust. [`CollectorCast::run`] makes every callback itself. A
/// test can instead drive each call [`CollectorCast::next`] returns exactly
/// once and supply the returned CPU on resumption. A decline after a
/// callback has run cannot hand the query back to the lifted entry: the
/// installer names it (`collision: mopp_ray: <cause>`).
pub struct CollectorCast<'w> {
    world: &'w CollisionWorld,
    vm: u32,
    entry_sp: u32,
    root_sp: u32,
    setup: Setup,
    precision: Precision,
    walk: RayWalk<Program>,
    resume: Resume,
    /// The walk has returned `None`; it is never asked again.
    walked: bool,
    /// The live hull faces over the ray, gathered once when the walk ends
    /// on a level collection and still to be yielded.
    live: Option<std::vec::IntoIter<u32>>,
}

impl<'w> CollectorCast<'w> {
    pub fn begin(
        cpu: &CpuAbi,
        g: &mut impl CollisionMemory,
        world: &'w CollisionWorld,
    ) -> Result<Self, Bail> {
        let (setup, walk) = prepare(cpu, g, world)?;
        // Aligned setup locals, root interpreter arguments, and its own
        // aligned locals and saved registers. Nested calls cost 0x1c0 each.
        let aligned = cpu.esp.checked_sub(4).ok_or(Bail::Fault)? & !15;
        let root_sp = aligned.checked_sub(0x210).ok_or(Bail::Fault)?;
        setup.write(g)?;
        Ok(Self {
            world,
            vm: cpu.ecx,
            entry_sp: cpu.esp,
            root_sp,
            setup,
            precision: Precision::from_control(cpu.x87.control)?,
            walk,
            resume: Resume::Walk,
            walked: false,
            live: None,
        })
    }

    /// The MXCSR and x87 exception flags the walk has left so far: the
    /// caller puts them in the CPU before each callback and at the return.
    pub fn raised(&self) -> Raised {
        self.walk.raised()
    }

    fn vm_word(&self, m: &impl Memory, off: u32) -> Result<u32, Bail> {
        m.u32(self.vm.wrapping_add(off)).map_err(|_| Bail::Fault)
    }

    fn method(
        &self,
        m: &impl Memory,
        this: u32,
        slot: u32,
        t: Terminal,
    ) -> Result<GuestCall, Bail> {
        let table = m.u32(this).map_err(|_| Bail::Fault)?;
        let target = m.u32(table.wrapping_add(slot)).map_err(|_| Bail::Fault)?;
        Ok(GuestCall::new(target)
            .ecx(this)
            .edx(table)
            .edi(t.key)
            .reserve(self.entry_sp - t.sp))
    }

    fn child(&mut self, g: &impl Memory, t: Terminal) -> Result<GuestCall, Bail> {
        let collection = self.vm_word(g, l::COLLECTION)?;
        let call = self.method(g, collection, l::COLLECTION_CHILD, t)?;
        self.resume = Resume::Child(t);
        Ok(call.eax(collection).args([t.key, t.sp + 0xa0]))
    }

    /// The walk to its end, each callback run in Rust
    /// ([`callbacks::call`]). `cpu` is the CPU at I's entry; it leaves with
    /// the MXCSR the callbacks' SSE raised and the last callee's EAX. A
    /// callback with no port is a named gap ([`callbacks`]).
    pub fn run(&mut self, g: &mut impl CollisionMemory, cpu: &mut CpuAbi) -> Result<(), Bail> {
        while let Some(call) = self.next(g, cpu)? {
            // Each callback runs under the flags the walk has raised.
            self.raise_into(cpu);
            cpu.eax = callbacks::call(g, self.world, cpu, &call)?;
        }
        self.raise_into(cpu);
        Ok(())
    }

    /// The walk's float flags, as the callback or the caller sees them.
    fn raise_into(&self, cpu: &mut CpuAbi) {
        let raised = self.raised();
        cpu.mxcsr = raised.mxcsr;
        cpu.x87.status |= raised.x87;
    }

    /// The first call ignores EAX. Thereafter EAX is the register returned
    /// by the guest callee. All mutable callback inputs are re-read from
    /// guest memory at the boundary where the interpreter reads them.
    pub fn next(
        &mut self,
        g: &mut impl CollisionMemory,
        cpu: &CpuAbi,
    ) -> Result<Option<GuestCall>, Bail> {
        let eax = cpu.eax;
        match std::mem::replace(&mut self.resume, Resume::Walk) {
            Resume::Filter(t) => {
                if g.u8(eax).map_err(|_| Bail::Fault)? != 0 {
                    return self.child(g, t).map(Some);
                }
            }
            Resume::Child(t) => {
                // A callback that changes the VM to the sibling output-record
                // path cannot continue as a collector trial.
                let output = self.vm_word(g, VM_OUTPUT)?;
                if output != 0 {
                    return Err(data_bail(
                        "collector child",
                        format_args!("vm {:#010x} output record {output:#010x} is set", self.vm),
                    ));
                }
                let call = self.method(g, eax, 0x24, t)?;
                let parent = self.vm_word(g, VM_PARENT)?;
                let info = g.u32(parent.wrapping_add(8)).map_err(|_| Bail::Fault)?;
                let collector = self.vm_word(g, l::COLLECTOR)?;
                let body = t.sp + 0x60;
                for (k, word) in [eax, t.key, info, parent].into_iter().enumerate() {
                    g.set_u32(body + k as u32 * 4, word)
                        .map_err(|_| Bail::Fault)?;
                }
                self.resume = Resume::Ray(t.key);
                return Ok(Some(call.eax(eax).esi(self.vm).args([
                    self.vm.wrapping_add(VM_INPUT),
                    body,
                    collector,
                ])));
            }
            Resume::Ray(key) => {
                let collector = self.vm_word(g, l::COLLECTOR)?;
                let f = g
                    .u32(collector.wrapping_add(l::COLLECTOR_FRACTION))
                    .map_err(|_| Bail::Fault)?;
                // A live face's cast that took the fraction in is a hit on it.
                let before = self.vm_word(g, l::FRACTION)?;
                if key >> 29 == live_faces::KEY_TYPE && f32::from_bits(f) < f32::from_bits(before) {
                    self.world.count_live(LiveEvent::Hit);
                }
                g.set_u32(self.vm.wrapping_add(l::FRACTION), f)
                    .map_err(|_| Bail::Fault)?;
            }
            Resume::Walk => {}
        }
        if !det::guest_env(cpu.mxcsr)
            || !det::x87_env(cpu.x87.control, cpu.x87.status, cpu.x87.tag, X87_FREE)
            || Precision::from_control(cpu.x87.control)? != self.precision
        {
            return Err(Bail::Env);
        }
        self.setup.check_walk_inputs(g)?;
        // The callbacks ran under the flags the walk had raised; the walk
        // goes on from what they left.
        self.walk.absorb(cpu.mxcsr, cpu.x87.status);
        if !self.walked {
            let fraction = self.vm_word(g, l::FRACTION)?;
            while let Some(step) = self.walk.next(fraction)? {
                let Event::Key(key) = step else { continue };
                // The walk has popped this terminal's frame; the levels left
                // are precisely its ancestors.
                let sp = self
                    .root_sp
                    .checked_sub(self.walk.depth() as u32 * 0x1c0)
                    .ok_or(Bail::Depth)?;
                return self.dispatch(g, Terminal { key, sp }).map(Some);
            }
            self.walked = true;
        }
        // The tree is spent. A level collection goes on to the live hull
        // faces, each as a key at the root's depth.
        match self.live_key(g)? {
            Some(key) => {
                let terminal = Terminal { key, sp: self.root_sp };
                self.dispatch(g, terminal).map(Some)
            }
            None => Ok(None),
        }
    }

    /// A terminal's first call: the filter if the VM has one, else the
    /// collection's child.
    fn dispatch(&mut self, g: &mut impl CollisionMemory, terminal: Terminal) -> Result<GuestCall, Bail> {
        let filter = self.vm_word(g, VM_FILTER)?;
        if filter == 0 {
            return self.child(g, terminal);
        }
        let (sp, key) = (terminal.sp, terminal.key);
        let collection = self.vm_word(g, l::COLLECTION)?;
        let call = self.method(g, filter, 0, terminal)?;
        self.resume = Resume::Filter(terminal);
        Ok(call.eax(sp + 0x3b).esi(collection).args([
            sp + 0x3b,
            self.vm.wrapping_add(VM_INPUT),
            collection,
            key,
        ]))
    }

    /// The next live face key over the ray, from the set gathered at the
    /// first ask. With no live bodies, or a collection that is not the
    /// level, there are none and nothing is read. Each step of the path is
    /// counted for `collision.stats` ([`LiveEvent`]).
    fn live_key(&mut self, g: &impl Memory) -> Result<Option<u32>, Bail> {
        if self.live.is_none() {
            let keys = match self.gather_live(g) {
                Ok(keys) => keys,
                Err(bail) => {
                    self.world.count_live(LiveEvent::Bail);
                    return Err(bail);
                }
            };
            self.live = Some(keys.into_iter());
        }
        let key = self.live.as_mut().and_then(Iterator::next);
        if key.is_some() {
            self.world.count_live(LiveEvent::Offered);
        }
        Ok(key)
    }

    /// The live face keys overlapping the ray's box.
    fn gather_live(&self, g: &impl Memory) -> Result<Vec<u32>, Bail> {
        let mut keys = Vec::new();
        if !live_faces::bodies() {
            return Ok(keys);
        }
        self.world.count_live(LiveEvent::Cast);
        if !self.collection_is_level(g) {
            self.world.count_live(LiveEvent::NotLevel);
            return Ok(keys);
        }
        let at = |off: u32| -> Result<[f32; 3], Bail> {
            let mut p = [0.0; 3];
            for (k, v) in p.iter_mut().enumerate() {
                let word = g
                    .u32(self.vm.wrapping_add(off + 4 * k as u32))
                    .map_err(|_| Bail::Fault)?;
                *v = f32::from_bits(word);
            }
            Ok(p)
        };
        let (from, to) = (at(VM_INPUT)?, at(VM_INPUT + l::INPUT_TO)?);
        // The polygon radius word, as the polygon builder reads it.
        let radius = f32::from_bits(g.u32(POLYGON_RADIUS).map_err(|_| Bail::Fault)?);
        let min = std::array::from_fn(|k| from[k].min(to[k]) - radius);
        let max = std::array::from_fn(|k| from[k].max(to[k]) + radius);
        live_faces::overlapping(min, max, &mut keys);
        Ok(keys)
    }

    /// Whether the VM's collection has the level's child method.
    fn collection_is_level(&self, g: &impl Memory) -> bool {
        let child = || {
            let collection = self.vm_word(g, l::COLLECTION).ok()?;
            let table = g.u32(collection).ok()?;
            g.u32(table.wrapping_add(l::COLLECTION_CHILD)).ok()
        };
        child() == Some(callbacks::target::LEVEL_CHILD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_collision::CollisionWorld;
    use sim_collision::mopp::{HEADER_BYTES, SIZE};
    use runtime::{Guest, guest::Permissions};
    use sim_core::Epoch;

    // The code's page also holds data a callback writes on every ray: the
    // watch's revision moves, the bytes the walk decoded do not.
    #[test]
    fn a_write_beside_the_code_moves_the_revision_without_declining_the_walk() {
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        let code = 0x10000;
        let mut g = Guest::new();
        g.map(code, 0x1000, 0, Permissions::RW).unwrap();
        g.set_u32(code + SIZE, HEADER_BYTES + 4).unwrap();
        let revision = g.mopp_revision(code).unwrap();
        let tree = world.mopp(&Read(&g, (0, 0)), code, revision).unwrap();
        let mut setup = Setup {
            vm: 0,
            code,
            bytes: [0; VM_LEN],
            revision,
            tree,
            constants: Constants {
                zero: 0,
                one: 0,
                unit: [0; 4],
                root_scale: 0,
            },
        };
        g.set_u8(code + 0x800, 1).unwrap();
        setup.check_code(&mut g).unwrap();
        assert_ne!(setup.revision, revision);
        // The next callback writes again: still the same bytes.
        g.set_u8(code + 0x801, 1).unwrap();
        setup.check_code(&mut g).unwrap();
        // A write into the bytecode is what the walk cannot follow.
        g.set_u8(code + HEADER_BYTES, 0x31).unwrap();
        assert!(setup.check_code(&mut g).is_err());
    }

    mod live {
        use super::*;
        use crate::mopp::live_child::tests::FACES;
        use callbacks::{data, target};
        use sim_collision::hulls::{self, Hull};
        use sim_havok::structure::POLYGON_VTABLE;

        const ARENA: u32 = 0x0001_0000;
        const GLOBALS: u32 = 0x0040_0000;
        const COLLECTION: u32 = ARENA + 0x600;
        const COLLECTION_VT: u32 = ARENA + 0x700;
        const INPUT: u32 = ARENA + 0x2000;
        const BODY: u32 = ARENA + 0x2100;
        const MOTION: u32 = ARENA + 0x2200;
        const COLLECTOR: u32 = ARENA + 0x2400;
        const COLLECTOR_VT: u32 = ARENA + 0x2480;
        const RESULT: u32 = ARENA + 0x2500;
        const VM: u32 = ARENA + 0x5000;
        const CODE: u32 = ARENA + 0x6000;
        const STACK: u32 = ARENA + 0xf000;

        fn f(v: f32) -> u32 {
            v.to_bits()
        }

        /// A level collection over a tree that yields no key, a downward
        /// ray, the phantom collector, and a structure material row.
        fn scene() -> Guest {
            let mut g = Guest::new();
            g.map(ARENA, 0x1_0000, 0, Permissions::RW).unwrap();
            g.map(GLOBALS, 0x12_0000, 0x1_0000, Permissions::RW).unwrap();
            for (at, v) in [
                (data::ONE, f(1.0)),
                (data::NEG_ONE, f(-1.0)),
                (data::MIN_LENGTH, 0x38d1_b717),
                (sim_havok::structure::POLYGON_RADIUS, 0x3c23_d70a),
                (POLYGON_VTABLE + 0x20, target::POLYGON_CAST),
                (POLYGON_VTABLE + 0x24, target::CONVEX_RAY),
                (l::ROOT_SCALE, f(1.0)),
                (COLLECTION, COLLECTION_VT),
                (COLLECTION_VT + l::COLLECTION_CHILD, target::LEVEL_CHILD),
            ] {
                g.set_u32(at, v).unwrap();
            }
            for k in 0..4 {
                g.set_u32(l::UNIT + 4 * k, f(1.0)).unwrap();
            }
            let rows = [0x10002, 0x10000, 0x2, 0x20000, 0x20001, 0x10000, 0x1, 0x2, 0x20001, 0x10002];
            for (k, w) in rows.into_iter().enumerate() {
                g.set_u32(data::PROJECTION + 4 * k as u32, w).unwrap();
            }
            let (structure, table, scenario) = (ARENA + 0x7000, ARENA + 0x7100, ARENA + 0x7200);
            g.set_u32(layout::ACTIVE_STRUCTURE, structure).unwrap();
            g.set_u32(structure + layout::STRUCTURE_MATERIAL_COUNT, 1).unwrap();
            g.set_u32(structure + layout::STRUCTURE_MATERIALS, table).unwrap();
            g.set_u32(layout::SCENARIO, scenario).unwrap();
            g.set_u32(scenario + layout::GLOBAL_MATERIAL_COUNT, 100).unwrap();
            g.set_u16(table + layout::STRUCTURE_MATERIAL_ID, 7).unwrap();
            // The code: origin zero, scale one, one byte (`00`: no node).
            g.set_u32(CODE + 0xc, f(1.0)).unwrap();
            g.set_u32(CODE + SIZE, HEADER_BYTES + 1).unwrap();
            // The ray from above the box to below it.
            let (from, to) = ([0.0, 0.0, 3.0], [0.0, 0.0, -3.0]);
            for k in 0..3 {
                g.set_u32(INPUT + 4 * k, f(from[k as usize])).unwrap();
                g.set_u32(INPUT + 0x10 + 4 * k, f(to[k as usize])).unwrap();
                g.set_u32(RESULT + 0x0c + 4 * k, f(to[k as usize] - from[k as usize])).unwrap();
            }
            g.set_u32(BODY + 4, 0x55).unwrap();
            g.set_u32(BODY + 8, MOTION).unwrap();
            for c in 0..3 {
                g.set_u32(MOTION + 0x20 + 0x10 * c + 4 * c, f(1.0)).unwrap();
            }
            g.set_u32(COLLECTOR, COLLECTOR_VT).unwrap();
            g.set_u32(COLLECTOR_VT, target::PHANTOM_COLLECTOR).unwrap();
            g.set_u32(COLLECTOR + 4, f(1.0)).unwrap();
            g.set_u32(COLLECTOR + 8, RESULT).unwrap();
            g.set_u32(COLLECTOR + 0x0c, u32::MAX).unwrap();
            g.set_u32(RESULT + 0x18, f(1.0)).unwrap();
            for (k, w) in [COLLECTION, CODE, INPUT, BODY, COLLECTOR].into_iter().enumerate() {
                g.set_u32(STACK + 4 + 4 * k as u32, w).unwrap();
            }
            g
        }

        fn cpu() -> CpuAbi {
            let mut c = CpuAbi { mxcsr: 0x1f80, esp: STACK, ecx: VM, eax: CODE, ..CpuAbi::default() };
            c.x87.control = 0x027f;
            c.x87.tag = 0xffff;
            c
        }

        fn publish_box() {
            let planes = vec![
                [1., 0., 0., 1.],
                [-1., 0., 0., 1.],
                [0., 1., 0., 1.],
                [0., -1., 0., 1.],
                [0., 0., 1., 1.],
                [0., 0., -1., 1.],
            ];
            hulls::publish(vec![Hull { planes }]);
        }

        /// Points the scene's ray from `from` to `to`.
        fn aim(g: &mut Guest, from: [f32; 3], to: [f32; 3]) {
            for k in 0..3 {
                g.set_u32(INPUT + 4 * k, f(from[k as usize])).unwrap();
                g.set_u32(INPUT + 0x10 + 4 * k, f(to[k as usize])).unwrap();
                g.set_u32(RESULT + 0x0c + 4 * k, f(to[k as usize] - from[k as usize])).unwrap();
            }
        }

        fn box_hull(min: [f32; 3], max: [f32; 3]) -> Hull {
            Hull {
                planes: vec![
                    [1., 0., 0., max[0]],
                    [-1., 0., 0., -min[0]],
                    [0., 1., 0., max[1]],
                    [0., -1., 0., -min[1]],
                    [0., 0., 1., max[2]],
                    [0., 0., -1., -min[2]],
                ],
            }
        }

        /// The hit fraction of a ray straight down through `top` at `(x, y)`,
        /// from 0.5 above to 0.5 below.
        fn drop_on(world: &CollisionWorld, x: f32, y: f32, top: f32) -> Option<f32> {
            let mut g = scene();
            aim(&mut g, [x, y, top + 0.5], [x, y, top - 0.5]);
            let mut c = cpu();
            begin(&mut g, &c, world).run(&mut g, &mut c).unwrap();
            (g.u8(COLLECTOR + 0x10).unwrap() == 1)
                .then(|| f32::from_bits(g.u32(RESULT + 0x18).unwrap()))
        }

        /// The lab's acceptance set: a deck, a wall on it and a larger,
        /// higher deck, published together. A wheel's ray finds the top of
        /// each deck wherever it stands on it.
        #[test]
        fn a_ray_down_finds_the_top_of_each_deck_of_a_set_wherever_it_stands() {
            static EPOCH: Epoch = Epoch::new();
            let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
            let world = CollisionWorld::new(&EPOCH);
            live_faces::register_bodies();
            hulls::publish(vec![
                box_hull([66., -124., 5.0], [78., -112., 5.5]),
                box_hull([75.5, -124., 5.5], [76., -112., 8.0]),
                box_hull([80., -150., 12.0], [110., -120., 12.5]),
            ]);
            let mut missed = Vec::new();
            let small = [(70.0, -115.98), (71.97, -119.03), (69.0, -121.0), (67.0, -113.0), (74.0, -123.0)];
            for (x, y) in small {
                if drop_on(&world, x, y, 5.5).is_none_or(|t| (t - 0.5).abs() > 0.02) {
                    missed.push((x, y, drop_on(&world, x, y, 5.5)));
                }
            }
            for i in 0..5 {
                for j in 0..5 {
                    let (x, y) = (83.0 + 6.0 * i as f32, -147.0 + 6.0 * j as f32);
                    if drop_on(&world, x, y, 12.5).is_none_or(|t| (t - 0.5).abs() > 0.02) {
                        missed.push((x, y, drop_on(&world, x, y, 12.5)));
                    }
                }
            }
            hulls::publish(Vec::new());
            assert!(missed.is_empty(), "{missed:?}");
        }

        fn begin<'w>(g: &mut Guest, c: &CpuAbi, world: &'w CollisionWorld) -> CollectorCast<'w> {
            CollectorCast::begin(c, g, world).unwrap()
        }

        #[test]
        fn a_level_cast_whose_tree_yields_nothing_hits_the_live_hulls_top_face() {
            static EPOCH: Epoch = Epoch::new();
            let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
            let world = CollisionWorld::new(&EPOCH);
            live_faces::register_bodies();
            publish_box();
            let mut g = scene();
            let mut c = cpu();
            begin(&mut g, &c, &world).run(&mut g, &mut c).unwrap();
            hulls::publish(Vec::new());
            assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "the hit byte");
            let fraction = f32::from_bits(g.u32(RESULT + 0x18).unwrap());
            assert!((fraction - 1.0 / 3.0).abs() < 0.01, "{fraction}");
            let normal = [0x1c, 0x20, 0x24].map(|o| f32::from_bits(g.u32(RESULT + o).unwrap()));
            assert!(normal[0].abs() < 1e-3 && normal[1].abs() < 1e-3 && normal[2] > 0.99, "{normal:?}");
        }

        #[test]
        fn the_same_cast_with_nothing_published_makes_no_callback() {
            static EPOCH: Epoch = Epoch::new();
            let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
            let world = CollisionWorld::new(&EPOCH);
            live_faces::register_bodies();
            hulls::publish(Vec::new());
            let mut g = scene();
            let c = cpu();
            let mut cast = begin(&mut g, &c, &world);
            assert!(cast.next(&mut g, &c).unwrap().is_none());
            assert!(cast.next(&mut g, &c).unwrap().is_none());
            assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 0);
            assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(1.0));
        }

        #[test]
        fn a_cast_that_hits_a_live_face_is_counted_from_the_key_to_the_hit() {
            static EPOCH: Epoch = Epoch::new();
            let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
            let world = CollisionWorld::new(&EPOCH);
            live_faces::register_bodies();
            publish_box();
            let mut g = scene();
            let mut c = cpu();
            begin(&mut g, &c, &world).run(&mut g, &mut c).unwrap();
            hulls::publish(Vec::new());
            let live = world.stats().live;
            assert_eq!((live.casts, live.not_level, live.bails, live.stale), (1, 0, 0, 0));
            // Only the faces the ray crosses are offered, and each is answered.
            assert!(live.offered >= 1, "{live:?}");
            assert_eq!(live.children, live.offered, "{live:?}");
            assert!(live.hits >= 1, "{live:?}");
        }

        #[test]
        fn a_cast_over_another_collection_skips_the_live_faces_and_says_so() {
            static EPOCH: Epoch = Epoch::new();
            let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
            let world = CollisionWorld::new(&EPOCH);
            live_faces::register_bodies();
            publish_box();
            let mut g = scene();
            // Not the level's child method: the keys are never read.
            g.set_u32(COLLECTION_VT + l::COLLECTION_CHILD, target::BSP_CHILD).unwrap();
            let c = cpu();
            let mut cast = begin(&mut g, &c, &world);
            assert!(cast.next(&mut g, &c).unwrap().is_none());
            hulls::publish(Vec::new());
            let live = world.stats().live;
            assert_eq!((live.casts, live.not_level), (1, 1));
            assert_eq!((live.offered, live.children, live.hits, live.bails), (0, 0, 0, 0));
        }

        #[test]
        fn a_cast_with_no_live_bodies_asks_for_no_live_keys() {
            static EPOCH: Epoch = Epoch::new();
            let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
            let world = CollisionWorld::new(&EPOCH);
            live_faces::register_bodies();
            hulls::publish(Vec::new());
            let mut g = scene();
            let mut c = cpu();
            begin(&mut g, &c, &world).run(&mut g, &mut c).unwrap();
            assert_eq!(world.stats().live, sim_collision::LiveStats::default());
        }
    }
}
