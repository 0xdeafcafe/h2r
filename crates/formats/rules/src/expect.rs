//! What a scenario expects of its run, and which line of the script a miss
//! comes from. A [`Scenario`] file may carry an `expect` block, or have the
//! run's whole printout beside it (`<name>.expected`,
//! `scripts/h3-rules-check.sh`); `h2 rules run` and Studio's Game types
//! screen judge both here. See `docs/formats/rules/rules-engine-security.md`,
//! "Tooling".

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ir::{Event, Op};
use crate::lang::ast::Item;
use crate::scenario::{self, RunResult, Scenario};
use crate::{Ir, caps};

/// How a run must come out. Each field left out is not judged; a script
/// error fails the run whatever it expects.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    /// Each player's score at the end, by slot.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scores: BTreeMap<u8, i32>,
    /// Each team's score at the end: its players' scores added up.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub teams: BTreeMap<u8, i32>,
    /// Whether the script ends the round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<bool>,
    /// How many times the script makes an action, by its name
    /// (`"spawn_objective": 2`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub calls: BTreeMap<String, usize>,
}

impl Expect {
    /// What `run` did, as the expectation a kept match is saved with: every
    /// player's score, every team's when there is more than one, and
    /// whether the round ended.
    pub fn of(run: &RunResult) -> Expect {
        let mut teams = BTreeMap::new();
        if run.game.teams.len() > 1 {
            for &t in &run.game.teams {
                teams.insert(t, team_score(run, t));
            }
        }
        Expect {
            scores: run.game.players.iter().map(|(&slot, p)| (slot, p.score)).collect(),
            teams,
            ended: Some(run.ended_at.is_some()),
            calls: BTreeMap::new(),
        }
    }
}

/// One thing a run did not do as expected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Miss {
    /// What happened and what was expected: "player 0 scored 2, not 3".
    pub words: String,
    /// The script's line (from 1) that did it, or the line of the first
    /// handler that could have: an `on` line. `None` when no line of this
    /// file can be named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// A scenario's run and where it missed.
#[derive(Clone, Debug)]
pub struct Tested {
    pub run: RunResult,
    pub misses: Vec<Miss>,
}

impl Tested {
    pub fn passed(&self) -> bool {
        self.misses.is_empty()
    }
}

/// Builds `src`, runs `scenario` over it and judges the run. `Err` is why
/// nothing ran.
pub fn test(src: &str, scenario: &Scenario) -> Result<Tested, String> {
    let (ir, _) = crate::build(src).map_err(|e| format!("the script does not build: {e}"))?;
    let run = scenario::run(ir.clone(), scenario).map_err(|e| format!("the scenario did not run: {e}"))?;
    let misses = judge(src, &ir, scenario, &run);
    Ok(Tested { run, misses })
}

/// Where `run`, a run of `ir` over `scenario`, missed what the scenario
/// expects. `src` is the source `ir` was built from: it gives the lines.
pub fn judge(src: &str, ir: &Ir, scenario: &Scenario, run: &RunResult) -> Vec<Miss> {
    let lines = Lines { ir, on: handler_lines(src, ir) };
    let mut out = Vec::new();
    if let Some(e) = run.script_error {
        out.push(Miss { words: run.outcome(), line: lines.of(e.handler as usize) });
    }
    let Some(expect) = &scenario.expect else { return out };
    for (&slot, &want) in &expect.scores {
        let Some(p) = run.game.players.get(&slot) else {
            out.push(Miss { words: format!("the scenario has no player {slot}"), line: None });
            continue;
        };
        if p.score != want {
            out.push(Miss {
                words: format!("player {slot} scored {}, not {want}", p.score),
                line: lines.maker(run, "score"),
            });
        }
    }
    for (&team, &want) in &expect.teams {
        let got = team_score(run, team);
        if got != want {
            out.push(Miss { words: format!("team {team} scored {got}, not {want}"), line: lines.maker(run, "score") });
        }
    }
    match (expect.ended, run.ended_at) {
        (Some(true), None) => out.push(Miss {
            words: "the script did not end the round".into(),
            line: lines.maker(run, "end_round"),
        }),
        (Some(false), Some(tick)) => out.push(Miss {
            words: format!("the script ended the round at tick {tick}"),
            line: lines.maker(run, "end_round"),
        }),
        _ => {}
    }
    for (name, &want) in &expect.calls {
        if !caps::ENTRIES.iter().any(|e| e.name == name) {
            out.push(Miss { words: format!("no action is called `{name}`"), line: None });
            continue;
        }
        let got = run.ticks.iter().flat_map(|t| &t.calls).filter(|c| c.entry == name).count();
        if got != want {
            let times = |n: usize| if n == 1 { "once".to_owned() } else { format!("{n} times") };
            out.push(Miss {
                words: format!("`{name}` was called {}, not {}", times(got), times(want)),
                line: lines.maker(run, name),
            });
        }
    }
    out
}

