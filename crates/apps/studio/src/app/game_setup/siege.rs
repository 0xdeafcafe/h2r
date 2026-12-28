//! The Siege tool of the Map home (docs/apps/studio/game-setup.md, "Siege"):
//! the open map's Siege layout, phase by phase, saved as its map variant.
//!
//! A layout is the form of the built-in layouts and `h2 siege layout`
//! (`forge_doc::siege_layout`; docs/formats/rules/rules-engine-modes.md,
//! "Siege layouts"): labels on the map's own entries. Each site is a
//! territory flag numbered by the phase it is taken in; the goal (the final
//! stand) is a flag numbered by the number of site phases; each phase's spawn areas are starting locations
//! labelled `siege_attack` or `siege_defend` with the phase; a gate is a
//! solid object (`siege_barrier`) that stands open from its phase on. The
//! phases run 0 to `phases - 1` for the sites, and the final assault is
//! phase `phases`.
//!
//! **Plan from map** runs the layout recipe over the open map as edited
//! (`siege.layout`'s plan) and takes its result; every entry can then be
//! moved to another phase, added or taken out on the timeline. Save writes
//! `map-variants/<map>/siege.h2mapvariant` of the edit target, a labels-only
//! document siege.rules reads as it reads a built-in layout.
use forge_doc::BlockKind;
use forge_doc::siege_layout::{Barrier, Plan, SiegeFlag, SiegeMap};
use scenario_edit::Session;
use serde_json::{Value, json};

use super::super::App;
use super::super::package_doc::Refusal;
use super::Check;
use super::variant_doc::{self, BaseLabel, Parts};

pub const SITE: &str = "siege_site";
pub const GOAL: &str = "siege_goal";
pub const ATTACK: &str = "siege_attack";
pub const DEFEND: &str = "siege_defend";
pub const BARRIER: &str = "siege_barrier";
/// The most site phases a layout has (`siege.rules`' spawn labels number
/// up to 16).
pub const MAX_PHASES: i32 = 8;

/// Which side spawns at a start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Attack,
    Defend,
}

impl Side {
    pub fn of(word: &str) -> Option<Self> {
        match word {
            "attack" | ATTACK => Some(Self::Attack),
            "defend" | DEFEND => Some(Self::Defend),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Attack => "attack",
            Self::Defend => "defend",
        }
    }
}

/// A layout: the labels it puts on the map's entries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Territory flags and the phase each is a site of.
    pub sites: Vec<(u32, i32)>,
    /// The final stand's flag.
    pub goal: Option<u32>,
    /// Starting locations and the phase each side spawns there.
    pub attack: Vec<(u32, i32)>,
    pub defend: Vec<(u32, i32)>,
    pub barriers: Vec<Barrier>,
}

impl Layout {
    /// The site phases: one past the highest site's.
    pub fn phases(&self) -> i32 {
        self.sites.iter().map(|s| s.1 + 1).max().unwrap_or(0)
    }

    pub fn of_plan(plan: &Plan) -> Self {
        Self {
            sites: plan.sites.clone(),
            goal: Some(plan.goal),
            attack: plan.attack.clone(),
            defend: plan.defend.clone(),
            barriers: plan.barriers.clone(),
        }
    }

    /// The labels the variant writes, in the recipe's order.
    pub fn labels(&self) -> Vec<BaseLabel> {
        let mut out = Vec::new();
        let l = |block, index, text: &str, number| BaseLabel { block, index, label: text.to_owned(), number };
        for &(i, n) in &self.sites {
            out.push(l(BlockKind::NetgameFlags, i, SITE, Some(n)));
        }
        if let Some(g) = self.goal {
            out.push(l(BlockKind::NetgameFlags, g, GOAL, Some(self.phases())));
        }
        for &(i, n) in &self.attack {
            out.push(l(BlockKind::StartingLocations, i, ATTACK, Some(n)));
        }
        for &(i, n) in &self.defend {
            out.push(l(BlockKind::StartingLocations, i, DEFEND, Some(n)));
        }
        for b in &self.barriers {
            out.push(l(b.block, b.index, BARRIER, Some(b.phase)));
        }
        out
    }

