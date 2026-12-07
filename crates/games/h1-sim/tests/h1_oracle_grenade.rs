//! Oracle level 4 (docs/games/h1/physics.md, "Oracle", "Grenade throw"):
//! Halo 1's grenade release `0x40320` against the port
//! ([`h1_sim::grenade`]), bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_grenade)'`
//!
//! Each case puts a unit (a disc `bipd`) and its grenade in the object
//! table, with the unit's throw state at 2 (releasing), and calls
//! `0x40320` on the unit. The routines it calls that are not the release's
//! are answered: `0x8f330` (the grenade leaves the hand), `0x8ba10` (the
//! unit's origin, the case's), `0x8eb40` (the grenade placed: its position
//! is recorded), `0xc1ea0` (the velocity change: the difference is
//! recorded), `0x8f120` (answered 1, so `0x8dc60` is not reached) and
//! `0x11000` (the drop's random speed, the case's). The head `0x3e480`
//! runs. The position and the velocity difference are compared with the
//! port's.

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_map::{H1Map, Tag};
use h1_sim::grenade::{self, Words};
use oracle::biped::{GLOBALS, GLOBALS_CELL, PLAYER_INFORMATION, find};
use oracle::rig::{self, H1Image, Hook, Machine, Mem, say};
use oracle::{ELEMS, HANDLE, OBJECT, SLOT, TABLE, cell, tags};

/// `0x40320` (stack: the unit, whether it drops; `ret 8`).
const RELEASE: u32 = 0x0004_0320;
/// The callees answered (entry, bytes their `ret` pops).
const DETACH: (u32, u32) = (0x0008_f330, 4);
const ORIGIN: (u32, u32) = (0x0008_ba10, 0);
const PLACE: (u32, u32) = (0x0008_eb40, 4);
const ACCELERATE: (u32, u32) = (0x000c_1ea0, 0);
const CONNECT: (u32, u32) = (0x0008_f120, 4);
const RANDOM: (u32, u32) = (0x0001_1000, 8);
/// Reaching these fails the case: an actor's aim, the grenade deleted.
const ACTOR_AIM: u32 = 0x0016_2060;
const DELETE: u32 = 0x0008_dc60;

/// The grenade's slot, handle and object.
const GRENADE_SLOT: u32 = SLOT + 1;
const GRENADE: u32 = 0xe3a1_0000 | GRENADE_SLOT;
const GRENADE_OBJECT: u32 = 0x0200_3000;

/// The unit's words `0x40320` and `0x3e480` read.
mod at {
    pub const PARENT: u32 = 0xcc;
    pub const LIMP: u32 = 0xb6;
    pub const KIND: u32 = 0x64;
    pub const ACTOR: u32 = 0x1a4;
    pub const PLAYER: u32 = 0x1c8;
    pub const AIM: u32 = 0x1ec;
    pub const THROW_STATE: u32 = 0x23d;
    pub const FRAME: u32 = 0x23e;
    pub const FRAMES: u32 = 0x240;
    pub const GRENADE: u32 = 0x244;
    pub const CROUCH: u32 = 0x464;
    /// The grenade's velocity.
    pub const VELOCITY: u32 = 0x18;
}

/// One throw.
#[derive(Clone, Copy, Debug)]
struct Case {
    origin: [f32; 3],
    aim: [f32; 3],
    crouch: f32,
    player: bool,
    held: [f32; 3],
    /// The drop: frame, frames, the random speed.
    drop: Option<(i16, i16, f32)>,
}

/// What `0x40320` did.
#[derive(Debug, Default)]
struct Seen {
    position: Option<[f32; 3]>,
    difference: Option<[f32; 3]>,
}

struct Scene {
    machine: Machine,
    words: Words,
}

fn resolver<'a>(map: &'a H1Map) -> impl Fn(h1_contract::physics::BlockField, usize) -> Option<&'a [u8]> + 'a {
    move |b, stride| map.block(h1_map::Block { count: b.count, address: b.address }, stride).ok()
}

