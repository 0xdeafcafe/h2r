//! The Squad tool (docs/apps/studio/encounters.md, "The tool"): who fights
//! in the level, where they can stand and where they are sent. A press on
//! the level puts down what the bar says, and what is picked has its rows
//! at the right. Every edit is one of `app::encounters`'s commands.

mod form;
mod list;
mod names;
mod sheet;

use scenario_edit::encounters::{EncounterState, Target};

use super::hand::Hand;
use super::parts;
#[cfg(feature = "native")]
use crate::app::agent_edit::Subject;
use crate::app::encounters::Placing;
use crate::app::encounters_live::paired_endpoint;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, EncounterAction};
#[cfg(feature = "native")]
use crate::ui::console::{AskSubject, ask_about_squad};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
#[cfg(feature = "native")]
use crate::ui::kit::layout::Pad;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
#[cfg(feature = "native")]
use crate::ui::kit::tokens::space;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::GizmoOp;
use crate::viewport::encounters::{area_of, squad_of};
use dear_imgui_rs::MouseButton;
use form::{About, Form};
use list::{List, Shown};
use names::Names;
#[cfg(feature = "native")]
pub(in crate::ui::screens) use names::TEAMS;

/// What a press on the level puts there, as the bar has them.
const PUTS: [(Placing, &str, &str, &str); 3] = [
    (Placing::Squad, "squad-put-squad", "New squad", "Places a squad with its first member"),
    (Placing::Start, "squad-put-member", "Member", "Places a member of the picked squad"),
    (Placing::Position, "squad-put-point", "Firing point", "Places a firing point in the picked area"),
];

#[derive(Default)]
pub(super) struct Squads {
    form: Form,
    list: List,
    /// Whether the level is a multiplayer one, and the world it was asked of.
    idle: Option<(u64, bool)>,
}

/// The level's squads, when they could be read.
fn readable(app: &App) -> Option<&EncounterState> {
    app.session.encounters().filter(|state| state.error.is_none())
}

/// Use the same structure names and current selection as the World bar.
/// `None` in a level with one, and until it can be told where things stand.
pub(super) fn structure(app: &App, target: Target) -> Option<String> {
    let bsps = app.areas.rendered.cached().filter(|l| l.len() > 1)?;
    if !app.bsps_told() {
        return None;
    }
    let Some(index) = app.encounter_bsp(target) else { return Some("Unassigned".into()) };
    let name = bsps.iter().find(|b| b.index == index).map(|b| b.plain()).unwrap_or_else(|| format!("BSP {index}"));
    Some(if app.bsp_now() == Some(index) { format!("{name} · Here") } else { name })
}

fn visible(app: &App, target: Target) -> bool {
    !app.bsp_only() || !app.bsps_told() || app.encounter_bsp(target) == app.bsp_now()
}

/// Why nothing can be put there of one kind, beside a full map.
fn put_off(app: &App, put: Placing) -> Option<&'static str> {
    let picked = app.desk().encounter_selected();
    match put {
        Placing::Squad => None,
        Placing::Start => squad_of(picked).is_none().then_some("Pick a squad first"),
        Placing::Position => {
            let area = readable(app).and_then(|state| area_of(state, picked));
            area.is_none().then_some("Pick an area first, under Squads: a firing point is part of one")
        }
    }
}

impl Hand for Squads {
    fn tool(&self) -> WorldTool {
        WorldTool::Squad
    }

    fn icon(&self) -> Icon {
        Icon::Encounter
    }

