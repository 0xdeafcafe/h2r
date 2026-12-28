//! The Creature tool (docs/apps/studio/creatures.md): flocks and herds in
//! the level. A drag over the ground draws where a flock stays, the pane at
//! the right says what it is, and the graph under the picture what it does,
//! while the flock goes about in the World. Every edit is one of
//! `app::creatures`'s commands.

mod behaviour;
mod form;
mod list;
mod species;

use ::content::creatures_doc::{Flock, MANNERS};
use dear_imgui_rs::{MouseButton, TextureId};

use super::hand::Hand;
use super::parts;
#[cfg(feature = "native")]
use super::pieces;
use crate::app::creatures::{Pick, Put};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, CreatureAction};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid};
use crate::ui::kit::{bar, feedback, menu};
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::GizmoOp;
use behaviour::{Ask, Itself, Sheet};
use form::Form;

/// What a press on the level puts there, as the bar has them.
const PUTS: [(Put, &str, Icon, &str, &str); 4] = [
    (Put::Flock, "creature-put-flock", Icon::Creature, "New flock", "A drag over the ground draws where a new flock stays. A press puts one in a small place"),
    (Put::Source, "creature-put-source", Icon::Drop, "Comes from", "Each press on the ground adds a place the picked flock comes in"),
    (Put::Sink, "creature-put-sink", Icon::Target, "Goes to", "Each press on the ground adds a place the picked flock goes to, and is gone"),
    (Put::Area, "creature-put-area", Icon::Volume, "Where they stay", "A drag over the ground draws the picked flock's area again"),
];

