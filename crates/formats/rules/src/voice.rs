//! The names `announce` and `say` take: a retail game event and a line of a
//! unit's own voice (docs/formats/rules/rules-world-api-reference.md,
//! "Audio").
//!
//! Both are strings written in the call, so the checker and the verifier
//! read them. An event is checked here against [`EVENTS`]; a line is one of
//! the loaded map's dialogue names, which the host checks at the start.

use crate::caps::id;
use crate::ir::{Ir, Op};
use crate::ty::Reg;

/// One block of the multiplayer globals' game events: the word a script
/// writes before the dot, the event record's type (`+0`), and the events in
/// the order of the record's index (`+4`). `_` is an index the game's own
/// definitions give no name, which no script can write.
pub struct EventBlock {
    pub name: &'static str,
    pub code: u8,
    pub events: &'static [&'static str],
}

/// Every event with a response block in the multiplayer globals (`mulg`,
/// `runtime`), under the names of `crates/formats/tag-defs-data/defs/mulg.txt`.
/// Types 5 and 7 have no block, so the game says nothing for them.
pub const EVENTS: &[EventBlock] = &[
    EventBlock {
        name: "general",
        code: 0,
        events: &[
            "kill",
            "suicide",
            "kill_teammate",
            "victory",
            "team_victory",
            "_",
            "_",
            "1_min_to_win",
            "team_1_min_to_win",
            "30_secs_to_win",
            "team_30_secs_to_win",
            "player_quit",
            "player_joined",
            "_",
            "30_minutes_left",
            "15_minutes_left",
            "5_minutes_left",
            "1_minute_left",
            "time_expired",
            "game_over",
            "respawn_tick",
            "last_respawn_tick",
            "teleporter_used",
            "player_changed_team",
            "player_rejoined",
            "gained_lead",
            "gained_team_lead",
            "lost_lead",
            "lost_team_lead",
            "tied_leader",
            "tied_team_leader",
            "round_over",
            "30_seconds_left",
            "10_seconds_left",
            "kill_falling",
            "kill_collision",
            "kill_melee",
            "sudden_death",
            "player_booted_player",
            "kill_flag_carrier",
            "kill_bomb_carrier",
            "kill_sticky_grenade",
            "kill_sniper",
            "kill_standard_melee",
            "boarded_vehicle",
            "start_team_notice",
            "telefrag",
            "10_secs_to_win",
            "team_10_secs_to_win",
        ],
    },
    EventBlock {
        name: "flavor",
        code: 1,
        events: &[
            "double_kill",
            "triple_kill",
            "killtacular",
            "killing_spree",
            "running_riot",
            "well_placed_kill",
            "broke_killing_spree",
            "kill_frenzy",
            "killtrocity",
            "killimajaro",
            "15_in_a_row",
            "20_in_a_row",
            "25_in_a_row",
        ],
    },
    EventBlock {
        name: "slayer",
        code: 2,
        events: &["game_start", "new_target"],
    },
    EventBlock {
        name: "ctf",
        code: 3,
        events: &[
            "game_start",
            "flag_taken",
            "flag_dropped",
            "flag_returned_by_player",
            "flag_returned_by_timeout",
            "flag_captured",
            "flag_new_defensive_team",
            "flag_return_failure",
            "side_switch_tick",
            "side_switch_final_tick",
            "side_switch_30_seconds",
            "side_switch_10_seconds",
            "flag_contested",
            "flag_capture_failure",
        ],
    },
    EventBlock {
        name: "oddball",
        code: 4,
        events: &[
            "game_start",
            "ball_spawned",
            "ball_picked_up",
            "ball_dropped",
            "ball_reset",
            "ball_tick",
        ],
    },
    EventBlock {
        name: "king",
        code: 6,
        events: &[
            "game_start",
            "hill_controlled",
            "hill_contested",
            "hill_tick",
            "hill_move",
            "hill_controlled_team",
            "hill_contested_team",
        ],
    },
    EventBlock {
        name: "juggernaut",
        code: 8,
        events: &["game_start", "new_juggernaut", "juggernaut_killed"],
    },
    EventBlock {
        name: "territories",
        code: 9,
        events: &[
            "game_start",
            "territory_control_gained",
            "territory_contest_lost",
            "all_territories_controlled",
            "team_territory_control_gained",
            "team_territory_control_lost",
            "team_all_territories_controlled",
        ],
    },
    EventBlock {
        name: "assault",
        code: 10,
        events: &[
            "game_start",
            "bomb_taken",
            "bomb_dropped",
            "bomb_returned_by_player",
            "bomb_returned_by_timeout",
            "bomb_captured",
            "bomb_new_defensive_team",
            "bomb_return_failure",
            "side_switch_tick",
            "side_switch_final_tick",
            "side_switch_30_seconds",
            "side_switch_10_seconds",
            "bomb_returned_by_defusing",
            "bomb_placed_on_enemy_post",
            "bomb_arming_started",
            "bomb_arming_completed",
            "bomb_contested",
        ],
    },
];

/// A retail game event: its record's type and index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameEvent {
    pub code: u8,
    pub index: u8,
}

/// The event a script writes as `<block>.<event>`, or `None` for a name no
/// block has.
pub fn event(name: &str) -> Option<GameEvent> {
    let (block, event) = name.split_once('.')?;
    let block = EVENTS.iter().find(|b| b.name == block)?;
    let index = block.events.iter().position(|&e| e == event && e != "_")?;
    Some(GameEvent {
        code: block.code,
        index: index as u8,
    })
}

