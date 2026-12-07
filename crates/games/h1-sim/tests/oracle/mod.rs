//! The Halo 1 physics oracle (docs/games/h1/physics.md, "Oracle").
//!
//! Halo 1's own routines run on the recompiler's interpreter, inside an
//! ignored, disc-only test, to produce reference trajectories. Nothing here
//! ships and no trajectory is committed.

pub mod biped;
pub mod moves;
pub mod rig;
pub mod tags;
pub mod world;

use h1_map::H1Map;

use rig::{H1Image, Hook, Machine, Mem};
use world::Plane;

/// The cells the routines read (docs/games/h1/physics.md, "Evidence").
pub mod cell {
    pub const OBJECT_TABLE: u32 = 0x002f_c6ac;
    pub const TAG_INDEX: u32 = 0x0039_ce24;
    /// The game globals the vehicle update's rider damage reads (`0x39bc3`:
    /// `[[0x39be4c] + 0x18c] + 0x8c`, the terminal velocity).
    pub const GAME_GLOBALS: u32 = 0x0039_be4c;
    /// The active structure the vehicle update's floor and ceiling read
    /// (`[0x39be58] + 0x10`, `+ 0x14`).
    pub const STRUCTURE: u32 = 0x0039_be58;
}

/// Where the hand-built game state lives: free RAM above the image.
pub const TABLE: u32 = 0x0200_0000;
pub const ELEMS: u32 = 0x0200_1000;
pub const OBJECT: u32 = 0x0200_2000;
pub const OBJECT_LEN: u32 = 0x800;
/// The mass point states (`0x130` each).
pub const ARGS: u32 = 0x0200_4000;
/// The powered mass point inputs a type control routine fills before it
/// calls the physics entry (`0x60` each: the jeep and tank write `+0`,
/// `+0x1c` to `+0x28` per point, `0x391c0`, `0x392e0`).
pub const INPUTS: u32 = 0x0200_6000;

/// The type control routines of the jump table at `0x39cf8`, by type word
/// (docs/games/h1/notes/2026-12-06-h1-physics-census.md).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// 0, `0x392e0`.
    Tread,
    /// 1, `0x391c0`.
    Wheeled,
    /// 3, `0x38ac0`.
    Plane,
    /// 4, `0x37ff0`, with the heading argument.
    Hover(f32),
    /// 5, `0x37f80`.
    Flying,
    /// 6: no routine, the physics entry with no powered inputs.
    Turret,
}

impl Control {
    /// The control for type word `kind`; 2 (`0x38e90`) has no vehicle on
    /// the disc.
    pub fn of(kind: u16) -> Option<Control> {
        Some(match kind {
            0 => Control::Tread,
            1 => Control::Wheeled,
            3 => Control::Plane,
            4 => Control::Hover(0.0),
            5 => Control::Flying,
            6 => Control::Turret,
            _ => return None,
        })
    }

    pub fn entry(self) -> u32 {
        match self {
            Control::Tread => 0x0003_92e0,
            Control::Wheeled => 0x0003_91c0,
            Control::Plane => 0x0003_8ac0,
            Control::Hover(_) => 0x0003_7ff0,
            Control::Flying => 0x0003_7f80,
            Control::Turret => PHYSICS,
        }
    }
}
/// Blocks the globals cells point at, zeroed unless a case writes them:
/// the falling damage element (the rider and crash damage ids 0, named;
/// the terminal velocity 0) and the floor and ceiling (0, none).
pub const GLOBALS: u32 = 0x0200_9000;
pub const GLOBALS_INNER: u32 = 0x0200_9400;
pub const STRUCTURE_BLOCK: u32 = 0x0200_9800;

/// Halo 1's vehicle update (`ecx` the handle).
pub const UPDATE: u32 = 0x0003_9450;