const GRAPH: &str = "behaviour";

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
        for (n, (put, id, icon, name, does)) in PUTS.into_iter().enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            let off = none.as_deref().or(put_off(cx.app, put));
            let on = now == Some(put);
            // Pressed again, a press only picks.
            if Tool::new(id, icon, name, does).on(on).off(off).show(ui) {
                cx.actions.push(Action::Creature(CreatureAction::Arm((!on).then_some(put))));
            }
        }
        bar::gap(ui);
        let picked = cx.app.desk().creature_selected();
        let area = matches!(picked, Some(Pick::Flock(f)) if cx.app.desk().flock_frame(f).is_some());
        let place = matches!(picked, Some(Pick::Source(..) | Pick::Sink(..)));
        let turns = area || matches!(picked, Some(Pick::Source(..)));
        let op = &mut cx.studio.viewport.op;
        for (kind, id, icon, name, does, off) in [
            (GizmoOp::Translate, "creature-move", Icon::Move, "Move", "Shows arrows on what is picked", (!area && !place).then_some("Pick a flock or a place of one first")),
            (GizmoOp::Rotate, "creature-turn", Icon::Rotate, "Turn", "Shows a ring round what is picked", (!turns).then_some("Pick a flock, or where one comes from, first")),
            (GizmoOp::Scale, "creature-size", Icon::Scale, "Size", "Makes the area larger or smaller", (!area).then_some("Pick a flock with an area first")),
        ] {
            if kind != GizmoOp::Translate {
                bar::next(ui);
            }
            if Tool::new(id, icon, name, does).on(*op == kind).off(off).show(ui) {
                *op = kind;
            }
        }
        bar::gap(ui);
        parts::snap(cx);
        bar::gap(ui);
        let moving = cx.app.creatures.moving;
        let (icon, name, does) = if moving {
            (Icon::Pause, "Pause", "Holds the preview and the flight path where they are")
        } else {
            (Icon::Play, "Play", "Continues the preview from here")
        };
        if Tool::new("creature-moving", icon, name, does).show(ui) {
            cx.actions.push(Action::Creature(CreatureAction::Moving(!moving)));
        }
        bar::next(ui);
        let empty = cx.app.session.flocks().is_empty().then_some("Add a flock first");
        if Tool::new("creature-restart", Icon::Refresh, "Restart", "Starts the same preview again and clears the path")
            .off(empty).show(ui)
        {
            cx.app.creatures.restart();
        }
        bar::next(ui);
        let flight = cx.app.creatures.show_flight;
        let off = match picked {
            None => Some("Pick a flock to follow one animal"),
            Some(p) if !cx.app.creatures.life.flies(p.flock()) => Some("This creature stays on the ground"),
            _ => None,
        };
        if Tool::new("creature-flight", Icon::Path, "Show flight", "Traces the last eight seconds of one animal's movement")
            .switch(flight).off(off).show(ui)
        {
            cx.app.creatures.show_flight = !flight;
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![
            Pane::new("flock", "Flock", Icon::Creature, Place::Right).size(size::RIGHT.0),
            Pane::new(GRAPH, "Behaviour", Icon::Graph, Place::Foot).size(280.0),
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
        let does = "How many flocks the level has";
        cells.push(Cell { id: "creature-count", words: count(app.session.flocks().len(), "flock"), does, acts: false });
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
        cx.show_pane("flocks");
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
            let (words, hint) = if cx.app.session.flocks().is_empty() {
                ("The level has no flocks", "Drag over the ground to draw where one stays")
            } else {
                ("No flock is picked", "Press on one in the picture, or in the list")
            };
            feedback::empty(ui, "behaviour-none", Icon::Graph, words, hint, None, cx.room);
            return;
        };
        let mut acts = Vec::new();
        let [w, h] = cx.room;
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
        if Tool::new("behaviour-add", Icon::Add, "Add a rule", "One more thing they do").show(ui) {
            menu::open_below(ui, "##behaviour-add-list", false);
        }
        if let Some(_list) = menu::popup(ui, "##behaviour-add-list") {
            acts.extend(self.sheet.add_row(ui, &flock, f));
        }
        bar::next(ui);
        if Tool::new("behaviour-fit", Icon::Fit, "Fit the whole graph", "Brings every node into sight").show(ui) {
            self.sheet.view.fit(false);
        }
        bar::next(ui);
        if Tool::new("behaviour-sort", Icon::Sort, "Sort into columns", "Puts every node back where it lay").show(ui) {
            self.sheet.sort();
        }
        bar::gap(ui);
        let like = flock.manner();
        let on = like.and_then(|m| MANNERS.iter().position(|of| of == m)).unwrap_or(MANNERS.len());
        let tip = Tip::new("Like", "Puts every number to those of one way of going about, to start from");
        let chosen = Combo::new("behaviour-like", tip, like.map_or("Their own way", |m| m.name), 140.0).bar().choose(ui, &MANNERS.map(|m| m.name), on);
        if let Some(manner) = chosen.and_then(|n| MANNERS.get(n)) {
            acts.push(CreatureAction::Change { flock: f, change: crate::app::creatures::Change::Manner(manner), drag: false });
        }
        end_at(ui, [x, y + size::PANE_TOOLS]);
        let name = species::called(&flock.creature);
        let picture = if flock.creature.is_empty() { None } else { picture(cx, &flock.creature) };
        let room = [w, (h - size::PANE_TOOLS).max(1.0)];
        let (edits, asks) = self.sheet.show(ui, &flock, f, Itself { name: &name, picture }, room, None);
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
                Some(name) => format!("Drag over the ground to draw where a new flock of {name} stays. Click a flock to pick it."),
                None => "Pick a creature first: this level has none of its own.".into(),
            },
            (Some(Put::Source), Some((f, flock))) => format!("Click the ground to add a place {} comes from.", title(flock, f)),
            (Some(Put::Sink), Some((f, flock))) => format!("Click the ground to add a place {} goes to.", title(flock, f)),
            (Some(Put::Area), Some((f, flock))) => format!("Drag over the ground to draw where {} stays.", title(flock, f)),
            (Some(_), None) => "Click a flock to pick it.".into(),
            (None, _) => "Click a flock or a place of one to pick it, and drag a place to move it.".into(),
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests;
