//! Water (docs/apps/studio/water-and-sky.md, "The Water tool"): sheets drawn
//! on the ground, water that fills it, and streams down it. The picked one is
//! in the pane at the right, over the list of all the level has. What
//! `water.add` placed and what the level came with are in the list too.

mod body;
mod look;
mod placed;

use dear_imgui_rs::Ui;
use level_packs::water_authored::PLAIN;
use water_edit::{Body, LEVEL, Level as Everywhere, Look, Op, Under};

use super::hand::Hand;
use super::{land, parts};
use crate::app::pools::{self, Way};
use crate::app::shortcuts::Command;
use crate::app::water::{Reload, STYLES};
use crate::app::world_tool::WorldTool;
use crate::app::{App, tag_api};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::{Cx, Pane, Place, Status};
use placed::{style_at, style_words};

const STYLE_W: f32 = 84.0;
#[cfg(feature = "native")]
const NOT_LISTED: &str = "The game has not listed this level's own water yet";
#[cfg(not(feature = "native"))]
const NOT_LISTED: &str = "Not in the browser: a running game lists the water a level came with";
#[cfg(feature = "native")]
const LISTED_BY: &str = "The water a level of the disc came with is listed once the game is on it";
#[cfg(not(feature = "native"))]
const LISTED_BY: &str = NOT_LISTED;

/// The ways to make water: the options bar's id, icon, name and what it does.
const WAYS: [(Way, &str, Icon, &str, &str); 3] = [
    (Way::Sheet, "water-sheet", Icon::Marquee, "Sheet", "Drag on the ground: a flat sheet of water that size, just over where you began"),
    (Way::Fill, "water-fill", Icon::Fill, "Fill the ground", "Press in a hollow: water fills it up to where it would run over"),
    (Way::Stream, "water-stream", Icon::Path, "Stream", "Press for each bend, from its source down. Return or a double click ends it"),
];

/// What a sheet `water.add` placed is called: `water-3` is Water 3.
pub(super) fn sheet_words(id: &str) -> String {
    match id.strip_prefix("water-") {
        Some(n) => format!("Placed water {n}"),
        None => id.to_owned(),
    }
}

/// What the `n`th of the level's own waters is called.
pub(super) fn own_words(n: usize) -> String {
    format!("Level water {}", n + 1)
}

/// A look in words: its shader's name, or the plain one every level has.
pub(super) fn look_words(look: &str) -> String {
    if look == PLAIN {
        return "Plain".to_owned();
    }
    tag_api::path_leaf(look).unwrap_or(look).to_owned()
}

/// The height all lower ground is under water to.
pub(super) fn everywhere(app: &App) -> Option<f32> {
    app.terrain.sheet()?.ground().water()
}

/// How many waters the level has, and what that number leaves out.
pub(super) fn count(app: &App) -> (usize, Option<&'static str>) {
    let n = app.pool_count() + usize::from(everywhere(app).is_some()) + app.water.doc().surfaces.len() + app.water.built_in.len();
    (n, (!app.water.listed).then_some(NOT_LISTED))
}

/// A body in the level's list and in the pane's: how high it is, or that it
/// runs.
pub(super) fn note(body: &Body) -> String {
    body.shape.z().map_or_else(|| "runs".to_owned(), |z| format!("{z:.2} high"))
}

fn told(app: &mut App, done: Result<(), String>) {
    if let Err(why) = done {
        app.error(why);
    }
}

/// What the pane's numbers are of.
enum Target {
    Body(Body),
    /// The water all low ground is under.
    Everywhere(Everywhere),
    /// The next that is made.
    Next,
}

impl Target {
    fn of(app: &App) -> Self {
        if let Some(body) = app.pool() {
            return Target::Body(body.clone());
        }
        if app.pool_level() { Target::Everywhere(app.level_water().map(|w| w.level.clone()).unwrap_or_default()) } else { Target::Next }
    }

    fn words(&self) -> String {
        match self {
            Target::Body(b) => pools::words(&b.id),
            Target::Everywhere(_) => "All low ground".to_owned(),
            Target::Next => "The next water".to_owned(),
        }
    }