/// The game's services the vehicle update and its tail call, which the
/// port hands the host as events (`sim_objects::steps::StepEvent`),
/// answered here as (entry, `eax`, the bytes their `ret` pops): the
/// animation `0x41b40` (`ret 4`), the blur permutation `0x8af00`
/// (`ret 0xc`), the damage `0x95680` (`ret 0x10`), the sound `0x2b660`
/// (`ret 0xc`), the material effect `0x1746f0` (`ret 0xc`), the effect
/// `0x112070` (`ret 0x24`) and the marker lookup `0x8d650` (`ret 8`,
/// answering no markers). The common tail itself (`0x37330`, `0x369f0`,
/// `0x37520`, `0x35630`, `0x36870`) and the thrusters (`0x36d20`) run.
pub const TAIL: [(u32, u32, u32); 7] = [
    (ANIMATE, 0, 4),
    (BLUR, 0, 0xc),
    (DAMAGE, 0, 0x10),
    (SOUND, 0, 0xc),
    (MATERIAL_EFFECT, 0, 0xc),
    (EFFECT, 0, 0x24),
    (MARKERS, 0, 8),
];
/// The services of [`TAIL`], by name.
pub const ANIMATE: u32 = 0x0004_1b40;
pub const BLUR: u32 = 0x0008_af00;
pub const DAMAGE: u32 = 0x0009_5680;
pub const SOUND: u32 = 0x0002_b660;
pub const MATERIAL_EFFECT: u32 = 0x0017_46f0;
pub const EFFECT: u32 = 0x0011_2070;
pub const MARKERS: u32 = 0x0008_d650;
/// Bytes of the globals' falling damage element the update and its tail
/// read at [`GLOBALS_INNER`] (through `+0x8c`).
pub const FALLING_LEN: usize = 0x90;

/// The effects the flying type controls call after their physics, which
/// the port leaves as named gaps, answered as [`TAIL`]'s: the hover
/// thrusters `0x36d20` (the hover and flying controls, `ret 4`) and the
/// plane's thrusters `0x37080` (`ret 4`).
pub const EFFECTS: [(u32, u32, u32); 2] = [(0x0003_6d20, 0, 4), (0x0003_7080, 0, 4)];

/// Unit words the routines follow (**E**): the driver `+0x2d4` and the
/// gunner `+0x2d8` (handles), and the actor `+0x1a4` (`0x3a580` asks
/// whether the driver, else the vehicle, has one; the staged fighter
/// `0x37c77` pitches a driver's facing that has none).
pub const DRIVER: u32 = 0x2d4;
pub const GUNNER: u32 = 0x2d8;
pub const ACTOR: u32 = 0x1a4;
/// The object's location (`+0x48`: the leaf, then the cluster `i16`).
pub const LOCATION: u32 = 0x48;

/// The object table slot the vehicle sits in.
pub const SLOT: u32 = 1;
/// Its handle: the slot's salt and index.
pub const HANDLE: u32 = 0xe3a0_0000 | SLOT;

/// Halo 1's physics entry: `handle`, then four optional pointers.
pub const PHYSICS: u32 = 0x0008_4d40;
/// The feature gather and the feature test, answered from the world.
pub const GATHER: u32 = 0x0017_1f10;
pub const TEST: u32 = 0x0008_6720;
/// The nearby-object gather: no other object exists.
pub const OBJECTS: u32 = 0x0008_d320;
/// The structure BSP leaf at a point (`ecx` the BSP, `edx` the point):
/// the first step of every cluster lookup.
pub const LEAF: u32 = 0x0017_a8b0;
/// Connect an object to the clusters its bounds touch (the tail of the
/// object placement routine, `0x8eb90`, which writes the pose).
pub const CLUSTERS: u32 = 0x0008_ddf0;
/// The object's cluster lookup and listing, the last step of the placement.
pub const LOCATE: u32 = 0x0008_e970;
/// The ray test against the structure: flags, origin, displacement, the
/// object to ignore, the result.
pub const RAY: u32 = 0x0017_21b0;

/// The state of the one object, as the routines read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub angular: [f32; 3],
}

/// Bytes of one mass point's state (`0x83970` clears and fills them).
pub const POINT_LEN: usize = 0x130;

/// One mass point's state after a tick, as the routines leave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Point(pub Vec<u8>);

impl Point {
    fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap())
    }
    /// The contact flags (bit 2: the ground probe's surface is not the
    /// structure's).
    pub fn flags(&self) -> u32 {
        self.word(0)
    }
    /// Where the point is in the world.
    pub fn position(&self) -> [f32; 3] {
        [4, 8, 12].map(|at| f32::from_bits(self.word(at)))
    }
    /// How far the ground probe found it inside the surface (`0x82380`).
    pub fn depth(&self) -> f32 {
        f32::from_bits(self.word(0x74))
    }
    /// The surface material the probe found, -1 for none.
    pub fn material(&self) -> i16 {
        i16::from_le_bytes([self.0[0x70], self.0[0x71]])
    }
}

