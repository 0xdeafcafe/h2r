//! Generate a local reference using only the initial pose and controller
//! samples. No later body transform or velocity feeds the interpreter.
#[allow(dead_code)]
mod oracle;

use h1_contract::physics::{curve, entry};
use h1_map::H1Map;
use h1_sim::{
    biped::{self, drive, walk},
    host, physics, reconcile,
};
use oracle::{
    OBJECT, Pose, Scene,
    moves::{self, BLOCK},
    rig::H1Image,
    tags,
    world::Plane,
};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf};

fn vector(v: &Value) -> [f32; 3] {
    serde_json::from_value(v.clone()).unwrap()
}
fn setting(name: &str) -> f32 {
    let x: f32 = env::var(name)
        .unwrap_or_else(|_| panic!("missing {name}"))
        .parse()
        .unwrap();
    assert!(x.is_finite());
    x
}
fn vehicle(image: &'static H1Image, probe: &Value, z: f32) -> Vec<Value> {
    let subject = probe["subject"].as_str().unwrap();
    let case = probe["case"].as_str().unwrap();
    let (map, leaf) = if subject == "rocket-warthog" {
        let dir =
            PathBuf::from(env::var_os("H1_PC_MAPS").expect("Rocket Warthog requires PC maps"));
        (
            H1Map::open_ce(dir.join("timberland.map"), &dir).unwrap(),
            "rwarthog",
        )
    } else {
        (tags::open_map(image, "b40"), subject)
    };
    let path = format!(r"vehicles\{leaf}\{leaf}");
    let phys = tags::phys(&map, &path);
    let initial = &probe["initial"]["vehicle"];
    let body = sim_objects::steps::Body {
        position: vector(&initial["position"]),
        velocity: vector(&initial["velocity"]),
        forward: vector(&initial["forward"]),
        up: vector(&initial["up"]),
        angular: vector(&initial["angular"]),
        attached: false,
    };
    let p = reconcile::pose_of(&body, Some(&phys));
    let pose = Pose {
        position: p.position,
        velocity: p.velocity,
        forward: p.forward,
        up: p.up,
        angular: p.angular,
    };
    let mut floor = Plane::ground(z);
    if matches!(case, "ramp" | "slope") {
        // The grade rises along world +X, passing through (start.x,0,z).
        let theta = setting("H1_CURVE_GRADE").to_radians();
        floor = Plane {
            n: [-theta.sin(), 0., theta.cos()],
            d: z * theta.cos() - body.position[0] * theta.sin(),
        };
    }
    let lip = (case == "ramp").then(|| (setting("H1_CURVE_LIP"), setting("H1_CURVE_LANDING")));
    let mut s = Scene::new(image, &map, &path, pose, floor, 0x027f);
    s.machine
        .mem
        .put_u32(oracle::cell::GAME_GLOBALS, oracle::GLOBALS);
    s.machine
        .mem
        .put_u32(oracle::GLOBALS + 0x18c, oracle::GLOBALS_INNER);
    s.machine
        .mem
        .put_u32(oracle::cell::STRUCTURE, oracle::STRUCTURE_BLOCK);
    s.stubs = oracle::TAIL
        .iter()
        .copied()
        .chain(oracle::EFFECTS)
        .collect();
    if case == "flip" {
        assert!(body.up[2] < 0., "start overturned");
        s.machine
            .mem
            .put(OBJECT + 0x424, &(1u16 << 4).to_le_bytes());
        s.machine.mem.put(OBJECT + 0x429, &[1]);
    }
    let mut ticks = Vec::new();
    for row in probe["ticks"].as_array().unwrap() {
        let c = &row["vehicle"]["control"];
        if let Some((x, h)) = lip
            && s.pose().position[0] >= x
        {
            s.plane = Plane::ground(h);
        }
        s.machine
            .mem
            .put_u32(OBJECT + 0x1b8, c["flags"].as_u64().unwrap() as u32 & 3);
        for (addr, v) in [
            (0x1d4, vector(&c["desired_facing"])),
            (0x228, vector(&c["throttle"])),
        ] {
            for (i, f) in v.into_iter().enumerate() {
                s.set_f32(addr + 4 * i as u32, f);
            }
        }
        s.set_f32(0x2e8, if case == "flip" { 0. } else { 1. });
        s.call(oracle::UPDATE, &[], &[(1, oracle::HANDLE)]).unwrap();
        let p = s.pose();
        let pose = physics::Pose {
            position: p.position,
            velocity: p.velocity,
            forward: p.forward,
            up: p.up,
            angular: p.angular,
        };
        ticks.push(
            json!({"tick":row["tick"],"position":reconcile::origin(&pose,Some(&phys)),
 "velocity":p.velocity.map(|x|x*30.),"forward":p.forward,"up":p.up}),
        );
    }
    ticks
}

