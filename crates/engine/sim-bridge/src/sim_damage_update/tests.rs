//! The typed damage update against the lifted `d5de0` on one memory and one
//! set of stub callees (`crate::lifted_diff`).
//!
//! The stubs answer `eax` and write one word; they leave the XMM registers
//! as they were, so a scene that makes a callee's `xmm0` matter (a unit's
//! team rate) is the kernel's test, not this one's: the typed side reads
//! zero where the lifted body reads what it loaded before the call.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::Regs;

/// A handle with no object.
const NONE: u32 = u32::MAX;
/// The body's damage fields start here.
const BASE: u32 = at::BODY;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY_AT: u32 = 0x0060_1000;
const SECTIONS_OFFSET: u32 = 0x200;
const SECTIONS_AT: u32 = BODY_AT + SECTIONS_OFFSET;
const INFO_AT: u32 = 0x0060_2000;
/// `d5b60`'s chain, now run as Rust against the lifted one on this memory:
/// the tag table, the object's definition (link at `+38`) and the linked
/// definition's block (`+60` count, `+64` data).
const TAGS: u32 = 0x0060_8000;
const OBJECT_DEF: u32 = 0x0060_8400;
const LINK_DEF: u32 = 0x0060_8500;
const DEFINITIONS: u32 = 0x0060_2200;
const GLOBALS: u32 = 0x0060_3000;
const TIME: u32 = 0x0060_3100;
const ACTORS: u32 = 0x0060_3200;
const ACTOR_DATA: u32 = 0x0060_4000;
const ACTOR_REC: u32 = 0x0060_6000;
/// The players' table, its rows, and the local users' HUD rows: `13a6e8`
/// runs as Rust against the lifted one on them.
const PLAYERS_AT: u32 = 0x0060_9000;
const PLAYER_ROWS: u32 = 0x0060_a000;
const HUD_AT: u32 = 0x0060_d000;
const HUD_BYTES: u32 = 4 * HudUser::SIZE;
const OBJECT: u32 = 0xe200_0001;
const PLAYER: u32 = 0xe100_0000;
/// The actor datum the body names: slot 3.
const ACTOR_DATUM: u32 = 0xa000_0003;
/// Retail's frame: where the callees' result words lie.
const FRAME_AT: u32 = STACK - FRAME;
/// `d9f70`'s entry `ESP`: below the frame, its argument and the return
/// address.
const CHECK_AT: u32 = FRAME_AT - 8;
/// The checked section's states (`0x50` bytes each), `ba690`'s region
/// list, and the information's regions (`0x14` bytes each, key at `+4`).
const STATES: u32 = 0x0060_2400;
const LIST: u32 = 0x0060_2800;
const REGIONS_AT: u32 = 0x0060_2900;
const REGION_KEY: u32 = 0x0bad_0001;
/// `d9f70`'s and `da110`'s callees the scenes reach.
const REGIONS: u32 = sim_objects::damage::section::REGIONS;
const STATE_NOTICE: u32 = sim_objects::damage::section::STATE_NOTICE;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn f(v: f32) -> Vec<u8> {
    le(v.to_bits())
}

/// What the state `da110` takes does to its record.
#[derive(Clone, Copy, PartialEq)]
enum Damage {
    Nothing,
    /// The state's region key is the information's first region, case 1:
    /// bit 0 of the low mask at `+2c`, an effect.
    Effect,
    /// The state's kill flag, outside the silent mode: bit 2 at `+30`.
    Destroyed,
}

/// What a case varies.
#[derive(Clone)]
struct Scene {
    kind: u8,
    flags: u16,
    shield_max: f32,
    shield: f32,
    body_max: f32,
    body: f32,
    shield_stun: u16,
    body_stun: u16,
    ticks_first: u8,
    step_first: f32,
    recent_first: f32,
    count_word: i16,
    actor: u32,
    team: u16,
    player: u32,
    mode: u32,
    network: u8,
    black_eye: u8,
    info_at: u32,
    info_count: i32,
    shield_rate: f32,
    body_rate: f32,
    regen_ceiling: f32,
    recharge_effect: u32,
    /// Each section's level, hold and timer.
    sections: Vec<(u8, u16, u16)>,
    rate: f32,
    ticks: i16,
    dt: f32,
    /// The frame word the entry finds at `S+24`.
    slot: u32,
    /// Whether `d9f70` passes the checked state: its region `+22` is
    /// negative, or `ba690` lists a level under the state's `+20`.
    check: bool,
    /// What `da110` leaves in its record: the region bit at `+2c`, the
    /// kill at `+30`.
    damage: Damage,
    overshield_player: u32,
    /// The overshield player's local user, and the shield every HUD shows.
    overshield_user: i16,
    hud_shield: f32,
    stun_hold: u32,
    recent: u32,
}