    /// A layout read back from its labels; labels of any other kind are
    /// left out.
    pub fn of_labels(labels: &[BaseLabel]) -> Self {
        let mut out = Self::default();
        for b in labels {
            let n = b.number.unwrap_or(0);
            match (b.label.as_str(), b.block) {
                (SITE, BlockKind::NetgameFlags) => out.sites.push((b.index, n)),
                (GOAL, BlockKind::NetgameFlags) => out.goal = Some(b.index),
                (ATTACK, BlockKind::StartingLocations) => out.attack.push((b.index, n)),
                (DEFEND, BlockKind::StartingLocations) => out.defend.push((b.index, n)),
                (BARRIER, block) if forge_doc::SOLID_BLOCKS.contains(&block) => {
                    out.barriers.push(Barrier { block, index: b.index, phase: n });
                }
                _ => {}
            }
        }
        out
    }

    /// Why the layout cannot be saved: no goal, no site, a phase with no
    /// site between the first and the last.
    pub fn refusal(&self) -> Option<String> {
        if self.sites.is_empty() {
            return Some("a Siege layout takes at least one site".into());
        }
        if self.goal.is_none() {
            return Some("a Siege layout needs its final stand: set the goal".into());
        }
        for p in 0..self.phases() {
            if !self.sites.iter().any(|s| s.1 == p) {
                return Some(format!("phase {p} has no site: each phase is taken at a site"));
            }
        }
        None
    }
}

/// A phase's name as the editor shows it: Phase 1 onward, the final
/// assault last.
pub fn phase_name(phase: i32, last: i32) -> String {
    if phase == last { "Final".to_owned() } else { format!("Phase {}", phase + 1) }
}

impl Layout {
    /// The readiness list: sites in every phase and the goal (Save waits on
    /// both), attack and defend spawns in every phase, the gates, and
    /// whether it is saved.
    pub fn checks(&self, saved: bool, dirty: bool) -> Vec<Check> {
        let last = self.phases();
        let missing = |list: &[(u32, i32)]| -> Vec<String> {
            (0..=last).filter(|p| !list.iter().any(|s| s.1 == *p)).map(|p| phase_name(p, last)).collect()
        };
        let spawns = |label, list: &[(u32, i32)]| {
            let gaps = missing(list);
            Check {
                label,
                done: gaps.is_empty(),
                note: if gaps.is_empty() { "Every phase has one".into() } else { format!("None in {}", gaps.join(", ")) },
                blocks: false,
            }
        };
        let site_gaps: Vec<String> = missing(&self.sites).into_iter().filter(|n| n != "Final").collect();
        vec![
            Check {
                label: "Sites",
                done: !self.sites.is_empty() && site_gaps.is_empty(),
                note: if self.sites.is_empty() {
                    "Take a flag as phase 1's site, or Plan from map".into()
                } else if site_gaps.is_empty() {
                    format!("{} across {last} phases", self.sites.len())
                } else {
                    format!("No site in {}", site_gaps.join(", "))
                },
                blocks: true,
            },
            Check {
                label: "Final stand",
                done: self.goal.is_some(),
                note: self.goal.map_or_else(|| "Pick the goal flag in Final".into(), |g| format!("flag {g}")),
                blocks: true,
            },
            spawns("Attack spawns", &self.attack),
            spawns("Defend spawns", &self.defend),
            Check {
                label: "Gates",
                done: !self.barriers.is_empty(),
                note: match self.barriers.len() {
                    0 => "Optional: objects that open as a phase starts".into(),
                    n => format!("{n} set"),
                },
                blocks: false,
            },
            Check {
                label: "Saved",
                done: saved && !dirty,
                note: match (saved, dirty) {
                    (_, true) => "Unsaved changes".into(),
                    (false, false) => "Not in the edit target yet".into(),
                    (true, false) => "Up to date".into(),
                },
                blocks: false,
            },
        ]
    }
}

