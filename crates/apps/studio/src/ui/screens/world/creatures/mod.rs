//! The Creature tool (docs/apps/studio/creatures.md): flocks and herds in
//! the level. A drag over the ground draws where a flock stays, the pane at
//! the right says what it is, and the graph under the picture what it does,
//! while the flock goes about in the World. Every edit is one of
//! `app::creatures`'s commands.

mod behaviour;
mod form;
mod list;
mod species;

use ::content::creatures_doc::Flock;
use dear_imgui_rs::{MouseButton, TextureId};

use super::hand::Hand;
use super::parts;
#[cfg(feature = "native")]
use super::pieces;
use crate::app::creatures::{Pick, Put};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, CreatureAction};
use crate::ui::kit::button::{self, Tool, ToolHit};
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback, menu, tabs};
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::GizmoOp;
use behaviour::{Ask, Itself, Sheet};
use form::Form;

/// What a press on the level puts there, as the bar has them.
const PUTS: [(Put, &str, &str); 4] = [
    (Put::Flock, "creature-put-flock", "New flock"),
    (Put::Source, "creature-put-source", "Comes from"),
    (Put::Sink, "creature-put-sink", "Goes to"),
    (Put::Area, "creature-put-area", "Area"),
];

pub(super) const GRAPH: &str = "behaviour";

#[derive(Default)]
pub(super) struct Creatures {
    form: Form,
    sheet: Sheet,
    find: String,
    naming: Option<crate::ui::kit::rename::Draft<(usize, String)>>,
}

/// The flock what is picked is of.
fn flock(app: &App) -> Option<(usize, &Flock)> {
    let f = app.desk().creature_selected()?.flock();
    app.session.flocks().get(f).map(|flock| (f, flock))
}

/// The picture of creature `id`, `crea:<path>`. The page draws none for a
/// card, which has the tool's icon.
fn picture(cx: &mut Cx<'_, '_>, id: &str) -> Option<TextureId> {
    #[cfg(feature = "native")]
    return pieces::picture(cx, &format!("tag:{id}"));
    #[cfg(not(feature = "native"))]
    {
        let _ = (cx, id);
        None
    }
}

/// What a flock is called where its name is not enough.
pub(super) fn title(flock: &Flock, index: usize) -> String {
    if flock.name.is_empty() { format!("Flock {}", index + 1) } else { flock.name.clone() }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn in_bsp(flock: &Flock, bsp: u16) -> bool {
    u16::try_from(flock.bsp).ok() == Some(bsp)
}

fn visible(app: &App, flock: &Flock) -> bool {
    !app.bsp_only() || app.bsp_now().is_some_and(|bsp| in_bsp(flock, bsp))
}

fn bsp_count(app: &App, bsp: Option<u16>) -> usize {
    app.session.flocks().iter().filter(|flock| bsp.is_none_or(|bsp| in_bsp(flock, bsp))).count()
}

/// Why `put` cannot be put down.
fn put_off(app: &App, put: Put) -> Option<&'static str> {
    (put != Put::Flock && flock(app).is_none()).then_some("Pick a flock first")
}

/// How many things keep a flock from doing what it says.
fn faults(app: &App) -> usize {
    (0..app.session.flocks().len()).map(|f| app.flock_faults(f).len()).sum()
}

impl Hand for Creatures {
    fn tool(&self) -> WorldTool {
        WorldTool::Creature
    }

    fn icon(&self) -> Icon {
        Icon::Creature
    }