/// The first line where a run's printout ([`RunResult::printout`] with its
/// trace) differs from the `.expected` file kept beside its scenario.
pub fn differs(printout: &str, expected: &str) -> Option<Miss> {
    let (got, want) = (printout.trim_end(), expected.trim_end());
    if got == want {
        return None;
    }
    let mut got = got.lines();
    let mut want = want.lines();
    let mut n = 0;
    loop {
        n += 1;
        let words = match (got.next(), want.next()) {
            (Some(a), Some(b)) if a == b => continue,
            (Some(a), Some(b)) => format!("output line {n} is \"{}\", not \"{}\"", a.trim(), b.trim()),
            (Some(a), None) => format!("output line {n}, \"{}\", is one more than expected", a.trim()),
            (None, Some(b)) => format!("the output stops before line {n}, \"{}\"", b.trim()),
            (None, None) => "the output differs in its line endings".to_owned(),
        };
        return Some(Miss { words, line: None });
    }
}

fn team_score(run: &RunResult, team: u8) -> i32 {
    run.game.players.values().filter(|p| p.team == team).map(|p| p.score).sum()
}

/// The line of each handler's `on`, in the IR's order. `None` when the
/// source's handlers are not the IR's one for one (a script of several
/// files), so no line is ever a wrong one.
fn handler_lines(src: &str, ir: &Ir) -> Option<Vec<u32>> {
    let tokens = crate::lang::lex::lex(src).ok()?;
    let (script, errors) = crate::lang::parse::parse_recovering(&tokens);
    if !errors.is_empty() {
        return None;
    }
    let on: Vec<(&str, u32)> = script
        .items
        .iter()
        .filter_map(|i| match i {
            Item::On { event, pos, .. } => Some((event.as_str(), pos.line)),
            _ => None,
        })
        .collect();
    let same = on.len() == ir.handlers.len()
        && on.iter().zip(&ir.handlers).all(|(&(name, _), h)| Event::named(name) == Some(h.event));
    same.then(|| on.into_iter().map(|(_, line)| line).collect())
}

struct Lines<'a> {
    ir: &'a Ir,
    on: Option<Vec<u32>>,
}

