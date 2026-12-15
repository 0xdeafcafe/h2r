//! A biped on the oracle rig (oracle level 4, docs/games/h1/physics.md,
//! "Oracle"): one disc `bipd` as the object, the words the biped routines
//! read written from the port's [`Biped`] and read back into one, and the
//! three routines of slice 13 called as `0x4c980` calls them.
//!
//! The move is stubbed to a free plane: the cases run the port's stand-in
//! between the routines and write its result to both sides.

use h1_map::{H1Map, Tag};
use h1_sim::biped::{Biped, Definition, Frame, at};
use h1_sim::state::BipedState;

use super::rig::{H1Image, Hook, Machine, Mem};
use super::{ELEMS, HANDLE, OBJECT, OBJECT_LEN, SLOT, TABLE, cell, tags};

/// `0x478d0` (`eax` the handle), `0x48090` (stack: handle, requests),
/// `0x4b170` (stack: handle).
pub const ORIENT: u32 = 0x0004_78d0;
pub const FACING: u32 = 0x0004_8090;
pub const JUMP: u32 = 0x0004_b170;
/// The jump's effect at a contact point (`ebx` the handle; stack: effect,
/// contact; `ret 8`): model markers and effects, answered and recorded.
pub const EFFECT: u32 = 0x0004_af60;
/// An actor's aim of the jump (`ret 8`): the cases give the biped no
/// actor, so reaching it is a failure.
pub const ACTOR_JUMP: u32 = 0x0015_7fb0;
/// The two request bytes `0x4c980` hands `0x48090`.
pub const REQUESTS: u32 = 0x0200_7000;
/// The game globals cell and the player information block the jump reads
/// for a player (`[0x39be4c] +0x174`, then `+0x84`).
pub const GLOBALS_CELL: u32 = 0x0039_be4c;
pub const GLOBALS: u32 = 0x0200_9000;
pub const PLAYER_INFORMATION: u32 = 0x0200_9400;
/// The super jump cheat byte.
pub const SUPER_JUMP: u32 = 0x002f_ab54;

/// The `bipd` named `name` on `map` and the words the port reads from it,
/// through `h1_contract` as the converter writes them.
pub fn definition<'m>(map: &'m H1Map, name: &str) -> (&'m Tag, Definition) {
    use h1_contract::physics::{biped, unit};
    let tag = map.find(tags::group(b"bipd"), name).unwrap_or_else(|| panic!("no bipd {name}"));
    let data = map.tag_data(tag).unwrap();
    let resolve = move |b: h1_contract::physics::BlockField, stride: usize| {
        map.block(h1_map::Block { count: b.count, address: b.address }, stride).ok()
    };
    let part = biped::part(data, &resolve).expect("the biped part");
    let b = biped::Biped::read(&part).expect("the biped part reads");
    let u = unit::Unit::read(&unit::part(data).expect("the unit part")).expect("the unit part reads");
    (tag, Definition::from_parts(&b, &u).expect("a biped's words"))
}

/// The first `bipd` on any of `maps` whose name ends with `suffix`: the
/// map and the tag's name.
pub fn find(image: &H1Image, maps: &[&str], suffix: &str) -> Option<(H1Map, String)> {
    for m in maps {
        let map = tags::open_map(image, m);
        let name = map.tags().iter().find(|t| t.group == tags::group(b"bipd") && t.name.ends_with(suffix)).map(|t| t.name.clone());
        if let Some(name) = name {
            return Some((map, name));
        }
    }
    None
}

/// One biped on a map's tags.
pub struct BipedScene {
    pub machine: Machine,
    /// The contact points `0x4af60` was asked about, in order.
    pub effects: Vec<u16>,
}

impl BipedScene {
    pub fn new(image: &'static H1Image, map: &H1Map, tag: &Tag, _control: u16) -> Self {
        let mut mem = Mem::new(image);
        mem.regions.push(tags::region(map));
        mem.put_u32(cell::TAG_INDEX, map.index().tag_array_address);
        mem.put_u32(cell::OBJECT_TABLE, TABLE);
        mem.put_u32(TABLE + 0x34, ELEMS);
        let e = ELEMS + 12 * SLOT;
        mem.put(e, &((HANDLE >> 16) as u16).to_le_bytes());
        // The element's type byte: a biped (**S**: the routines here do not
        // read it).
        mem.put(e + 3, &[0]);
        mem.put_u32(e + 8, OBJECT);
        mem.put_u32(OBJECT, tag.id.0);
        // The game globals for a player's jump: an empty information block
        // until a case sets the penalty.
        mem.put_u32(GLOBALS_CELL, GLOBALS);
        mem.put_u32(GLOBALS + 0x174, PLAYER_INFORMATION);
        mem.put_f32(PLAYER_INFORMATION + 0x84, 0.0);
        let mut s = BipedScene { machine: Machine::new(image, mem, 0x027f), effects: Vec::new() };
        s.machine.mem.watch("object", OBJECT, OBJECT_LEN);
        s
    }

