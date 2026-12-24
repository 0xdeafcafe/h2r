use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Rng, Tick};

use super::*;
use crate::entry::{Args, Reg, Ret};
use crate::records::Squad;
use crate::tags_l2::{CharImage, RawBlock};
use crate::x::{Host, HostFuture, Stores};
use crate::{Ai, AiTags, Nav};

const CHAR: u32 = 0xe001_0007;
const PARENT: u32 = 0xe001_0008;

#[derive(Clone)]
struct Call {
    addr: u32,
    args: Args,
}

/// A host that answers every callout from a table, records it, and reads and writes a flat guest memory.
#[derive(Default)]
struct Stub {
    held: bool,
    mem: HashMap<u32, u8>,
    calls: Vec<Call>,
    rets: HashMap<u32, VecDeque<u32>>,
    /// What a callee does to the AI's store, by address.
    hook: Option<fn(u32, &Args, &mut Ai)>,
    /// What a callee writes into the blocks it was given, by address.
    fill: Option<fn(u32, &mut Args)>,
}

impl Host for Stub {
    fn behaviour_held(&mut self, _: u32) -> bool {
        self.held
    }

    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(Call { addr, args: args.clone() });
        if let Some(hook) = self.hook {
            hook(addr, args, st.ai);
        }
        if let Some(fill) = self.fill {
            fill(addr, args);
        }
        let ret = self.rets.get_mut(&addr).and_then(|q| if q.len() > 1 { q.pop_front() } else { q.front().copied() }).unwrap_or(0);
        Box::pin(async move { Ret::eax(ret) })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.mem.get(&(addr + i as u32)).copied().unwrap_or(0);
        }
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(addr + i as u32, *b);
        }
    }
}

struct World {
    ai: Ai,
    objects: crate::Objects,
    players: crate::Players,
    game: crate::Game,
    rng: Rng,
    tick: Tick,
    tags: AiTags,
    nav: Nav,
    host: Stub,
}

impl World {
    fn new() -> Self {
        let mut game = crate::Game::default();
        game.inputs.engine = Some(sim_game::engine::Env { mode: 1, ..Default::default() });
        let mut ai = Ai::new();
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        Self {
            ai,
            objects: crate::Objects::default(),
            players: crate::Players::default(),
            game,
            rng: Rng::new(1),
            tick: Tick::new(77, 30),
            tags: AiTags::default(),
            nav: Nav::default(),
            host: Stub::default(),
        }
        .with_guest_tag()
    }

    /// The tests' own character tag is in guest memory with no parent, so a walk of its chain ends.
    fn with_guest_tag(mut self) -> Self {
        self.guest_character(CHAR, NONE, 0);
        self
    }

    fn cx(&mut self) -> AiCx<'_> {
        AiCx {
            ai: &mut self.ai,
            objects: &mut self.objects,
            players: &self.players,
            game: &self.game,
            rng: &mut self.rng,
            tick: self.tick,
            tags: &self.tags,
            nav: &self.nav,
            host: &mut self.host,
        }
    }

    fn put32(&mut self, at: u32, v: u32) {
        self.host.write_mem(at, &v.to_le_bytes());
    }

    fn put16(&mut self, at: u32, v: u16) {
        self.host.write_mem(at, &v.to_le_bytes());
    }

    fn put8(&mut self, at: u32, v: u8) {
        self.host.write_mem(at, &[v]);
    }

    /// The tag `character` in guest memory as `1e4990`'s port reads it (the tag index at `[0x4e3b44]`, 16 bytes a tag,
    /// the definition at `+8`; the definition's parent at `+8`, block `+0x34`'s count and first element at `+0x34`, `+0x38`).
    fn guest_character(&mut self, character: u32, parent: u32, count_34: u32) {
        let mut index = self.get32(0x004e_3b44);
        if index == 0 {
            index = 0x0100_0000;
            self.put32(0x004e_3b44, index);
        }
        let entry = index + ((character & 0xffff) << 4) + 8;
        let mut def = self.get32(entry);
        if def == 0 {
            def = 0x0200_0000 + (character & 0xffff) * 0x100;
            self.put32(entry, def);
        }
        self.put32(def + 8, parent);
        self.put32(def + 0x34, count_34);
        self.put32(def + 0x38, def + 0x80);
    }

    fn get32(&mut self, at: u32) -> u32 {
        let mut b = [0u8; 4];
        self.host.read_mem(at, &mut b);
        u32::from_le_bytes(b)
    }

    /// The tag `character` as a character with the blocks `blocks` (by count offset: element bytes), all other
    /// character blocks empty.
    fn character(&mut self, character: u32, parent: u32, blocks: &[(u32, u32, Vec<u8>)]) {
        let mut map = BTreeMap::new();
        for &(off, stride) in crate::tags_l2::CHAR_BLOCKS {
            map.insert(off, RawBlock { count: 0, stride, data: Vec::new() });
        }
        for (off, count, data) in blocks {
            let stride = map[off].stride;
            map.insert(*off, RawBlock { count: *count as i32, stride, data: data.clone() });
        }
        let flags = blocks.iter().find(|b| b.0 == 0x34).map(|b| le32(&b.2, 0));
        self.guest_character(character, parent, blocks.iter().find(|b| b.0 == 0x34).map_or(0, |b| b.1));
        self.tags.l2 = std::mem::take(&mut self.tags.l2).with_char(character, CharImage { parent, blocks: map });
        // The typed view the actors' own code (`1e3b60`, `1e1a00`) reads.
        let typed = crate::tags::CharacterTag { parent, general_flags: flags, ..Default::default() };
        self.tags = std::mem::take(&mut self.tags).with_character(character, typed);
    }

    fn object(&mut self, body: &[(u32, u32)]) -> u32 {
        let mut bytes = vec![0u8; 0x400];
        bytes[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
        bytes[0x12c..0x130].copy_from_slice(&NONE.to_le_bytes());
        bytes[0x212..0x214].fill(0xff); // Neither hand holds a weapon.
        for &(at, v) in body {
            bytes[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
        }
        let record = ObjectRecord { body_size: 0x400, body: bytes, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn addrs(&self) -> Vec<u32> {
        self.host.calls.iter().map(|c| c.addr).collect()
    }

    fn call(&self, addr: u32) -> Call {
        self.host.calls.iter().find(|c| c.addr == addr).unwrap_or_else(|| panic!("no call of {addr:#x}")).clone()
    }

    fn ret(&mut self, addr: u32, values: &[u32]) {
        self.host.rets.insert(addr, values.iter().copied().collect());
    }
}

/// Drives a future that never suspends (the stub answers at once).
fn run<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// The element of a `+0x34` block: the flags, and the kind word at `+4`.
fn block34(flags: u32, word4: i16) -> (u32, u32, Vec<u8>) {
    let mut e = vec![0u8; 12];
    e[0..4].copy_from_slice(&flags.to_le_bytes());
    e[4..6].copy_from_slice(&word4.to_le_bytes());
    (0x34, 1, e)
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

#[test]
fn a_new_actor_is_set_up_like_a_fresh_one() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(0b1000, 3)]);
    w.ai.word_4686c4 = 9;
    let h = run(actor_new(&mut w.cx(), CHAR));
    assert_ne!(h, NONE);
    let a = w.ai.actors.get(Handle::from_raw(h)).expect("live");
    assert_eq!((a.character(), a.o4(), a.o7(), a.unit(), a.other(), a.squad()), (CHAR, 3, 0, NONE, NONE, NONE));
    assert_eq!((a.o8(), a.active(), a.update_level(), a.level2(), a.team()), (1, 0, 3, 1, 0));
    assert_eq!((a.o3e(), le32(&a.bytes, 0x4c)), (9, 77), "the word of `[0x4686c4]` and the game tick");
    assert_eq!(le16(&a.bytes, 0x2f4), 300, "ten ticks a rate unit");
    assert_eq!((a.stack_top(), a.layer_behaviour(0)), (0, 1));
    assert_eq!(le32(&a.bytes, 0x98), 77);
    assert_eq!(f32::from_bits(le32(&a.bytes, 0x6e0)), 1.0, "the forward vector");
    assert_eq!(f32::from_bits(le32(&a.bytes, 0x710)), 1.0);
    assert_eq!(w.ai.script_globals.o6(), 1, "bit 3 of the flags raises the count");
    assert!(w.addrs().is_empty());
}

#[test]
fn a_mounted_character_starts_behaviour_0x72() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(0b11, 3)]);
    let h = run(actor_new(&mut w.cx(), CHAR));
    assert_eq!(w.ai.actors.get(Handle::from_raw(h)).unwrap().layer_behaviour(0), 0x72);
    let a = w.ai.actors.get(Handle::from_raw(h)).expect("live");
    assert_eq!((a.o7(), le16(&a.bytes, 0x229) as u8), (1, 1), "bit 0 is o7 and bit 1 the byte at +0x229");
    assert_eq!(w.ai.script_globals.o6(), 0);
}