impl Scene {
    fn new() -> Self {
        Scene {
            kind: 2,
            flags: 0,
            shield_max: 0.0,
            shield: 0.0,
            body_max: 0.0,
            body: 0.0,
            shield_stun: 0,
            body_stun: 0,
            ticks_first: 0,
            step_first: 0.0,
            recent_first: 0.0,
            count_word: 0,
            actor: NONE,
            team: 0,
            player: NONE,
            mode: 0,
            network: 0,
            black_eye: 0,
            info_at: INFO_AT,
            info_count: 0,
            shield_rate: 0.5,
            body_rate: 0.5,
            regen_ceiling: 1.0,
            recharge_effect: 0x55,
            sections: vec![(0, 0, 0); 4],
            rate: 0.0,
            ticks: 2,
            dt: 0.5,
            slot: 0xaabb_cc00,
            check: false,
            damage: Damage::Nothing,
            overshield_player: NONE,
            overshield_user: 0,
            hud_shield: 1.75,
            stun_hold: 0,
            recent: 0,
        }
    }
}

fn body(s: &Scene) -> Vec<u8> {
    let mut b = DamageBody::default();
    b.set_health(s.body_max);
    b.set_shield_vitality(s.shield_max);
    b.set_vitality(s.body);
    b.set_shield(s.shield);
    b.set_shield_sum(s.recent_first);
    b.set_body_sum(0.125);
    b.set_shield_pending(s.step_first);
    b.set_body_pending(0.25);
    b.set_stun(s.shield_stun);
    b.set_regen_stun(s.body_stun);
    b.set_shield_count(s.ticks_first);
    b.set_body_count(3);
    b.set_flags(s.flags);
    b.set_sections_size(s.count_word as u16);
    b.set_sections_offset(SECTIONS_OFFSET as u16);
    b.set_actor(s.actor);
    b.set_team(s.team);
    b.set_player(s.player);
    b.to_retail()
}

