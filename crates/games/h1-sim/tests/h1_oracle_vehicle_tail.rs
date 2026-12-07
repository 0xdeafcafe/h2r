//! Oracle level 3 for the vehicle update's common tail, end and export
//! (docs/games/h1/physics.md, "Oracle"; slice 17): Halo 1's against the
//! port, tick by tick and bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_vehicle_tail)'`
//!
//! The interpreter runs the whole update `0x39450` with its common tail
//! (`0x37330`, `0x369f0`, `0x37520`, `0x35630`) and its at-rest coast
//! (`0x36870`), the game's services answered ([`oracle::TAIL`]), and a
//! falling damage element of the case's own at [`oracle::GLOBALS_INNER`]
//! (no rider damage, a crash damage named) that the port reads too
//! ([`oracle::tags::tail`]).
//!
//! | Case | Compares |
//! |---|---|
//! | warthog drives, warthog rests | `h1_sim::vehicle::step` against the update: the pose, the object flags `0x81b90` owns, the vehicle words `+0x424..+0x454` (the counters, travel, hover and thrust words and the suspension bytes), and each tick how often the update called each service against the events the port handed back (sounds, damage, material effects, animation, blur); after each tick the export `0x35a70` against `h1_sim::vehicle::export::export` (object `+0xd4..+0xe4`) |
//! | sphere | `0xb8840` with 16 divisions, the table `0xb5460` fills for the thrusters' directions, against `h1_sim::vehicle::thrusters::sphere`, vertex for vertex |

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_sim::physics;
use h1_sim::physics::integrate::object_flag;
use h1_sim::state::{Body, H1Object, VehicleState};
use h1_sim::vehicle::{self, Control, Input, Outcome, export, thrusters};
use oracle::rig::{self, Hook, say};
use oracle::world::Plane;
use oracle::{OBJECT, Pose, Scene, tags};
use sim_objects::steps::StepEvent;

const TICK_CONTROL: u16 = 0x027f;
/// Object words: the flags, the unit control bits, the facing, the
/// throttle, the driver's and gunner's power, the vehicle words through the
/// suspension bytes, the function inputs.
const FLAGS: u32 = 0x04;
const UNIT_CONTROL: u32 = 0x1b8;
const FACING: u32 = 0x1d4;
const THROTTLE: u32 = 0x228;
const POWER: u32 = 0x2e8;
const VEHICLE: u32 = 0x424;
const VEHICLE_LEN: usize = 0x30;
const INPUTS: u32 = 0xd4;
/// The vehicle type definition's export slot (`ecx` the handle).
const EXPORT: u32 = 0x0003_5a70;
/// The geodesic sphere (`eax` the divisions) and the allocator it calls:
/// `0x13585(flags, size)` (`ret 8`) and `0x13567(block)` (`ret 4`).
const SPHERE: u32 = 0x000b_8840;
const MALLOC: u32 = 0x0001_3585;
const FREE: u32 = 0x0001_3567;
/// Free RAM the allocator hands out, below the interpreter's stack.
const HEAP: u32 = 0x0300_0000;

/// The falling damage element's words the update reads (`matg` falling
/// damage block element 0): the rider damage, the crash damage, the
/// terminal velocity.
const RIDERS: usize = 0x38;
const CRASH: usize = 0x48;
const TERMINAL: usize = 0x8c;

const WARTHOG: &str = "vehicles\\warthog\\warthog";

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