#[test]
fn a_character_without_a_block_reads_the_null_page() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[]);
    let h = run(actor_new(&mut w.cx(), CHAR));
    let a = w.ai.actors.get(Handle::from_raw(h)).expect("live");
    assert_eq!((a.o4(), a.o7()), (0, 0));
}

#[test]
fn the_block_comes_from_the_parent_chain() {
    let mut w = World::new();
    w.character(CHAR, PARENT, &[]);
    w.character(PARENT, NONE, &[block34(1, 7)]);
    let h = run(actor_new(&mut w.cx(), CHAR));
    assert_eq!(w.ai.actors.get(Handle::from_raw(h)).expect("live").o4(), 7);
}

#[test]
fn no_character_or_no_room_is_none() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(0, 0)]);
    assert_eq!(run(actor_new(&mut w.cx(), NONE)), NONE);
    assert!(w.host.calls.is_empty());
    for _ in 0..w.ai.actors.capacity() {
        w.ai.actors.alloc(Actor::default()).expect("room");
    }
    assert_eq!(run(actor_new(&mut w.cx(), CHAR)), NONE, "the array is full: the limit is the pool's capacity");
}

#[test]
fn a_unit_attaches_to_an_actor_and_the_unit_is_taken_up() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(0, 0)]);
    let unit = w.object(&[]);
    let actor = Handle::from_raw(run(actor_new(&mut w.cx(), CHAR)));
    w.host.calls.clear();
    run(actor_attach_unit(&mut w.cx(), actor, unit));
    assert_eq!(w.ai.actors.get(actor).expect("live").unit(), unit);
    assert_eq!(w.objects.at_slot_of(unit).expect("live").1.field(foreign::BODY_12C_WORD), actor.raw());
    assert_eq!(w.addrs(), [0xcbf60]);
    assert_eq!(&w.call(0xcbf60).args.stack[..2], &[unit, 1]);
    w.host.calls.clear();
    run(actor_attach_unit(&mut w.cx(), actor, unit));
    assert!(w.host.calls.is_empty(), "the same pair again does nothing");
}

#[test]
fn an_actor_with_a_unit_lets_it_go_first() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(0, 0)]);
    let (old, new) = (w.object(&[]), w.object(&[]));
    let actor = Handle::from_raw(run(actor_new(&mut w.cx(), CHAR)));
    run(actor_attach_unit(&mut w.cx(), actor, old));
    w.host.calls.clear();
    run(actor_attach_unit(&mut w.cx(), actor, new));
    assert_eq!(w.addrs(), [0xcbf60, 0xcbf60]);
    assert_eq!(&w.host.calls[0].args.stack[..2], &[old, 0]);
    assert_eq!(&w.host.calls[1].args.stack[..2], &[new, 1]);
    assert_eq!(w.objects.at_slot_of(old).unwrap().1.field(foreign::BODY_12C_WORD), NONE);
    assert_eq!(w.objects.at_slot_of(new).unwrap().1.field(foreign::BODY_12C_WORD), actor.raw());
    assert_eq!(w.ai.actors.get(actor).expect("live").unit(), new);
}

fn unit_actor_world() -> World {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(0, 3)]);
    w.tags = w.tags.with_bsp(vec![0xff], vec![]);
    w.ret(0xcbd50, &[NONE]);
    w
}

fn swarm_world() -> World {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(1, 3)]);
    w
}

#[test]
fn a_swarm_actor_is_placed_on_its_swarm_with_the_team_of_its_kind() {
    let mut w = swarm_world();
    w.host.hook = Some(|addr, args, ai| {
        if addr == 0x28e090 {
            ai.actors.get_mut(Handle::from_raw(args.stack(0))).unwrap().set_other(args.stack(1));
        }
    });
    let h = run(actor_create_internal(&mut w.cx(), NONE, CHAR, NONE, 5, 0));
    assert_ne!(h, NONE);
    assert_eq!(w.addrs(), [0x28e090, 0x203f60, 0x290bf0, 0x28f8d0]);
    assert_eq!(&w.call(0x28e090).args.stack[..2], &[h, 5]);
    assert_eq!(w.call(0x203f60).args.regs[Reg::Ecx as usize], h, "no squad");
    let team = w.call(0x290bf0).args;
    assert_eq!((team.eax(), team.esi() as u16), (5, 3), "swarm in eax, team in si");
    let a = w.ai.actors.get(Handle::from_raw(h)).expect("live");
    assert_eq!(a.team(), 3, "the table's word for kind 3");
    assert_eq!(a.update_level(), 3, "not a lead");

    w.host.calls.clear();
    run(crate::x::ai::actor_set_team(&mut w.cx(), Handle::from_raw(h), 0x80fe));
    assert_eq!(w.addrs(), [0x290bf0]);
    let team = w.call(0x290bf0).args;
    assert_eq!((team.eax(), team.esi() as u16), (5, 0x80fe));
    assert_eq!(w.ai.actors.get(Handle::from_raw(h)).unwrap().team() as u16, 0x80fe);
}

