//! The built-in scripts' own scenarios, files of `scenarios/` beside each
//! package's scripts. Each says what its run must come to
//! ([`crate::expect`]); `tests/modes.rs` plays the same files and checks
//! each call. A scenario is named for its script: `ctf_capture` runs
//! `ctf.rules`.

/// One scenario of a built-in script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinScenario {
    /// Its file's stem.
    pub name: &'static str,
    /// The scenario file ([`crate::scenario::Scenario`]).
    pub json: &'static str,
}

const fn one(name: &'static str, json: &'static str) -> BuiltinScenario {
    BuiltinScenario { name, json }
}

const SLAYER: &[BuiltinScenario] =
    &[one("slayer_scoring", include_str!("../../../../../content/core/rules/scenarios/slayer_scoring.json"))];
const CTF: &[BuiltinScenario] = &[
    one("ctf_capture", include_str!("../../../../../content/core/rules/scenarios/ctf_capture.json")),
    one("ctf_flag_return", include_str!("../../../../../content/core/rules/scenarios/ctf_flag_return.json")),
];
const ASSAULT: &[BuiltinScenario] =
    &[one("assault_arm", include_str!("../../../../../content/core/rules/scenarios/assault_arm.json"))];
const ODDBALL: &[BuiltinScenario] =
    &[one("oddball_time_held", include_str!("../../../../../content/core/rules/scenarios/oddball_time_held.json"))];
const KING: &[BuiltinScenario] =
    &[one("koth_contest", include_str!("../../../../../content/core/rules/scenarios/koth_contest.json"))];
const TERRITORIES: &[BuiltinScenario] =
    &[one("territories_capture", include_str!("../../../../../content/core/rules/scenarios/territories_capture.json"))];
/// It expects no scores: they turn on who is made the first Juggernaut.
const JUGGERNAUT: &[BuiltinScenario] =
    &[one("juggernaut_scoring", include_str!("../../../../../content/core/rules/scenarios/juggernaut_scoring.json"))];
const GUN_GAME: &[BuiltinScenario] =
    &[one("gun_game_climb", include_str!("../../../../../content/modes/rules/scenarios/gun_game_climb.json"))];
const RACE: &[BuiltinScenario] =
    &[one("race_laps", include_str!("../../../../../content/modes/rules/scenarios/race_laps.json"))];
const VIP: &[BuiltinScenario] =
    &[one("vip_succession", include_str!("../../../../../content/modes/rules/scenarios/vip_succession.json"))];
const HEADHUNTER: &[BuiltinScenario] =
    &[one("headhunter_win", include_str!("../../../../../content/modes/rules/scenarios/headhunter_win.json"))];

/// The scenarios of the built-in script whose `rules` line names it
/// `name`; none for a name no built-in has.
pub fn scenarios(name: &str) -> &'static [BuiltinScenario] {
    match name {
        "Slayer" => SLAYER,
        "Capture the Flag" => CTF,
        "Assault" => ASSAULT,
        "Oddball" => ODDBALL,
        "King of the Hill" => KING,
        "Territories" => TERRITORIES,
        "Juggernaut" => JUGGERNAUT,
        "Gun Game" => GUN_GAME,
        "Race" => RACE,
        "VIP" => VIP,
        "Headhunter" => HEADHUNTER,
        _ => &[],
    }
}

/// The script a scenario file is for, by its stem: the longest of `scripts`
/// it is, or starts with before a `_` (`h3_vip_takedown` is `h3_vip`'s).
pub fn owner<'a>(scenario: &str, scripts: &[&'a str]) -> Option<&'a str> {
    scripts
        .iter()
        .copied()
        .filter(|s| scenario.strip_prefix(s).is_some_and(|rest| rest.is_empty() || rest.starts_with('_')))
        .max_by_key(|s| s.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Scenario;

    #[test]
    fn every_builtin_scenario_passes_on_its_script() {
        let mut ran = 0;
        for b in super::super::ALL.iter().chain(super::super::LISTED).filter(|b| b.preset.is_none()) {
            let name = crate::compile(b.source).unwrap().header.name;
            for s in scenarios(&name) {
                let scenario: Scenario = serde_json::from_str(s.json).unwrap_or_else(|e| panic!("{}: {e}", s.name));
                let t = crate::expect::test(b.source, &scenario).unwrap_or_else(|e| panic!("{}: {e}", s.name));
                assert!(t.passed(), "{}: {:?}", s.name, t.misses);
                ran += 1;
            }
        }
        assert_eq!(ran, 12);
    }

    /// An option of the script changed under it shows as a miss, on the
    /// line of the handler that scores.
    #[test]
    fn a_changed_script_fails_its_scenario_on_a_line() {
        let src = crate::form::set_default(super::super::CTF, "flag_points", 2).unwrap();
        let scenario: Scenario = serde_json::from_str(scenarios("Capture the Flag")[0].json).unwrap();
        let t = crate::expect::test(&src, &scenario).unwrap();
        assert_eq!(t.misses.len(), 1, "{:?}", t.misses);
        assert_eq!(t.misses[0].words, "player 0 scored 2, not 1");
        let line = t.misses[0].line.expect("a line") as usize;
        assert!(src.lines().nth(line - 1).unwrap().trim_start().starts_with("on "), "line {line}");
    }

    #[test]
    fn a_scenario_is_the_longest_script_name_it_starts_with() {
        let scripts = ["h3_vip", "h3", "gun_game"];
        assert_eq!(owner("h3_vip_takedown", &scripts), Some("h3_vip"));
        assert_eq!(owner("h3_ctf_plays", &scripts), Some("h3"));
        assert_eq!(owner("gun_game", &scripts), Some("gun_game"));
        assert_eq!(owner("gun_games", &scripts), None);
    }
}
