//! Select a few events leading up to the first score, or the last
//! illustrated event when nobody scored. Trace lines are zero based.

use std::sync::Arc;
use rules::scenario::{Scenario, ScenarioEvent};
use rules::vm::Arg;
use rules::workbench::SPAWNED_BASE;

use crate::app::rules_edit::cases::CaseRun;
use crate::ui::kit::event_strip::{Event, Mark};

pub(super) struct Strip {
    source: Arc<Scenario>,
    pub events: Vec<Event>,
    pub lines: Vec<usize>,
    pub picked: Option<usize>,
}

impl Strip {
    pub fn from_run(run: &CaseRun) -> Option<Self> {
        let source = run.scenario.clone()?;
        let player = |slot| (Mark::Player(slot), source.players.iter().find(|p| p.slot == slot).map(|p| p.team));
        let map_team = |object| source.map.as_ref()?.iter().find(|p| p.object == object)?.team;
        // The simulator allocates objectives in call order. A placed item
        // has its own team in the scenario map.
        let spawned: Vec<_> = run.timeline.iter().filter(|(_, _, call)| call.entry == "spawn_objective").map(|(_, _, call)| {
            match call.args.get(2) { Some(Arg::Team(team)) => *team, _ => None }
        }).collect();
        let object_team = |id: u32| map_team(id).or_else(|| {
            let slot = id.checked_sub(SPAWNED_BASE)? as usize;
            spawned.get(slot).copied().flatten()
        });
        let mut moments = Vec::new();
        // Only show inputs the simulator actually reported. In particular
        // a stopped run may have fewer events than the scenario file.
        let mut tick = None;
        let mut input = 0;
        for (line, words) in run.printout.lines().enumerate() {
            if let Some((number, _)) = words.strip_prefix("tick ").and_then(|s| s.split_once(':')) {
                tick = number.parse::<u32>().ok();
                input = 0;
                continue;
            }
            let Some(tick) = tick else { continue };
            let Some((name, _)) = words.strip_prefix("  on ").and_then(|s| s.split_once(':')) else { continue };
            if !matches!(name, "pickup" | "drop" | "enter" | "leave" | "kill") { continue; }
            let Some(step) = source.ticks.get(tick as usize) else { continue };
            let Some(i) = step.events[input..].iter().position(|e| e.input().is_some_and(|x| x.event().name() == name)) else { continue };
            input += i + 1;
            let (left, right, name, detail) = match &step.events[input - 1] {
                ScenarioEvent::Pickup { player: p, object } | ScenarioEvent::Drop { player: p, object } => {
                    let (name, action) = if name == "pickup" { ("Pickup", "picks up") } else { ("Drop", "drops") };
                    (player(*p), (Mark::Object, object_team(*object)), name, format!("Player {p} {action} object {object}"))
                }
                ScenarioEvent::Enter { zone, object } | ScenarioEvent::Leave { zone, object } => {
                    let (name, action) = if name == "enter" { ("Enter", "enters") } else { ("Leave", "leaves") };
                    let Some(p) = source.players.iter().find(|p| p.unit == Some(*object)) else { continue };
                    (player(p.slot), (Mark::Zone, map_team(*zone)), name, format!("Player {} {action} zone {zone}", p.slot))
                }
                ScenarioEvent::Kill { killer: Some(k), victim } => {
                    (player(*k), player(*victim), "Kill", format!("Player {k} kills player {victim}"))
                }
                _ => continue,
            };
            moments.push((line, Event { tick, name, detail, left, right }));
        }
        let mut score = None;
        for (tick, line, call) in &run.timeline {
            let (left, right, name, detail) = match (call.entry, call.args.as_slice()) {
                ("score", [Arg::Player(Some(p)), Arg::Int(n)]) => {
                    score.get_or_insert(*line);
                    (player(*p), (Mark::Points(*n), None), "Score", format!("Player {p} receives {n:+}"))
                }
                ("reset_objective", [Arg::Object(Some(o)), ..]) => {
                    let team = object_team(*o);
                    ((Mark::Object, team), (Mark::Zone, team), "Return", format!("Objective {o} returns home"))
                }
                _ => continue,
            };
            moments.push((*line, Event { tick: *tick, name, detail, left, right }));
        }
        moments.sort_by_key(|(line, _)| *line);
        let end = score.map_or(moments.len(), |line| moments.partition_point(|(n, _)| *n <= line));
        let start = end.saturating_sub(3);
        let (lines, events): (Vec<_>, Vec<_>) = moments.into_iter().skip(start).take(end - start).unzip();
        let picked = events.len().checked_sub(1);
        Some(Self { source, events, lines, picked })
    }

    pub fn matches(&self, run: &CaseRun) -> bool {
        run.scenario.as_ref().is_some_and(|input| Arc::ptr_eq(&self.source, input))
    }

    pub fn line(&self) -> Option<usize> {
        self.lines.get(self.picked?).copied()
    }
}