    fn name(&self) -> &'static str {
        "Squad"
    }

    fn does(&self) -> &'static str {
        "Puts characters in the level, and says where they fight"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let full = cx.app.squad_growth_off();
        let now = cx.app.encounters.placing;
        let ids = PUTS.map(|(_, id, _, _)| id);
        let labels = PUTS.map(|(_, _, name, does)| (name, does));
        let off = PUTS.map(|(put, ..)| full.as_deref().or(put_off(cx.app, put)));
        let selected = PUTS.iter().position(|&(put, ..)| now == Some(put)).unwrap_or(PUTS.len());
        let icons = [Icon::Squad, Icon::Encounter, Icon::Target];
        let choice = bar::centred(ui, size::field(), || {
            tabs::named_icons(ui, "squad-placement", &ids, &labels, &off, selected, &icons)
        });
        if let Some(n) = choice {
            // Press the active segment again to go back to picking.
            cx.actions.push(Action::Encounter(EncounterAction::Arm((n != selected).then_some(PUTS[n].0))));
        }
        bar::gap(ui);
        let picked = cx.app.desk().encounter_selected();
        let turns = matches!(picked, Some(Target::Start(..)));
        let stands = turns || matches!(picked, Some(Target::Position(..)));
        let op = &mut cx.studio.viewport.op;
        let off = (!stands).then_some("Pick a member or a firing point first");
        if Tool::new("squad-move", Icon::Move, "Move", "Shows arrows on what is picked").switch(*op == GizmoOp::Translate).off(off).show(ui) {
            *op = GizmoOp::Translate;
        }
        bar::next(ui);
        let off = (!turns).then_some("Pick a member first: only they face a way");
        if Tool::new("squad-turn", Icon::Rotate, "Turn", "Shows a ring round the picked member").switch(*op == GizmoOp::Rotate).off(off).show(ui) {
            *op = GizmoOp::Rotate;
        }
        bar::next(ui);
        let off = (!stands).then_some("Pick a member or a firing point first");
        let drop = Tool::new("squad-drop", Icon::Drop, "Drop to the ground", "Lowers what is picked onto the ground under it");
        if drop.key(Bound::Shell(crate::app::shortcuts::Command::SnapToGround)).off(off).show(ui)
            && let Some(target) = picked
        {
            cx.actions.push(Action::Encounter(EncounterAction::Ground(target)));
        }
        bar::gap(ui);
        parts::snap(cx);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        let foot = size::PANE_TITLE + size::PANE_TOOLS + size::BAND + size::FOOT_TAB + 4.0 * size::ROW + size::PANE_GAP;
        vec![
            Pane::new("squad", "Squad", Icon::Squad, Place::Right),
            Pane::new("squads", "Squads", Icon::Squad, Place::Foot).size(foot),
        ]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if let Some(why) = cx.app.session.encounters().and_then(|state| state.error.clone()) {
            feedback::empty(cx.ui, "squads-unread", Icon::Warning, "The squads could not be read", &why, None, cx.room);
            return;
        }
        if id == "squads" { self.foot(cx) } else { self.right(cx) }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let state = readable(app)?;
        let target = app.desk().encounter_selected()?;
        let (name, what) = names::title(state, &Names::read(app, state), target);
        let zone = |z: i16| state.now.zones.get(usize::try_from(z).ok()?).map(|z| z.name());
        let more = match target {
            Target::Squad(s) => state.now.squads.get(s).and_then(|q| zone(q.zone())),
            Target::Start(s, i) => {
                let start = state.now.squads.get(s)?.starts.get(i)?;
                let degrees = scenario_edit::encounters::start_facing(start)[0].to_degrees().rem_euclid(360.0);
                Some(format!("Faces {:.0}°", degrees.round().rem_euclid(360.0)))
            }
            Target::Area(z, _) | Target::Position(z, _) => zone(z as i16),
            _ => None,
        };
        Some((name, more.map_or(what.clone(), |zone| format!("{what}, {zone}"))))
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        if let Some(state) = readable(app) {
            let wrong = names::wrong(&app.encounters.check.findings).count();
            if wrong > 0 {
                let does = "Shows what is wrong with the squads and where they go";
                cells.push(Cell { id: "squad-problems", words: names::count(wrong, "problem"), does, acts: true });
            }
            let all = state.now.squads.len();
            let (n, does) = if let Some(bsp) = app.bsp_now().filter(|_| app.bsps_told()) {
                let here = (0..all).filter(|&n| app.encounter_bsp(Target::Squad(n)) == Some(bsp)).count();
                (here, "How many squads are in this BSP")
            } else {
                (all, "How many squads are in the level")
            };
            // Beside a list of all of them it is a share.
            let words = if n == all { names::count(all, "squad") } else { format!("{n} of {}", names::count(all, "squad")) };
            cells.push(Cell { id: "squad-count", words, does, acts: false });
        }
        Status { hint: hint(app), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "squad-problems" {
            self.list.problems();
            cx.show_pane("squads");
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.studio.viewport.op = GizmoOp::Translate;
        cx.show_pane("squad");
        cx.show_pane("squads");
        // Reopening is a fresh pick, even if the camera has crossed a border.
        let _ = cx.app.scenario_bsps();
        let target = cx.app.desk().encounter_selected().filter(|&t| visible(cx.app, t)).or_else(|| {
            (0..readable(cx.app)?.now.squads.len()).map(Target::Squad).find(|&t| visible(cx.app, t))
        });
        let target = cx.actions.iter().rev().find_map(|action| match action {
            Action::Encounter(EncounterAction::Select(pick)) => Some(*pick),
            _ => None,
        }).unwrap_or_else(|| {
            cx.actions.push(Action::Encounter(EncounterAction::Select(target)));
            target
        });
        // With something to look at a press picks: one meant to look round
        // must not leave a member behind. A level with nobody yet starts
        // with its first squad.
        cx.actions.push(Action::Encounter(EncounterAction::Arm(target.is_none().then_some(Placing::Squad))));
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.tools.squad.put_away();
        cx.studio.viewport.op = GizmoOp::Translate;
        // The level may have gone, and what was armed with it.
        if cx.app.session.encounters().is_some() {
            cx.actions.push(Action::Encounter(EncounterAction::EndGesture));
            cx.actions.push(Action::Encounter(EncounterAction::Arm(None)));
        }
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        if readable(cx.app).is_none() {
            return;
        }
        // A number dragged in the pane is one step until it is let go. The
        // frame of letting go still has its last value.
        let ui = cx.ui;
        if cx.app.encounters.in_gesture() && !ui.is_mouse_down(MouseButton::Left) && !ui.is_mouse_released(MouseButton::Left) {
            cx.actions.push(Action::Encounter(EncounterAction::EndGesture));
        }
        cx.app.encounter_findings();
        let world = cx.app.session.world_rev();
        if self.idle.is_none_or(|(of, _)| of != world) {
            self.form.reset_names();
            self.list.naming = None;
            let map = cx.app.session.source().and_then(|source| source.open().ok());
            let idle = map.is_some_and(|map| map.header().cache_type == map::CacheType::Multiplayer);
            self.idle = Some((world, idle));
        }
        if cx.app.encounters.live.is_on() {
            crate::perf::keep_drawing("live AI");
        }
    }
}