fn pose_bits(p: &physics::Pose) -> Vec<u32> {
    [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten().map(|f| f.to_bits()).collect()
}

fn fail(tag: &str, tick: usize, what: &str, at: usize, a: u32, b: u32) -> ! {
    panic!(
        "{tag}: tick {tick}: {what} differs first at +{at:#x}: oracle {a:#010x} ({}), port {b:#010x} ({})",
        f32::from_bits(a),
        f32::from_bits(b)
    )
}

/// The vehicle words `+0x424..+0x454` as the port holds them.
fn vehicle_bytes(v: &VehicleState) -> Vec<u8> {
    let mut b = Vec::with_capacity(VEHICLE_LEN);
    b.extend(v.flags.to_le_bytes());
    b.extend(v.rest_ticks.to_le_bytes());
    b.extend([v.air_ticks, v.flip_kind, v.flip_ticks, v.ground_ticks]);
    for f in [v.speed, v.slide, v.turn, v.travel[0], v.travel[1], v.travel[2], v.hover, v.thrust] {
        b.extend(f.to_bits().to_le_bytes());
    }
    b.extend(v.suspension);
    b
}

/// The driver's control on a tick, written to the object as the unit
/// leaves it and handed to the port.
fn write_control(scene: &mut Scene, c: &Control) {
    let bits = u32::from(c.crouch) | u32::from(c.jump) << 1;
    scene.machine.mem.put_u32(OBJECT + UNIT_CONTROL, bits);
    for (i, v) in c.facing.iter().enumerate() {
        scene.set_f32(FACING + 4 * i as u32, *v);
    }
    for (i, v) in c.throttle.iter().enumerate() {
        scene.set_f32(THROTTLE + 4 * i as u32, *v);
    }
    for (i, v) in c.power.iter().enumerate() {
        scene.set_f32(POWER + 4 * i as u32, *v);
    }
}

fn read_floats<const N: usize>(scene: &mut Scene, at: u32) -> [f32; N] {
    std::array::from_fn(|i| scene.machine.mem.f32(OBJECT + at + 4 * i as u32))
}

/// How often the update has called each service: the sound, the damage,
/// the material effect, the animation, the blur.
fn services(scene: &Scene) -> [u32; 5] {
    [oracle::SOUND, oracle::DAMAGE, oracle::MATERIAL_EFFECT, oracle::ANIMATE, oracle::BLUR]
        .map(|a| scene.machine.answered.get(&a).copied().unwrap_or(0))
}

/// The port's events in the same order: a rider damage is a call per
/// child, and the object has none.
fn events(e: &[StepEvent]) -> [u32; 5] {
    let n = |f: fn(&StepEvent) -> bool| e.iter().filter(|x| f(x)).count() as u32;
    [
        n(|x| matches!(x, StepEvent::Sound { .. })),
        n(|x| matches!(x, StepEvent::CollisionDamage { .. })),
        n(|x| matches!(x, StepEvent::MaterialEffect { .. })),
        n(|x| matches!(x, StepEvent::Animate)),
        n(|x| matches!(x, StepEvent::Blur { .. })),
    ]
}

/// The falling damage element of the cases: no rider damage, a crash
/// damage named, a terminal velocity of 0.5.
fn falling() -> Vec<u8> {
    let mut f = vec![0u8; oracle::FALLING_LEN];
    f[RIDERS..RIDERS + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    f[CRASH..CRASH + 4].copy_from_slice(&0xe001_0001u32.to_le_bytes());
    f[TERMINAL..TERMINAL + 4].copy_from_slice(&0.5f32.to_le_bytes());
    f
}

fn upright(height: f32) -> Pose {
    Pose { position: [1.5, -0.75, height], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

/// The driver faces `degrees` left of +x, level.
fn facing(degrees: f32) -> [f32; 3] {
    let r = degrees.to_radians();
    [r.cos(), r.sin(), 0.0]
}

/// `tag` on `map` from `start`, `ticks` ticks of `control`.
fn full(map: &str, tag: &str, start: Pose, ticks: usize, control: impl Fn(usize) -> Control) {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, map);
    let phys = tags::phys(&m, tag);
    let words = tags::vehicle(&m, tag);
    let materials = tags::materials(&m);
    let falling = falling();
    let tail_words = tags::tail(&m, tag, &falling);
    let mut scene = Scene::new(image, &m, tag, start, Plane::ground(0.0), TICK_CONTROL);
    scene.machine.mem.put(oracle::GLOBALS_INNER, &falling);
    let mut world = h1_sim::world::Plane::ground(0.0);

    let state = VehicleState::at_rest(phys.points.len());
    scene.machine.mem.put(OBJECT + VEHICLE, &vehicle_bytes(&state));
    let mut object = H1Object {
        handle: oracle::HANDLE,
        entry: 0,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(port_pose(&start)),
        body: Body::Vehicle(state),
    };
    let mut totals = [0u32; 5];
    let mut rests = 0;
    for tick in 0..ticks {
        let c = control(tick);
        write_control(&mut scene, &c);
        let before = services(&scene);
        if let Err(e) = scene.update() {
            panic!("{tag}: tick {tick}: 0x39450 on the interpreter: {e}");
        }
        let called: [u32; 5] = std::array::from_fn(|i| services(&scene)[i] - before[i]);
        let input = Input { control: c, ..Input::default() };
        let tail = match vehicle::step(&mut object, &words, &tail_words, Some(&phys), &materials, &input, &mut world) {
            Outcome::Ran(t) => t,
            Outcome::Unported(why) => panic!("{tag}: tick {tick}: the port: {why}"),
        };

        let oracle_pose = pose_bits(&port_pose(&scene.pose()));
        let port = pose_bits(object.pose.as_ref().unwrap());
        if let Some((i, (a, b))) = oracle_pose.iter().zip(&port).enumerate().find(|(_, (a, b))| a != b) {
            fail(tag, tick, "the pose (position, velocity, forward, up, angular)", 4 * i, *a, *b);
        }
        let flags = scene.machine.mem.u32(OBJECT + FLAGS) & object_flag::MASK;
        assert_eq!(flags, object.flags & object_flag::MASK, "{tag}: tick {tick}: the object flags (+0x04)");
        let Body::Vehicle(v) = &object.body else { unreachable!() };
        let mut oracle_words = vec![0u8; VEHICLE_LEN];
        scene.machine.mem.read_into(OBJECT + VEHICLE, &mut oracle_words);
        assert_eq!(oracle_words, vehicle_bytes(v), "{tag}: tick {tick}: the vehicle words +0x424..+0x454");
        assert_eq!(
            called,
            events(&tail.events),
            "{tag}: tick {tick}: the services called (sound, damage, material effect, animation, blur) against the port's events {:?}",
            tail.events
        );

        // The export, on the state the tick left.
        let previous: [f32; 4] = read_floats(&mut scene, INPUTS);
        if let Err(e) = scene.call(EXPORT, &[], &[(1, oracle::HANDLE)]) {
            panic!("{tag}: tick {tick}: 0x35a70 on the interpreter: {e}");
        }
        let oracle_inputs: [f32; 4] = read_floats(&mut scene, INPUTS);
        let port_inputs = export::export(v, object.pose.as_ref().unwrap(), object.flags, &words, previous);
        for (i, (a, b)) in oracle_inputs.iter().zip(&port_inputs).enumerate() {
            if a.to_bits() != b.to_bits() {
                fail(tag, tick, "the function inputs (+0xd4)", 4 * i, a.to_bits(), b.to_bits());
            }
        }

        for (t, c) in totals.iter_mut().zip(called) {
            *t += c;
        }
        rests += usize::from(flags & object_flag::REST != 0);
        if tick % 20 == 0 || tick + 1 == ticks {
            let p = object.pose.unwrap();
            say(format!(
                "{tag} tick {tick:3}: pos {:?} vel {:?} air {} ground {} rest {} suspension {:?} inputs {:?}",
                p.position, p.velocity, v.air_ticks, v.ground_ticks, v.rest_ticks, v.suspension, port_inputs
            ));
        }
    }
    say(format!(
        "{map} {tag}: 0x39450 with its tail and 0x35a70 match bit for bit over {ticks} ticks (at rest on {rests}); \
         sounds {}, damage {}, material effects {}, animations {}, blur changes {}; sources {:?}",
        totals[0], totals[1], totals[2], totals[3], totals[4], words.function_inputs
    ));
}

/// Dropped from 1.5 units under full throttle, then turning hard both
/// ways at speed (the wheels slide: material effects), then braking: the
/// suspension compresses on landing (the suspension sound), the counters
/// run, the export follows the speed and turn.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_tail_warthog_drives() {
    full("b40", WARTHOG, upright(1.5), 240, |tick| {
        let (throttle, degrees, jump) = match tick {
            0..=59 => (1.0, 0.0, false),
            60..=119 => (1.0, 80.0, false),
            120..=179 => (1.0, -80.0, false),
            _ => (0.0, 0.0, true),
        };
        Control { throttle: [throttle, 0.0], facing: facing(degrees), jump, ..Control::default() }
    });
}

/// Dropped from 1 unit with no input: it lands, settles and comes to rest;
/// the rest timer runs the coast (`0x36870`) and the suspension on the
/// at-rest path.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_tail_warthog_rests() {
    full("b40", WARTHOG, upright(1.0), 200, |_| Control { facing: facing(0.0), ..Control::default() });
}

/// `0xb8840(16)` on the interpreter, its allocations served from free RAM:
/// the vertices (`+4`, count `+0xc`) against the port's table.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_tail_sphere() {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, "b40");
    let mut scene = Scene::new(image, &m, WARTHOG, upright(1.0), Plane::ground(0.0), TICK_CONTROL);
    let mut next = HEAP;
    let s = scene
        .machine
        .call(SPHERE, &[], &[(0, 16)], &mut |pc, cpu, mem| match pc {
            MALLOC => {
                let size = mem.u32(cpu.gpr[4] + 8);
                let at = next;
                next += (size + 15) & !15;
                mem.put(at, &vec![0; size as usize]);
                Hook::Answer { eax: at, pop: 8, st0: None }
            }
            FREE => Hook::Answer { eax: 0, pop: 4, st0: None },
            _ => Hook::Run,
        })
        .unwrap_or_else(|e| panic!("0xb8840 on the interpreter: {e}"));
    let mut head = [0u8; 0x10];
    scene.machine.mem.read_into(s, &mut head);
    let count = i16::from_le_bytes([head[0xc], head[0xd]]) as usize;
    let at = u32::from_le_bytes(head[4..8].try_into().unwrap());
    let table = thrusters::sphere();
    assert_eq!(count, table.len(), "the vertex count");
    for (i, v) in table.iter().enumerate() {
        for (k, c) in v.iter().enumerate() {
            let o = scene.machine.mem.u32(at + 12 * i as u32 + 4 * k as u32);
            if o != c.to_bits() {
                panic!(
                    "the sphere's vertex {i} component {k}: oracle {o:#010x} ({}), port {:#010x} ({c})",
                    f32::from_bits(o),
                    c.to_bits()
                );
            }
        }
    }
    say(format!("0xb8840(16): {count} vertices match bit for bit"));
}