/// One phase of a [`Walk`]: the flag the walker stood on, whether the
/// script opened each side's spawns for it, the starts the layout gives
/// each side there, and the gates the script opened during it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkPhase {
    pub phase: i32,
    pub flag: u32,
    pub attack_opened: bool,
    pub defend_opened: bool,
    pub attack_starts: usize,
    pub defend_starts: usize,
    pub gates_opened: usize,
    /// The script sent the attackers' bots at this phase's flag.
    pub bots_sent: bool,
}

/// What **Walk phases** found: the `siege` script run on the fake game
/// (`rules::scenario`) over the layout as it was (`forge_doc::siege_layout::scenario`),
/// one attacker standing on the first site of each phase in turn, then on
/// the goal. It checks the script's reading of the labels; it does not
/// check the map's geometry, reachability or balance.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    /// The layout walked: a later edit makes the walk out of date.
    pub layout: Layout,
    /// The attackers took the goal and the round ended, with no script error.
    pub won: bool,
    /// How the run ended, in a sentence (`RunResult::outcome`).
    pub outcome: String,
    pub phases: Vec<WalkPhase>,
    /// What the script showed the players, in order.
    pub lines: Vec<String>,
}

impl Walk {
    pub fn json(&self, current: &Layout) -> Value {
        json!({
            "won": self.won,
            "outcome": self.outcome,
            "stale": self.layout != *current,
            "phases": self.phases.iter().map(|p| json!({
                "phase": p.phase, "flag": p.flag,
                "attack_opened": p.attack_opened, "defend_opened": p.defend_opened,
                "attack_starts": p.attack_starts, "defend_starts": p.defend_starts,
                "gates_opened": p.gates_opened, "bots_sent": p.bots_sent,
            })).collect::<Vec<_>>(),
            "lines": self.lines,
        })
    }
}

/// The built-in `siege` script, compiled once.
fn siege_source() -> Result<&'static str, String> {
    static REGISTRY: std::sync::OnceLock<rules::builtin::Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(rules::builtin::Registry::baked);
    registry.script("siege").map(|s| s.source.as_str()).ok_or_else(|| "the built-in set has no siege script".to_owned())
}

