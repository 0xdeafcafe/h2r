//! Siege on a level: the phases in the order they are played, and for the one
//! that is picked its sites, where each side starts and what opens with it.

use scenario_edit::BlockKind;

use super::land::add;
use super::{Head, head, land, many, send};
use crate::app::Action;
use crate::app::game_setup::siege::{self as plan, Layout, Side, SiegeEdit, SiegeTool, Walk, WalkPhase};
use crate::app::game_setup::{MapMode, Saved, SetupAction};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

pub(super) struct Siege {
    /// The phases, the picked one, and the last walk.
    open: [bool; 3],
}

impl Default for Siege {
    fn default() -> Self {
        Self { open: [true; 3] }
    }
}

fn edit(actions: &mut Vec<Action>, asked: SiegeEdit) {
    send(actions, SetupAction::Siege(asked));
}

fn name(phase: i32, last: i32) -> String {
    if phase == last { "The final stand".to_owned() } else { plan::phase_name(phase, last) }
}

/// What a phase has, and whether it lacks something it is played with.
fn sums(l: &Layout, phase: i32, last: i32) -> (String, bool) {
    let of = |list: &[(u32, i32)]| list.iter().filter(|s| s.1 == phase).count();
    let (sites, attack, defend) = (of(&l.sites), of(&l.attack), of(&l.defend));
    let (what, set) = match l.goal {
        Some(flag) if phase == last => (format!("goal flag {flag}"), true),
        None if phase == last => ("no goal".to_owned(), false),
        _ => (many(sites, "site"), sites > 0),
    };
    let gates = l.barriers.iter().filter(|b| b.phase == phase).count();
    let gates = if gates == 0 { String::new() } else { format!(", {}", many(gates, "gate")) };
    (format!("{what}, {attack} and {defend} starts{gates}"), !(set && attack > 0 && defend > 0))
}

/// What a walk found in one phase.
fn walked(p: &WalkPhase) -> (Level, String) {
    let side = |who: &str, opened: bool, starts: usize| match (opened, starts) {
        (true, 0) => (false, format!("{who} had no start")),
        (true, n) => (true, format!("{who} had {}", many(n, "start"))),
        (false, _) => (false, format!("{who} was never let in")),
    };
    let (a, attack) = side("the attack", p.attack_opened, p.attack_starts);
    let (d, defend) = side("the defence", p.defend_opened, p.defend_starts);
    let bots = if p.bots_sent { "" } else { ", and the bots were not sent at it" };
    let gates = if p.gates_opened == 0 { String::new() } else { format!(", {} opened", many(p.gates_opened, "gate")) };
    let good = a && d && p.bots_sent;
    (if good { Level::Done } else { Level::Warning }, format!("flag {}: {attack}, {defend}{gates}{bots}", p.flag))
}

/// Something of a phase: a row that picks it, and while it is picked the
/// phase it is in. Answers the phase it goes to, or none when it is taken out.
struct Entry<'a> {
    id: String,
    name: &'a str,
    icon: Icon,
    phase: i32,
    it: (BlockKind, u32),
}

impl Entry<'_> {
    fn show(&self, cx: &mut Cx<'_, '_>, phases: &[(i32, String)]) -> Option<Option<i32>> {
        let ui = cx.ui;
        let it = Some((self.it.0, self.it.1 as usize));
        let on = cx.app.session.selected() == it;
        let row = Row::new(&self.id, self.name).list().icon(self.icon).selected(on, cx.focused).does("Picks it in the picture. Twice goes to it");
        let hit = row.trail_on_hover(Icon::Remove, "Take it out", "It stays in the level, and is no part of the phases").show(ui);
        if hit.trail {
            return Some(None);
        }
        if hit.opened {
            cx.actions.extend([Action::Select(it), Action::FocusSelected]);
        } else if hit.clicked {
            cx.actions.push(Action::Select(it));
        }
        if !on {
            return None;
        }
        let names: Vec<&str> = phases.iter().map(|p| p.1.as_str()).collect();
        let now = phases.iter().position(|p| p.0 == self.phase).unwrap_or(phases.len());
        let tip = Tip::new("Is part of", "The phase it belongs to");
        land::one_of(ui, "siege-phase", tip, &names, now).map(|n| Some(phases[n].0))
    }
}

