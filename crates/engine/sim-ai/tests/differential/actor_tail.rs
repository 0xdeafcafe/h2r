//! Differential cases for `actor_tail`: the character block lookups `1e4c70` to `1e5450` and the control link
//! kind switch `1e54d0`.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::CommandScript;
use sim_ai::tags::StyleTag;
use sim_ai::tags_l2::{CHAR_BLOCKS, CharImage, Lane2Tags, RawBlock};

const NONE: u32 = u32::MAX;
const STYLE: u32 = 0xe003_0005;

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
    cases.extend([
        sim_ai::case!(0x1e5160, "a character of none", seed: |_| {}, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e5160, "the first element", seed: |f| character_with(f, 0x54, 2), args: Args::none().with_reg(Reg::Ecx, seed::CHAR), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "a character of none", seed: |f| actor_of(f, NONE), args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "one element", seed: |f| character_with(f, 0x4c, 1), args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "four elements, no flag, level 0", seed: |f| character_with(f, 0x4c, 4), args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e51a0, "four elements, the flag set", seed: |f| { character_with(f, 0x4c, 4); let a = f.ai.actors.handle_at(0).expect("seeded"); f.ai.actors.get_mut(a).expect("live").set_o26c(7); }, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e5240, "no weapon", seed: |f| character_with(f, 0xcc, 0), args: Args::none().with_reg(Reg::Esi, 0), compare: [Ret]),
        sim_ai::case!(0x1e5300, "a character of none", seed: |f| actor_of(f, NONE), args: keyed(5), compare: [Ret]),
        sim_ai::case!(0x1e5300, "no element has the key", seed: |f| character_with(f, 0xd4, 2), args: keyed(5), compare: [Ret]),
        sim_ai::case!(0x1e5380, "no unit", seed: |f| character_with(f, 0xdc, 0), args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x1e5450, "a character of none", seed: |f| actor_of(f, NONE), args: keyed(5), compare: [Ret]),
        sim_ai::case!(0x1e5450, "no element has the key", seed: |f| character_with(f, 0xe4, 2), args: keyed(5), compare: [Ret]),
        sim_ai::case!(0x1e54d0, "kind 2 from none", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[0, NONE, 0, 0, 0, 0, 0, 0]).with_stack(0, 2), compare: [Mem]),
        sim_ai::case!(0x1e54d0, "kind 2 again", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[2, NONE, 0, 0, 7, 7, 7, 7]).with_stack(0, 2), compare: [Mem]),
    ]);
    cases
}