/// Walk `layout`'s phases with the `siege` script on the fake game, as one
/// round (`rules/tests/modes.rs` walks the built-in layouts the same way).
/// Refused while Save would refuse the layout.
pub fn walk(layout: &Layout) -> Result<Walk, String> {
    use forge_doc::siege_layout::{self as sl, Plan};
    use rules::ir::OptionValue;
    use rules::vm::Arg;
    if let Some(why) = layout.refusal() {
        return Err(why);
    }
    let goal = layout.goal.ok_or("set the goal first")?;
    let plan = Plan {
        sites: layout.sites.clone(),
        goal,
        attack: layout.attack.clone(),
        defend: layout.defend.clone(),
        barriers: layout.barriers.clone(),
        phases: layout.phases(),
    };
    let mut scenario: rules::scenario::Scenario =
        serde_json::from_value(sl::scenario(&plan)).map_err(|e| format!("the walk: {e}"))?;
    let (ir, _) = rules::build(siege_source()?).map_err(|e| format!("the siege script does not build: {e}"))?;
    // One round: a second would swap the sides.
    let bits = scenario.options.unwrap_or_else(|| ir.default_options());
    let given: Vec<(String, OptionValue)> = (0..ir.options.len())
        .map(|i| {
            let name = ir.option_name(i).to_owned();
            let v = if name == "round_count" { 1 } else { ir.option_value(bits, &name).unwrap_or_default() };
            (name, OptionValue::Int(i64::from(v)))
        })
        .collect();
    scenario.options = Some(ir.pack_options(&given).map_err(|e| format!("the siege options: {e:?}"))?);
    let r = rules::scenario::run(ir, &scenario).map_err(|e| format!("the walk did not run: {e}"))?;
    let calls = |entry: &str| -> Vec<(u32, Vec<Arg>)> {
        r.ticks
            .iter()
            .flat_map(|t| t.calls.iter().filter(move |c| c.entry == entry).map(move |c| (t.tick, c.args.clone())))
            .collect()
    };
    let opened: Vec<(String, i32)> = calls("spawn_areas")
        .into_iter()
        .filter_map(|(_, a)| match a.as_slice() {
            [_, Arg::Label(l), Arg::Int(n)] => Some((l.clone(), *n)),
            _ => None,
        })
        .collect();
    let sent: Vec<u32> = calls("bot_goal_attack")
        .into_iter()
        .filter_map(|(_, a)| match a.as_slice() {
            [_, Arg::Object(Some(z))] => Some(*z),
            _ => None,
        })
        .collect();
    let gate_ticks: Vec<u32> = calls("set_open")
        .into_iter()
        .filter_map(|(t, a)| match a.as_slice() {
            [Arg::Object(Some(o)), Arg::Bool(true)] if *o >= sl::SCENARIO_OBJECT => Some(t),
            _ => None,
        })
        .collect();
    let last = plan.phases;
    let tick_phase = |t: u32| (t as usize / sl::SCENARIO_PHASE_TICKS) as i32;
    let phases = (0..=last)
        .map(|p| {
            let flag = if p == last { goal } else { plan.sites.iter().find(|s| s.1 == p).map_or(goal, |s| s.0) };
            let of = |list: &[(u32, i32)]| list.iter().filter(|s| s.1 == p).count();
            WalkPhase {
                phase: p,
                flag,
                attack_opened: opened.iter().any(|(l, n)| l == ATTACK && *n == p),
                defend_opened: opened.iter().any(|(l, n)| l == DEFEND && *n == p),
                attack_starts: of(&plan.attack),
                defend_starts: of(&plan.defend),
                gates_opened: gate_ticks.iter().filter(|t| tick_phase(**t) == p).count(),
                bots_sent: sent.contains(&(sl::SCENARIO_FLAG + flag)),
            }
        })
        .collect();
    let won = r.script_error.is_none() && r.ended_at.is_some() && r.game.players.get(&0).is_some_and(|p| p.score > 0);
    Ok(Walk {
        layout: layout.clone(),
        won,
        outcome: r.outcome(),
        phases,
        lines: r.game.messages.iter().map(|m| m.line.clone()).collect(),
    })
}

/// The tool's state for the open map.
#[derive(Clone, Debug)]
pub struct SiegeTool {
    pub map: Option<String>,
    pub layout: Layout,
    pub saved: Option<Layout>,
    pub source: Option<(String, String)>,
    /// The timeline's phase: what the place rows label next.
    pub phase: i32,
    pub overlay: bool,
    /// The last **Walk phases**, or why it could not run.
    pub walk: Option<Result<Walk, String>>,
}

impl Default for SiegeTool {
    fn default() -> Self {
        Self { map: None, layout: Layout::default(), saved: None, source: None, phase: 0, overlay: true, walk: None }
    }
}

/// An edit of the layout.
#[derive(Clone, Debug, PartialEq)]
pub enum SiegeEdit {
    /// The timeline's phase.
    Phase(i32),
    /// Flag `flag` is a site of `phase`, or no site (`None`).
    Site { flag: u32, phase: Option<i32> },
    Goal(Option<u32>),
    /// Start `start` is `side`'s in `phase`, or neither side's (`None`).
    Start { start: u32, side: Side, phase: Option<i32> },
    /// A gate: the solid entry opens from `phase` on, or is no gate.
    Barrier { block: BlockKind, index: u32, phase: Option<i32> },
    /// The whole layout (Plan from map, a reset).
    Layout(Box<Layout>),
    Overlay(bool),
}

fn check_phase(n: i32) -> Result<(), String> {
    if !(0..=MAX_PHASES).contains(&n) {
        return Err(format!("a phase is 0 to {MAX_PHASES}, not {n}"));
    }
    Ok(())
}