#[test]
fn a_lead_actor_updates_every_tick() {
    let mut w = swarm_world();
    let h = run(actor_create_internal(&mut w.cx(), NONE, CHAR, NONE, 5, 1));
    assert_eq!(w.ai.actors.get(Handle::from_raw(h)).expect("live").update_level(), 0);
}

#[test]
fn nothing_to_place_on_or_no_character_is_none() {
    let mut w = swarm_world();
    assert_eq!(run(actor_create_internal(&mut w.cx(), NONE, CHAR, NONE, NONE, 0)), NONE);
    assert_eq!(run(actor_create_internal(&mut w.cx(), NONE, NONE, NONE, 5, 0)), NONE);
    assert_eq!(run(actor_create(&mut w.cx(), NONE, CHAR, NONE, 0)), NONE);
    assert_eq!(run(actor_create(&mut w.cx(), NONE, NONE, 0, 0)), NONE);
    assert!(w.host.calls.is_empty());
    assert_eq!(w.ai.actors.len(), 0);
}

#[test]
fn a_damage_notice_restarts_only_the_first_flagged_live_timer() {
    for (mode, count, repeats, period, restart) in [
        (1, 3, 1, 0x80ab, true),
        (2, 3, 1, 0x80ab, false),
        (1, 0xffff, 1, 0x80ab, false),
        (1, 1, 1, 0x80ab, false),
        (1, 3, 0, 0x80ab, false),
        (1, 3, 0xffff, 0x80ab, false),
        (1, 3, 1, 0xffff, false),
    ] {
        let mut w = World::new();
        w.game.inputs.engine.as_mut().unwrap().mode = mode;
        let actor = w.ai.actors.alloc(crate::records::Actor::default()).unwrap();
        let hurt = w.object(&[(0x12c, actor.raw()), (0x138, 1)]);
        let source = w.object(&[(0x138, 2), (0x248, NONE), (0x24c, NONE)]);
        w.ret(0xbadc0, &[1]);
        // The game snapshot is empty. The live table has the opposite direction,
        // then the matching reversed row and a later eligible duplicate.
        w.put32(0x4f55ec, 0x4000);
        w.put16(0x4000, count);
        for (row, teams, flag) in [(0x4004, 0x0001_0002, 8), (0x4018, 0x0002_0001, 8), (0x402c, 0x0001_0002, 9)] {
            w.put32(row, teams);
            w.put16(row + 6, 50);
            w.put8(row + flag, 1);
            w.put32(row + 0xc, 0x1234_0002);
            w.put32(row + 0x10, 0x8765_4321);
        }
        w.put16(0x4018 + 6, period);
        w.put16(0x4018 + 0xc, repeats);
        let mut expected = w.host.mem.clone();
        if restart {
            expected.insert(0x4018 + 0xe, 0xab);
            expected.insert(0x4018 + 0xf, 0x80);
        }
        run(crate::notices::ai_handle_damage(&mut w.cx(), hurt, source, 1, 0.5, 0, false));
        assert_eq!(w.addrs(), [0xbadc0]);
        assert_eq!(w.host.mem, expected);
    }
}

#[test]
fn a_unit_actor_samples_all_fourteen_position_words() {
    let mut w = unit_actor_world();
    w.host.fill = Some(|addr, args| match addr {
        0xb8d30 if args.stack(1) == 0x0400_0095 => {
            args.mem[0].as_mut().unwrap().words[24..27].copy_from_slice(&[1, 2, 3]);
        }
        0xba1d0 => args.mem[0].as_mut().unwrap().words[..3].copy_from_slice(&[11, 12, 13]),
        _ => {}
    });
    let unit = w.object(&[
        (0x28, 10), (0x2c, 0x0001_0000),
        (0x64, 4), (0x68, 5), (0x6c, 6), (0x70, 7), (0x74, 8), (0x78, 9),
    ]);
    let h = run(actor_create(&mut w.cx(), NONE, CHAR, unit, 0));
    let a = w.ai.actors.get(Handle::from_raw(h)).unwrap();
    let block: [u32; 14] = std::array::from_fn(|i| le32(&a.bytes, 0x22c + 4 * i));
    assert_eq!(block, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0x0001_0000, 11, 12, 13]);
    assert!(!w.addrs().contains(&0x1e3a00));
}

#[test]
fn a_unit_actor_takes_its_squad_and_team_and_gives_the_squad_a_team_byte() {
    let mut w = unit_actor_world();
    for _ in 0..6 {
        w.ai.squads.alloc(Squad::default()).expect("room");
    }
    let salt = u32::from(w.ai.squads.handle_at(5).expect("live").salt());
    // The scenario's squad 5 names team 9 at `+0x24`.
    w.put32(0x4e0350, 0x1000);
    w.put32(0x1000 + 0x164, 0x2000);
    w.put16(0x2000 + 5 * 0x74 + 0x24, 9);
    let unit = w.object(&[(0x138, 4)]);
    let h = run(actor_create(&mut w.cx(), 5, CHAR, unit, 0));
    assert_ne!(h, NONE);
    let join = w.call(0x203d70);
    assert_eq!(&join.args.stack[..3], &[h, salt << 16 | 5, 0], "an unsalted squad takes its slot's salt");
    assert_eq!(w.ai.actors.get(Handle::from_raw(h)).unwrap().team(), 9, "the scenario squad's team comes first");
    assert_eq!(w.objects.at_slot_of(unit).unwrap().1.field(foreign::UNIT_TEAM_138), 9);
    assert!(!w.addrs().contains(&0x1e1150));
    let record = w.ai.squads.get(w.ai.squads.handle_at(5).expect("live")).expect("live");
    assert_eq!(record.o76(), 9, "the squad takes the actor's team byte");
}

#[test]
fn the_team_falls_back_to_the_units_then_the_kind() {
    for (team, expected) in [(4, 4), (0, 3), (0xffff, 3), (0xfffe, -2)] {
        let mut w = unit_actor_world();
        let unit = w.object(&[(0x138, 0x1234_0000 | team)]);
        let h = run(actor_create(&mut w.cx(), NONE, CHAR, unit, 0));
        assert_eq!(w.ai.actors.get(Handle::from_raw(h)).unwrap().team(), expected, "team {team:#x}");
        let body = w.objects.at_slot_of(unit).unwrap().1;
        assert_eq!(le32(&body.body, 0x138), 0x1234_0000 | u32::from(expected as u16));
        assert!(!w.addrs().contains(&0x1e1150));
    }
}