    fn look(&self, app: &App) -> String {
        match self {
            Target::Body(b) => b.look.clone(),
            Target::Everywhere(level) => level.look.clone(),
            Target::Next => app.water.pools.next_look(),
        }
    }

    fn edit(&self, cx: &mut Cx<'_, '_>, ops: &[Op]) {
        let done = cx.app.pools_do(ops);
        told(cx.app, done);
    }

    /// The step that gives it the look `name`; none for the next water, which
    /// is no part of the level yet.
    fn looks(&self, name: &str) -> Option<Op> {
        let look = name.to_owned();
        match self {
            Target::Body(b) => Some(Op::Put { body: Body { look, ..b.clone() }, at: None }),
            Target::Everywhere(level) => Some(Op::Level { level: Everywhere { look, ..level.clone() } }),
            Target::Next => None,
        }
    }

    fn take_look(&self, cx: &mut Cx<'_, '_>, name: &str) {
        match self.looks(name) {
            Some(op) => self.edit(cx, &[op]),
            None => cx.app.water.pools.look = Some(name.to_owned()),
        }
    }

    /// Puts `look` in the map and gives it this look, in one step.
    fn keep_look(&self, cx: &mut Cx<'_, '_>, look: Look) {
        let name = look.name.clone();
        let mut ops = vec![Op::PutLook { look, at: None }];
        ops.extend(self.looks(&name));
        self.edit(cx, &ops);
        if matches!(self, Target::Next) {
            cx.app.water.pools.look = Some(name);
        }
    }

    fn flow(&self, cx: &mut Cx<'_, '_>, flow: [f32; 2]) {
        match self {
            Target::Body(b) => self.edit(cx, &[Op::Put { body: Body { flow, ..b.clone() }, at: None }]),
            Target::Everywhere(level) => self.edit(cx, &[Op::Level { level: Everywhere { flow, ..level.clone() } }]),
            Target::Next => {}
        }
    }

    fn under(&self, cx: &mut Cx<'_, '_>, under: Under, floats: bool) {
        match self {
            Target::Body(b) => self.edit(cx, &[Op::Put { body: Body { under, floats, ..b.clone() }, at: None }]),
            Target::Everywhere(level) => self.edit(cx, &[Op::Level { level: Everywhere { under, floats, ..level.clone() } }]),
            Target::Next => {}
        }
    }
}

pub(super) struct Water {
    naming: Option<Draft<String>>,
    /// The picked one, its look, how it looks, how it moves, being in it, and
    /// all there is.
    open: [bool; 6],
    picked: body::Picked,
    looks: look::Looks,
    sheet: placed::Sheet,
}

impl Default for Water {
    fn default() -> Self {
        let [picked, looks, numbers, moves, all] = [true; 5];
        Self { naming: None, open: [picked, looks, numbers, moves, false, all], picked: Default::default(), looks: Default::default(), sheet: Default::default() }
    }
}

impl Water {
    /// The level's own water, or what the next is made with.
    fn pool(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let on = Target::of(cx.app);
        let waters = cx.app.level_water().cloned().unwrap_or_default();
        let kind = match &on {
            Target::Body(b) => pools::kind(&b.shape),
            Target::Everywhere(_) => "Under one height",
            Target::Next => WAYS.iter().find(|w| w.0 == cx.app.water.pools.way).map_or("", |w| w.3),
        };
        form::band(ui, "water-picked", &on.words(), kind, &mut self.open[0]);
        if self.open[0] {
            match &on {
                Target::Body(b) => self.picked.place(cx, b),
                Target::Everywhere(_) => self.picked.everywhere(cx, &waters),
                Target::Next => next(cx),
            }
        }
        let dry = matches!(on, Target::Everywhere(_)) && everywhere(cx.app).is_none();
        if dry {
            return;
        }
        let [_, looks, numbers, ..] = &mut self.open;
        let mut open = [*looks, *numbers];
        self.looks.draw(cx, &on, &waters, &mut open);
        [*looks, *numbers] = open;
        let (flow, under, floats) = match &on {
            Target::Body(b) => (Some(b.flow).filter(|_| b.shape.z().is_some()), &b.under, b.floats),
            Target::Everywhere(level) => (Some(level.flow), &level.under, level.floats),
            Target::Next => return,
        };
        if let Some(flow) = flow {
            form::band(ui, "water-moves", "Moves", "", &mut self.open[3]);
            if self.open[3] {
                self.picked.moves(cx, &on, flow);
            }
        }
        form::band(ui, "water-in", "Being in it", "", &mut self.open[4]);
        if self.open[4] {
            body::under(cx, &on, under, floats);
        }
    }

    fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        // Water takes any level; low ground needs ground to be low.
        if cx.app.terrain.sheet().is_some() {
            let high = everywhere(cx.app);
            let note = high.map_or_else(|| "no water".to_owned(), |z| format!("{z:.2} high"));
            let does = "All ground lower than one height is under water: a sea, or a flooded map";
            let on = cx.app.pool_level();
            if Row::new("waters-level", "All low ground").icon(Icon::Water).note(&note).list().selected(on, cx.focused).dim(high.is_none()).does(does).show(ui).clicked {
                cx.app.pool_pick(Some(LEVEL.to_owned()));
            }
        }
        let bodies = cx.app.level_water().map_or_else(Vec::new, |w| w.bodies.clone());
        for body in &bodies {
            if let Some(draft) = self.naming.as_mut().filter(|draft| draft.of == body.id) {
                if let Some(name) = draft.row(ui, "water-row-name", size::ROW) {
                    self.naming = None;
                    if let Some(name) = name {
                        cx.app.pool_pick(Some(body.id.clone()));
                        let done = cx.app.pool_rename(&name);
                        told(cx.app, done);
                    }
                }
                continue;
            }
            let on = cx.app.water.pools.picked.as_ref() == Some(&body.id);
            let does = format!("{}: {}", pools::kind(&body.shape), look::words(&body.look));
            let id = format!("waters-{}", body.id);
            let words = pools::words(&body.id);
            let hit = Row::new(&id, &words)
                .icon(Icon::Water)
                .note(&note(body))
                .list()
                .selected(on, cx.focused)
                .does(&does)
                .trail_on_hover(Icon::Delete, "Remove", "Takes this water out of the level")
                .show(ui);
            let mut rename = hit.rename;
            if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                rename |= MenuRow::new("water-row-rename", "Rename").does("Changes the water name").key(Bound::Own("F2")).show(ui);
            }
            if rename {
                self.naming = Some(Draft::new(body.id.clone(), &words));
                crate::perf::keep_drawing("water rename");
            } else if hit.trail {
                let done = cx.app.pool_remove_whole(&body.id);
                told(cx.app, done);
            } else if hit.opened {
                let [x, y] = pools::middle(&body.shape);
                let z = body.shape.z().or_else(|| cx.app.terrain.on_ground([x, y]).map(|p| p[2])).unwrap_or(0.0);
                parts::go_to(cx.app, [x, y, z], pools::across(&body.shape));
            } else if hit.clicked {
                cx.app.pool_pick(Some(body.id.clone()));
            }
        }
        let sheets = cx.app.water.doc().surfaces.clone();
        for s in &sheets {
            let on = cx.app.water.selected.as_ref() == Some(&s.id);
            let note = format!("{:.2} high", s.height);
            let does = format!("{}: placed for a running game, which draws it", look_words(&s.look));
            let hit = Row::new(&format!("waters-placed-{}", s.id), &sheet_words(&s.id))
                .icon(Icon::Water)
                .note(&note)
                .list()
                .selected(on, cx.focused)
                .does(&does)
                .trail_on_hover(Icon::Delete, "Remove", "Takes this water out of the level")
                .show(ui);
            if hit.trail {
                let done = cx.app.desk_mut().water_remove(&s.id);
                told(cx.app, done);
            } else if hit.opened {
                parts::go_to(cx.app, s.centre(), (s.rect[2] - s.rect[0]).max(s.rect[3] - s.rect[1]));
            } else if hit.clicked {
                cx.app.water.select_placed(Some(s.id.clone()));
            }
        }
        for (n, b) in cx.app.water.built_in.clone().iter().enumerate() {
            let on = cx.app.water.builtin_selected.as_ref() == Some(&b.id);
            let note = style_words(cx.app.water.style_of(&b.id)).to_owned();
            let does = format!("{}: part of the level, to style but not to move", look_words(&b.look));
            let hit = Row::new(&format!("waters-{}", b.id), &own_words(n)).icon(Icon::Water).note(&note).list().selected(on, cx.focused).does(&does).show(ui);
            if hit.opened {
                parts::go_to(cx.app, b.centre, 0.0);
            } else if hit.clicked
                && let Err(why) = cx.app.water_select_builtin(&b.id)
            {
                cx.app.info(why);
            }
        }
        if !cx.app.water.listed {
            land::say(ui, Level::Info, LISTED_BY);
        }
        if bodies.is_empty() && sheets.is_empty() {
            land::say(ui, Level::Info, "No water of your own yet. Drag on the ground to draw a sheet of it");
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(why) = cx.app.water_off() {
            feedback::empty(ui, "water-off", Icon::Water, "No water here", &why, None, cx.room);
            return;
        }
        if let Some(why) = cx.app.level_water_problem().map(str::to_owned) {
            land::say(ui, Level::Error, &why);
        }
        if let Reload::Refused(why) = &cx.app.water.reload {
            land::say(ui, Level::Warning, &format!("The game does not show it: {why}"));
        }
        let water = &cx.app.water;
        let sheet = water.selected.as_deref().and_then(|id| water.doc().get(id)).cloned();
        let own = water.builtin_selected.as_deref().and_then(|id| water.built_in.iter().position(|b| b.id == id)).map(|n| (n, water.built_in[n].clone()));
        match (&sheet, &own) {
            (Some(s), _) => {
                form::band(ui, "water-picked", &sheet_words(&s.id), "Placed", &mut self.open[0]);
                if self.open[0] {
                    self.sheet.draw(cx, s);
                }
            }
            (None, Some((n, b))) => {
                form::band(ui, "water-picked", &own_words(*n), "The level's own", &mut self.open[0]);
                if self.open[0] {
                    placed::own(cx, b);
                }
            }
            (None, None) => {
                cx.app.water.picker = false;
                self.pool(cx);
            }
        }
        let (n, _) = count(cx.app);
        form::band(ui, "water-all", "In this level", &n.to_string(), &mut self.open[5]);
        if self.open[5] {
            self.list(cx);
        }
    }
}