impl Scene {
    fn new(image: &'static H1Image, map: &H1Map, tag: &Tag) -> Scene {
        use h1_contract::physics::{biped, player, unit};
        let data = map.tag_data(tag).unwrap();
        let b = biped::Biped::read(&biped::part(data, &resolver(map)).expect("the biped part")).expect("reads");
        let u = unit::Unit::read(&unit::part(data).expect("the unit part")).expect("reads");
        let matg = map.tags().iter().find(|t| t.group == tags::group(b"matg")).expect("a matg tag");
        let info = player::part(map.tag_data(matg).unwrap(), &resolver(map)).expect("the player part");
        let p = player::read(&info).expect("reads").expect("a player information element");
        let words = Words {
            grenade_velocity: u.word(unit::GRENADE_VELOCITY).expect("the grenade velocity"),
            camera_heights: [
                b.word(biped::STANDING_CAMERA_HEIGHT).unwrap(),
                b.word(biped::STANDING_CAMERA_HEIGHT + 4).unwrap(),
            ],
            origin: p.grenade_origin,
        };

        let mut mem = Mem::new(image);
        mem.regions.push(tags::region(map));
        mem.put_u32(cell::TAG_INDEX, map.index().tag_array_address);
        mem.put_u32(cell::OBJECT_TABLE, TABLE);
        mem.put_u32(TABLE + 0x34, ELEMS);
        for (slot, handle, object) in [(SLOT, HANDLE, OBJECT), (GRENADE_SLOT, GRENADE, GRENADE_OBJECT)] {
            let e = ELEMS + 12 * slot;
            mem.put(e, &((handle >> 16) as u16).to_le_bytes());
            mem.put_u32(e + 8, object);
        }
        mem.put_u32(OBJECT, tag.id.0);
        mem.put_u32(GLOBALS_CELL, GLOBALS);
        mem.put_u32(GLOBALS + 0x174, PLAYER_INFORMATION);
        mem.put(PLAYER_INFORMATION, &info[..player::LEN]);
        Scene { machine: Machine::new(image, mem, 0x027f), words }
    }

    fn put3(&mut self, at: u32, v: [f32; 3]) {
        for (i, c) in v.iter().enumerate() {
            self.machine.mem.put_f32(at + 4 * i as u32, *c);
        }
    }

    /// `0x40320` on the case's unit.
    fn oracle(&mut self, c: &Case) -> Result<Seen, String> {
        let m = &mut self.machine.mem;
        m.put_u32(OBJECT + at::PARENT, u32::MAX);
        m.put(OBJECT + at::LIMP, &[0]);
        m.put(OBJECT + at::KIND, &0u16.to_le_bytes());
        m.put_u32(OBJECT + at::ACTOR, u32::MAX);
        m.put_u32(OBJECT + at::PLAYER, if c.player { 0 } else { u32::MAX });
        m.put(OBJECT + at::THROW_STATE, &[2]);
        let (frame, frames, r) = c.drop.unwrap_or((0, 1, 0.0));
        m.put(OBJECT + at::FRAME, &frame.to_le_bytes());
        m.put(OBJECT + at::FRAMES, &frames.to_le_bytes());
        m.put_u32(OBJECT + at::GRENADE, GRENADE);
        m.put_f32(OBJECT + at::CROUCH, c.crouch);
        self.put3(OBJECT + at::AIM, c.aim);
        self.put3(GRENADE_OBJECT + at::VELOCITY, c.held);
        let mut seen = Seen::default();
        let origin = c.origin;
        let three = |mem: &mut Mem, at: u32| -> [f32; 3] { std::array::from_fn(|i| mem.f32(at + 4 * i as u32)) };
        self.machine.call(RELEASE, &[HANDLE, u32::from(c.drop.is_some())], &[], &mut |pc, cpu, mem| {
            let answer = |(_, pop): (u32, u32)| Hook::Answer { eax: 0, pop, st0: None };
            match pc {
                p if p == DETACH.0 => answer(DETACH),
                p if p == ORIGIN.0 => {
                    for (i, v) in origin.iter().enumerate() {
                        mem.put_f32(cpu.gpr[0] + 4 * i as u32, *v);
                    }
                    answer(ORIGIN)
                }
                p if p == PLACE.0 => {
                    seen.position = Some(three(mem, cpu.gpr[6]));
                    answer(PLACE)
                }
                p if p == ACCELERATE.0 => {
                    seen.difference = Some(three(mem, cpu.gpr[2]));
                    answer(ACCELERATE)
                }
                p if p == CONNECT.0 => Hook::Answer { eax: 1, pop: CONNECT.1, st0: None },
                p if p == RANDOM.0 => Hook::Answer { eax: 0, pop: RANDOM.1, st0: Some(r) },
                ACTOR_AIM => panic!("0x162060 reached: the case's unit has no actor"),
                DELETE => panic!("0x8dc60 reached: 0x8f120 was answered 1"),
                _ => Hook::Run,
            }
        })?;
        Ok(seen)
    }

