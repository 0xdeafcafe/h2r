//! Differential cases for `orders`. Each case seeds the actor in slot 0 and the style views the
//! port reads (`AiTags::with_styles`: the scenario's palette at `+0x150`, its squad block at
//! `+0x240` and the style tags); the harness writes the same into the guest's tags.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};
use sim_ai::records::{CommandScript, Squad};
use sim_ai::tags::StyleTag;

use crate::seed::{self, NONE};

/// A style tag in slot 0x21 and one in slot 0x22 (stance by byte, stance by word).
const BY_BYTE: u32 = 0xe003_0021;
const BY_WORD: u32 = 0xe003_0022;

fn styles(f: &mut Fixture) {
    f.tags = std::mem::take(&mut f.tags).with_styles(
        vec![BY_BYTE, NONE, BY_WORD],
        vec![0, 1, 2, 3, -1],
        vec![(BY_BYTE, StyleTag { byte_32: 3, word_24: 9, ..StyleTag::default() }), (BY_WORD, StyleTag { byte_32: 0, word_24: 5, ..StyleTag::default() })],
    );
}

/// An actor with no command script and no squad.
fn bare(f: &mut Fixture) {
    let ah = seed::actor(f, NONE, seed::CHAR);
    let a = f.ai.actors.get_mut(ah).expect("live");
    a.set_squad(NONE);
    a.set_command_script(NONE);
    styles(f);
}

/// The actor's squad is in slot 0, with scenario squad `SQUAD`.
fn squad<const SQUAD: i16>(f: &mut Fixture) {
    bare(f);
    let mut s = Squad::default();
    s.set_scenario_squad(SQUAD);
    let sh = f.ai.squads.alloc(s).expect("room");
    let ah = f.ai.actors.handle_at(0).expect("live");
    f.ai.actors.get_mut(ah).expect("live").set_squad(sh.raw());
}

/// The actor's command script is in slot 0, naming the style tag slot `TAG` when `SET` is nonzero;
/// the actor's squad is scenario squad 0 (the byte style).
fn script<const SET: u8, const TAG: u32>(f: &mut Fixture) {
    squad::<0>(f);
    let mut c = CommandScript::default();
    c.set_style_set(SET);
    c.set_style_tag(TAG);
    let ch = f.ai.command_scripts.alloc(c).expect("room");
    let ah = f.ai.actors.handle_at(0).expect("live");
    f.ai.actors.get_mut(ah).expect("live").set_command_script(ch.raw());
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let actor = || Args::none().with_reg(Reg::Ecx, 0);
    vec![
        sim_ai::case!(0x272a00, "no script, no squad", seed: bare, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "squad with no scenario entry (-1)", seed: squad::<-1>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "squad whose style is the first palette entry", seed: squad::<0>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "squad whose palette entry is a none reference", seed: squad::<1>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "squad whose style is the word's", seed: squad::<2>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "squad whose palette index is past the palette", seed: squad::<3>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "squad whose palette index is negative", seed: squad::<4>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "script without a style: the squad's", seed: script::<0, 0x21>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "script with a style: the script's", seed: script::<1, 0x22>, args: actor(), compare: [Ret]),
        sim_ai::case!(0x272a00, "script with the byte style", seed: script::<1, 0x21>, args: actor(), compare: [Ret]),
    ]
}
