//! Differential cases for `actor_tail`: the character block lookups `1e4c70` to `1e5450` and the control link
//! kind switch `1e54d0`.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::CommandScript;
use sim_ai::tags::{CharWeapon, StyleTag};
use sim_ai::tags_l2::{CHAR_BLOCKS, CharImage, Lane2Tags, RawBlock};
use sim_world::Handle;

const NONE: u32 = u32::MAX;
const STYLE: u32 = 0xe003_0005;
const WEAPON_DEF: u32 = 0xe004_000a;
const WEAPON_F1C: f32 = 19.625;

/// One actor (slot 0, AI on) of the character `seed::CHAR`, with no unit, squad or command script.
fn actor_of(f: &mut Fixture, character: u32) {
    let h = seed::actor(f, NONE, character);
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_command_script(NONE);
    a.set_squad(NONE);
    a.set_o26c(NONE);
}

/// The character's block at `off` holds `count` elements of `stride` bytes, element `i` filled with `i + 1`.
fn character_with(f: &mut Fixture, off: u32, count: i32) {
    actor_of(f, seed::CHAR);
    let mut blocks = std::collections::BTreeMap::new();
    for &(o, stride) in CHAR_BLOCKS {
        let n = if o == off { count } else { 0 };
        let data = if o == off { (0..count as usize * stride as usize).map(|i| (i / stride as usize + 1) as u8).collect() } else { Vec::new() };
        blocks.insert(o, RawBlock { count: n, stride, data });
    }
    f.tags.l2 = Lane2Tags::default().with_char(seed::CHAR, CharImage { parent: NONE, blocks });
}

/// `character_with`, the actor's command script naming a style whose pick byte `pick` is `byte`.
fn styled(f: &mut Fixture, off: u32, count: i32, pick: usize, byte: u8) {
    character_with(f, off, count);
    let mut picks = [0u8; 8];
    picks[pick] = byte;
    f.tags = std::mem::take(&mut f.tags).with_styles(Vec::new(), Vec::new(), vec![(STYLE, StyleTag { picks, ..StyleTag::default() })]);
    let mut script = CommandScript::default();
    script.set_style_set(1);
    script.set_style_tag(STYLE);
    let s = f.ai.command_scripts.alloc(script).expect("room");
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_command_script(s.raw());
}

/// Actor 1 holds the weapon in unit slot 1. Only the second character weapon matches its definition.
fn armed(f: &mut Fixture) {
    actor_of(f, NONE);
    let unit = seed::object(f, 0, 0);
    let weapon = seed::object(f, 2, WEAPON_DEF);
    seed::set_u8(f, unit, 0x212, 1);
    seed::set_u32(f, unit, 0x218, NONE);
    seed::set_u32(f, unit, 0x21c, weapon.raw());
    seed::actor(f, unit.raw(), seed::CHAR);
    let matching = CharWeapon {
        flags: 0xa5,
        f0c: 35.0,
        f14: 11.0,
        f18: 15.0,
        f1c: WEAPON_F1C,
        f24: 41.0,
        f28: 45.0,
        f2c: 51.0,
        f30: 55.0,
        f58: 0.375,
        f5c: 1.25,
        f8c: 2.5,
        f90: 7.5,
        s94: -2,
        s96: 17,
        v60: [1.0, -2.0, 3.0],
    };
    let mut tag = seed::character(None);
    tag.weapons = vec![(WEAPON_DEF + 1, CharWeapon { f1c: -1.0, ..matching }), (WEAPON_DEF, matching)];
    f.tags = std::mem::take(&mut f.tags).with_character(seed::CHAR, tag);
}

/// Actor 1 has a match in the second vehicle element, keyed at +4 (weapons use +8).
fn vehicle_match(f: &mut Fixture) {
    actor_of(f, NONE);
    seed::actor(f, NONE, seed::CHAR);
    let mut data = vec![0x5a; 2 * 0xb4];
    data[0xb4 + 4..0xb4 + 8].copy_from_slice(&seed::VEHICLE_DEF.to_le_bytes());
    data[0xb4 + 0x18..0xb4 + 0x1c].copy_from_slice(&17.25f32.to_le_bytes());
    let block = RawBlock { count: 2, stride: 0xb4, data };
    f.tags.l2 = Lane2Tags::default().with_char(seed::CHAR, CharImage { parent: NONE, blocks: [(0xe4, block)].into() });
}