impl SiegeTool {
    pub fn apply(&mut self, edit: SiegeEdit) -> Result<(), String> {
        let l = &mut self.layout;
        match edit {
            SiegeEdit::Phase(n) => {
                check_phase(n)?;
                self.phase = n;
            }
            SiegeEdit::Site { flag, phase } => {
                if let Some(n) = phase {
                    check_phase(n)?;
                    if n == MAX_PHASES {
                        return Err("the last phase is the final assault on the goal: a site is in an earlier one".into());
                    }
                }
                l.sites.retain(|s| s.0 != flag);
                if l.goal == Some(flag) && phase.is_some() {
                    l.goal = None;
                }
                if let Some(n) = phase {
                    l.sites.push((flag, n));
                    l.sites.sort_by_key(|s| (s.1, s.0));
                }
            }
            SiegeEdit::Goal(flag) => {
                if let Some(f) = flag {
                    l.sites.retain(|s| s.0 != f);
                }
                l.goal = flag;
            }
            SiegeEdit::Start { start, side, phase } => {
                if let Some(n) = phase {
                    check_phase(n)?;
                }
                // A start has one label: the other side's goes.
                l.attack.retain(|s| s.0 != start);
                l.defend.retain(|s| s.0 != start);
                if let Some(n) = phase {
                    let list = match side {
                        Side::Attack => &mut l.attack,
                        Side::Defend => &mut l.defend,
                    };
                    list.push((start, n));
                    list.sort_by_key(|s| (s.1, s.0));
                }
            }
            SiegeEdit::Barrier { block, index, phase } => {
                if !forge_doc::SOLID_BLOCKS.contains(&block) {
                    return Err(format!("a gate is scenery, a crate, a machine or a vehicle, not {}", block.name()));
                }
                if let Some(n) = phase {
                    check_phase(n)?;
                }
                l.barriers.retain(|b| (b.block, b.index) != (block, index));
                if let Some(phase) = phase {
                    l.barriers.push(Barrier { block, index, phase });
                    l.barriers.sort_by_key(|b| (b.phase, b.block.name(), b.index));
                }
            }
            SiegeEdit::Layout(layout) => *l = *layout,
            SiegeEdit::Overlay(on) => self.overlay = on,
        }
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        self.saved.as_ref().is_some_and(|s| *s != self.layout)
    }

    /// What the timeline shows: each phase with its sites, spawn areas and
    /// the gates that open in it, the final assault last.
    pub fn timeline(&self) -> Vec<Value> {
        let l = &self.layout;
        let last = l.phases();
        (0..=last)
            .map(|p| {
                let of = |list: &[(u32, i32)]| list.iter().filter(|s| s.1 == p).map(|s| s.0).collect::<Vec<_>>();
                json!({
                    "phase": p,
                    "final": p == last,
                    "sites": of(&l.sites),
                    "goal": if p == last { json!(l.goal) } else { Value::Null },
                    "attack": of(&l.attack),
                    "defend": of(&l.defend),
                    "gates": l.barriers.iter().filter(|b| b.phase == p).map(|b| json!({"block": b.block.name(), "index": b.index})).collect::<Vec<_>>(),
                })
            })
            .collect()
    }
}

/// The rows the recipe reads, from the open map's scenario as edited.
pub(crate) fn map_of(s: &scenario_edit::Scenario) -> Result<SiegeMap, String> {
    let flags = BlockKind::NetgameFlags;
    let starts = BlockKind::StartingLocations;
    let get = |kind: BlockKind, i: usize, field: &str| s.get(kind, i, field).map_err(|e| format!("{} {i}: {e}", kind.name()));
    let mut map = SiegeMap::default();
    for i in 0..s.block(flags).len() {
        map.flags.push(SiegeFlag {
            position: get(flags, i, "position")?.as_vec3().unwrap_or_default(),
            kind: get(flags, i, "type")?.as_int().unwrap_or(-1) as u16,
            team: get(flags, i, "team")?.as_int().unwrap_or(-1) as u16,
        });
    }
    for i in 0..s.block(starts).len() {
        map.starts.push(get(starts, i, "position")?.as_vec3().unwrap_or_default());
    }
    for kind in forge_doc::SOLID_BLOCKS {
        map.counts.insert(kind, s.block(kind).len() as u32);
    }
    Ok(map)
}