impl Squads {
    fn right(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let full = cx.app.squad_growth_off();
        let mut fill = cx.app.encounters.fill;
        let events = cx.app.events_now();
        let mut follow = None;
        let mut open_tag = None;
        let mut acts = Vec::new();
        let picked = cx.app.desk().encounter_selected();
        // No agent runs beside the browser's.
        #[cfg(feature = "native")]
        if squad_of(picked).is_some() {
            pane.bottom(size::PANE_TOOLS, |foot| {
                foot.pad(Pad::sides(space::EDGE, space::ICON)).draw(ui, |_| {
                    let subject = subject(cx.app);
                    let view = subject.as_ref().and_then(|s| cx.app.agent_view(&s.subject));
                    ask_about_squad(ui, subject, view, cx.actions);
                });
            });
        }
        let body = pane.rest();
        if let Some(state) = readable(cx.app) {
            match picked {
                None => {
                    let words = if state.now.squads.is_empty() {
                        "No squads yet"
                    } else if cx.app.bsp_only() && !(0..state.now.squads.len()).any(|s| visible(cx.app, Target::Squad(s))) {
                        "No squads in this BSP"
                    } else {
                        "Pick a squad"
                    };
                    let ready = cx.app.encounters.placing == Some(Placing::Squad);
                    let act = (!ready && full.is_none()).then_some(("New squad", "Choose where its first member stands"));
                    let detail = full.as_deref().unwrap_or(if words == "Pick a squad" { "Use the Squads list below." } else { "" });
                    if body.draw(ui, |area| feedback::empty(ui, "squad-first", Icon::Squad, words, detail, act, area.size())) == Some(true) {
                        acts.push(EncounterAction::Arm(Some(Placing::Squad)));
                    }
                }
                Some(target) => {
                    let mut about = About {
                        ui,
                        state,
                        scenario: cx.app.session.scenario(),
                        open_tag: &mut open_tag,
                        names: &Names::read(cx.app, state),
                        findings: &cx.app.encounters.check.findings,
                        events: &events,
                        follow: &mut follow,
                        placing: cx.app.encounters.placing,
                        fill: &mut fill,
                        full: full.as_deref(),
                        idle: self.idle.is_some_and(|(_, idle)| idle),
                        focused: cx.focused,
                        acts: &mut acts,
                    };
                    self.form.show(&mut about, target, body);
                }
            }
        }
        match open_tag {
            Some(Ok(id)) => cx.actions.push(Action::OpenDoc(crate::app::Doc::Tag(id))),
            Some(Err(why)) => cx.app.info(why),
            None => {}
        }
        if let Some((i, row)) = follow {
            super::events::follow(cx, i, Some(row));
        }
        cx.app.encounters.fill = fill;
        cx.actions.extend(acts.into_iter().map(Action::Encounter));
    }