/// Compare the typed result with the bytes at the lifted getter's EAX in the same guest image.
pub(crate) fn check_lookup(cx: &mut sim_ai::AiCx<'_>, addr: u32, args: &Args, retail_ptr: u32) {
    use sim_ai::actor_tail;

    let (typed, stride) = match addr {
        0x1e4f90 => {
            let actor = Handle::from_raw(args.ebx());
            if cx.actor(actor).character() == seed::CHAR {
                assert_ne!(retail_ptr, 0, "the lifted lookup must select a seeded charge element");
            }
            (actor_tail::character_definition_charge_multi_properties_get(cx, actor), 0x40)
        }
        0x1e5450 => {
            let actor = Handle::from_raw(args.ecx());
            if args.stack(0) == seed::VEHICLE_DEF {
                assert_ne!(retail_ptr, 0, "the lifted lookup must find the seeded vehicle");
            }
            (actor_tail::character_vehicle_properties_get(cx, actor, args.stack(0)), 0xb4)
        }
        0x1e5240 => {
            let actor = Handle::from_raw(args.esi());
            let typed = actor_tail::actor_weapon_properties_get(cx, actor);
            if cx.actor(actor).unit() != NONE {
                assert_ne!(retail_ptr, 0, "the lifted lookup must find the held weapon");
            }
            if retail_ptr == 0 {
                assert_eq!(typed, None, "the lifted weapon lookup returned null");
                return;
            }
            let w = typed.expect("the lifted weapon lookup returned an element");
            let mut bytes = [0; 0xcc];
            cx.mem_read(retail_ptr, &mut bytes);
            assert_eq!(&bytes[8..0xc], &WEAPON_DEF.to_le_bytes(), "the held weapon's definition");
            assert_eq!(&bytes[0x1c..0x20], &WEAPON_F1C.to_le_bytes(), "the matching weapon's sentinel");
            assert_eq!(w.flags, bytes[0]);
            for (off, value) in [
                (0x0c, w.f0c), (0x14, w.f14), (0x18, w.f18), (0x1c, w.f1c),
                (0x24, w.f24), (0x28, w.f28), (0x2c, w.f2c), (0x30, w.f30),
                (0x58, w.f58), (0x5c, w.f5c), (0x60, w.v60[0]), (0x64, w.v60[1]),
                (0x68, w.v60[2]), (0x8c, w.f8c), (0x90, w.f90),
            ] {
                assert_eq!(&value.to_le_bytes(), &bytes[off..off + 4], "weapon +{off:#x}");
            }
            assert_eq!(&w.s94.to_le_bytes(), &bytes[0x94..0x96], "weapon +0x94");
            assert_eq!(&w.s96.to_le_bytes(), &bytes[0x96..0x98], "weapon +0x96");
            return;
        }
        _ => panic!("unexpected actor lookup {addr:#x}"),
    };
    let retail = (retail_ptr != 0).then(|| {
        let mut bytes = vec![0; stride];
        cx.mem_read(retail_ptr, &mut bytes);
        bytes
    });
    assert_eq!(typed, retail, "{addr:#x} element at {retail_ptr:#x}");
}

fn actor() -> Args {
    Args::none().with_reg(Reg::Ebx, 0)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    macro_rules! picked {
        ($addr:expr, $off:expr, $pick:expr) => {
            [
                sim_ai::case!($addr, "a character of none", seed: |f| actor_of(f, NONE), args: actor(), compare: [Ret]),
                sim_ai::case!($addr, "no style: the first element", seed: |f| character_with(f, $off, 3), args: actor(), compare: [Ret]),
                sim_ai::case!($addr, "the style picks the third", seed: |f| styled(f, $off, 3, $pick, 3), args: actor(), compare: [Ret]),
                sim_ai::case!($addr, "a pick past the block is the first", seed: |f| styled(f, $off, 3, $pick, 9), args: actor(), compare: [Ret]),
            ]
        };
    }
    let mut cases: Vec<Case> = Vec::new();
    cases.extend(picked!(0x1e4c70, 0x84, 0));
    cases.extend(picked!(0x1e4d10, 0x8c, 1));
    cases.extend(picked!(0x1e4db0, 0x9c, 2));
    cases.extend(picked!(0x1e4e50, 0xa4, 3));
    cases.extend(picked!(0x1e4ef0, 0x94, 4));
    cases.extend(picked!(0x1e4f90, 0x7c, 5));
    cases.extend(picked!(0x1e5030, 0x6c, 6));
    cases.extend(picked!(0x1e50c0, 0xac, 7));
    let keyed = |key: u32| actor().with_stack(0, key);
    let vehicle = |slot: u32, key: u32| Args::none().with_reg(Reg::Ecx, slot).with_stack(0, key);
    cases.extend([
        sim_ai::case!(0x1e5160, "a character of none", seed: |_| {}, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e5160, "the first element", seed: |f| character_with(f, 0x54, 2), args: Args::none().with_reg(Reg::Ecx, seed::CHAR), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "a character of none", seed: |f| actor_of(f, NONE), args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "one element", seed: |f| character_with(f, 0x4c, 1), args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "four elements, no flag, level 0", seed: |f| character_with(f, 0x4c, 4), args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "four elements, the flag set", seed: |f| { character_with(f, 0x4c, 4); let a = f.ai.actors.handle_at(0).expect("seeded"); f.ai.actors.get_mut(a).expect("live").set_o26c(7); }, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e5240, "no weapon", seed: |f| character_with(f, 0xcc, 0), args: Args::none().with_reg(Reg::Esi, 0), compare: [Ret]),
        sim_ai::case!(0x1e5240, "the held weapon matches the second element", seed: armed, args: Args::none().with_reg(Reg::Esi, 1), compare: [Ret]),
        sim_ai::case!(0x1e5300, "a character of none", seed: |f| actor_of(f, NONE), args: keyed(5), compare: [Ret]),
        sim_ai::case!(0x1e5300, "no element has the key", seed: |f| character_with(f, 0xd4, 2), args: keyed(5), compare: [Ret]),
        sim_ai::case!(0x1e5380, "no unit", seed: |f| character_with(f, 0xdc, 0), args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x1e5450, "a character of none", seed: |f| actor_of(f, NONE), args: vehicle(0, 5), compare: [Ret]),
        sim_ai::case!(0x1e5450, "no element has the key", seed: |f| character_with(f, 0xe4, 2), args: vehicle(0, 5), compare: [Ret]),
        sim_ai::case!(0x1e5450, "the second vehicle matches", seed: vehicle_match, args: vehicle(1, seed::VEHICLE_DEF), compare: [Ret]),
        sim_ai::case!(0x1e54d0, "kind 2 from none", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[0, NONE, 0, 0, 0, 0, 0, 0]).with_stack(0, 2), compare: [Mem]),
        sim_ai::case!(0x1e54d0, "kind 2 again", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[2, NONE, 0, 0, 7, 7, 7, 7]).with_stack(0, 2), compare: [Mem]),
    ]);
    cases
}