/// Where an entry the layout names stands, for the overlay.
pub fn position(session: &Session, block: BlockKind, index: u32) -> Option<[f32; 3]> {
    let s = session.scenario()?;
    s.get(block, index as usize, "position").ok()?.as_vec3()
}

impl App {
    /// The tool's state, made afresh for another map and read from the
    /// edit target's Siege variant of the map the first time.
    pub fn siege_tool(&mut self) -> &mut SiegeTool {
        let map = self.session.map_name().map(str::to_owned);
        if self.game_setup.siege.map != map {
            self.game_setup.siege = SiegeTool { map: map.clone(), ..SiegeTool::default() };
            if let Some(map) = map {
                let target = self.patch_package(None);
                let rel = variant_doc::source_of(&map, "siege");
                if let Ok(Some(doc)) = variant_doc::open(self, &target, &rel) {
                    let parts = variant_doc::read(&doc);
                    let t = &mut self.game_setup.siege;
                    t.layout = Layout::of_labels(&parts.labels);
                    t.source = Some((target, rel));
                }
            }
            let t = &mut self.game_setup.siege;
            t.saved = Some(t.layout.clone());
        }
        &mut self.game_setup.siege
    }

    /// Plan from map: the layout recipe over the open map as edited.
    /// On a level Siege is not for, such as a mission, that is the reason a
    /// refusal gives, not the flag stands the level lacks.
    pub fn siege_plan(&mut self, recipe: &forge_doc::siege_layout::Recipe) -> Result<(), String> {
        let blocked = self.map_mode_blocker();
        let scenario = self.session.scenario().ok_or("no map is open")?;
        let map = map_of(scenario)?;
        let plan = forge_doc::siege_layout::plan(&map, recipe).map_err(|why| blocked.map_or(why, str::to_owned))?;
        self.siege_tool().apply(SiegeEdit::Layout(Box::new(Layout::of_plan(&plan))))
    }

    /// **Walk phases**: [`walk`] over the layout as it is now, kept for the
    /// editor and `siege.status`.
    pub fn siege_walk(&mut self) -> Result<bool, String> {
        let result = walk(&self.siege_tool().layout);
        let won = result.as_ref().map(|w| w.won).map_err(Clone::clone);
        self.game_setup.siege.walk = Some(result);
        won
    }

    /// Save the layout as the open map's Siege variant in `package`.
    pub fn siege_save(&mut self, package: &str) -> Result<String, Refusal> {
        let map = self.session.map_name().ok_or_else(|| Refusal::Refused("no map is open".into()))?.to_owned();
        let layout = self.siege_tool().layout.clone();
        if let Some(why) = layout.refusal() {
            return Err(Refusal::Refused(why));
        }
        let counts = |kind: BlockKind| self.session.scenario().map_or(0, |s| s.block(kind).len() as u32);
        for b in layout.labels() {
            if b.index >= counts(b.block) {
                return Err(Refusal::Refused(format!("{} {} names {} {}, which the map does not have", b.label, b.index, b.block.name(), b.index)));
            }
        }
        let sha = variant_doc::base_hash(self).map_err(Refusal::Failed)?;
        let parts = Parts { labels: layout.labels(), ..Parts::default() };
        let title = variant_doc::title("Siege", &map);
        let doc = variant_doc::compose(&map, sha, &title, "Laid out in ick's Siege tool.", &parts).map_err(Refusal::Refused)?;
        let rel = variant_doc::source_of(&map, "siege");
        variant_doc::save(self, package, &rel, &doc)?;
        let t = &mut self.game_setup.siege;
        t.saved = Some(layout);
        t.source = Some((package.to_owned(), rel.clone()));
        Ok(rel)
    }