    fn foot(&mut self, cx: &mut Cx<'_, '_>) {
        let full = cx.app.squad_growth_off();
        let no_game = paired_endpoint(cx.app.pairing.published.as_ref()).err();
        let events = cx.app.events_now();
        let callers = callers(&events);
        let live = &cx.app.encounters.live;
        let game = live.is_shown().then(|| live.snapshot());
        let mut search = std::mem::take(&mut cx.app.encounters.search);
        let mut acts = Vec::new();
        #[cfg(feature = "native")]
        let take_off = crate::play::possession::off(cx.app);
        #[cfg(feature = "native")]
        let mut take = None;
        if let Some(state) = readable(cx.app) {
            let mut shown = Shown {
                app: cx.app,
                ui: cx.ui,
                state,
                names: &Names::read(cx.app, state),
                findings: &cx.app.encounters.check.findings,
                selected: cx.app.desk().encounter_selected(),
                game: game.as_ref(),
                events: &events,
                callers: &callers,
                no_game: no_game.as_deref(),
                full: full.as_deref(),
                search: &mut search,
                focused: cx.focused,
                acts: &mut acts,
                #[cfg(feature = "native")]
                take_off: take_off.as_deref(),
                #[cfg(feature = "native")]
                take: None,
            };
            self.list.show(&mut shown, cx.room);
            #[cfg(feature = "native")]
            {
                take = shown.take;
            }
        }
        #[cfg(feature = "native")]
        if take.is_some() {
            cx.actions.push(Action::TakeOver(take));
        }
        cx.app.encounters.search = search;
        cx.actions.extend(acts.into_iter().map(Action::Encounter));
    }
}

/// Spatial Firefight spawns name kit slots. Only SpawnSquad names
/// a scenario squad. An order by itself does not bring anyone in.
fn callers(now: &crate::app::events::EventsNow) -> std::collections::BTreeMap<String, Vec<(usize, usize)>> {
    let mut by_squad = std::collections::BTreeMap::<String, Vec<(usize, usize)>>::new();
    for (i, event) in now.list.events.iter().enumerate() {
        for (row, action) in event.actions.iter().enumerate() {
            if let ::rules::events::Action::SpawnSquad { squad, .. } = action {
                by_squad.entry(squad.to_ascii_lowercase()).or_default().push((i, row));
            }
        }
    }
    by_squad
}

/// What the next press on the level does.
fn hint(app: &App) -> String {
    if let Some(why) = app.squad_growth_off() {
        let mut why: String = why.chars().take(1).flat_map(char::to_uppercase).chain(why.chars().skip(1)).collect();
        if !why.ends_with('.') {
            why.push('.');
        }
        return why;
    }
    let picked = app.desk().encounter_selected();
    let name = |target| readable(app).map(|state| names::title(state, &Names::read(app, state), target).0).unwrap_or_default();
    match (app.encounters.placing, squad_of(picked)) {
        (None, _) => "Drag a start to move it. End drops it to the floor. Double click an area to edit its firing points.".into(),
        (Some(Placing::Start), Some(s)) => format!("Click the ground to add one to {}.", name(Target::Squad(s))),
        (Some(Placing::Squad | Placing::Start), _) => "Click the ground to put a new squad there.".into(),
        (Some(Placing::Position), _) => match readable(app).and_then(|state| area_of(state, picked)) {
            Some((z, a)) => format!("Click the ground to add a firing point to {}.", name(Target::Area(z, a))),
            None => "Pick an area under Squads first, then click the ground for a firing point.".into(),
        },
    }
}

/// What **Ask Agent** is about: the picked squad, or the picked member's.
#[cfg(feature = "native")]
fn subject(app: &mut App) -> Option<AskSubject> {
    let index = squad_of(app.desk().encounter_selected())?;
    let context = app.edit_context(None)?;
    let tag = app.session.scenario()?.tag;
    if app.tags.tag(tag).is_none() {
        app.sync_tags();
    }
    let scenario = format!("scnr:{}", app.tags.tag(tag)?.name);
    let name = app.session.encounters()?.now.squads.get(index)?.name();
    Some(AskSubject { subject: Subject::Squad { scenario, index, name }, context })
}

#[cfg(test)]
mod tests;