#[test]
fn a_squad_with_a_team_byte_keeps_it() {
    let mut w = unit_actor_world();
    let h = w.ai.squads.alloc(Squad::default()).expect("room");
    w.ai.squads.get_mut(h).expect("live").set_o76(2);
    let unit = w.object(&[]);
    run(actor_create(&mut w.cx(), h.raw(), CHAR, unit, 0));
    assert_eq!(w.ai.squads.get(h).expect("live").o76(), 2);
}

/// What the callee does that ends a placement: the actor is left without its `+0x254`.
fn unplaceable(addr: u32, _args: &Args, ai: &mut Ai) {
    if addr == 0x28f8d0 {
        let h = ai.actors.handle_at(0).expect("the actor");
        ai.actors.get_mut(h).expect("live").set_o254(-1);
    }
}

#[test]
fn an_actor_without_a_place_is_deleted_again() {
    let mut w = swarm_world();
    w.host.hook = Some(unplaceable);
    assert_eq!(run(actor_create_internal(&mut w.cx(), NONE, CHAR, NONE, 5, 0)), NONE);
    assert_eq!(w.ai.actors.len(), 0, "`1e1a00` freed it");
}

fn ranges_of(floats: [f32; 4], difficulty: i16, doubled: bool) -> (f32, f32) {
    let mut e = vec![0u8; 0x70];
    for (i, f) in floats.iter().enumerate() {
        e[4 + 4 * i..8 + 4 * i].copy_from_slice(&f.to_bits().to_le_bytes());
    }
    ranges(&e, difficulty, doubled)
}

#[test]
fn the_ranges_follow_the_difficulty() {
    let all = [1.0, 2.0, 5.0, 7.0];
    assert_eq!(ranges_of(all, 0, false), (1.0, 2.0));
    assert_eq!(ranges_of(all, 1, false), (1.0, 2.0));
    assert_eq!(ranges_of(all, 3, false), (5.0, 7.0), "the hard words");
    assert_eq!(ranges_of(all, 2, false), ((1.0 + 5.0) * 0.5, (7.0 + 2.0) * 0.5), "the means");
    assert_eq!(ranges_of([1.0, 2.0, 0.0, 0.0], 3, false), (1.0, 2.0), "neither above 0: the base words");
    assert_eq!(ranges_of([1.0, 2.0, 0.0, 0.0], 2, false), (1.0, 2.0));
    assert_eq!(ranges_of([1.0, 2.0, 0.0, 4.0], 3, false), (0.0, 4.0), "either above 0 takes both");
    assert_eq!(ranges_of(all, 0, true), (2.0, 4.0), "the skull doubles them");
    assert!(ranges_of([1.0, 2.0, f32::NAN, 0.0], 3, false).0.is_nan(), "an unordered word counts as above 0");
}

/// A character with a block at `+0x3c` of one element, the floats at `+4`, `+8`, `+0xc` and `+0x10`.
fn range_character(w: &mut World, floats: [f32; 4], flags: u32) {
    let mut e = vec![0u8; 0x70];
    for (i, f) in floats.iter().enumerate() {
        e[4 + 4 * i..8 + 4 * i].copy_from_slice(&f.to_bits().to_le_bytes());
    }
    w.character(CHAR, NONE, &[block34(flags, 0), (0x3c, 1, e)]);
}

#[test]
fn a_unit_is_given_its_ranges_in_the_campaign_by_difficulty() {
    let mut w = World::new();
    range_character(&mut w, [1.0, 2.0, 5.0, 7.0], 0);
    w.put32(0x4e6948, 0x3000);
    w.put16(0x3000 + 0x132, 3);
    run(actor_customize_unit(&mut w.cx(), NONE, CHAR, 0x77, NONE, -1));
    let c = w.call(0xd5c90);
    assert_eq!(c.args.regs[Reg::Ecx as usize], 0x77);
    let first = c.args.mem.iter().flatten().find(|m| m.at == crate::entry::Slot::Reg(Reg::Edi)).expect("edi block");
    let second = c.args.mem.iter().flatten().find(|m| m.at == crate::entry::Slot::Reg(Reg::Ebx)).expect("ebx block");
    assert_eq!((f32::from_bits(first.words[0]), f32::from_bits(second.words[0])), (5.0, 7.0));
}

#[test]
fn a_unit_with_no_range_above_zero_is_left_alone() {
    let mut w = World::new();
    range_character(&mut w, [0.0, -1.0, 0.0, 0.0], 0);
    run(actor_customize_unit(&mut w.cx(), NONE, CHAR, 0x77, NONE, -1));
    assert!(w.host.calls.is_empty());
}

#[test]
fn the_primary_weapon_is_made_and_taken_or_released() {
    let mut w = World::new();
    range_character(&mut w, [0.0; 4], 0);
    w.ret(0xb7b40, &[0x4444]);
    w.ret(0xcd0c0, &[1]);
    run(actor_customize_unit(&mut w.cx(), 0x9001, CHAR, 0x77, NONE, -1));
    assert_eq!(w.addrs(), [0xccff0, 0xb7930, 0xb7b40, 0xcd0c0]);
    assert_eq!(&w.call(0xb7930).args.stack[..3], &[0x9001, 0x77, 0]);
    assert_eq!(&w.call(0xcd0c0).args.stack[..3], &[0x77, 0x4444, 1]);
    let mut w = World::new();
    range_character(&mut w, [0.0; 4], 0);
    w.ret(0xb7b40, &[0x4444]);
    w.ret(0xcd0c0, &[0]);
    run(actor_customize_unit(&mut w.cx(), 0x9001, CHAR, 0x77, NONE, -1));
    assert_eq!(w.addrs(), [0xccff0, 0xb7930, 0xb7b40, 0xcd0c0, 0xb8540], "refused: released");
    let mut w = World::new();
    range_character(&mut w, [0.0; 4], 0);
    w.ret(0xb7b40, &[NONE]);
    run(actor_customize_unit(&mut w.cx(), 0x9001, CHAR, 0x77, NONE, -1));
    assert_eq!(w.addrs(), [0xccff0, 0xb7930, 0xb7b40], "no weapon made");
}

#[test]
fn the_secondary_weapon_tries_mode_5_first_when_the_character_says_so() {
    for (flags, takes, want) in [
        (4u32, vec![1u32], vec![0xb7930, 0xb7b40, 0xcd0c0]),
        (4, vec![0, 1], vec![0xb7930, 0xb7b40, 0xcd0c0, 0xcd0c0]),
        (4, vec![0, 0], vec![0xb7930, 0xb7b40, 0xcd0c0, 0xcd0c0, 0xb8540]),
        (0, vec![1], vec![0xb7930, 0xb7b40, 0xcd0c0]),
        (0, vec![0], vec![0xb7930, 0xb7b40, 0xcd0c0, 0xb8540]),
    ] {
        let mut w = World::new();
        range_character(&mut w, [0.0; 4], flags);
        w.ret(0xb7b40, &[0x4444]);
        w.ret(0xcd0c0, &takes);
        run(actor_customize_unit(&mut w.cx(), NONE, CHAR, 0x77, 0x9002, -1));
        assert_eq!(w.addrs(), want, "flags {flags}, takes {takes:?}");
        let modes: Vec<u32> = w.host.calls.iter().filter(|c| c.addr == 0xcd0c0).map(|c| c.args.stack[2]).collect();
        let first = if flags == 4 { 5 } else { 1 };
        assert_eq!(modes[0], first);
    }
}

