//! Orders (lane 5): `272000` to `276000`.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[(0x272a00, "orders::f272a00")];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `272a00` (`ecx` an actor): the style tag the actor acts by, as `(byte +0x32, word +0x24)`, none
/// when it has none. The actor's command script wins when it names a style (`+0x86` set, the tag
/// slot at `+0x88`); otherwise the style of the squad's scenario entry (`2729b0`: the palette index
/// at `+0x20` of the entry at the squad's `+0x2a`).
pub fn f272a00(cx: &mut AiCx, actor: Handle) -> Option<(u8, u16)> {
    style_of(cx, actor).map(|s| (s.byte_32, s.word_24))
}

/// The style tag `272a00` finds for the actor (the whole tag view, for the callers that read more
/// of it than the stance pair).
pub fn style_of(cx: &mut AiCx, actor: Handle) -> Option<crate::tags::StyleTag> {
    let script = cx.actor(actor).command_script();
    if script != NONE {
        let Some(h) = cx.ai.command_scripts.handle_at(script as u16) else {
            panic!("sim-ai: command script slot {:#x} is free", script & 0xffff);
        };
        let c = cx.ai.command_scripts.get(h).expect("live");
        if c.style_set() != 0 {
            return Some(cx.tags.style(c.style_tag()));
        }
    }
    let squad = cx.actor(actor).squad();
    if squad == NONE {
        return None;
    }
    let Some(h) = cx.ai.squads.handle_at(squad as u16) else {
        panic!("sim-ai: squad slot {:#x} is free", squad & 0xffff);
    };
    let scenario_squad = cx.ai.squads.get(h).expect("live").scenario_squad();
    if scenario_squad == -1 {
        return None;
    }
    cx.tags.squad_style(scenario_squad)
}