fn moved(
    s: &mut oracle::biped::BipedScene,
    m: &walk::Move,
    world: &mut h1_sim::world::Plane,
) -> walk::Moved {
    s.machine.mem.put(BLOCK, &moves::block(m));
    s.machine
        .call(moves::MOVE, &[BLOCK], &[], &mut |pc, cpu, mem| {
            moves::answer(world, pc, cpu, mem)
        })
        .unwrap();
    let mem = &mut s.machine.mem;
    walk::Moved {
        plane: std::array::from_fn(|i| mem.f32(BLOCK + 0x80 + 4 * i as u32)),
        object: mem.u32(BLOCK + 0x98),
        ride: mem.u32(BLOCK + 0x9c),
        flags: mem.u32(BLOCK + 0xa0) as u16,
        ground: mem.u32(BLOCK + 0xa4),
        edge: mem.u32(BLOCK + 0xa8),
        position: std::array::from_fn(|i| mem.f32(BLOCK + 0xac + 4 * i as u32)),
        velocity: std::array::from_fn(|i| mem.f32(BLOCK + 0xb8 + 4 * i as u32)),
        depth: mem.f32(BLOCK + 0xc4),
        lost: mem.f32(BLOCK + 0xc8),
        records: Vec::new(),
    }
}

// The interpreter supplies orient, facing, the complete movement block
// and launch. The port still supplies the block builder and landing logic.
fn player(image: &'static H1Image, probe: &Value, z: f32) -> Vec<Value> {
    let map = tags::open_map(image, "a10");
    let (tag, def) = oracle::biped::definition(&map, r"characters\cyborg\cyborg");
    let matg = map
        .tags()
        .iter()
        .find(|t| t.group == tags::group(b"matg"))
        .unwrap();
    let data = entry::from_halo1(
        entry::Kind::Biped,
        &entry::Sources {
            object: map.tag_data(tag).unwrap(),
            matg: map.tag_data(matg).unwrap(),
            phys: None,
            model: None,
            graph: None,
        },
        &|b, stride| {
            map.block(
                h1_map::Block {
                    count: b.count,
                    address: b.address,
                },
                stride,
            )
            .ok()
        },
    )
    .unwrap()
    .read()
    .unwrap();
    let globals = host::globals(&data, None).unwrap();
    let drive = drive::Tag::of(&data).unwrap();
    let mut s = oracle::biped::BipedScene::new(image, &map, tag, 0x027f);
    s.set_globals(globals.jump_penalty, false);
    let start = &probe["initial"];
    let mut b = biped::Biped {
        frame: host::frame(&sim_objects::steps::Motion {
            position: vector(&start["position"]),
            velocity: vector(&start["velocity"]),
            forward: vector(&start["forward"]),
            up: vector(&start["up"]),
            player: true,
            full_speed: 1.,
            ..Default::default()
        }),
        state: Default::default(),
    };
    b.state.normal = [0., 0., 1.];
    if start["airborne"] == true {
        b.state.flags |= biped::flag::AIRBORNE;
    }
    let mut ticks = Vec::new();
    let mut world = h1_sim::world::Plane::ground(z);
    for (i, row) in probe["ticks"].as_array().unwrap().iter().enumerate() {
        let mut live = host::Live::default();
        let c = &row["control"];
        b.frame.throttle = vector(&c["throttle"]);
        b.frame.aim = vector(&c["aim"]);
        b.frame.desired_facing = vector(&c["desired_facing"]);
        b.frame.animation_state =
            host::base_state(host::COMBAT, b.state.next_crouch, -1, false, false) as u8;
        let crouch = probe["case"] == "crouch" && i < 90;
        let jump = probe["case"] == "jump" && i == 10;
        b.frame.control_flags = u32::from(crouch) | (u32::from(jump) << 1);
        s.put(&b);
        s.orient().unwrap();
        let oriented = s.get();
        b.frame.up = oriented.frame.up;
        b.frame.forward = oriented.frame.forward;
        b.state.bank = oriented.state.bank;
        biped::controls(&mut b, &def);
        s.put(&b);
        let mut req = s.facing([0, u8::from(crouch)]).unwrap();
        let facing = s.get();
        b.frame.forward = facing.frame.forward;
        b.frame.angular = facing.frame.angular;
        let m = drive::block(
            &mut b,
            &def,
            &drive,
            &globals,
            oracle::HANDLE,
            &mut req,
            &mut live,
        )
        .unwrap()
        .unwrap();
        let result = moved(&mut s, &m, &mut world);
        // Keep stand's landing counter, let the executable perform the launch.
        b.frame.control_flags &= !2;
        drive::writeback(
            &mut b, &def, &drive, &globals, &m, &result, &mut req, &mut live,
        );
        if jump && (b.state.landing as i8) > 5 && result.flags & walk::moved::HEAD_BLOCKED == 0 {
            b.frame.control_flags |= 2;
            s.put(&b);
            s.jump().unwrap();
            let jumped = s.get();
            b.frame.velocity = jumped.frame.velocity;
            b.state.flags = jumped.state.flags;
            b.state.landing = jumped.state.landing;
            b.state.ground = jumped.state.ground;
        }
        biped::after::after(&mut b, &def, &globals, &mut req, &mut live);
        b.state.next_crouch = req[1] != 0;
        let damage = live
            .actions
            .iter()
            .find_map(|a| match a {
                host::Action::FallingDamage(scale) => Some(*scale),
                host::Action::TerminalDamage => Some(-1.),
                _ => None,
            })
            .unwrap_or(0.);
        ticks.push(
            json!({"tick":row["tick"],"position":b.frame.position,"forward":b.frame.forward,
 "up":b.frame.up,"velocity":b.frame.velocity.map(|x|x*30.),"crouch":b.frame.crouch,
 "store":{"h1":{"landing_damage":damage}}}),
        );
    }
    ticks
}