    fn name(&self) -> &'static str {
        "Creature"
    }

    fn does(&self) -> &'static str {
        "Puts flocks and herds in the level, and says how they go about"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let none = cx.app.creatures_off();
        let now = cx.app.creatures.placing;
        let ids = PUTS.map(|(_, id, _)| id);
        let labels = PUTS.map(|(_, _, name)| (name, "Choose what a click in the level places"));
        let off = PUTS.map(|(put, ..)| none.as_deref().or(put_off(cx.app, put)));
        let selected = PUTS.iter().position(|&(put, ..)| now == Some(put)).unwrap_or(PUTS.len());
        let choice = bar::centred(ui, size::field(), || {
            tabs::named_choices(ui, "creature-placement", &ids, &labels, &off, selected, None)
        });
        if let Some(n) = choice {
            cx.actions.push(Action::Creature(CreatureAction::Arm((n != selected).then_some(PUTS[n].0))));
        }
        bar::gap(ui);
        let picked = cx.app.desk().creature_selected();
        let area = matches!(picked, Some(Pick::Flock(f)) if cx.app.desk().flock_frame(f).is_some());
        let place = matches!(picked, Some(Pick::Source(..) | Pick::Sink(..)));
        let turns = area || matches!(picked, Some(Pick::Source(..)));
        let op = &mut cx.studio.viewport.op;
        for (kind, id, icon, name, does, off) in [
            (GizmoOp::Translate, "creature-move", Icon::Move, "Move", "Shows arrows on what is picked. Hold or right-click for Snap", (!area && !place).then_some("Pick a flock or a place of one first")),
            (GizmoOp::Rotate, "creature-turn", Icon::Rotate, "Turn", "Shows a ring round what is picked", (!turns).then_some("Pick a flock, or where one comes from, first")),
            (GizmoOp::Scale, "creature-size", Icon::Scale, "Size", "Makes the area larger or smaller", (!area).then_some("Pick a flock with an area first")),
        ] {
            if kind != GizmoOp::Translate {
                bar::next(ui);
            }
            let tool = Tool::new(id, icon, name, does).switch(*op == kind).off(off);
            let tool = if kind == GizmoOp::Translate { tool.behind() } else { tool };
            match tool.answer(ui) {
                Some(ToolHit::Run) => *op = kind,
                Some(ToolHit::More) => menu::open_below(ui, "##creature-snap", ui.is_mouse_down(MouseButton::Left)),
                None => {}
            }
        }
        if let Some(_menu) = menu::popup(ui, "##creature-snap") {
            parts::snap(cx);
        }
        bar::gap(ui);
        let mut moving = cx.app.creatures.moving;
        let off = cx.app.session.flocks().is_empty().then_some("Add a flock first");
        let tip = Tip::new("Going about", "Runs or pauses the flock preview");
        if button::check(ui, "creature-moving", &tip, &mut moving, false, off) {
            cx.actions.push(Action::Creature(CreatureAction::Moving(moving)));
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![
            Pane::new("flock", "Flock", Icon::Creature, Place::Right).size(size::RIGHT.0),
            Pane::new(GRAPH, "What they do", Icon::Graph, Place::Foot)
                .size(size::PANE_TITLE + size::PANE_TOOLS + 8.0 * size::ROW),
            Pane::new("flocks", "Flocks", Icon::List, Place::Left).size(size::LEFT.0),
        ]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if let Some(why) = cx.app.creatures_off() {
            feedback::empty(cx.ui, "creatures-off", Icon::Warning, "Creatures can't be changed here", &why, None, cx.room);
            return;
        }
        let picked = cx.app.desk().creature_selected();
        match id {
            GRAPH => self.graph(cx),
            "flocks" => list::show(cx, &mut self.find, &mut self.naming),
            _ => match picked {
                Some(pick) => self.form.show(cx, &mut self.sheet, pick.flock(), pick),
                None => self.form.next(cx),
            },
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let (f, flock) = flock(app)?;
        let of = species::called(&flock.creature);
        let what = match app.desk().creature_selected()? {
            Pick::Flock(_) if app.creatures.show_flight && app.creatures.life.flies(f) => {
                let animals = if flock.creature.is_empty() { "creature".to_owned() } else { of.to_lowercase() };
                return Some((count(app.creatures.life.count(f), &animals), "Flight over the last 8 s".into()));
            }
            Pick::Flock(_) => format!("{} of {of}", app.creatures.life.count(f)),
            Pick::Source(..) => "where they come from".into(),
            Pick::Sink(..) => "where they go".into(),
        };
        Some((title(flock, f), what))
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        let wrong = faults(app);
        if wrong > 0 {
            let does = "Shows the flocks, with what keeps each from doing what it says";
            cells.push(Cell { id: "creature-problems", words: count(wrong, "problem"), does, acts: true });
        }
        let bsp = app.bsp_now();
        let does = if bsp.is_some() { "How many flocks are in this BSP" } else { "How many flocks are in the level" };
        cells.push(Cell { id: "creature-count", words: count(bsp_count(app, bsp), "flock"), does, acts: false });
        Status { hint: self.hint(app), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "creature-problems" {
            cx.show_pane("flocks");
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.studio.viewport.op = GizmoOp::Translate;
        cx.show_pane("flock");
        cx.show_pane(GRAPH);
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.tools.creature.put_away();
        cx.studio.viewport.op = GizmoOp::Translate;
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        // A number dragged in a pane is one step until it is let go. The
        // frame of letting go still has its last value.
        let ui = cx.ui;
        if cx.app.creatures.in_gesture() && !ui.is_mouse_down(MouseButton::Left) && !ui.is_mouse_released(MouseButton::Left) {
            cx.actions.push(Action::Creature(CreatureAction::EndGesture));
        }
        if let Some((f, _)) = flock(cx.app) {
            self.sheet.turn_to(cx.app.session.world_rev(), f);
        }
    }
}

impl Creatures {
    /// What the picked flock does, as a graph.
    fn graph(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some((f, flock)) = flock(cx.app).map(|(f, flock)| (f, flock.clone())) else {
            if cx.app.session.flocks().iter().any(|flock| visible(cx.app, flock)) {
                feedback::empty(ui, "behaviour-none", Icon::Graph, "Pick a flock to see its rules", "", None, cx.room);
            }
            return;
        };
        let mut acts = Vec::new();
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let zoom = format!("{:.0}%", self.sheet.view.zoom() * 100.0);
        let mut flight = cx.app.creatures.show_flight;
        let flight_tip = Tip::new("Show flight", "Traces the last eight seconds of one animal’s movement");
        let flight_off = (!cx.app.creatures.life.flies(f)).then_some("This creature stays on the ground");
        let flight_width = (size::CHECK + space::tab() + ui.calc_text_size(flight_tip.name)[0]).ceil();
        let preview_width = flight_width + bar::strip_rule_width() + 2.0 * size::TOOL;
        pane.top(size::PANE_TOOLS, |bar| bar::pane_bar(ui, "flock-graph-tools", bar.width(), preview_width, |end, _| match end {
            bar::End::Left => {
                if Tool::new("behaviour-add", Icon::Add, "Add a rule", "One more thing they do").more().show(ui) {
                    menu::open_below(ui, "##behaviour-add-list", false);
                }
                if let Some(_list) = menu::popup(ui, "##behaviour-add-list") {
                    acts.extend(self.sheet.add_row(ui, &flock, f));
                }
                bar::next(ui);
                let off = (!self.sheet.has_picked_rule()).then_some("Pick a rule first");
                if Tool::new("behaviour-remove", Icon::Delete, "Remove rule", "Takes the picked rules out of the graph")
                    .key(Bound::Own("Delete")).off(off).show(ui)
                {
                    acts.extend(self.sheet.delete(&flock, f));
                }
                bar::gap(ui);
                if Tool::new("behaviour-fit", Icon::Fit, "Fit the whole graph", "Brings every node into sight").show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    self.sheet.view.fit(false);
                }
                bar::next(ui);
                bar::said(ui, &zoom);
            }
            bar::End::Right => {
                button::check(ui, "creature-flight", &flight_tip, &mut flight, false, flight_off);
                bar::gap(ui);
                let moving = cx.app.creatures.moving;
                let (icon, name) = if moving { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
                if Tool::new("creature-pause", icon, name, "Pauses or resumes the flock preview").show(ui) {
                    acts.push(CreatureAction::Moving(!moving));
                }
                bar::next(ui);
                if Tool::new("creature-restart", Icon::Refresh, "Restart", "Starts the preview again and clears the path").show(ui) {
                    cx.app.creatures.restart();
                }
            }
        }));
        cx.app.creatures.show_flight = flight;
        let name = species::called(&flock.creature);
        let picture = if flock.creature.is_empty() { None } else { picture(cx, &flock.creature) };
        let (edits, asks) = pane.fill(|graph| {
            self.sheet.show(ui, &flock, f, Itself { name: &name, picture }, graph.size(), None)
        }).unwrap_or_default();
        acts.extend(edits);
        cx.actions.extend(acts.into_iter().map(Action::Creature));
        for ask in asks {
            match ask {
                Ask::Type => cx.show_pane("flock"),
                Ask::Look => form::look(cx, &flock.creature),
            }
        }
    }

    /// What the next press on the level does.
    fn hint(&self, app: &App) -> String {
        if let Some(why) = app.creatures_off() {
            return format!("{why}.");
        }
        if let Some(why) = &self.sheet.view.why {
            return format!("{why}.");
        }
        let held = || app.creature_held().map(|id| species::called(&id).to_lowercase());
        match (app.creatures.placing, flock(app)) {
            (Some(Put::Flock), _) => match held() {
                Some(name) => format!("Drag over the ground to draw where a new flock of {name} stays."),
                None => "Pick a creature first: this level has none of its own.".into(),
            },
            (Some(Put::Source), Some((f, flock))) => format!("Click the ground to add a place {} comes from.", title(flock, f)),
            (Some(Put::Sink), Some((f, flock))) => format!("Click the ground to add a place {} goes to.", title(flock, f)),
            (Some(Put::Area), Some((f, flock))) => format!("Drag over the ground to draw where {} stays.", title(flock, f)),
            (Some(_), None) => "Click a flock to pick it.".into(),
            (None, Some(_)) => "Drag a number to see the flock change. Pull a line off Turn to stop a rule.".into(),
            (None, None) => "Click a flock or a place of one to pick it, and drag a place to move it.".into(),
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests;