/// The object and its mass points after one tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub pose: Pose,
    pub points: Vec<Point>,
}

impl Tick {
    /// Every float the tick holds, as bits: two runs are identical when
    /// these are.
    pub fn bits(&self) -> Vec<u32> {
        let p = &self.pose;
        let mut v: Vec<u32> = [p.position, p.velocity, p.forward, p.up, p.angular]
            .iter()
            .flatten()
            .map(|f| f.to_bits())
            .collect();
        for pt in &self.points {
            v.extend(pt.0.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())));
        }
        v
    }
}

/// What a routine did on one tick, in the order seen.
#[derive(Clone, Debug, Default)]
pub struct Calls {
    pub gathers: u32,
    pub tests: u32,
    pub objects: u32,
    pub leaves: u32,
    pub clusters: u32,
    pub rays: u32,
}

/// One object on a Halo 1 map's tags, ready to step.
pub struct Scene {
    pub machine: Machine,
    pub plane: Plane,
    /// The radius the last gather asked about (the test that follows is
    /// answered at it).
    radius: f32,
    pub calls: Calls,
    /// How many mass points the vehicle's `phys` tag holds (`+0x74`).
    pub points: usize,
    /// Routines answered before the world's (entry, `eax`, bytes popped).
    pub stubs: Vec<(u32, u32, u32)>,
}

const FIELDS: [(&str, u32); 5] = [
    ("position", 0x0c),
    ("velocity", 0x18),
    ("forward", 0x24),
    ("up", 0x30),
    ("angular", 0x3c),
];

impl Scene {
    /// A scene on `map`, with the vehicle tag `tag_name` as the object.
    pub fn new(image: &'static H1Image, map: &H1Map, tag_name: &str, pose: Pose, plane: Plane, control: u16) -> Self {
        let tag = map
            .find(tags::group(b"vehi"), tag_name)
            .unwrap_or_else(|| panic!("no vehi {tag_name}"));
        let mut mem = Mem::new(image);
        let region = tags::region(map);
        // The tag index, the tag array the cell points at.
        let tag_array = map.index().tag_array_address;
        mem.regions.push(region);
        mem.put_u32(cell::TAG_INDEX, tag_array);

        // The object table: a data array whose element block is at +0x34,
        // 12 bytes an element, the object's address at +8.
        mem.put_u32(cell::OBJECT_TABLE, TABLE);
        mem.put_u32(TABLE + 0x34, ELEMS);
        let e = ELEMS + 12 * SLOT;
        mem.put(e, &((HANDLE >> 16) as u16).to_le_bytes());
        // The element's type byte: a vehicle.
        mem.put(e + 3, &[1]);
        mem.put_u32(e + 8, OBJECT);

        mem.put_u32(OBJECT, tag.id.0);
        // The `phys` tag the vehicle names (`vehi +0x8c`) and its mass points.
        let phys = map
            .tag(h1_map::TagId(tags::u32_at(map, tag, 0x8c)))
            .unwrap_or_else(|e| panic!("the vehicle's phys tag: {e}"));
        let points = tags::u32_at(map, phys, 0x74) as usize;
        assert!(points * POINT_LEN <= 0x2000, "{points} mass points do not fit the state buffer");
        let mut s = Scene {
            machine: Machine::new(image, mem, control),
            plane,
            radius: 0.0,
            calls: Calls::default(),
            points,
            stubs: Vec::new(),
        };
        s.machine.mem.watch("object", OBJECT, OBJECT_LEN);
        s.set_pose(pose);
        // The links to other objects, clusters and the parent are all
        // empty (`0xb4` to `0xd0`, each a handle or index of -1).
        for off in (0xb4..=0xd0).step_by(4) {
            s.machine.mem.put_u32(OBJECT + off, u32::MAX);
        }
        // No driver, no gunner and no actor: a zero handle would name the
        // empty slot 0, whose object address is 0 (the staged fighter read
        // `[0 + 0x1a4]` at `0x37c77`). The location is no leaf and no
        // cluster, so the water depth `0x58020` answers no water, as the
        // analytic world does.
        for off in [DRIVER, GUNNER, ACTOR, LOCATION] {
            s.machine.mem.put_u32(OBJECT + off, u32::MAX);
        }
        s.machine.mem.put(OBJECT + LOCATION + 4, &u16::MAX.to_le_bytes());
        s
    }

