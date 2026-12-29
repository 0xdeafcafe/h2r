//! Water (docs/apps/studio/water-and-sky.md, "The Water tool"): sheets drawn
//! on the ground, water that fills it, and streams down it. The picked one is
//! in the pane at the right. The Level tree lists the water.

mod body;
mod look;
mod placed;
mod shore;
mod whose;

pub(super) use body::looping_sound;

use level_packs::water_authored::PLAIN;
use water_edit::{Body, Halo, LEVEL, Level as Everywhere, Look, Op, Under};

use super::hand::Hand;
use super::{land, mode};
use crate::app::pools::{self, Way};
use crate::app::shortcuts::Command;
use crate::app::water::{BuiltIn, Reload, STYLES};
use crate::app::world_tool::WorldTool;
use crate::app::mood::capital;
use crate::app::{Action, App, tag_api};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Cx, Pane, Place, Status};

const WAY_NAMES: [&str; 3] = ["Sheet", "Fill the ground", "Stream"];
const WAY_TIPS: [&str; 3] = ["Draws a flat sheet of water", "Fills a hollow up to where it would run over", "Draws a stream from its source down"];

fn draw_hint(way: Way) -> &'static str {
    match way {
        Way::Sheet => "Drag on the ground for a new sheet.",
        Way::Fill => "Click a hollow to fill it.",
        Way::Stream => "Click the source, then each bend.",
        Way::Look => "Click water to take its look.",
        Way::Mirror => "Pick water, then drag a line: a copy goes on its other side.",
    }
}

/// What a sheet `water.add` placed is called: `water-3` is Water 3.
pub(super) fn sheet_words(id: &str) -> String {
    match id.strip_prefix("water-") {
        Some(n) => format!("Placed water {n}"),
        None => id.to_owned(),
    }
}

/// What the `n`th of the level's `own` waters is called. An area has one open
/// sea, and a level of many areas may have more.
pub(super) fn own_words(own: &[BuiltIn], n: usize) -> String {
    if !own.get(n).is_some_and(BuiltIn::is_sea) {
        return format!("Level water {}", n + 1);
    }
    match own[..n].iter().filter(|b| b.is_sea()).count() {
        0 => "Open sea".to_owned(),
        before => format!("Open sea {}", before + 1),
    }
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
    (n, app.water.short())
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

    /// Whose water it is.
    fn whose(&self, app: &App) -> Halo {
        match self {
            Target::Body(b) => b.of,
            Target::Everywhere(level) => level.of,
            Target::Next => app.water_next_of(),
        }
    }

    /// Its id, for what changes its look; none for the next water, which is no
    /// part of the level yet.
    fn id(&self) -> Option<&str> {
        match self {
            Target::Body(b) => Some(&b.id),
            Target::Everywhere(_) => Some(LEVEL),
            Target::Next => None,
        }
    }

    fn edit(&self, cx: &mut Cx<'_, '_>, ops: &[Op]) {
        let done = cx.app.pools_do(ops);
        told(cx.app, done);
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

/// The look of the water all low ground is under, to pick on Ground's pane:
/// the same step the Water tool makes.
pub(super) fn level_look(cx: &mut Cx<'_, '_>) {
    let level = cx.app.level_water().map(|w| w.level.clone()).unwrap_or_default();
    let mut names: Vec<String> = cx.app.level_water().map_or_else(Look::presets, look::all).into_iter().map(|l| l.name).collect();
    let on = names.iter().position(|name| *name == level.look).unwrap_or_else(|| {
        names.push(level.look.clone());
        names.len() - 1
    });
    let words: Vec<String> = names.iter().map(|name| capital(name)).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let tip = Tip::new("Look", "How the water over all low ground looks. The Water tool changes its colour and waves");
    if let Some(n) = land::one_of(cx.ui, "ground-water-look", tip, &words, on) {
        let done = cx.app.water_look_pick(Some(LEVEL), &names[n], false);
        told(cx.app, done);
    }
}

/// What the pane shows of water that was made here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Look,
    Shape,
    Under,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Look, Tab::Shape, Tab::Under];

    fn words(self) -> (&'static str, &'static str) {
        match self {
            Tab::Look => ("Look", "How it looks: its colour, its waves and its foam"),
            Tab::Shape => ("Shape", "What it is called, where it is, how large it is and how it moves"),
            Tab::Under => ("Under it", "What it is like in the water"),
        }
    }
}