impl Lines<'_> {
    fn of(&self, handler: usize) -> Option<u32> {
        self.on.as_ref()?.get(handler).copied()
    }

    /// The handler behind the run's last call of `entry`; when it made
    /// none, the first handler that could.
    fn maker(&self, run: &RunResult, entry: &str) -> Option<u32> {
        let last = run.ticks.iter().rev().find_map(|t| {
            let at = t.calls.iter().rposition(|c| c.entry == entry)?;
            let fired = t.made.iter().position(|&(from, to)| (from..to).contains(&at));
            Some(fired.and_then(|i| t.fired.get(i)).map(|(event, _)| *event))
        });
        let event = last.flatten();
        self.calling(entry, event).or_else(|| self.calling(entry, None)).and_then(|h| self.of(h))
    }

    /// The first handler whose code calls `entry`, of `event`'s handlers
    /// when one is named. The per-tick group, `tick`, runs the timers too.
    fn calling(&self, entry: &str, event: Option<&str>) -> Option<usize> {
        self.ir.handlers.iter().position(|h| {
            let of_event = match event {
                None => true,
                Some("tick") => matches!(h.event, Event::Tick | Event::Timer),
                Some(name) => h.event.name() == name,
            };
            of_event
                && h.code.iter().any(|op| {
                    matches!(op, Op::Call { entry: id, .. }
                        if caps::entry(*id, caps::API_VERSION).is_some_and(|e| e.name == entry))
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"rules "Count" 1
type slayer

on spawn(p) {
    score(p, 1)
}

on kill(victim, killer) {
    if killer != none {
        score(killer, 1)
        end_round(killer.team)
    }
}
"#;

    fn scenario(expect: &str) -> Scenario {
        serde_json::from_str(&format!(
            r#"{{"players":[{{"slot":0}},{{"slot":1,"team":1}}],
                "ticks":[{{"events":[{{"spawn":0}}]}},{{"events":[{{"kill":{{"victim":1,"killer":0}}}}]}}],
                "expect":{expect}}}"#
        ))
        .unwrap()
    }

    fn misses(expect: &str) -> Vec<(String, Option<u32>)> {
        test(SRC, &scenario(expect)).unwrap().misses.into_iter().map(|m| (m.words, m.line)).collect()
    }

    #[test]
    fn a_run_that_does_what_it_should_misses_nothing() {
        assert!(misses(r#"{"scores":{"0":2,"1":0},"teams":{"0":2},"ended":true,"calls":{"score":2}}"#).is_empty());
        assert!(misses("{}").is_empty());
    }

    #[test]
    fn a_miss_says_what_happened_and_names_the_handler_that_did_it() {
        assert_eq!(misses(r#"{"scores":{"0":3}}"#), [("player 0 scored 2, not 3".to_owned(), Some(8))]);
        assert_eq!(misses(r#"{"teams":{"1":2}}"#), [("team 1 scored 0, not 2".to_owned(), Some(8))]);
        assert_eq!(misses(r#"{"ended":false}"#), [("the script ended the round at tick 1".to_owned(), Some(8))]);
        assert_eq!(misses(r#"{"calls":{"score":1}}"#), [("`score` was called 2 times, not once".to_owned(), Some(8))]);
        assert_eq!(misses(r#"{"calls":{"delete":1}}"#), [("`delete` was called 0 times, not once".to_owned(), None)]);
        assert_eq!(misses(r#"{"calls":{"scoer":1}}"#), [("no action is called `scoer`".to_owned(), None)]);
        assert_eq!(misses(r#"{"scores":{"7":1}}"#), [("the scenario has no player 7".to_owned(), None)]);
    }

    /// With no call made, the line is the first handler that could make it.
    #[test]
    fn a_call_never_made_names_the_handler_that_makes_it() {
        let mut s = scenario(r#"{"ended":true}"#);
        s.ticks.truncate(1);
        let got = test(SRC, &s).unwrap().misses;
        assert_eq!(got, [Miss { words: "the script did not end the round".into(), line: Some(8) }]);
    }

    #[test]
    fn a_kept_match_expects_what_it_did() {
        let mut s = scenario("{}");
        let first = test(SRC, &s).unwrap();
        let expect = Expect::of(&first.run);
        assert_eq!(expect.scores, BTreeMap::from([(0, 2), (1, 0)]));
        assert_eq!(expect.ended, Some(true));
        s.expect = Some(expect);
        assert!(test(SRC, &s).unwrap().passed());
        let again: Scenario = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(again, s);
    }

    #[test]
    fn a_printout_is_compared_to_the_first_line_that_differs() {
        assert_eq!(differs("a\nb\n", "a\nb"), None);
        assert_eq!(differs("a\nb\n", "a\nc\n").unwrap().words, "output line 2 is \"b\", not \"c\"");
        assert_eq!(differs("a\n", "a\nc\n").unwrap().words, "the output stops before line 2, \"c\"");
        assert_eq!(differs("a\nb\n", "a\n").unwrap().words, "output line 2, \"b\", is one more than expected");
    }

    #[test]
    fn a_scenario_with_an_unknown_expectation_is_refused() {
        assert!(serde_json::from_str::<Scenario>(r#"{"expect":{"score":1}}"#).is_err());
    }
}