    pub fn set_globals(&mut self, penalty: f32, super_jump: bool) {
        self.machine.mem.put_f32(PLAYER_INFORMATION + 0x84, penalty);
        self.machine.mem.put(SUPER_JUMP, &[super_jump as u8]);
    }

    fn put3(&mut self, off: u32, v: [f32; 3]) {
        for (i, c) in v.iter().enumerate() {
            self.machine.mem.put_f32(OBJECT + off + 4 * i as u32, *c);
        }
    }

    fn get3(&mut self, off: u32) -> [f32; 3] {
        std::array::from_fn(|i| self.machine.mem.f32(OBJECT + off + 4 * i as u32))
    }

    fn byte(&mut self, off: u32) -> u8 {
        let mut b = [0u8];
        self.machine.mem.read_into(OBJECT + off, &mut b);
        b[0]
    }

    fn half(&mut self, off: u32) -> u16 {
        let mut b = [0u8; 2];
        self.machine.mem.read_into(OBJECT + off, &mut b);
        u16::from_le_bytes(b)
    }

    /// Writes every word of `b` the routines read.
    pub fn put(&mut self, b: &Biped) {
        let (f, s) = (&b.frame, &b.state);
        for (off, v) in [
            (at::POSITION, f.position),
            (at::VELOCITY, f.velocity),
            (at::FORWARD, f.forward),
            (at::UP, f.up),
            (at::ANGULAR, f.angular),
            (at::DESIRED_FACING, f.desired_facing),
            (at::THROTTLE, f.throttle),
            (at::NORMAL, s.normal),
        ] {
            self.put3(off, v);
        }
        let m = &mut self.machine.mem;
        let flags = m.u32(OBJECT + at::OBJECT_FLAGS);
        m.put_u32(OBJECT + at::OBJECT_FLAGS, (flags & !(1 << 5)) | (u32::from(f.at_rest) << 5));
        m.put(OBJECT + at::REST_TICKS, &f.rest_ticks.to_le_bytes());
        m.put(OBJECT + at::LIMP, &[if f.limp { 4 } else { 0 }]);
        m.put_u32(OBJECT + at::PARENT, if f.parented { HANDLE } else { u32::MAX });
        m.put_u32(OBJECT + at::ACTORS, f.actors[0]);
        m.put_u32(OBJECT + at::ACTORS + 4, f.actors[1]);
        m.put_u32(OBJECT + at::UNIT_FLAGS, f.unit_flags);
        m.put_u32(OBJECT + at::CONTROL_FLAGS, f.control_flags);
        m.put_u32(OBJECT + at::PLAYER, f.player);
        m.put(OBJECT + at::ANIMATION_TURN, &[f.animation_turn as u8]);
        m.put(OBJECT + at::ANIMATION_STATE, &[f.animation_state]);
        m.put_f32(OBJECT + at::STUN, f.stun);
        m.put_u32(OBJECT + at::FLAGS, s.flags);
        m.put(OBJECT + at::TURN_MODE, &[s.turn_mode]);
        m.put_u32(OBJECT + at::GROUND, s.ground);
        m.put(OBJECT + at::AIRBORNE_TICKS, &[s.airborne_ticks]);
        m.put(OBJECT + at::STATE_TICKS, &[s.state_ticks]);
        m.put(OBJECT + at::LANDING, &[s.landing]);
        m.put(OBJECT + at::ACTION, &s.action.to_le_bytes());
        m.put_f32(OBJECT + at::BANK, s.bank);
    }