#[derive(Default)]
pub(super) struct Water {
    tab: Tab,
    built_in_open: bool,
    /// A pick of whose water it is is for all of the level's.
    whole: bool,
    picked: body::Picked,
    looks: look::Looks,
    sheet: placed::Sheet,
    edge: shore::Edge,
}

impl Water {
    /// The level's own water, or what the next is made with.
    fn pool(&mut self, cx: &mut Cx<'_, '_>) {
        let on = Target::of(cx.app);
        let waters = cx.app.level_water().cloned().unwrap_or_default();
        self.tabs(cx);
        if matches!(on, Target::Next) {
            self.next(cx);
        }
        match self.tab {
            Tab::Look => self.looks.draw(cx, &on, &waters, &mut self.whole),
            Tab::Shape => self.shape(cx, &on, &waters),
            Tab::Under => match &on {
                Target::Body(b) => body::under(cx, &on, &b.under, b.floats),
                Target::Everywhere(level) => body::under(cx, &on, &level.under, level.floats),
                Target::Next => {}
            },
        }
    }

    /// The three tabs, with Undo and the lock at their right.
    fn tabs(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let words = Tab::ALL.map(Tab::words);
        let on = Tab::ALL.iter().position(|tab| *tab == self.tab).unwrap_or(0);
        let mut to = None;
        layout::column(ui, |body| body.inset(Pad::sides(space::EDGE, space::GROUP), |line| {
            line.put(|width| {
                let cells = [Len::REST, Len::Is(size::TOOL), Len::Is(size::TOOL)];
                layout::across(ui, [width, size::TOOL], &cells, 0.0, |n, _| match n {
                    0 => to = tabs::strip_tabs(ui, "water-tab", &words, on),
                    1 => undo(cx),
                    _ => look::locks(cx),
                });
            });
        }));
        if let Some(n) = to {
            self.tab = Tab::ALL[n];
        }
    }

    /// Where it is, how large and how it moves.
    fn shape(&mut self, cx: &mut Cx<'_, '_>, on: &Target, waters: &water_edit::Waters) {
        let flow = match on {
            Target::Body(body) => {
                if self.picked.place(cx, body) {
                    return;
                }
                self.picked.shape(cx, body);
                Some(body.flow).filter(|_| body.shape.z().is_some())
            }
            Target::Everywhere(level) => {
                self.picked.everywhere(cx, waters);
                Some(level.flow).filter(|_| everywhere(cx.app).is_some())
            }
            Target::Next => None,
        };
        if let Some(flow) = flow {
            self.picked.moves(cx, on, flow);
        }
    }