#[test]
fn grenades_are_drawn_between_the_keys_low_and_high_words() {
    let mut w = World::new();
    range_character(&mut w, [0.0; 4], 0);
    let grenade = crate::tags::CharBlock3c { s34: 2, s36: 4, f38: 1.0 };
    w.tags = std::mem::take(&mut w.tags).with_character(CHAR, crate::tags::CharacterTag { grenades: vec![(6, grenade)], ..Default::default() });
    let mut shadow = Rng::new(1);
    let r = shadow.next_u32() >> 16;
    let want = ((((4 + 1) - 2) * r) >> 16) + 2;
    run(actor_customize_unit(&mut w.cx(), NONE, CHAR, 0x77, NONE, 6));
    let c = w.call(0xcccd0);
    assert_eq!((c.args.regs[Reg::Eax as usize], c.args.regs[Reg::Edx as usize], c.args.stack[0]), (0x77, 6, want));
    assert!((2..=4).contains(&want));
    assert_eq!(w.rng.next_u32(), shadow.next_u32(), "one draw");
    // A key the character has no grenades for draws nothing.
    let mut w = World::new();
    range_character(&mut w, [0.0; 4], 0);
    w.tags = std::mem::take(&mut w.tags).with_character(CHAR, crate::tags::CharacterTag::default());
    run(actor_customize_unit(&mut w.cx(), NONE, CHAR, 0x77, NONE, 6));
    assert!(w.host.calls.is_empty());
    assert_eq!(w.rng.next_u32(), Rng::new(1).next_u32());
}

fn element(dword: u32, ty: i16) -> [u8; 12] {
    let mut e = [0u8; 12];
    e[0..4].copy_from_slice(&dword.to_le_bytes());
    e[4..6].copy_from_slice(&ty.to_le_bytes());
    e
}

fn variants(w: &mut World, rows: &[(u32, i16)]) {
    let data: Vec<u8> = rows.iter().flat_map(|&(d, t)| element(d, t)).collect();
    w.character(CHAR, NONE, &[(0x2c, rows.len() as u32, data)]);
}

/// An actor of `CHAR` whose unit has the variant byte `ty`.
fn actor_of_type(w: &mut World, ty: i8) {
    let unit = w.object(&[]);
    w.objects.at_slot_of(unit).expect("live");
    let h = w.objects.handle_at(unit as u16).expect("live");
    w.objects.get_mut(h).expect("live").set_field(foreign::OBJECT_B1, ty);
    let a = w.ai.actors.alloc(Actor::default()).expect("room");
    let r = w.ai.actors.get_mut(a).expect("live");
    r.set_character(CHAR);
    r.set_unit(unit);
    r.set_active(1);
}

#[test]
fn a_variant_block_of_none_or_one_draws_nothing() {
    let mut w = World::new();
    variants(&mut w, &[]);
    assert_eq!(actor_select_character_variant(&mut w.cx(), CHAR), 0);
    variants(&mut w, &[(0x5151, 9)]);
    assert_eq!(actor_select_character_variant(&mut w.cx(), CHAR), 0x5151);
    assert_eq!(w.rng.next_u32(), Rng::new(1).next_u32());
}

#[test]
fn the_least_used_variant_is_drawn() {
    let mut w = World::new();
    variants(&mut w, &[(0xa0, 0), (0xb0, 1), (0, 2), (0xd0, 1), (0xe0, 0x40), (0xf0, -1)]);
    for ty in [0, 0, 1] {
        actor_of_type(&mut w, ty);
    }
    // The other character's actor is not counted.
    actor_of_type(&mut w, 1);
    let other = w.ai.actors.handle_at(3).expect("live");
    w.ai.actors.get_mut(other).expect("live").set_character(PARENT);
    let mut shadow = Rng::new(1);
    let drawn = (((shadow.next_u32() >> 16) * 2) >> 16) as usize;
    // Type 1 is the least used (one unit); the elements of it are 1 and 3 (the dword 0, type 0x40 and type -1 are passed over).
    assert_eq!(actor_select_character_variant(&mut w.cx(), CHAR), [0xb0, 0xd0][drawn]);
    assert_eq!(w.rng.next_u32(), shadow.next_u32(), "one draw");
}

#[test]
fn variants_tied_at_zero_are_all_candidates_and_an_empty_pick_is_zero() {
    let mut w = World::new();
    variants(&mut w, &[(0xa0, 0), (0xb0, 1)]);
    let mut shadow = Rng::new(1);
    let drawn = (((shadow.next_u32() >> 16) * 2) >> 16) as usize;
    assert_eq!(actor_select_character_variant(&mut w.cx(), CHAR), [0xa0, 0xb0][drawn]);
    let mut w = World::new();
    variants(&mut w, &[(0, 0), (0, 1)]);
    assert_eq!(actor_select_character_variant(&mut w.cx(), CHAR), 0, "every element passed over");
    assert_eq!(w.rng.next_u32(), Rng::new(1).next_u32(), "and no draw");
}

#[test]
fn a_spawn_with_no_block_is_none_without_a_call() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[]);
    assert_eq!(run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0)), NONE);
    assert!(w.host.calls.is_empty());
}

#[test]
fn a_spawn_whose_swarm_cannot_be_made_is_none() {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(1, 3)]);
    w.ret(0x28dab0, &[NONE]);
    assert_eq!(run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0)), NONE);
    assert_eq!(w.addrs(), [0x28dab0]);
    assert_eq!(&w.call(0x28dab0).args.stack[..2], &[CHAR, 0x5000]);
}

#[test]
fn a_swarm_spawn_places_the_actor_on_the_swarm_and_leaves_the_flags_alone() {
    let mut w = swarm_world();
    w.ret(0x28dab0, &[5]);
    // The placement's flag byte `+0x1c`: bit 0 takes the actor's second level.
    w.put8(0x5000 + 0x1c, 1);
    let h = run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    assert_ne!(h, NONE);
    assert_eq!(&w.call(0x28e090).args.stack[..2], &[h, 5]);
    let a = w.ai.actors.get(Handle::from_raw(h)).expect("live");
    assert_eq!(a.level2(), 0);
    assert_eq!(w.host.calls.last().map(|c| c.addr), Some(0xa7b30), "the creation scope is closed with none");
    assert_eq!(w.host.calls.last().expect("a call").args.regs[Reg::Edi as usize], NONE);
}