#[test]
#[ignore = "local disc and prepared probe.move capture"]
fn h1_oracle_curves() {
    let Some(input) = env::var_os("H1_CURVE_CAPTURE") else {
        return;
    };
    let probe: Value = serde_json::from_slice(&fs::read(input).unwrap()).unwrap();
    let image = oracle::rig::image().expect("H1_ISO");
    let z = setting("H1_CURVE_GROUND");
    let subject = probe["subject"].as_str().unwrap();
    let case = probe["case"].as_str().unwrap();
    let params = curve::plan(subject, case).unwrap();
    assert_eq!(params["steps"], probe["params"]["steps"]);
    assert_eq!(params["ticks"], probe["ticks"].as_array().unwrap().len());
    let ticks = if subject == "player" {
        player(image, &probe, z)
    } else {
        vehicle(image, &probe, z)
    };
    let reference = json!({"subject":subject,"case":case,"ticks":ticks});
    fs::write(
        env::var_os("H1_CURVE_EXPECTED").unwrap(),
        serde_json::to_vec(&reference).unwrap(),
    )
    .unwrap();
    let result = curve::compare(&reference, &probe).unwrap();
    assert_eq!(
        result["pass"], true,
        "first difference {}, maxima {}",
        result["first_difference"], result["max_error"]
    );
}