    /// Reads every word back.
    pub fn get(&mut self) -> Biped {
        let mut frame = Frame {
            position: self.get3(at::POSITION),
            velocity: self.get3(at::VELOCITY),
            forward: self.get3(at::FORWARD),
            up: self.get3(at::UP),
            angular: self.get3(at::ANGULAR),
            desired_facing: self.get3(at::DESIRED_FACING),
            throttle: self.get3(at::THROTTLE),
            ..Frame::default()
        };
        let normal = self.get3(at::NORMAL);
        frame.at_rest = self.machine.mem.u32(OBJECT + at::OBJECT_FLAGS) & (1 << 5) != 0;
        frame.rest_ticks = self.half(at::REST_TICKS);
        frame.limp = self.byte(at::LIMP) & 4 != 0;
        frame.parented = self.machine.mem.u32(OBJECT + at::PARENT) != u32::MAX;
        frame.actors = [self.machine.mem.u32(OBJECT + at::ACTORS), self.machine.mem.u32(OBJECT + at::ACTORS + 4)];
        frame.unit_flags = self.machine.mem.u32(OBJECT + at::UNIT_FLAGS);
        frame.control_flags = self.machine.mem.u32(OBJECT + at::CONTROL_FLAGS);
        frame.player = self.machine.mem.u32(OBJECT + at::PLAYER);
        frame.animation_turn = self.byte(at::ANIMATION_TURN) as i8;
        frame.animation_state = self.byte(at::ANIMATION_STATE);
        frame.stun = self.machine.mem.f32(OBJECT + at::STUN);
        let state = BipedState {
            flags: self.machine.mem.u32(OBJECT + at::FLAGS),
            turn_mode: self.byte(at::TURN_MODE),
            ground: self.machine.mem.u32(OBJECT + at::GROUND),
            airborne_ticks: self.byte(at::AIRBORNE_TICKS),
            state_ticks: self.byte(at::STATE_TICKS),
            landing: self.byte(at::LANDING),
            action: self.half(at::ACTION),
            bank: self.machine.mem.f32(OBJECT + at::BANK),
            normal,
            ..BipedState::default()
        };
        Biped { frame, state }
    }

    fn call(&mut self, entry: u32, args: &[u32], regs: &[(usize, u32)]) -> Result<u32, String> {
        let mut effects = std::mem::take(&mut self.effects);
        let res = self.machine.call(entry, args, regs, &mut |pc, cpu, mem| match pc {
            EFFECT => {
                let esp = cpu.gpr[4];
                effects.push(mem.u32(esp + 8) as u16);
                Hook::Answer { eax: 0, pop: 8, st0: None }
            }
            ACTOR_JUMP => panic!("0x157fb0 reached: the case's biped has no actor"),
            _ => Hook::Run,
        });
        self.effects = effects;
        res
    }

    /// `0x478d0` for the biped.
    pub fn orient(&mut self) -> Result<(), String> {
        self.call(ORIENT, &[], &[(0, HANDLE)]).map(|_| ())
    }

    /// `0x48090` for the biped with the requests `0x4c980` starts it with;
    /// the requests it leaves.
    pub fn facing(&mut self, requests: [u8; 2]) -> Result<[u8; 2], String> {
        self.machine.mem.put(REQUESTS, &requests);
        self.call(FACING, &[HANDLE, REQUESTS], &[])?;
        let mut out = [0u8; 2];
        self.machine.mem.read_into(REQUESTS, &mut out);
        Ok(out)
    }

    /// `0x4b170` for the biped: whether it launched (`al`).
    pub fn jump(&mut self) -> Result<bool, String> {
        self.call(JUMP, &[HANDLE], &[]).map(|eax| eax & 0xff != 0)
    }

    /// The object offsets the routines read and wrote, outside the words
    /// [`BipedScene::put`] writes: what the port's frame does not carry.
    pub fn unknown_touches(&self) -> Vec<String> {
        let known: &[(u32, u32)] = &[
            (0x00, 4),
            (at::OBJECT_FLAGS, 4),
            (at::POSITION, 0x3c),
            (at::REST_TICKS, 2),
            (at::LIMP, 1),
            (at::PARENT, 4),
            (at::ACTORS, 8),
            (at::UNIT_FLAGS, 4),
            (at::CONTROL_FLAGS, 4),
            (at::PLAYER, 4),
            (at::DESIRED_FACING, 12),
            (at::THROTTLE, 12),
            (at::ANIMATION_TURN, 1),
            (at::ANIMATION_STATE, 1),
            (at::STUN, 4),
            (at::FLAGS, 4),
            (at::TURN_MODE, 1),
            (at::GROUND, 4),
            (at::AIRBORNE_TICKS, 2),
            (at::LANDING, 1),
            (at::ACTION, 2),
            (at::BANK, 4),
            (at::NORMAL, 12),
        ];
        let inside = |off: u32, len: u32| known.iter().any(|(k, n)| off >= *k && off + len <= k + n);
        let w = &self.machine.mem.watches[0];
        let mut out = Vec::new();
        for (what, set) in [("read", &w.reads), ("write", &w.writes)] {
            for (off, len) in set.iter() {
                if !inside(*off, *len) {
                    out.push(format!("{what} +{off:#x} ({len})"));
                }
            }
        }
        out
    }
}