/// A unit placement: the character's definition at `0x6000` (its unit tag at `+0x10`), the placement at `0x5000`.
fn unit_world() -> (World, u32) {
    let mut w = unit_actor_world();
    for _ in 0..3 {
        w.ai.squads.alloc(Squad::default()).expect("room");
    }
    w.put32(0x4e3b44, 0x7000);
    w.put32(0x7000 + 7 * 16 + 8, 0x6000);
    w.put32(0x6000 + 8, NONE);
    w.put32(0x6000 + 0x10, 0xe0aa_0001);
    w.put32(0x6000 + 0x28, NONE);
    for at in [0x22u32, 0x24] {
        w.put16(0x5000 + at, 0xffff);
    }
    let unit = w.object(&[]);
    w.ret(0xb7b40, &[unit]);
    (w, unit)
}

#[test]
fn a_unit_spawn_places_arms_and_gives_the_unit_its_actor() {
    let (mut w, unit) = unit_world();
    let h = run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    assert_ne!(h, NONE);
    let order = w.addrs();
    let at = |addr| order.iter().position(|&a| a == addr).unwrap_or_else(|| panic!("no call of {addr:#x}"));
    assert!(at(0xb7930) < at(0x11dfb0) && at(0x11dfb0) < at(0xb7b40));
    assert_eq!(&w.call(0xb7930).args.stack[..3], &[0xe0aa_0001, NONE, 0], "the character's unit tag");
    let a = w.ai.actors.get(Handle::from_raw(h)).expect("live");
    assert_eq!(a.unit(), unit);
    assert_eq!(w.objects.at_slot_of(unit).expect("live").1.field(foreign::BODY_12C_WORD), h);
    assert_eq!(w.host.calls.last().map(|c| c.addr), Some(0xa7b30));
    assert_eq!(w.host.calls.last().expect("a call").args.regs[Reg::Edi as usize], unit, "the unit is the creation's object");
}

#[test]
fn the_placements_variant_or_a_pick_goes_in_the_placement() {
    let (mut w, _) = unit_world();
    w.put32(0x5000 + 0x30, 0xe0bb_0002);
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    let made = w.call(0xb7b40).args.mem.iter().flatten().next().cloned().expect("the placement block");
    assert_eq!(made.words[3], 0xe0bb_0002);
    // With none in the placement it is `1e06b0`'s pick of the character's own block.
    let (mut w, _) = unit_world();
    w.character(CHAR, NONE, &[block34(0, 3), (0x2c, 1, element(0x7777, 0).to_vec())]);
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    let made = w.call(0xb7b40).args.mem.iter().flatten().next().cloned().expect("the placement block");
    assert_eq!(made.words[3], 0x7777);
}

#[test]
fn a_unit_that_cannot_be_made_is_none() {
    let (mut w, _) = unit_world();
    w.ret(0xb7b40, &[NONE]);
    assert_eq!(run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0)), NONE);
    assert!(w.ai.actors.handle_at(0).is_none());
}

#[test]
fn the_scenarios_starting_blocks_arm_the_unit() {
    let (mut w, unit) = unit_world();
    // Starts 0 and 1 hold the weapons 0x1111 and 0x2222; the placement names 1 for the primary and 0 for the secondary.
    w.put32(0x4e0350, 0x1000);
    w.put32(0x1000 + 0x98, 2);
    w.put32(0x1000 + 0x9c, 0x2000);
    w.put32(0x2000 + 4, 0x1111);
    w.put32(0x2000 + 40 + 4, 0x2222);
    w.put16(0x5000 + 0x22, 1);
    w.put16(0x5000 + 0x24, 0);
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    let made: Vec<Call> = w.host.calls.iter().filter(|c| c.addr == 0xb7930).cloned().collect();
    assert_eq!(made.len(), 3, "the unit and the two weapons");
    assert_eq!(&made[1].args.stack[..3], &[0x2222, unit, 0]);
    assert_eq!(&made[2].args.stack[..3], &[0x1111, unit, 0]);
    // A start past the count is none.
    let (mut w, _) = unit_world();
    w.put32(0x4e0350, 0x1000);
    w.put32(0x1000 + 0x98, 2);
    w.put16(0x5000 + 0x22, 2);
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    assert_eq!(w.host.calls.iter().filter(|c| c.addr == 0xb7930).count(), 1);
}

#[test]
fn a_placement_with_a_speed_pushes_its_unit_along_its_angles() {
    let (mut w, _) = unit_world();
    w.put32(0x5000 + 0x38, 3.0f32.to_bits());
    w.put32(0x5000 + 0x14, 0.5f32.to_bits());
    w.put32(0x5000 + 0x18, 0.25f32.to_bits());
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    let push = w.call(0x1f34b0);
    assert_eq!(f32::from_bits(push.args.stack[0]), 3.0);
    assert_eq!(push.args.stack[1], NONE);
    let dir = push.args.mem.iter().flatten().find(|m| m.at == crate::entry::Slot::Reg(Reg::Edx)).expect("direction").to_floats::<3>();
    let want = [0.5f64.cos() * 0.25f64.cos(), 0.5f64.sin() * 0.25f64.cos(), 0.25f64.sin()];
    for (got, want) in dir.iter().zip(want) {
        assert!((f64::from(*got) - want).abs() < 1e-6, "{got} vs {want}");
    }
    // No speed, no push.
    let (mut w, _) = unit_world();
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    assert!(!w.addrs().contains(&0x1f34b0));
}

#[test]
fn a_placement_of_kind_two_commands_a_flagged_character() {
    let (mut w, _) = unit_world();
    w.put16(0x5000 + 0x3e, 2);
    let mut e = vec![0u8; 0x24];
    e[0] = 0x20;
    w.character(CHAR, NONE, &[block34(0, 3), (0x5c, 1, e)]);
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    let c = w.call(0xe6900);
    let block = c.args.mem.iter().flatten().next().expect("the command block");
    assert_eq!((block.words[0], block.words[1] as u8), (0x2c, 1));
    // Without the flag nothing is commanded.
    let (mut w, _) = unit_world();
    w.put16(0x5000 + 0x3e, 2);
    w.character(CHAR, NONE, &[block34(0, 3), (0x5c, 1, vec![0u8; 0x24])]);
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    assert!(!w.addrs().contains(&0xe6900));
}

#[test]
fn a_held_placement_holds_its_unit() {
    let (mut w, unit) = unit_world();
    w.put8(0x5000 + 0x1c, 0x10);
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    let c = w.call(0xb9c60);
    assert_eq!((c.args.regs[Reg::Eax as usize], c.args.stack[0]), (unit, 1));
    let (mut w, _) = unit_world();
    run(actor_place(&mut w.cx(), CHAR, NONE, 0x5000, 0));
    assert!(!w.addrs().contains(&0xb9c60));
}