/// What to do for some, while none is picked.
fn next(cx: &Cx<'_, '_>) {
    let ui = cx.ui;
    let tool = &cx.app.water.pools;
    match (tool.way, tool.stream.len()) {
        (Way::Sheet, _) => land::say(ui, Level::Info, "Drag on the ground to draw it"),
        (Way::Fill, _) => land::say(ui, Level::Info, "Press in a hollow of the ground to fill it"),
        (Way::Stream, 0) => land::say(ui, Level::Info, "Press on the ground where it springs, then at each bend"),
        (Way::Stream, 1) => land::say(ui, Level::Info, "1 bend. Press where it goes next"),
        (Way::Stream, n) => land::say(ui, Level::Info, &format!("{n} bends. Return lays it, Delete takes the last one back")),
    }
}

/// The three ways to make water.
fn ways(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let now = cx.app.water.pools.way;
    let need = cx.app.pools_need_ground();
    for (n, (way, id, icon, name, does)) in WAYS.into_iter().enumerate() {
        if n > 0 {
            bar::next(ui);
        }
        let off = need.filter(|_| way != Way::Sheet);
        if Tool::new(id, icon, name, does).on(way == now).off(off).show(ui) && way != now {
            cx.app.water.pools.let_go();
            cx.app.water.pools.way = way;
            // What was picked is let go of: the pane is of what comes next.
            cx.app.pool_pick(None);
        }
    }
}