    /// The port's position (a player's) and velocity difference.
    fn port(&self, c: &Case) -> (Option<[f32; 3]>, [f32; 3]) {
        let position = c.player.then(|| {
            let head = grenade::head(c.origin, c.crouch, self.words.camera_heights);
            grenade::player_position(head, c.aim, self.words.origin)
        });
        let mut v = grenade::velocity(self.words.grenade_velocity, c.aim);
        if let Some((frame, frames, r)) = c.drop {
            v = grenade::dropped(v, c.aim, frame, frames, f64::from(r));
        }
        let difference = std::array::from_fn(|i| (f64::from(v[i]) - f64::from(c.held[i])) as f32);
        (position, difference)
    }

    fn check(&mut self, name: &str, c: &Case) {
        let seen = self.oracle(c).unwrap_or_else(|e| panic!("{name}: 0x40320 on the interpreter: {e}"));
        let (position, difference) = self.port(c);
        let bits = |v: Option<[f32; 3]>| v.map(|v| v.map(f32::to_bits));
        assert_eq!(bits(seen.position), bits(position), "{name}: position: oracle {:?}, port {position:?}\n{c:?}", seen.position);
        assert_eq!(
            bits(seen.difference),
            bits(Some(difference)),
            "{name}: velocity difference: oracle {:?}, port {difference:?}\n{c:?}",
            seen.difference
        );
    }
}

fn scene() -> Option<Scene> {
    let image = rig::image()?;
    let (map, name) = find(image, &["a10", "b30", "bloodgulch"], "cyborg")?;
    let tag = map.find(tags::group(b"bipd"), &name).expect("found");
    say(format!("bipd {name}"));
    Some(Scene::new(image, &map, tag))
}

/// A small deterministic generator (the cases are fixed, not sampled).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }

    fn signed(&mut self, r: f32) -> f32 {
        (2.0 * self.next() - 1.0) * r
    }

    fn unit(&mut self) -> [f32; 3] {
        let v = [self.signed(1.0), self.signed(1.0), self.signed(1.0)];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-3);
        v.map(|c| c / l)
    }
}

/// A player's throws: level, up, down, straight up (the side falls back
/// to up), crouched and half crouched, a held velocity, a unit no player
/// holds (not placed), and drops at a quarter, at the end and past it.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_grenade_named_throws() {
    let Some(mut scene) = scene() else { return };
    let s = Case {
        origin: [10.0, -4.0, 0.3],
        aim: [1.0, 0.0, 0.0],
        crouch: 0.0,
        player: true,
        held: [0.0; 3],
        drop: None,
    };
    let cases: Vec<(&str, Case)> = vec![
        ("level", s),
        ("diagonal", Case { aim: [0.6, 0.8, 0.0], ..s }),
        ("up", Case { aim: [0.6, 0.0, 0.8], ..s }),
        ("down", Case { aim: [0.0, -0.8, -0.6], ..s }),
        ("straight up", Case { aim: [0.0, 0.0, 1.0], ..s }),
        ("crouched", Case { crouch: 1.0, ..s }),
        ("half crouched", Case { crouch: 0.5, aim: [0.36, 0.48, 0.8], ..s }),
        ("held velocity", Case { held: [0.05, -0.02, 0.1], ..s }),
        ("no player", Case { player: false, held: [0.01, 0.0, 0.0], ..s }),
        ("dropped at a quarter", Case { drop: Some((3, 12, 0.031)), ..s }),
        ("dropped at the end", Case { drop: Some((12, 12, 0.031)), ..s }),
        ("dropped past the end", Case { drop: Some((14, 12, 0.031)), ..s }),
    ];
    for (name, c) in &cases {
        scene.check(name, c);
    }
    say(format!("{} named throws bit for bit; {} interpreter steps", cases.len(), scene.machine.steps));
}

/// 1000 throws from a fixed generator: any aim, crouch, origin and held
/// velocity, a player's or not, one in four dropped.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_grenade_swept() {
    let Some(mut scene) = scene() else { return };
    let mut g = Lcg(0x4032_0000);
    let n = 1000;
    for i in 0..n {
        let drop = (g.next() < 0.25).then(|| {
            let frames = 2 + (g.next() * 20.0) as i16;
            let frame = (g.next() * f32::from(frames + 2)) as i16;
            (frame, frames, 0.02 + g.next() * 0.0267)
        });
        let c = Case {
            origin: [g.signed(100.0), g.signed(100.0), g.signed(20.0)],
            aim: g.unit(),
            crouch: g.next(),
            player: g.next() < 0.8,
            held: [g.signed(0.1), g.signed(0.1), g.signed(0.1)],
            drop,
        };
        scene.check(&format!("throw {i}"), &c);
    }
    say(format!("{n} swept throws bit for bit"));
}