fn writes(s: &Scene) -> Vec<(u32, Vec<u8>)> {
    let mut info = DamageInfo::default();
    info.set_vitality_ceiling(s.regen_ceiling);
    info.set_effect(s.recharge_effect);
    info.set_count(s.info_count);
    info.set_sections(DEFINITIONS);
    info.set_shield_rate(s.shield_rate);
    info.set_vitality_rate(s.body_rate);
    let mut actor = ActorRecord::default();
    actor.set_vitality_ceiling(0.5);
    actor.set_vitality_rate(0.25);
    actor.set_shield_rate(0.375);
    let mut w = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY_AT)),
        (BODY_AT + BASE, body(s)),
        (BODY_AT, le(5)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + (5 << 4) + 8, le(OBJECT_DEF)),
        (TAGS + (6 << 4) + 8, le(LINK_DEF)),
        (OBJECT_DEF + 0x38, le(6)),
        (LINK_DEF + 0x60, le(u32::from(s.info_at != 0))),
        (LINK_DEF + 0x64, le(s.info_at)),
        (BODY_AT + at::KIND, vec![s.kind]),
        (points::GAME_GLOBALS.base, le(GLOBALS)),
        (GLOBALS + 8, le(s.mode)),
        (GLOBALS + 0xc, vec![s.network]),
        (points::GAME_TIME.base, le(TIME)),
        (TIME + 2, s.ticks.to_le_bytes().to_vec()),
        (TIME + 4, f(s.dt)),
        (BLACK_EYE, vec![s.black_eye]),
        (ONE, f(1.0)),
        (THRESHOLD, f(0.0)),
        (RATE_SCALE, f(2.0)),
        (MAX_OVERSHIELD, f(3.0)),
        (DRAIN_SCALE, f(1.0)),
        (BYTE_SCALE, f(100.0)),
        // The record's fields lie from the information's `+38`.
        (INFO_AT + sim_objects::damage_update::info::RECORD, info.to_retail()),
        (points::ACTORS.base, le(ACTORS)),
        (ACTORS + DATA, le(ACTOR_DATA)),
        (ACTOR_DATA + 3 * 0x888 + 0x54, le(ACTOR_REC)),
        (ACTOR_REC, actor.to_retail()),
        // What the entry finds in its frame.
        (FRAME_AT + 0x24, le(s.slot)),
        (points::PLAYERS.base, le(PLAYERS_AT)),
        (PLAYERS_AT + DATA, le(PLAYER_ROWS)),
        (HUD_USERS, le(HUD_AT)),
        (HUD_AT, vec![0x5a; HUD_BYTES as usize]),
    ];
    for user in 0..4 {
        w.push((HudUser::SHIELD.at(HUD_AT + user * HudUser::SIZE), f(s.hud_shield)));
    }
    if s.overshield_player != NONE {
        let row = PLAYER_ROWS + (s.overshield_player & 0xffff) * Player::SIZE;
        w.push((Player::LOCAL_USER.at(row), s.overshield_user.to_le_bytes().to_vec()));
    }
    // The checked section's states, the third of them `d9f70`'s and
    // `da110`'s: no region (`+22` all ones) when the check passes, region 0
    // otherwise, with no effect, spawn, seats or end.
    let entry = STATES + 3 * 0x50;
    w.push((STATES, vec![0; 8 * 0x50]));
    w.push((entry + 0x22, if s.check { vec![0xff, 0xff] } else { vec![0, 0] }));
    w.push((entry + 0x20, vec![0, 0]));
    w.push((entry + 0x10, le(NONE)));
    w.push((entry + 0x18, le(NONE)));
    w.push((entry + 4, le(if s.damage == Damage::Destroyed { 0x80 } else { 0 })));
    if s.damage == Damage::Effect {
        w.push((entry + 2, vec![1, 0]));
        w.push((entry + 0x3c, le(REGION_KEY)));
        w.push((INFO_AT + 0xe0, le(1)));
        w.push((INFO_AT + 0xe4, le(REGIONS_AT)));
        w.push((REGIONS_AT + 4, le(REGION_KEY)));
    }
    // `ba690`'s list: region 0 at level 5, not under the state's 0.
    w.push((LIST, vec![0, 5, 0, 0, 0, 0, 0, 0]));
    // `da110`'s reads of the object: the header's type byte (a biped),
    // and the body's attachment word (the silent mode's byte is the
    // network byte at the globals' `+c`).
    w.push((DATA_PTR + 12, le(0)));
    w.push((BODY_AT + 0xd4, le(NONE)));
    for (i, &(level, hold, timer)) in s.sections.iter().enumerate() {
        let mut section = DamageSection::default();
        section.set_level(level);
        section.set_word(hold);
        section.set_timer(timer);
        w.push((SECTIONS_AT + 8 * i as u32, section.to_retail()));
        w.push((DEFINITIONS + 0x38 * i as u32 + 0x2c, f(s.rate)));
        w.push((DEFINITIONS + 0x38 * i as u32 + 0x10, le(STATES)));
    }
    w
}

fn stubs(s: &Scene) -> Vec<Stub> {
    vec![
        // `d9f70`'s and `da110`'s callees: they run as Rust on the typed
        // side and lifted on the other. `ba690` fills the count over the
        // object's slot and the list's pointer below `d9f70`'s frame.
        Stub { effect: Some((CHECK_AT + 4, 1)), second: Some((CHECK_AT - 0xc, LIST)), ..Stub::new(REGIONS, 1, 4, 0x1111) },
        Stub::new(STATE_NOTICE, 3, 0xc, 0x1212),
        Stub::new(SECTION_EFFECTS, 3, 12, 0x2222),
        Stub::new(SECTION_DESTROYED, 1, 4, 0x3333),
        Stub::new(ACTOR, 0, 0, ACTOR_REC),
        Stub::new(OWNER, 2, 8, 0x4444),
        Stub::new(DEPLETE, 4, 16, 1),
        Stub::new(PENDING, 3, 12, 0x5555),
        Stub::new(PLAYER_RATE, 1, 4, 0x6666),
        Stub::new(OVERSHIELD_OWNER, 0, 0, s.overshield_player),
        Stub::new(REPLICATE, 1, 4, 0x8888),
        Stub::new(TEAM_RATE, 0, 0, 0x9999),
        Stub::new(SHIELD_EFFECT, 4, 16, 0xaaaa),
        Stub::new(RECHARGE_EFFECT, 4, 16, 0xbbbb),
        Stub::new(STUN_HOLD, 0, 0, s.stun_hold),
        // `d8b50` xors `al` with itself first: it reads none of `eax`, and
        // the high bytes are retail's leftovers.
        Stub { eax_low: true, ..Stub::new(RECENT_DAMAGE, 1, 4, s.recent) },
    ]
}

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(update_entry(cx))
}