impl Siege {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, ready: &mut bool) {
        let ui = cx.ui;
        cx.app.siege_tool();
        let tool = cx.app.game_setup.siege.clone();
        let l = &tool.layout;
        let top = Head {
            mode: MapMode::Siege,
            what: Saved::Siege,
            refusal: l.refusal(),
            dirty: tool.dirty(),
            source: tool.source.clone(),
            checks: l.checks(tool.source.is_some(), tool.dirty()),
            marks: tool.overlay,
        };
        if let Some(on) = head(cx, ready, &top) {
            edit(cx.actions, SiegeEdit::Overlay(on));
        }
        let last = l.phases();
        // There is a phase to start past the last while there is room.
        let room = last < plan::MAX_PHASES;
        let phase = tool.phase.clamp(0, last + i32::from(room));
        form::band(ui, "siege-phases", "Phases", &(last + 1).to_string(), &mut self.open[0]);
        if self.open[0] {
            phases(cx, l, phase, last, room);
        }
        let title = if phase > last { "A new phase".to_owned() } else { name(phase, last) };
        form::band(ui, "siege-phase-of", &title, "", &mut self.open[1]);
        if self.open[1] {
            if phase > last {
                land::say(ui, Level::Info, "Take a flag as its site. The final stand comes after it");
                sites(cx, l, last);
            } else {
                one(cx, l, phase, last);
            }
        }
        form::band(ui, "siege-walk", "The last walk", "", &mut self.open[2]);
        if self.open[2] {
            walk(cx, &tool);
        }
    }
}

fn phases(cx: &mut Cx<'_, '_>, l: &Layout, phase: i32, last: i32, room: bool) {
    let ui = cx.ui;
    for p in 0..=last {
        let (note, lacks) = sums(l, p, last);
        let icon = if lacks { Icon::Warning } else { Icon::Flag };
        let id = format!("siege-col-{p}");
        let words = name(p, last);
        if Row::new(&id, &words).list().icon(icon).note(&note).selected(p == phase, cx.focused).does(&note).show(ui).clicked {
            edit(cx.actions, SiegeEdit::Phase(p));
        }
    }
    if room {
        let id = format!("siege-col-{}", last + 1);
        let does = "Another phase before the final stand";
        if Row::new(&id, "Add a phase").list().icon(Icon::Add).selected(phase > last, cx.focused).does(does).show(ui).clicked {
            edit(cx.actions, SiegeEdit::Phase(last + 1));
        }
    }
    land::acts(ui, |w| {
        if Button::new("siege-plan", "Lay it out", "Puts the phases in order between the two flag stands, in place of these").width(land::half(w)).show(ui) {
            send(cx.actions, SetupAction::PlanSiege);
        }
    });
}

/// A flag that is no part of the phases yet, as a site of `phase`.
fn sites(cx: &mut Cx<'_, '_>, l: &Layout, phase: i32) {
    let flags = cx.app.session.scenario().map_or(0, |s| s.block(BlockKind::NetgameFlags).len()) as u32;
    let free: Vec<u32> = (0..flags).filter(|f| l.goal != Some(*f) && !l.sites.iter().any(|s| s.0 == *f)).collect();
    let names: Vec<String> = free.iter().map(|f| format!("Flag {f}")).collect();
    let tip = Tip::new("Add a site", "A flag the attackers take in this phase");
    if let Some(n) = add(cx.ui, "siege-site-add", tip, "A flag", &names, "Every flag is taken: put another in the level first") {
        edit(cx.actions, SiegeEdit::Site { flag: free[n], phase: Some(phase) });
        edit(cx.actions, SiegeEdit::Phase(phase));
    }
}

/// The picked phase: what is taken, where each side starts, what opens.
fn one(cx: &mut Cx<'_, '_>, l: &Layout, phase: i32, last: i32) {
    let ui = cx.ui;
    let all: Vec<(i32, String)> = (0..=last).map(|p| (p, name(p, last))).collect();
    if phase == last {
        let flags = cx.app.session.scenario().map_or(0, |s| s.block(BlockKind::NetgameFlags).len());
        let mut names = vec!["None".to_owned()];
        names.extend((0..flags).map(|f| format!("Flag {f}")));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = l.goal.map_or(0, |g| g as usize + 1);
        if let Some(n) = land::one_of(ui, "siege-goal", Tip::new("Goal", "The flag that wins the game"), &names, on) {
            edit(cx.actions, SiegeEdit::Goal(n.checked_sub(1).map(|f| f as u32)));
        }
        if let Some(g) = l.goal {
            land::acts(ui, |w| {
                if Button::new("siege-goal-select", "Go to it", "Picks the goal, and brings it to the middle of the picture").width(land::half(w)).show(ui) {
                    cx.actions.extend([Action::Select(Some((BlockKind::NetgameFlags, g as usize))), Action::FocusSelected]);
                }
            });
        }
    } else {
        for &(flag, p) in l.sites.iter().filter(|s| s.1 == phase) {
            let e = Entry { id: format!("siege-site-{flag}"), name: &format!("Site, flag {flag}"), icon: Icon::Flag, phase: p, it: (BlockKind::NetgameFlags, flag) };
            if let Some(phase) = e.show(cx, &all[..all.len() - 1]) {
                edit(cx.actions, SiegeEdit::Site { flag, phase });
            }
        }
        sites(cx, l, phase);
    }
    let starts = cx.app.session.scenario().map_or(0, |s| s.block(BlockKind::StartingLocations).len()) as u32;
    let free: Vec<u32> = (0..starts).filter(|s| !l.attack.iter().chain(&l.defend).any(|x| x.0 == *s)).collect();
    let names: Vec<String> = free.iter().map(|s| format!("Start {s}")).collect();
    for (side, list, who) in [(Side::Attack, &l.attack, "Attack"), (Side::Defend, &l.defend, "Defence")] {
        for &(start, p) in list.iter().filter(|x| x.1 == phase) {
            let e = Entry {
                id: format!("siege-{}-{start}", side.word()),
                name: &format!("{who}, start {start}"),
                icon: Icon::Players,
                phase: p,
                it: (BlockKind::StartingLocations, start),
            };
            if let Some(phase) = e.show(cx, &all) {
                edit(cx.actions, SiegeEdit::Start { start, side, phase });
            }
        }
        let tip = Tip::new(who, "A start this side comes in at while the phase lasts");
        if let Some(n) = add(ui, &format!("siege-add-{}", side.word()), tip, "Add a start", &names, "Every start of the level is in use") {
            edit(cx.actions, SiegeEdit::Start { start: free[n], side, phase: Some(phase) });
        }
    }
    gates(cx, l, phase, &all[1..]);
}