    pub fn set_pose(&mut self, p: Pose) {
        for ((_, off), v) in FIELDS.iter().zip([p.position, p.velocity, p.forward, p.up, p.angular]) {
            for (i, c) in v.iter().enumerate() {
                self.machine.mem.put_f32(OBJECT + off + 4 * i as u32, *c);
            }
        }
    }

    pub fn pose(&mut self) -> Pose {
        let mut v = [[0.0f32; 3]; 5];
        for ((_, off), out) in FIELDS.iter().zip(v.iter_mut()) {
            for (i, c) in out.iter_mut().enumerate() {
                *c = self.machine.mem.f32(OBJECT + off + 4 * i as u32);
            }
        }
        Pose { position: v[0], velocity: v[1], forward: v[2], up: v[3], angular: v[4] }
    }

    /// One call of the physics entry (`0x84d40`) for the object, with no
    /// powered inputs (the turret's call, `0x39b92`).
    pub fn physics(&mut self) -> Result<(), String> {
        self.run(PHYSICS, &[HANDLE, 0, ARGS, 0, 0], &[])
    }

    /// One call of the type control routine `control` for the object: the
    /// routine the jump table at `0x39cf8` picks, called as the vehicle
    /// update (`0x39450`) calls it, with the powered inputs scratch at
    /// [`INPUTS`] and the mass point states at [`ARGS`]. It calls the
    /// physics entry itself.
    pub fn control(&mut self, control: Control) -> Result<(), String> {
        match control {
            // `0x399aa`, `0x399c5`: stack (handle, points), `edi` the inputs.
            Control::Tread | Control::Wheeled => self.run(control.entry(), &[HANDLE, ARGS], &[(7, INPUTS)]),
            // `0x39b20`: stack (handle, inputs, points).
            Control::Plane => self.run(control.entry(), &[HANDLE, INPUTS, ARGS], &[]),
            // `0x39b3f`: stack (handle, the heading the head of `0x39450`
            // works out with `fpatan`, inputs, points).
            Control::Hover(heading) => {
                self.run(control.entry(), &[HANDLE, heading.to_bits(), INPUTS, ARGS], &[])
            }
            // `0x39b63`: `esi` the handle, `ecx` the points, `edx` the inputs.
            Control::Flying => self.run(control.entry(), &[], &[(6, HANDLE), (1, ARGS), (2, INPUTS)]),
            Control::Turret => self.physics(),
        }
    }

    /// Writes the `f32` at `off` of the object: a control input the head of
    /// `0x39450` would have written from the driver's throttle.
    pub fn set_f32(&mut self, off: u32, v: f32) {
        self.machine.mem.put_f32(OBJECT + off, v);
    }