/// The section's hold word: the held count over the sub-index.
fn hold(held: u16, sub: u16) -> u16 {
    held << 3 | sub
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene::new;
    // What `da110` leaves at `+2c` (an effect) and at `+30` (a destroyed
    // section).
    let (effect, destroyed) = (Damage::Effect, Damage::Destroyed);
    let shielded = || Scene { shield_max: 1.0, shield: 0.25, ..base() };
    let draining = || Scene {
        mode: 2,
        ticks: 4,
        shield_max: 3.0,
        shield: 1.5,
        overshield_player: PLAYER,
        ..base()
    };
    let regenerating = || Scene { body_max: 1.0, body: 0.5, ..base() };
    let sectioned = || Scene {
        info_count: 2,
        count_word: 2 << 3,
        sections: vec![(0, hold(2, 5), 0), (0, hold(1, 3), 0), (0, 0, 0), (0, 0, 0)],
        check: true,
        ..base()
    };
    let decaying = |level: u8, timer: u16| Scene {
        info_count: 1,
        count_word: 1 << 3,
        sections: vec![(level, 0, timer), (0, 0, 0), (0, 0, 0), (0, 0, 0)],
        rate: 1.0,
        body_max: 1.0,
        body: 1.0,
        ..base()
    };
    vec![
        ("no damage information", Scene { info_at: 0, flags: 0x20, ..base() }),
        ("no information, the black eye", Scene { info_at: 0, kind: 0, mode: 1, black_eye: 1, player: PLAYER, ..base() }),
        ("the black eye with a player", Scene { kind: 0, mode: 1, black_eye: 1, player: PLAYER, ..base() }),
        ("the black eye, not the campaign", Scene { kind: 0, mode: 3, black_eye: 1, player: PLAYER, ..base() }),
        ("an idle object", base()),
        ("an idle object, the frame word", Scene { slot: 0x1234_5678, flags: 0x4, ..base() }),
        ("a shield recharges", Scene { flags: 0x200, ..shielded() }),
        ("a shield recharges, the effect and owner", shielded()),
        ("a shield recharges with the effect owed", Scene { flags: 0x8, ..shielded() }),
        ("a shield fills", Scene { shield: 0.9, flags: 0x8, ..shielded() }),
        ("a shield, a stun", Scene { shield_stun: 5, flags: 0x200, ..shielded() }),
        ("a shield, a held stun", Scene { shield_stun: 5, stun_hold: 1, flags: 0x200, ..shielded() }),
        ("a shield, a stun at the cap", Scene { shield_stun: 0x7fff, ..shielded() }),
        ("a full shield", Scene { shield: 1.0, flags: 0x200, ..shielded() }),
        ("a shield with no maximum", Scene { shield_max: 0.0, shield: 0.25, ..base() }),
        ("a depleted body's shield", Scene { flags: 0x4, ..shielded() }),
        ("a not-a-number shield maximum", Scene { shield_max: f32::NAN, ..shielded() }),
        ("an overshield charges", Scene { shield_max: 3.0, shield: 0.5, flags: 0x10, ticks: 4, ..base() }),
        ("an overshield caps", Scene { shield_max: 3.0, shield: 2.9, flags: 0x10 | 0x200, ticks: 4, ..base() }),
        ("a shield drains, a player", draining()),
        ("a shield drains to the ceiling, a player", Scene { shield: 1.25, ..draining() }),
        ("a shield drains, another player and user", Scene {
            overshield_player: PLAYER | 0x000a_000f,
            overshield_user: 3,
            ..draining()
        }),
        ("a shield drains, a remote player", Scene { overshield_user: -1, ..draining() }),
        ("a shield drains past the shown shield", Scene { hud_shield: 0.125, ..draining() }),
        ("a shield drains, a not-a-number shown shield", Scene {
            hud_shield: f32::from_bits(0x7fc0_1234),
            ..draining()
        }),
        ("a shield drains, an infinite shown shield", Scene { hud_shield: f32::INFINITY, ..draining() }),
        ("a shield drains to the ceiling", Scene { mode: 2, ticks: 4, shield_max: 3.0, shield: 1.25, ..base() }),
        ("a shield above one outside mode two", Scene { mode: 1, shield_max: 3.0, shield: 1.5, flags: 0x200, ..base() }),
        ("a player's ceiling", Scene { mode: 2, kind: 1, player: PLAYER, ..shielded() }),
        ("a body regenerates", Scene { body_rate: 0.5, ..regenerating() }),
        ("a body regenerates to its ceiling", Scene { body: 0.9, ..regenerating() }),
        ("a body with no rate", Scene { body_rate: 0.0, ..regenerating() }),
        ("a full body", Scene { body: 1.0, ..regenerating() }),
        ("a depleted body", Scene { flags: 0x4, ..regenerating() }),
        ("a body, a stun", Scene { body_stun: 3, ..regenerating() }),
        ("a body, a held stun", Scene { body_stun: 3, stun_hold: 1, ..regenerating() }),
        ("an actor's body, a stun", Scene { kind: 0, actor: ACTOR_DATUM, body_stun: 2, body: 0.25, ..regenerating() }),
        ("a pending kill", Scene { flags: 0x2000 | 0x10, ..base() }),
        ("a pending kill and damage", Scene { flags: 0x2000 | 0x40 | 0x400 | 0x100, ..base() }),
        ("pending damage", Scene { flags: 0x20 | 0x100, ..base() }),
        ("pending damage, bit six", Scene { flags: 0x40, ..base() }),
        ("pending damage, bit ten", Scene { flags: 0x400 | 0x8000, ..base() }),
        ("pending damage, network four", Scene { flags: 0x40 | 0x400, network: 4, ..base() }),
        ("sections held", Scene { check: false, ..sectioned() }),
        ("sections checked, no effect", sectioned()),
        ("a section damaged, an effect", Scene { damage: effect, ..sectioned() }),
        ("a section damaged, destroyed", Scene { damage: destroyed, ..sectioned() }),
        ("a section with no definition", Scene { info_count: 0, ..sectioned() }),
        ("a section decays", decaying(80, 0)),
        ("a section empties", decaying(30, 0)),
        ("a section's timer", decaying(80, 3)),
        ("a section's timer wraps", Scene { info_count: 0, ..decaying(80, 0) }),
        ("a section with no rate", Scene { rate: 0.0, ..decaying(80, 0) }),
        ("a section with a not-a-number rate", Scene { rate: f32::NAN, ..decaying(80, 0) }),
        ("a section decays hard", Scene { rate: 1.0e9, ..decaying(80, 0) }),
        ("a depleted body's sections", Scene { flags: 0x4, ..decaying(80, 0) }),
        ("the first pair counts down", Scene { flags: 0x800, ticks_first: 2, step_first: 1.5, recent_first: 0.5, ..base() }),
        ("the first pair is out", Scene { flags: 0x800 | 0x200, ticks_first: 0, recent_first: 0.5, ..base() }),
        ("the first pair, a negative counter", Scene { flags: 0x800, ticks_first: 0x90, ..base() }),
        ("the accumulators, flags two and three", Scene { flags: 0x4 | 0x8, ..base() }),
        ("the accumulators answer", Scene { recent: 0x0001_0207, ..base() }),
        ("the accumulators, an actor", Scene { kind: 0, actor: ACTOR_DATUM, recent: 1, ..base() }),
    ]
}

#[test]
fn the_typed_update_matches_the_lifted_one() {
    for (name, s) in scenes() {
        let w = writes(&s);
        let st = stubs(&s);
        let case = Case {
            point: points::OBJECT_DAMAGE_UPDATE.base,
            writes: &w,
            regs: Regs { ecx: 0x1111, edx: 0x2222, ebx: 0x3333, ebp: 0x4444, esi: 0x5555, edi: 0x6666, ..Default::default() },
            stack: &[OBJECT],
            stubs: &st,
            watch: &[(BODY_AT + BASE, DamageBody::SIZE as u32), (SECTIONS_AT, 0x20), (HUD_AT, HUD_BYTES)],
        };
        if !check(name, &case, &entry) {
            return;
        }
    }
}

#[test]
fn the_frame_is_retails_under_the_entry() {
    // `sub esp, 70` and four pushes; the object argument is above it.
    assert_eq!(FRAME, 0x70 + 4 * 4);
    assert_eq!(FRAME_AT + FRAME + 4, STACK + 4);
}