/// `2036c0` answers that the character has a value, 0.3.
fn has_a_value(addr: u32, args: &mut Args) {
    if addr == 0x2036c0 {
        for m in args.mem.iter_mut().flatten() {
            match m.at {
                crate::entry::Slot::Reg(Reg::Esi) => m.words[0] = 1,
                crate::entry::Slot::Reg(Reg::Edi) => m.words[0] = 0.3f32.to_bits(),
                _ => {}
            }
        }
    }
}

fn chain_world() -> World {
    let (mut w, _) = unit_world();
    // The scenario's squad 2 and the character's parent: tag slot 8, its definition at `0x6100`.
    w.put32(0x4e0350, 0x1000);
    w.put32(0x1000 + 0x164, 0x2000);
    w.put16(0x2000 + 2 * 0x74 + 0x30, 0x55);
    w.put32(0x6000 + 0x28, PARENT);
    w.put32(0x7000 + 8 * 16 + 8, 0x6100);
    w.put32(0x6100 + 0x28, NONE);
    w.put32(0x6100 + 0x10, 0xe0cc_0003);
    w.character(PARENT, NONE, &[block34(0, 3)]);
    w.character(CHAR, NONE, &[block34(0, 3)]);
    w
}

#[test]
fn a_squad_steps_the_character_up_its_chain_while_it_says_so() {
    let mut w = chain_world();
    w.host.fill = Some(has_a_value);
    w.ret(0x203900, &[1]);
    run(actor_place(&mut w.cx(), CHAR, 2, 0x5000, 1));
    let c = w.call(0x2036c0);
    assert_eq!((c.args.regs[Reg::Ecx as usize], c.args.stack[0]), (CHAR, 0x55), "the squad's word at +0x30 keys the value");
    let up = w.call(0x203900);
    assert_eq!((up.args.regs[Reg::Ecx as usize], f32::from_bits(up.args.stack[0])), (2, 0.3));
    assert_eq!(w.host.calls.iter().filter(|c| c.addr == 0x2036c0).count(), 1, "the parent has no parent of its own");
    assert_eq!(&w.call(0xb7930).args.stack[..3], &[0xe0cc_0003, NONE, 0], "the unit tag is the parent's");
}

#[test]
fn a_squad_that_says_no_leaves_the_character() {
    let mut w = chain_world();
    w.host.fill = Some(has_a_value);
    w.ret(0x203900, &[0]);
    run(actor_place(&mut w.cx(), CHAR, 2, 0x5000, 1));
    assert_eq!(&w.call(0xb7930).args.stack[..3], &[0xe0aa_0001, NONE, 0]);
    // Without a value the callee's other byte decides, and that is clear.
    let mut w = chain_world();
    run(actor_place(&mut w.cx(), CHAR, 2, 0x5000, 1));
    assert!(!w.addrs().contains(&0x203900));
    assert_eq!(&w.call(0xb7930).args.stack[..3], &[0xe0aa_0001, NONE, 0]);
}

#[test]
fn the_step_up_runs_only_while_the_update_byte_is_set() {
    let mut w = chain_world();
    run(actor_place(&mut w.cx(), CHAR, 2, 0x5000, 0));
    assert!(!w.addrs().contains(&0x2036c0));
}

#[test]
fn the_squads_lead_bit_is_the_actors_lead_flag() {
    let mut w = chain_world();
    w.put32(0x2000 + 2 * 0x74 + 0x20, 1 << 10);
    let h = run(actor_place(&mut w.cx(), CHAR, 2, 0x5000, 0));
    assert_eq!(w.ai.actors.get(Handle::from_raw(h)).expect("live").update_level(), 0, "bit 10 of the squad's flags");
}


/// A spawned actor with one selector (1) and one action (2).
fn behaviour_world() -> (World, Handle) {
    let mut w = World::new();
    w.character(CHAR, NONE, &[block34(0, 3)]);
    w.put32(0x46eeb8 + 4, 0x2000);
    w.put32(0x46eeb8 + 8, 0x2100);
    for (at, id) in [(0x2000, 1), (0x2100, 2)] {
        w.put16(at + 2, id);
        w.put32(at + 4, NONE);
        w.put16(at + 0x20, 0xffff);
    }
    w.put32(0x557c74, 6);
    w.put32(0x2040, 0x3000);
    w.put32(0x2118, 0x3004);
    w.put32(0x2140, 0x3008);
    w.put32(0x4f55f0, 0x5000);
    w.put32(0x5044, 0x6000);
    w.ret(0x3000, &[2]);
    w.ret(0x3004, &[1]);
    w.ret(0x3008, &[1]);
    let actor = Handle::from_raw(run(actor_new(&mut w.cx(), CHAR)));
    crate::behaviour::table::behavior_stimulus_register(&mut w.cx(), actor, [7, 2, 3, 1, 2, 3]);
    (w, actor)
}

#[test]
fn a_selector_carries_the_action_request_into_the_world_layer() {
    use crate::behaviour::table::{action_selection, behavior_update, behavior_control};
    let (mut w, actor) = behaviour_world();
    w.host.fill = Some(|address, args| match address {
        0x3000 => args.mem[0].as_mut().unwrap().words[4] = 42,
        0x3004 => {
            let r = &mut args.mem[0].as_mut().unwrap().words;
            assert_eq!((r[0], r[4]), (2, 42));
            r[3] = 4;
        }
        _ => {}
    });
    w.put32(0x2144, 0x1b7850);
    w.put32(0x2148, 0x1b5fe0);
    run(action_selection(&mut w.cx(), actor));
    run(behavior_update(&mut w.cx(), actor));
    run(behavior_control(&mut w.cx(), actor));
    assert_eq!(w.addrs(), [0x3000, 0x3004, 0x3008]);
    assert_eq!(&w.call(0x3008).args.stack[..2], &[actor.raw(), 0x60d0]);
    let a = w.ai.actors.get(actor).unwrap();
    assert_eq!((a.stack_top(), a.layer_behaviour(1)), (1, 2));
    assert_eq!((le32(&a.bytes, 0xd8), le32(&a.bytes, 0xdc), le32(&a.bytes, 0xe0)), (77, 3, 42));
    assert_eq!(a.bytes[0x484], 1);
    assert_eq!(le16(&a.bytes, 0x1cc), 1);
    assert_eq!((w.get32(0x200c), w.get32(0x210c)), (1, 1));
    w.ret(0x3000, &[0xfffe]);
    run(action_selection(&mut w.cx(), actor));
    assert_eq!(w.addrs(), [0x3000, 0x3004, 0x3008, 0x3000, 0x3008]);
    assert_eq!(le16(&w.ai.actors.get(actor).unwrap().bytes, 0x1c4), 0xffff);
}