    /// Runs `entry` to its return, the collision and cluster routines
    /// answered from the plane; `eax` on return.
    pub fn call(&mut self, entry: u32, args: &[u32], regs: &[(usize, u32)]) -> Result<u32, String> {
        let plane = self.plane;
        let mut radius = self.radius;
        let mut calls = std::mem::take(&mut self.calls);
        let stubs = self.stubs.clone();
        let res = self.machine.call(entry, args, regs, &mut |pc, cpu, mem| match pc {
            _ if stubs.iter().any(|s| s.0 == pc) => {
                let &(_, eax, pop) = stubs.iter().find(|s| s.0 == pc).expect("found");
                Hook::Answer { eax, pop, st0: None }
            }
            GATHER => {
                calls.gathers += 1;
                let esp = cpu.gpr[4];
                let point = mem.u32(esp + 8);
                let p = [mem.f32(point), mem.f32(point + 4), mem.f32(point + 8)];
                radius = mem.f32(esp + 12);
                let hit = plane.depth(p, radius) > 0.0;
                Hook::Answer { eax: hit as u32, pop: 0x1c, st0: None }
            }
            TEST => {
                calls.tests += 1;
                let esp = cpu.gpr[4];
                let point = mem.u32(esp + 8);
                let out = mem.u32(esp + 12);
                let p = [mem.f32(point), mem.f32(point + 4), mem.f32(point + 8)];
                mem.put_f32(out, plane.depth(p, radius));
                for i in 0..3 {
                    mem.put_f32(out + 0x10 + 4 * i, plane.n[i as usize]);
                }
                mem.put_f32(out + 0x1c, plane.d);
                // A structure surface: no owner, no material.
                mem.put_u32(out + 0x20, u32::MAX);
                mem.put_u32(out + 0x24, 0);
                mem.put(out + 0x28, &[0, 0]);
                mem.put(out + 0x2a, &0xffffu16.to_le_bytes());
                Hook::Answer { eax: 1, pop: 0xc, st0: None }
            }
            OBJECTS => {
                calls.objects += 1;
                Hook::Answer { eax: 0, pop: 0x18, st0: None }
            }
            RAY => {
                calls.rays += 1;
                let esp = cpu.gpr[4];
                let origin = mem.u32(esp + 8);
                let delta = mem.u32(esp + 12);
                let out = mem.u32(esp + 20);
                let o = [mem.f32(origin), mem.f32(origin + 4), mem.f32(origin + 8)];
                let d = [mem.f32(delta), mem.f32(delta + 4), mem.f32(delta + 8)];
                let hit = plane.ray(o, d);
                // The result as the routine leaves a miss, then a hit over it.
                mem.put(out, &[0xff; 0x14]);
                mem.put_f32(out + 0x14, 1.0);
                if let Some(t) = hit {
                    mem.put(out, &2u16.to_le_bytes());
                    mem.put_f32(out + 0x14, t);
                    for i in 0..3 {
                        mem.put_f32(out + 0x18 + 4 * i as u32, o[i] + d[i] * t);
                        mem.put_f32(out + 0x24 + 4 * i as u32, plane.n[i]);
                    }
                    mem.put_f32(out + 0x30, plane.d);
                    // No material, no owner object: a structure surface.
                    mem.put(out + 0x34, &0xffffu16.to_le_bytes());
                    mem.put_u32(out + 0x44, u32::MAX);
                    mem.put_u32(out + 0x48, 0);
                    mem.put(out + 0x4c, &[0, 0]);
                    mem.put(out + 0x4e, &0xffffu16.to_le_bytes());
                }
                Hook::Answer { eax: hit.is_some() as u32, pop: 0x14, st0: None }
            }
            LOCATE => {
                // Finding the object's cluster and listing it there.
                calls.clusters += 1;
                Hook::Answer { eax: 0, pop: 8, st0: None }
            }
            CLUSTERS => {
                // Connecting the object to the clusters its bounds touch:
                // the analytic world has none.
                calls.clusters += 1;
                Hook::Answer { eax: 0, pop: 4, st0: None }
            }
            LEAF => {
                calls.leaves += 1;
                // The analytic world has no structure BSP: no leaf, so no
                // cluster, and the liquid depth routine (`0x58020`) runs its
                // own no-liquid answer.
                Hook::Answer { eax: u32::MAX, pop: 0, st0: None }
            }
            _ => Hook::Run,
        });
        self.radius = radius;
        self.calls = calls;
        res
    }

    /// One call of the vehicle update `0x39450` for the object, the game's
    /// services answered ([`TAIL`]) and the globals cells pointed at
    /// [`GLOBALS`] and [`STRUCTURE_BLOCK`].
    pub fn update(&mut self) -> Result<(), String> {
        self.machine.mem.put_u32(cell::GAME_GLOBALS, GLOBALS);
        self.machine.mem.put_u32(GLOBALS + 0x18c, GLOBALS_INNER);
        self.machine.mem.put_u32(cell::STRUCTURE, STRUCTURE_BLOCK);
        self.stubs = TAIL.to_vec();
        let r = self.run(UPDATE, &[], &[(1, HANDLE)]);
        self.stubs.clear();
        r
    }

    fn run(&mut self, entry: u32, args: &[u32], regs: &[(usize, u32)]) -> Result<(), String> {
        self.call(entry, args, regs).map(|_| ())
    }

    /// One tick: the physics entry, then the object and its mass points.
    pub fn tick(&mut self) -> Result<Tick, String> {
        self.physics()?;
        Ok(self.read_tick())
    }

    /// One tick of the type control routine, then the object and its mass
    /// points.
    pub fn tick_control(&mut self, control: Control) -> Result<Tick, String> {
        self.control(control)?;
        Ok(self.read_tick())
    }

    fn read_tick(&mut self) -> Tick {
        let pose = self.pose();
        let points = (0..self.points)
            .map(|i| {
                let mut b = vec![0; POINT_LEN];
                let at = ARGS + (i * POINT_LEN) as u32;
                self.machine.mem.read_into(at, &mut b);
                Point(b)
            })
            .collect();
        Tick { pose, points }
    }
}