/// The style of all the water the level came with.
fn own_style(cx: &mut Cx<'_, '_>) {
    let ui: &Ui = cx.ui;
    let words = STYLES.map(|(_, words)| words);
    bar::word(ui, "The level's own");
    let off = match (cx.app.water.built_in.is_empty(), cx.app.water.listed) {
        (true, false) => Some(NOT_LISTED),
        (true, true) => Some("This level came with no water"),
        _ => None,
    };
    let own = &cx.app.water.built_in;
    let styles: Vec<usize> = own.iter().map(|b| style_at(cx.app.water.style_of(&b.id))).collect();
    let on = styles.first().copied().filter(|first| styles.iter().all(|s| s == first));
    let shown = match on {
        Some(n) => words[n],
        None if styles.is_empty() => words[0],
        None => "They differ",
    };
    let tip = Tip::new("The level's own water", "Draws all the water this part of the level came with as one game's. Water you made stays as it is");
    if let Some(n) = Combo::new("water-own-style", tip, shown, STYLE_W).bar().off(off).choose(ui, &words, on.unwrap_or(usize::MAX)) {
        let done = cx.app.desk_mut().water_set_built_in_style(STYLES[n].0);
        told(cx.app, done);
    }
}

impl Hand for Water {
    fn tool(&self) -> WorldTool {
        WorldTool::Water
    }

    fn icon(&self) -> Icon {
        Icon::Water
    }

    fn name(&self) -> &'static str {
        "Water"
    }

    fn does(&self) -> &'static str {
        "Draws a sheet of water, fills the ground with it, or runs a stream down it"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        ways(cx);
        bar::gap(ui);
        let picked = cx.app.pool().is_some() || cx.app.water.selected.is_some();
        let off = (!picked).then_some("Pick water you made first");
        let does = "Takes the picked water out of the level";
        if Tool::new("water-delete", Icon::Delete, "Remove", does).key(Bound::Shell(Command::Delete)).off(off).show(ui) {
            if let Some(id) = cx.app.pool().map(|b| b.id.clone()) {
                let done = cx.app.pool_remove_whole(&id);
                told(cx.app, done);
            } else {
                cx.app.desk_mut().water_remove_selected();
            }
        }
        bar::gap(ui);
        own_style(cx);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("water", "Water", Icon::Water, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##water-pane", room, || self.draw(cx));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        if let Some(body) = app.pool() {
            return Some((pools::words(&body.id), format!("{}, {}", pools::kind(&body.shape), note(body))));
        }
        if let Some(z) = app.pool_level().then(|| everywhere(app)).flatten() {
            return Some(("All low ground".to_owned(), format!("Under water to {z:.2}")));
        }
        if let Some(n) = app.water.builtin_selected.as_ref().and_then(|id| app.water.built_in.iter().position(|b| b.id == *id)) {
            return Some((own_words(n), look_words(&app.water.built_in[n].look)));
        }
        let id = app.water.selected.as_deref()?;
        let sheet = app.water.shown().into_iter().find(|s| s.id == id)?;
        let [w, d] = [(sheet.rect[2] - sheet.rect[0]).abs(), (sheet.rect[3] - sheet.rect[1]).abs()];
        Some((sheet_words(&sheet.id), format!("{w:.1} \u{d7} {d:.1} units, {:.2} high", sheet.height)))
    }

    fn status(&self, app: &App) -> Status {
        let tool = &app.water.pools;
        let hint = if !tool.stream.is_empty() {
            "Press for the next bend. Return or a double click lays the stream, Delete takes a bend back, Esc drops it."
        } else if app.pool().is_some() || app.water.selected.is_some() {
            "Drag it to move it, a corner to shape it, the arrow for its height. A double click on an edge adds a corner."
        } else if app.water.builtin_selected.is_some() {
            "This water came with the level: give it a style in the Water pane."
        } else {
            match tool.way {
                Way::Sheet => "Drag on the ground for a sheet of water, or press water to pick it.",
                Way::Fill => "Press in a hollow to fill it with water, or press water to pick it.",
                Way::Stream => "Press on the ground where the stream springs, then at each bend.",
            }
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waters_and_their_looks_are_named_as_a_person_would() {
        assert_eq!([sheet_words("water-3"), sheet_words("lake"), own_words(0)], ["Placed water 3", "lake", "Level water 1"]);
        assert_eq!([look_words(PLAIN), look_words(r"scenarios\shaders\lake")], ["Plain", "lake"]);
    }
}