#[test]
fn a_refused_child_marks_the_choice_and_retries_the_parent_without_aging() {
    let (mut w, actor) = behaviour_world();
    w.ret(0x3004, &[0]);
    run(crate::behaviour::table::action_selection(&mut w.cx(), actor));
    assert_eq!(w.addrs(), [0x3000, 0x3004, 0x3000]);
    assert_eq!((w.get32(0x2008), w.get32(0x2108)), (1, 1));
    let a = w.ai.actors.get(actor).unwrap();
    assert_eq!((a.stack_top(), a.layer_state(1)), (0, 2));
    assert_eq!(le16(&a.bytes, 0x1cc), 2);
}

#[test]
fn a_campaign_hold_prevents_even_the_selection_stamp() {
    let (mut w, actor) = behaviour_world();
    w.host.held = true;
    run(crate::behaviour::table::action_selection(&mut w.cx(), actor));
    assert!(w.addrs().is_empty());
    assert_eq!((w.get32(0x46f348), w.get32(0x46f34c)), (0, 0));
    assert_eq!(le16(&w.ai.actors.get(actor).unwrap().bytes, 0x1cc), 2);
}

#[test]
fn commands_override_squad_bits_and_intersect_the_targets_style() {
    use crate::behaviour::table::generate_style_vector;
    use crate::records::CommandScript;
    use crate::tags::{CharacterTag, StyleTag};
    let (mut w, actor) = behaviour_world();
    let mut block = vec![0; 0xb4];
    block[4..8].copy_from_slice(&0xabcdu32.to_le_bytes());
    block[12..16].copy_from_slice(&12u32.to_le_bytes());
    w.character(CHAR, NONE, &[block34(0, 3), (0xe4, 1, block)]);
    let style = |bits| StyleTag { behaviours: [bits; 5], ..Default::default() };
    w.tags = std::mem::take(&mut w.tags)
        .with_character(CHAR, CharacterTag { style: 11, ..Default::default() })
        .with_styles(vec![], vec![], vec![(10, style(6)), (11, style(5)), (12, style(3))]);
    let target = w.object(&[(0, 0xabcd)]);
    let mut squad = Squad::default();
    squad.set_behaviours([1; 5]);
    let squad = w.ai.squads.alloc(squad).unwrap();
    let mut script = CommandScript::default();
    script.set_style_tag(10);
    let script = w.ai.command_scripts.alloc(script).unwrap();
    let a = w.ai.actors.get_mut(actor).unwrap();
    a.set_squad(squad.raw());
    a.set_command_script(script.raw());
    a.set_o26c(target);
    a.set_o269(0);
    assert_eq!(generate_style_vector(&mut w.cx(), actor), [1; 5]);
    w.ai.command_scripts.get_mut(script).unwrap().set_style_set(1);
    assert_eq!(generate_style_vector(&mut w.cx(), actor), [2; 5]);
    w.ai.actors.get_mut(actor).unwrap().set_o269(1);
    assert_eq!(generate_style_vector(&mut w.cx(), actor), [4; 5]);
}

#[test]
fn deletion_dispatches_the_selector_event_only_for_a_full_descriptor() {
    let (mut w, actor) = behaviour_world();
    w.put32(0x202c, 0x300c);
    run(crate::x::ai::actor_handle_deleted_object(&mut w.cx(), actor.raw(), 6));
    assert_eq!(w.addrs(), [0x300c]);
    assert_eq!(&w.call(0x300c).args.stack[..3], &[actor.raw(), 0x6090, 6]);

    // A ranking record ends before +0x2c, so those bytes belong to a neighbour.
    w.put16(0x2002, 0);
    w.host.calls.clear();
    run(crate::x::ai::actor_handle_deleted_object(&mut w.cx(), actor.raw(), 7));
    assert!(w.host.calls.is_empty());
}

#[test]
fn a_joint_releases_only_the_references_owned_by_its_layer() {
    use crate::records::Joint;
    let (mut w, actor) = behaviour_world();
    let mut j = Joint::default();
    j.set_o80(7);
    j.set_o84(8);
    j.set_o88(9);
    let joint = w.ai.joints.alloc(j).unwrap();
    let a = w.ai.actors.get_mut(actor).unwrap();
    let layer = a.layer_mut(0);
    layer[0x10..0x14].copy_from_slice(&joint.raw().to_le_bytes());
    layer[0x1c..0x1e].copy_from_slice(&0x33u16.to_le_bytes());
    layer[0x20..0x24].copy_from_slice(&6u32.to_le_bytes());
    layer[0x24..0x28].copy_from_slice(&9u32.to_le_bytes());

    // A removal on either side clears the pair and only bits 0 and 4.
    w.put32(0x202c, 0x1bdfd0);
    run(crate::actor_helpers::actor_handle_deleted_object(&mut w.cx(), actor, 5));
    assert_eq!(w.ai.joints.get(joint).unwrap().o80(), 7);
    run(crate::actor_helpers::actor_handle_deleted_object(&mut w.cx(), actor, 6));
    assert_eq!(w.ai.joints.get(joint).unwrap().o80(), NONE);
    let layer = w.ai.actors.get(actor).unwrap().layer(0);
    assert_eq!((le16(layer, 0x1c), le32(layer, 0x20)), (0x22, NONE));

    w.put32(0x2028, 0x1b4f10);
    run(crate::actors::actor_flush_prop(&mut w.cx(), 9, actor));
    assert_eq!(w.ai.joints.get(joint).unwrap().o88(), NONE);
    assert_eq!(le32(w.ai.actors.get(actor).unwrap().layer(0), 0x24), NONE);

    w.put32(0x2024, 0x257cb0);
    w.ai.joints.get_mut(joint).unwrap().set_o80(7);
    run(crate::actors::actor_handle_deleted_actor(&mut w.cx(), actor, 8));
    let j = w.ai.joints.get(joint).unwrap();
    assert_eq!((j.o80(), j.o84()), (NONE, NONE));
    assert!(w.addrs().is_empty());
}

#[test]
fn the_second_joint_reference_clears_on_reset_only_in_state_one() {
    use crate::records::Joint;
    let (mut w, actor) = behaviour_world();
    let mut j = Joint::default();
    j.set_o84(8);
    let joint = w.ai.joints.alloc(j).unwrap();
    let a = w.ai.actors.get_mut(actor).unwrap();
    a.set_prop_refs(NONE);
    a.layer_mut(0)[0x10..0x14].copy_from_slice(&joint.raw().to_le_bytes());
    w.put32(0x2030, 0x1b68f0);
    run(crate::actors::actor_flush_structure_indices(&mut w.cx(), actor));
    assert_eq!(w.ai.joints.get(joint).unwrap().o84(), 8);
    w.ai.joints.get_mut(joint).unwrap().set_o94(1);
    run(crate::actors::actor_flush_structure_indices(&mut w.cx(), actor));
    assert_eq!(w.ai.joints.get(joint).unwrap().o84(), NONE);
    assert!(w.addrs().is_empty());
}