    /// What `siege.status` answers.
    pub fn siege_json(&mut self) -> Value {
        let blocked = self.map_mode_blocker();
        let t = self.siege_tool().clone();
        let at = |block, index| position(&self.session, block, index);
        let l = &t.layout;
        let flags = BlockKind::NetgameFlags;
        let starts = BlockKind::StartingLocations;
        json!({
            "map": t.map,
            "dirty": t.dirty(),
            "source": t.source.as_ref().map(|(p, r)| json!({"package": p, "path": r})),
            "phases": l.phases(),
            "phase": t.phase,
            "sites": l.sites.iter().map(|&(i, n)| json!({"flag": i, "phase": n, "position": at(flags, i)})).collect::<Vec<_>>(),
            "goal": l.goal.map(|g| json!({"flag": g, "position": at(flags, g)})),
            "attack": l.attack.iter().map(|&(i, n)| json!({"start": i, "phase": n, "position": at(starts, i)})).collect::<Vec<_>>(),
            "defend": l.defend.iter().map(|&(i, n)| json!({"start": i, "phase": n, "position": at(starts, i)})).collect::<Vec<_>>(),
            "gates": l.barriers.iter().map(|b| json!({"block": b.block.name(), "index": b.index, "phase": b.phase, "position": at(b.block, b.index)})).collect::<Vec<_>>(),
            "timeline": t.timeline(),
            "refusal": l.refusal(),
            "overlay": t.overlay,
            "checklist": l.checks(t.source.is_some(), t.dirty()).iter().map(Check::json).collect::<Vec<_>>(),
            "walk": match &t.walk {
                None => Value::Null,
                Some(Ok(w)) => w.json(l),
                Some(Err(why)) => json!({"refused": why}),
            },
            "blocked": blocked,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_edited_phase_by_phase_and_reads_back_from_its_labels() {
        let mut t = SiegeTool::default();
        t.apply(SiegeEdit::Site { flag: 2, phase: Some(0) }).unwrap();
        t.apply(SiegeEdit::Site { flag: 3, phase: Some(1) }).unwrap();
        t.apply(SiegeEdit::Goal(Some(1))).unwrap();
        t.apply(SiegeEdit::Start { start: 0, side: Side::Attack, phase: Some(0) }).unwrap();
        t.apply(SiegeEdit::Start { start: 4, side: Side::Defend, phase: Some(2) }).unwrap();
        t.apply(SiegeEdit::Barrier { block: BlockKind::Crates, index: 22, phase: Some(2) }).unwrap();
        assert_eq!(t.layout.phases(), 2);
        assert_eq!(t.layout.refusal(), None);
        let timeline = t.timeline();
        assert_eq!(timeline.len(), 3, "two site phases and the final assault");
        assert_eq!(timeline[2]["goal"], json!(1));
        assert_eq!(timeline[2]["gates"][0]["index"], json!(22));
        let back = Layout::of_labels(&t.layout.labels());
        assert_eq!(back, t.layout);
        let goal = t.layout.labels().into_iter().find(|l| l.label == GOAL).unwrap();
        assert_eq!(goal.number, Some(2), "the goal's number marks the layout as phased");
        // A start moved to the other side loses its first label.
        t.apply(SiegeEdit::Start { start: 0, side: Side::Defend, phase: Some(1) }).unwrap();
        assert!(t.layout.attack.is_empty());
        // A site taken out leaves a gap the save refuses.
        t.apply(SiegeEdit::Site { flag: 2, phase: None }).unwrap();
        assert!(t.layout.refusal().unwrap().contains("phase 0"));
    }

    #[test]
    fn the_checks_name_the_phases_that_lack_a_site_or_a_spawn() {
        let empty = Layout::default().checks(false, false);
        assert_eq!(empty.iter().filter(|c| c.blocks && !c.done).count(), 2, "sites and the goal");
        assert!(empty[0].note.contains("Plan from map"));
        let mut t = SiegeTool::default();
        t.apply(SiegeEdit::Site { flag: 2, phase: Some(0) }).unwrap();
        t.apply(SiegeEdit::Site { flag: 3, phase: Some(2) }).unwrap();
        t.apply(SiegeEdit::Goal(Some(1))).unwrap();
        t.apply(SiegeEdit::Start { start: 0, side: Side::Attack, phase: Some(0) }).unwrap();
        let c = t.layout.checks(true, false);
        assert_eq!(c[0].note, "No site in Phase 2");
        assert_eq!(c[1].note, "flag 1");
        assert_eq!(c[2].note, "None in Phase 2, Phase 3, Final");
        assert_eq!(c[3].note, "None in Phase 1, Phase 2, Phase 3, Final");
        assert!(c[5].done);
        assert_eq!(phase_name(3, 3), "Final");
    }

    /// A two-phase layout on invented indices: the walk takes each site,
    /// opens each phase's spawns and the gate in its phase, and wins at
    /// the goal.
    #[test]
    fn a_complete_layout_walks_to_the_goal_and_a_refused_one_does_not_run() {
        let mut t = SiegeTool::default();
        for (flag, phase) in [(2, 0), (3, 1)] {
            t.apply(SiegeEdit::Site { flag, phase: Some(phase) }).unwrap();
        }
        t.apply(SiegeEdit::Goal(Some(1))).unwrap();
        for p in 0..=2 {
            t.apply(SiegeEdit::Start { start: 10 + p as u32, side: Side::Attack, phase: Some(p) }).unwrap();
            t.apply(SiegeEdit::Start { start: 20 + p as u32, side: Side::Defend, phase: Some(p) }).unwrap();
        }
        t.apply(SiegeEdit::Barrier { block: BlockKind::Crates, index: 5, phase: Some(2) }).unwrap();
        let w = walk(&t.layout).unwrap();
        assert!(w.won, "{}: {:?}", w.outcome, w.lines);
        assert_eq!(w.phases.len(), 3);
        assert_eq!(w.phases.iter().map(|p| p.flag).collect::<Vec<_>>(), [2, 3, 1]);
        assert!(w.phases.iter().all(|p| p.attack_opened), "each phase opens the attackers' spawns: {:?}", w.phases);
        assert!(w.phases.iter().map(|p| p.gates_opened).sum::<usize>() > 0, "the gate opens: {:?}", w.phases);
        assert_eq!(w.phases[0].attack_starts, 1);
        assert_eq!(w.json(&t.layout)["stale"], false);
        t.apply(SiegeEdit::Goal(None)).unwrap();
        assert_eq!(w.json(&t.layout)["stale"], true, "an edit makes the walk out of date");
        assert!(walk(&t.layout).unwrap_err().contains("goal"));
    }

    /// With one phase every site is numbered 0: the goal's number still
    /// makes the layout phased, so either site takes the phase.
    #[test]
    fn a_one_phase_layout_with_two_sites_walks_to_the_goal() {
        let mut t = SiegeTool::default();
        for flag in [2, 3] {
            t.apply(SiegeEdit::Site { flag, phase: Some(0) }).unwrap();
        }
        t.apply(SiegeEdit::Goal(Some(1))).unwrap();
        let w = walk(&t.layout).unwrap();
        assert!(w.won, "{}: {:?}", w.outcome, w.lines);
        assert_eq!(w.lines[0], "Sites to take: 1. Then the defenders' flag");
    }

    #[test]
    fn bad_edits_are_refused() {
        let mut t = SiegeTool::default();
        assert!(t.apply(SiegeEdit::Phase(-1)).is_err());
        assert!(t.apply(SiegeEdit::Site { flag: 0, phase: Some(MAX_PHASES) }).is_err());
        assert!(t.apply(SiegeEdit::Barrier { block: BlockKind::NetgameFlags, index: 0, phase: Some(1) }).is_err());
        assert_eq!(Layout::default().refusal().unwrap(), "a Siege layout takes at least one site");
        assert_eq!(Side::of("siege_attack"), Some(Side::Attack));
    }
}