/// What opens as `phase` starts. `later` are the phases one may open with.
fn gates(cx: &mut Cx<'_, '_>, l: &Layout, phase: i32, later: &[(i32, String)]) {
    let ui = cx.ui;
    for b in l.barriers.iter().filter(|b| b.phase == phase) {
        let named = cx.app.session.scenario().map(|s| s.label(b.block, b.index as usize)).unwrap_or_default();
        let e = Entry { id: format!("siege-gate-{}-{}", b.block.name(), b.index), name: &format!("Gate, {named}"), icon: Icon::Door, phase, it: (b.block, b.index) };
        if let Some(phase) = e.show(cx, later) {
            edit(cx.actions, SiegeEdit::Barrier { block: b.block, index: b.index, phase });
        }
    }
    let solid = cx.app.session.selected().filter(|(k, _)| forge_doc::SOLID_BLOCKS.contains(k));
    let off = match (phase, solid) {
        (0, _) => Some("The first phase starts open: a gate opens with a later one"),
        (_, None) => Some("Pick a crate, a machine, scenery or a vehicle in the picture first"),
        _ => None,
    };
    land::acts(ui, |w| {
        let does = "What is picked in the picture stands in the way until this phase starts";
        if Button::new("siege-gate-add", "Make it a gate", does).width(land::half(w)).off(off).show(ui)
            && let Some((block, index)) = solid
        {
            edit(cx.actions, SiegeEdit::Barrier { block, index: index as u32, phase: Some(phase) });
        }
    });
}

/// How the phases went the last time they were played through on paper.
fn walk(cx: &mut Cx<'_, '_>, tool: &SiegeTool) {
    let ui = cx.ui;
    let w: &Walk = match &tool.walk {
        None => return land::say(ui, Level::Info, "Not walked yet. Walk phases plays them through, without the level itself"),
        Some(Err(why)) => return land::say(ui, Level::Error, why),
        Some(Ok(w)) => w,
    };
    if w.layout != tool.layout {
        land::say(ui, Level::Warning, "The phases changed since. Walk them again");
    }
    if w.won {
        land::say(ui, Level::Done, "The attack took every phase and the goal");
    } else {
        land::say(ui, Level::Error, &format!("The attack did not win. {}", w.outcome));
    }
    let last = w.phases.len() as i32 - 1;
    for p in &w.phases {
        let (level, words) = walked(p);
        land::say(ui, level, &format!("{}, {words}", name(p.phase, last)));
    }
    if !w.lines.is_empty() {
        land::say(ui, Level::Info, &format!("The players were told: {}", w.lines.join(". ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phase_says_what_it_has_and_whether_it_lacks_something() {
        let mut l = Layout { sites: vec![(3, 0)], attack: vec![(1, 0)], defend: vec![(2, 0), (4, 0)], ..Layout::default() };
        assert_eq!(l.phases(), 1);
        assert_eq!(sums(&l, 0, 1), ("1 site, 1 and 2 starts".to_owned(), false));
        assert_eq!(sums(&l, 1, 1), ("no goal, 0 and 0 starts".to_owned(), true));
        (l.goal, l.attack, l.defend) = (Some(5), vec![(1, 1)], vec![(2, 1)]);
        assert_eq!(sums(&l, 1, 1), ("goal flag 5, 1 and 1 starts".to_owned(), false));
        assert!(sums(&l, 0, 1).1, "the first has no starts left");
    }

    #[test]
    fn a_walk_says_which_side_could_not_come_in() {
        let good = WalkPhase { phase: 0, flag: 3, attack_opened: true, defend_opened: true, attack_starts: 1, defend_starts: 2, gates_opened: 1, bots_sent: true };
        assert_eq!(walked(&good), (Level::Done, "flag 3: the attack had 1 start, the defence had 2 starts, 1 gate opened".to_owned()));
        let (level, words) = walked(&WalkPhase { defend_opened: false, ..good });
        assert_eq!(level, Level::Warning);
        assert!(words.contains("the defence was never let in"), "{words}");
    }
}