/// Every event a script may announce, as it writes it.
pub fn event_names() -> impl Iterator<Item = String> {
    EVENTS.iter().flat_map(|b| {
        let named = b.events.iter().filter(|e| **e != "_");
        named.map(move |e| format!("{}.{e}", b.name))
    })
}

/// Why `name` is no event, in words for the script's author.
pub fn event_problem(name: &str) -> String {
    let block = name.split_once('.').and_then(|(b, _)| EVENTS.iter().find(|x| x.name == b));
    match block {
        Some(b) => {
            let known: Vec<&str> = b.events.iter().copied().filter(|e| *e != "_").collect();
            format!("{name} is no game event; {} has {}", b.name, known.join(", "))
        }
        None => {
            let blocks: Vec<&str> = EVENTS.iter().map(|b| b.name).collect();
            format!(
                "{name} is no game event; write one as \"flavor.double_kill\", its block first: {}",
                blocks.join(", ")
            )
        }
    }
}

/// The argument of `entry` that is a name written in the call, for the two
/// entries that take one.
pub fn name_arg(entry: u16) -> Option<usize> {
    match entry {
        id::ANNOUNCE => Some(0),
        id::SAY => Some(1),
        _ => None,
    }
}

/// The register an op writes.
fn written(op: &Op) -> Option<Reg> {
    match *op {
        Op::Const { dst, .. }
        | Op::Move { dst, .. }
        | Op::Arith { dst, .. }
        | Op::Neg { dst, .. }
        | Op::Cmp { dst, .. }
        | Op::Not { dst, .. }
        | Op::Load { dst, .. }
        | Op::Opt { dst, .. }
        | Op::Variant { dst, .. }
        | Op::TableRead { dst, .. }
        | Op::TableFind { dst, .. }
        | Op::ForEach { dst, .. }
        | Op::Granted { dst, .. } => Some(dst),
        Op::Call { dst, .. } => dst,
        _ => None,
    }
}

/// The name the call at `pc` gives, when the last op before it that writes
/// the argument's register is a constant of the string table. The verifier
/// holds every `announce` and `say` to this ([`mod@crate::verify`]).
pub(crate) fn name_of<'a>(ir: &'a Ir, code: &[Op], pc: usize) -> Option<&'a str> {
    let Op::Call { entry, args, .. } = code.get(pc)? else {
        return None;
    };
    let reg = *args.get(name_arg(*entry)?)?;
    match code[..pc].iter().rev().find(|op| written(op) == Some(reg))? {
        Op::Const { value, .. } => {
            let index = usize::try_from(*value).ok()?;
            ir.strings.get(index).map(String::as_str)
        }
        _ => None,
    }
}

/// The dialogue lines a script's `say` calls name, once each.
pub fn said(ir: &Ir) -> Vec<&str> {
    let mut lines = Vec::new();
    for h in &ir.handlers {
        for (pc, op) in h.code.iter().enumerate() {
            if matches!(op, Op::Call { entry: id::SAY, .. })
                && let Some(line) = name_of(ir, &h.code, pc)
                && !lines.contains(&line)
            {
                lines.push(line);
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_a_script_says_are_listed_once() {
        let src = "rules \"T\" 1\ntype slayer\nrequires audio.play\nlabel elite: object\n\
                   on spawn(p) { say(elite, \"seefoe\")\nsay(elite, \"seefoe\") }\n\
                   on tick { say(elite, \"pain_mjr\") }\n";
        let mut lines = said(&crate::compile(src).unwrap()).into_iter().map(str::to_string).collect::<Vec<_>>();
        lines.sort();
        assert_eq!(lines, ["pain_mjr", "seefoe"]);
    }

    #[test]
    fn an_event_is_its_blocks_type_and_its_place_in_it() {
        let of = |name| event(name).map(|e| (e.code, e.index));
        assert_eq!(of("general.kill"), Some((0, 0)));
        assert_eq!(of("general.gained_lead"), Some((0, 25)));
        assert_eq!(of("flavor.killing_spree"), Some((1, 3)));
        assert_eq!(of("ctf.flag_captured"), Some((3, 5)));
        assert_eq!(of("king.hill_move"), Some((6, 4)));
        assert_eq!(of("assault.game_start"), Some((10, 0)));
        for name in ["", "kill", "general._", "general.", "ctf.bomb_taken", "medic.game_start"] {
            assert_eq!(of(name), None, "{name}");
        }
    }

    #[test]
    fn every_name_reads_back_as_its_own_event() {
        let names: Vec<String> = event_names().collect();
        assert_eq!(names.len(), EVENTS.iter().map(|b| b.events.len()).sum::<usize>() - 3);
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            let e = event(&name).unwrap_or_else(|| panic!("{name}"));
            assert!(seen.insert((e.code, e.index)), "{name}");
            assert!(name.len() <= crate::ir::MAX_TEXT_BYTES, "{name}");
        }
    }

    #[test]
    fn a_wrong_event_is_answered_with_what_its_block_has() {
        assert_eq!(
            event_problem("juggernaut.start"),
            "juggernaut.start is no game event; juggernaut has game_start, new_juggernaut, juggernaut_killed"
        );
        assert!(event_problem("double_kill").contains("its block first: general, flavor, slayer"));
    }
}