    fn next(&mut self, cx: &mut Cx<'_, '_>) {
        let tool = &cx.app.water.pools;
        let hint = if tool.stream.is_empty() { selected_way_hint(cx.app, tool.way) } else { format!("{} bends", tool.stream.len()) };
        land::say(cx.ui, Level::Info, &hint);
        if cx.app.terrain.sheet().is_none() {
            return;
        }
        let mut flood = false;
        let does = "Sets the height below which all ground is under water";
        land::acts(cx.ui, |w| flood = Button::new("water-flood", "All low ground", does).width(w).show(cx.ui));
        if flood {
            cx.app.pool_pick(Some(LEVEL.to_owned()));
            // Its height is what makes it.
            self.tab = Tab::Shape;
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.app.session.is_open() {
            let act = ("Open a level", "Choose a level to add water to", mode::levels_key());
            if feedback::empty_keyed(ui, "water-no-level", Icon::Water, "No level is open", "", Some(act), cx.room) {
                mode::to_levels(cx);
            }
            return;
        }
        if let Some(why) = cx.app.water_off() {
            let act = ("Save the level", "Names the level to keep its water", Bound::Shell(Command::Save));
            if feedback::empty_keyed(ui, "water-off", Icon::Water, "Water needs a saved level", &why, Some(act), cx.room) {
                cx.actions.push(Action::Save);
            }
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
        let own = water.builtin_selected.as_deref().and_then(|id| water.built_in.iter().position(|b| b.id == id));
        let own = own.map(|n| (own_words(&water.built_in, n), water.built_in[n].clone()));
        if sheet.is_some() || own.is_some() {
            whose::row(cx, self.whole);
            whose::all(cx, &mut self.whole);
        }
        match (&sheet, &own) {
            (Some(s), _) => self.sheet.draw(cx, s, &mut self.edge, self.whole),
            (None, Some((words, b))) => {
                placed::own(cx, b, words, &mut self.edge, self.whole);
                form::band(ui, "water-level-styles", "All built-in water", "", &mut self.built_in_open);
                if self.built_in_open {
                    own_style(cx);
                }
            }
            (None, None) => {
                cx.app.water.picker = false;
                self.pool(cx);
            }
        }
    }
}

fn undo(cx: &mut Cx<'_, '_>) {
    let off = (!cx.app.environment_can_undo(true)).then_some("Nothing of the water was changed");
    if Tool::new("water-undo", Icon::Undo, "Undo", "Takes the last change of the water back").off(off).show(cx.ui) {
        cx.actions.push(Action::Undo);
    }
}

fn selected_way_hint(app: &App, way: Way) -> String {
    if way.runs()
        && let Some(why) = app.pools_need_ground()
    {
        return format!("{}.  Choose Sheet to draw water here.", why.trim_end_matches('.'));
    }
    draw_hint(way).to_owned()
}

/// The three ways to make water, then the eyedropper and the mirror.
fn ways(cx: &mut Cx<'_, '_>) {
    let now = cx.app.water.pools.way;
    let need = cx.app.pools_need_ground();
    let on = Way::ALL.iter().position(|&way| way == now).unwrap_or(0);
    let options = std::array::from_fn::<_, 3, _>(|i| (WAY_NAMES[i], WAY_TIPS[i]));
    // The disabled-ground view has its own existing automation IDs.
    let ids = if need.is_some() { ["water-way-0", "water-way-1", "water-way-2"] }
        else { ["water-sheet", "water-fill", "water-stream"] };
    let picked = bar::centred(cx.ui, size::field(), || {
        tabs::named_choices(cx.ui, "water-way", &ids, &options, &[None, need, need], on, None)
    });
    let mut to = picked.filter(|n| *n != on).map(|n| Way::ALL[n]);
    bar::gap(cx.ui);
    let no_water = (cx.app.pool_count() == 0 && everywhere(cx.app).is_none()).then_some("There is no water to take a look from");
    let does = "Gives the picked water, or the next, the look of the water you click";
    let look = Tool::new("water-eyedropper", Icon::Eyedrop, "Take a look", does).key(Bound::Panel("Paint: the bar's fourth tool, and Water's"));
    if look.switch(now == Way::Look).off(no_water.filter(|_| now != Way::Look)).show(cx.ui) {
        to = Some(if now == Way::Look { Way::Sheet } else { Way::Look });
    }
    bar::next(cx.ui);
    let none = (cx.app.pool().is_none() && now != Way::Mirror).then_some("Pick a sheet, a lake or a stream first");
    let does = "Copies the picked water to the other side of a line you drag";
    let mirror = Tool::new("water-mirror", Icon::Mirror, "Mirror", does).key(Bound::Panel("Paint: the bar's fifth tool, and Water's"));
    if mirror.switch(now == Way::Mirror).off(none).show(cx.ui) {
        to = Some(if now == Way::Mirror { Way::Sheet } else { Way::Mirror });
    }
    if let Some(way) = to {
        let done = cx.app.pool_way(way);
        told(cx.app, done);
    }
}

/// The style of all the water the level came with.
fn own_style(cx: &mut Cx<'_, '_>) {
    let words = STYLES.map(|(_, words)| words);
    let none = cx.app.water.built_in.is_empty();
    let off = none.then(|| cx.app.water.short().unwrap_or("This level came with no water"));
    let own = &cx.app.water.built_in;
    let styles: Vec<usize> = own.iter().map(|b| STYLES.iter().position(|(id, _)| *id == cx.app.water.style_of(&b.id)).unwrap_or(usize::MAX)).collect();
    let on = styles.first().copied().filter(|first| styles.iter().all(|s| s == first));
    let shown = match on {
        Some(n) => words.get(n).copied().unwrap_or("Fresh water"),
        None if styles.is_empty() => words[0],
        None => "They differ",
    };
    let tip = Tip::new("The level's own water", "Draws all the water this part of the level came with as one game's. Water you made stays as it is");
    let mut picked = None;
    land::property(cx.ui, "water-own-style", tip, None, |width| {
        picked = Combo::new("water-own-style", tip, shown, width).off(off).choose(cx.ui, &words, on.unwrap_or(usize::MAX));
    });
    if let Some(n) = picked {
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
        whose::options(cx);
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
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("water", "Water", Icon::Water, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        land::inspector(ui, "##water-pane", room, || self.draw(cx));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        if let Some(body) = app.pool() {
            let extent = self.picked.extent(app, &body.id).unwrap_or_else(|| pools::kind(&body.shape).to_owned());
            return Some((pools::words(&body.id), extent));
        }
        if let Some(z) = app.pool_level().then(|| everywhere(app)).flatten() {
            let extent = self.picked.extent(app, LEVEL).unwrap_or_else(|| format!("Under water to {z:.2}"));
            return Some(("All low ground".to_owned(), extent));
        }
        if let Some(n) = app.water.builtin_selected.as_ref().and_then(|id| app.water.built_in.iter().position(|b| b.id == *id)) {
            return Some((own_words(&app.water.built_in, n), look_words(&app.water.built_in[n].look)));
        }
        let id = app.water.selected.as_deref()?;
        let sheet = app.water.shown().into_iter().find(|s| s.id == id)?;
        let [w, d] = [(sheet.rect[2] - sheet.rect[0]).abs(), (sheet.rect[3] - sheet.rect[1]).abs()];
        Some((sheet_words(&sheet.id), format!("{w:.1} \u{d7} {d:.1} units")))
    }

    fn status(&self, app: &App) -> Status {
        let tool = &app.water.pools;
        let hint = if !tool.stream.is_empty() {
            "Click for the next bend. Return finishes, Delete takes a bend back, Esc clears."
        } else if app.pool().is_some() || app.water.selected.is_some() {
            match app.pool().map(|body| &body.shape) {
                Some(water_edit::Shape::River { .. }) => "Drag a bend to move it. Double-click an edge to add one.",
                Some(water_edit::Shape::Lake { .. }) => "Drag the arrow to change the height.",
                _ if tool.way == Way::Sheet => "Drag on the ground for a new sheet. Drag a corner to shape it, the arrow for its height.",
                _ => "Drag a corner to shape it or the arrow to change its height.",
            }
        } else if let Some(of) = app.water_all_of() {
            return Status { hint: format!("{} is {} water. Drag on the ground for more.", if app.water.listed() { "All water in this level" } else { "All water made here" }, of.name()), cells: Vec::new() };
        } else {
            ""
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_empty_state_follows_the_selected_creation_tool() {
        let app = App::new();
        assert_eq!(selected_way_hint(&app, Way::Sheet), draw_hint(Way::Sheet));
        let reason = app.pools_need_ground().expect("there is no editable ground");
        for way in [Way::Fill, Way::Stream] {
            let hint = selected_way_hint(&app, way);
            assert!(hint.starts_with(reason.trim_end_matches('.')), "{hint}");
            assert!(hint.ends_with("Choose Sheet to draw water here."), "{hint}");
        }
        assert!(Water::default().status(&app).hint.is_empty());
    }

    #[test]
    fn waters_and_their_looks_are_named_as_a_person_would() {
        assert_eq!([sheet_words("water-3"), sheet_words("lake"), own_words(&[], 0)], ["Placed water 3", "lake", "Level water 1"]);
        let own = ["bsp:000000af:0", "bsp:000000af:sea", "bsp:000000b0:sea"].map(|id| BuiltIn { id: id.into(), look: String::new(), loaded_style: None, centre: [0.0; 3] });
        assert_eq!([0, 1, 2].map(|n| own_words(&own, n)), ["Level water 1", "Open sea", "Open sea 2"]);
        assert_eq!([look_words(PLAIN), look_words(r"scenarios\shaders\lake")], ["Plain", "lake"]);
    }
}
