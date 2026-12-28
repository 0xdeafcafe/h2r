//! The Building inspector and the pieces that fit the current handle.

use std::sync::Arc;

use building_chunks::{Axis, Kind, Part, Pulls, Puts, Side, Step};
use dear_imgui_rs::Ui;

use super::{OFFER, facts, picture, run, told};
use crate::app::App;
use crate::app::world_tool::{BuildingView, WorldState};
use crate::app::building::{Ask, COUNT, InHand, Like, Move, is_name, pulled};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::card::{BUILDING, Card};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Number, Shown, TextField};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::{bar, tabs, words};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::screens::world::metres::METRES;
use crate::ui::screens::world::{land, parts};
use crate::ui::shell::Cx;
use crate::viewport::building_tool::Asked;

const WAIT: &str = "Wait for the work that runs";
/// Ends of a storey's height nearer than this are one, in metres.
const STILL: f32 = 0.1;

pub(super) struct Form {
    shape: bool,
    floor: bool,
    outline_open: bool,
    floor_rows: bool,
    edge_rows: bool,
    checks: bool,
    more: bool,
    handles: bool,
    openings: bool,
    files: bool,
    history: bool,
    seek_checks: bool,
    /// The heights of the storeys in world units on their way to the building.
    heights: Vec<land::Draft<f32>>,
    filter: Option<&'static str>,
    find: String,
    /// Next offer seed, held as text to keep every bit of an agent-supplied seed.
    seed: Option<(u64, String, String)>,
    name: Option<Draft<(u64, String)>>,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            shape: true,
            floor: true,
            outline_open: true,
            floor_rows: true,
            edge_rows: true,
            checks: true,
            more: false,
            handles: true,
            openings: false,
            files: true,
            history: false,
            seek_checks: false,
            heights: Vec::new(),
            filter: None,
            find: String::new(),
            seed: None,
            name: None,
        }
    }
}

/// Two buttons side by side across the pane. `draw` has the width of one.
fn pair(ui: &Ui, draw: impl FnOnce(f32, &mut crate::ui::kit::bar::ActionGroup<'_>)) {
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |body| {
        body.put(|width| bar::action_group_spaced(ui, space::word(), |row| draw(land::half(width), row)));
    }));
}

impl Form {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, files: &[String]) {
        let ui = cx.ui;
        land::inspector(ui, "##building-pane", cx.room, || {
            match cx.app.building.hand().cloned() {
                Some(hand) => self.hand(cx, &hand, files),
                None => {
                    self.name = None;
                    let act = Some(("Show buildings", "Opens the buildings pane under the picture"));
                    if feedback::empty(ui, "building-none", Icon::Building, "No building selected", "", act, [cx.room[0], size::SCREEN_THUMB[1]]) {
                        cx.show_pane(OFFER);
                    }
                    super::rooms::begin(cx, None);
                    self.files(cx, files);
                }
            }
        });
    }

    /// The building's name, for the other kind of building's pane.
    pub(super) fn name(&mut self, cx: &mut Cx<'_, '_>, files: &[String]) {
        name(cx, &mut self.name, files);
    }

    pub(super) fn show_edges(&mut self) {
        self.outline_open = true;
        self.edge_rows = true;
    }

    pub(super) fn to_checks(&mut self) {
        self.checks = true;
        self.seek_checks = true;
    }

    fn hand(&mut self, cx: &mut Cx<'_, '_>, hand: &Arc<InHand>, files: &[String]) {
        let ui = cx.ui;
        let busy = cx.app.building.is_busy();
        let world = &cx.app.world;
        let floor_index = world.building_floor;
        let floor = building_floor(hand, floor_index);
        let view = world.building_view;
        let mut marked = floor.filter(|_| view != BuildingView::Outside).map(|p| p.id.clone());

        name(cx, &mut self.name, files);
        let style = Tip::new("Built like", "The style used for this building. Opens the styles for the next offer").note(&hand.ready.style.name);
        form::Property { id: "building-built-like", tip: style, fixed: true, ..Default::default() }.show(ui, |width, _| {
            if Shown::opens("building-built-like", style, &hand.ready.style.name, width).show(ui).clicked {
                cx.show_pane(OFFER);
            }
        });
        let source = &hand.ready.styled.sources[hand.held.base];
        readout(ui, "building-taken-from", "Taken from", "The structure the building began with", &source.name);

        form::band_with(ui, "building-shape", "Shape", "", &mut self.shape, size::TOOL, || {
            if Tool::new("#building-more", Icon::More, "More tools", "Shows files, ends, wings and openings").switch(self.more).show(ui) {
                self.more = !self.more;
            }
        });
        if self.shape {
            let floors = hand.parts.iter().filter(|part| part.kind == Kind::Storey).count();
            readout(ui, "building-floors", "Floors", "The number of floors in this building", &floors.to_string());
            if let Some(part) = floor {
                self.heights.resize_with(floors, land::Draft::default);
                if let Some(asked) = floor_height(ui, part, &mut self.heights[floor_index], busy, &mut marked) {
                    run(cx.app, &asked);
                }
            }
            let rev = cx.app.session.world_rev();
            let name = cx.app.building.name();
            if self.seed.as_ref().is_some_and(|(world, of, _)| *world != rev || of != name) {
                self.seed = None;
            }
            let mut value = self.seed.as_ref().map(|(_, _, text)| text.clone())
                .unwrap_or_else(|| cx.app.building.offer().seed.wrapping_add(1).to_string());
            let tip = Tip::new("Seed", "The number Show more starts from. Use the same seed to repeat a set");
            land::property(ui, "building-seed", tip, None, |w| {
                if TextField::new("building-seed", tip, "A whole number", w).off(busy.then_some(WAIT)).show(ui, &mut value) {
                    self.seed = Some((rev, name.to_owned(), value.clone()));
                }
            });
            if place(cx, value.trim().parse().ok()) {
                self.seed = None;
            }
        }

        if let Some(part) = floor {
            let title = floor_name(floor_index);
            form::band(ui, "building-floor-detail", &title, "", &mut self.floor);
            if self.floor || view != BuildingView::Outside {
                floor_detail(cx, hand, part, view, self.floor);
            }
        }

        if std::mem::take(&mut self.seek_checks) {
            ui.set_scroll_here_y(0.0);
        }
        form::band(ui, "building-checks", "Checks", "", &mut self.checks);
        if self.checks {
            for check in &hand.checks {
                let at = if check.ok { Level::Done } else { Level::Warning };
                let width = ui.content_region_avail()[0];
                feedback::message(ui, at, &check.says, width);
                tips::last(ui, &Tip::new(check.name, &check.says));
            }
        }
        if let Some(why) = cx.app.building.problem() {
            parts::lines(ui, Icon::Warning, t::TEXT, why);
        }

        if self.more {
            acts(cx);
            form::band(ui, "building-parts", "Ends and wings", "", &mut self.handles);
            if self.handles && let Some(asked) = handles(ui, hand, busy) {
                run(cx.app, &asked);
            }
            if let Some(roof) = hand.parts.iter().find(|p| p.kind == Kind::Roof) {
                let tip = Tip::new("Roof", "Shows roof pieces that fit here");
                mark(ui, &roof.id, &mut marked, || {
                    land::property(ui, "building-roof", tip, None, |w| {
                        if fits_button(ui, &roof.id, w, busy) {
                            run(cx.app, &Asked::Fits(roof.id.clone()));
                        }
                    });
                });
            }
            form::band(ui, "building-openings", "Openings and stairs", "", &mut self.openings);
            if self.openings {
                add(ui, cx.app);
                if let Some(asked) = openings(ui, hand, busy, &mut marked) {
                    run(cx.app, &asked);
                }
            }
            form::band(ui, "building-made", "How it was made", "", &mut self.history);
            if self.history {
                for did in hand.says() {
                    parts::lines(ui, Icon::Extrude, t::TEXT, &did);
                }
            }
            if Button::new("building-show-offer", "Show buildings", "Choose another building or style").show(ui) {
                cx.show_pane(OFFER);
            }
            self.files(cx, files);
        }
        cx.studio.viewport.tools.building.marked = marked;
    }

    pub(super) fn options(&mut self, ui: &Ui, hand: &InHand, world: &mut WorldState) {
        use crate::ui::kit::{field::Combo, menu::MenuRow};
        let storeys: Vec<_> = hand.parts.iter().filter(|p| p.kind == Kind::Storey).collect();
        if storeys.is_empty() {
            world.building_view = BuildingView::Outside;
            return;
        }
        world.building_floor = world.building_floor.min(storeys.len() - 1);
        let views = BuildingView::ALL;
        let choices = [
            (views[0].label(), "See the building in the World"),
            (views[1].label(), "Show a plan of the chosen floor in Building"),
            (views[2].label(), "Show the chosen floor at an angle in Building"),
        ];
        let on = views.iter().position(|&view| view == world.building_view).unwrap_or_default();
        if let Some(n) = bar::centred(ui, size::field(), || tabs::switch(ui, "building-view", &choices, on)) {
            world.building_view = views[n];
        }

        bar::gap(ui);
        bar::word(ui, "Floor");
        let name = floor_name(world.building_floor);
        let name = name.strip_suffix(" floor").unwrap_or(&name);
        Combo::new("building-floor", Tip::new("Floor", "Choose the floor to inspect"), name, size::COMBO_MIN).bar().list(ui, || {
            for n in 0..storeys.len() {
                if MenuRow::new(&format!("building-floor-{n}"), &floor_name(n)).mark(n == world.building_floor)
                    .does("Inspect this floor").show(ui)
                {
                    world.building_floor = n;
                }
            }
        });
        bar::gap(ui);
    }

    pub(super) fn outline(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(hand) = cx.app.building.hand().cloned() else { return };
        let busy = cx.app.building.is_busy();
        land::inspector(ui, "##building-outline", cx.room, || {
            crate::ui::screens::parts::inset(ui, Pad { top: space::GROUP, ..Pad::default() }, |_| {
                let _bold = words::push_bold(ui);
                branch(ui, "building-outline-root", cx.app.building.name(), &hand.ready.style.name, Icon::Building, 0, &mut self.outline_open);
            });
            if !self.outline_open {
                return;
            }
            let floors: Vec<_> = hand.parts.iter().filter(|p| p.kind == Kind::Storey).collect();
            let fitting = cx.app.building.fitting().map(|f| f.handle.clone());
            if floors.is_empty() {
                Row::new("building-outline-floors", "Floors").tree(1, None).icon(Icon::Layers).note("none").dim(true).show(ui);
            } else {
                branch(ui, "building-outline-floors", "Floors", &floors.len().to_string(), Icon::Layers, 1, &mut self.floor_rows);
            }
            if self.floor_rows {
                for (index, part) in floors.into_iter().enumerate() {
                    let name = floor_name(index);
                    let id = format!("building-inspect-{}", part.id);
                    let row = Row::new(&id, &name).tree(2, None).icon(Icon::Room)
                        .selected(index == cx.app.world.building_floor, cx.focused && fitting.is_none()).does("Inspect this floor in Building");
                    if row.show(ui).clicked {
                        cx.app.world.building_floor = index;
                        self.floor = true;
                        cx.show_pane(super::PANE);
                    }
                }
            }
            let count = hand.handles.iter().filter(|h| h.pulls == Pulls::Joint).count();
            if count > 0 {
                branch(ui, "building-outline-edges", "Open edges", &count.to_string(), Icon::Warning, 1, &mut self.edge_rows);
                if self.edge_rows && let Some(asked) = open_edges(ui, &hand, busy, fitting.as_deref(), cx.focused) {
                    run(cx.app, &asked);
                }
            }
        });
    }

    /// What else fits at the handle that was asked for.
    pub(super) fn fits(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let (Some(fitting), Some(hand)) = (cx.app.building.fitting(), cx.app.building.hand()) else { return };
        let handle = fitting.handle.clone();
        let at = hand.called_by(&handle);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let count = fitting.list.len();
        let all = format!("Fits here {}", words::thousands(count));
        let mut kinds = Vec::new();
        for (fit, _) in &fitting.list {
            let kind = fit_kind(&fit.step);
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        // When all the results are alike, the count alone describes the shelf.
        if kinds.len() < 2 {
            kinds.clear();
        }
        self.filter = self.filter.filter(|kind| kinds.contains(kind));
        let current = kinds.iter().position(|&kind| Some(kind) == self.filter).map_or(0, |n| n + 1);
        let categories: Vec<_> = std::iter::once(all.as_str()).chain(kinds.iter().copied()).collect();
        dock.top(size::PANE_TOOLS, |bar| {
            let search_width = bar.columns(&[Len::REST; 2], space::WORD)[1].width().min(size::SHELF_SEARCH);
            bar::pane_bar(ui, "building-fits-more", bar.width(), search_width, |end, w| match end {
                bar::End::Left => {
                    let tips = ["Show all the changes that fit here", "Only show changes of this kind"];
                    if kinds.is_empty() {
                        bar::said(ui, &all);
                    } else if let Some(n) = bar::centred(ui, size::field(), || {
                        tabs::choice(ui, "Pieces", &categories, &tips, "building-fits-view", current, w)
                    }) {
                        self.filter = n.checked_sub(1).map(|i| kinds[i]);
                    }
                }
                bar::End::Right => {
                    let tip = Tip::new("Search pieces", "Match the change, size or triangle count").note(&at);
                    crate::ui::kit::field::search(ui, "building-fits-find", tip, "Search pieces", &mut self.find, search_width);
                }
            });
        });
        let list: Vec<_> = fitting.list.iter().enumerate().filter_map(|(n, (fit, shown))| {
            if self.filter.is_some_and(|kind| kind != fit_kind(&fit.step)) {
                return None;
            }
            let (says, note) = (fit.step.says(), facts(&fit.held.judged));
            (self.find.trim().is_empty() || crate::ui::kit::find::fits(&format!("{says} {note}"), self.find.trim()).is_some())
                .then(|| (n, says, note, shown.clone()))
        }).collect();
        let room = dock.rest();
        if list.is_empty() {
            let (name, hint, action) = if count == 0 {
                ("No pieces fit", "Choose another handle or opening", ("Show Building", "Opens the handles in the Building inspector"))
            } else {
                ("No matching pieces", "", ("Clear search", "Shows all pieces that fit here"))
            };
            if room.draw(ui, |slot| feedback::empty(ui, "building-fit-empty", Icon::Building, name, hint, Some(action), slot.size())) == Some(true) {
                if count == 0 {
                    self.more = true;
                    self.handles = true;
                    cx.show_pane(super::PANE);
                } else {
                    self.clear_find();
                }
            }
            return;
        }
        let inset = Pad { bottom: space::GROUP, ..Pad::all(space::EDGE) };
        room.scroll(ui, "##building-fits", |column| column.inset(inset, |body| {
            body.put(|width| self.cards(cx, width, &handle, &list));
        }));
    }

    pub(super) fn clear_find(&mut self) {
        self.filter = None;
        self.find.clear();
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, width: f32, handle: &str, list: &[(usize, String, String, Option<Arc<super::Picture>>)]) {
        let ui = cx.ui;
        let off = cx.app.building.is_busy().then_some(WAIT);
        let mut pressed = None;
        layout::flow(ui, width, [space::WORD; 2], &vec![BUILDING; list.len()], |n, slot| {
            let (index, says, note, shown) = &list[n];
            let picture = picture(cx, &format!("fit-{index}"), shown.as_ref());
            let id = format!("building-fit-{index}");
            let tip = Tip::new(says, "Takes it for what is there now").note(note);
            let card = Card { id: &id, tip, note, picture, icon: Icon::Building, selected: false, off };
            if card.building(ui, slot.width()).clicked {
                pressed = Some(*index);
            }
        });
        if let Some(n) = pressed.filter(|_| off.is_none()) {
            let done = cx.app.building_step(handle, Move::Swap(n));
            told(cx.app, done);
        }
    }

    /// The buildings the map has a file of.
    fn files(&mut self, cx: &mut Cx<'_, '_>, files: &[String]) {
        if files.is_empty() {
            return;
        }
        let ui = cx.ui;
        form::band(ui, "building-files", "In this level", &files.len().to_string(), &mut self.files);
        if !self.files {
            return;
        }
        let off = cx.app.building.is_busy().then_some(WAIT);
        let mut pressed = None;
        for name in files {
            let id = format!("building-file-{name}");
            let on = cx.app.building.held().is_some() && cx.app.building.name() == name;
            let row = Row::new(&id, name).icon(Icon::Building).selected(on, cx.focused).does("Takes the building in hand, to change it or stand it again");
            if row.off(off).show(ui).clicked {
                pressed = Some(name);
            }
        }
        if let Some(name) = pressed.filter(|_| off.is_none()) {
            self.name = None;
            let done = cx.app.building_open_file(name);
            told(cx.app, done);
        }
    }
}

pub(super) fn readout(ui: &Ui, id: &str, name: &str, does: &str, value: &str) {
    let tip = Tip::new(name, does).note(value);
    form::Property { id, tip, fixed: true, ..Default::default() }.show(ui, |w, _| {
        Shown::new(id, tip, value, w).show(ui);
    });
}

/// A fitting describes a change to the structure, not a tagged library piece.
fn fit_kind(step: &Step) -> &'static str {
    match step {
        Step::Swap { puts: Puts::Wall, .. } => "Walls",
        Step::Swap { puts: Puts::Opening, .. } => "Openings",
        Step::Swap { puts: Puts::Stairs, .. } => "Stairs",
        Step::Join { cut, .. } if cut.axis == Axis::Z && cut.side == Side::High => "Roofs",
        Step::Join { cut, .. } if cut.axis == Axis::Z => "Floors",
        Step::Join { cut, .. } if cut.wing.is_some() => "Wings",
        Step::Join { .. } => "Ends",
        Step::Attach { .. } => "Joints",
        Step::Mirror { .. } => "Mirrors",
        Step::Repeat { .. } | Step::Drop { .. } => "Size",
    }
}

fn branch(ui: &Ui, id: &str, name: &str, note: &str, icon: Icon, depth: usize, open: &mut bool) {
    let hit = Row::new(id, name).tree(depth, Some(*open)).icon(icon).note(note).does("Folds or opens this group").show(ui);
    if let Some(next) = hit.fold.or_else(|| hit.clicked.then_some(!*open)) {
        *open = next;
    }
}

fn floor_name(index: usize) -> String {
    match index {
        0 => "Ground floor".to_owned(),
        1 => "First floor".to_owned(),
        2 => "Second floor".to_owned(),
        3 => "Third floor".to_owned(),
        n => format!("Floor {n}"),
    }
}

fn building_floor(hand: &InHand, index: usize) -> Option<&Part> {
    hand.parts.iter().filter(|p| p.kind == Kind::Storey).nth(index)
}

fn floor_height(ui: &Ui, part: &Part, draft: &mut land::Draft<f32>, busy: bool, marked: &mut Option<String>) -> Option<Asked> {
    let id = format!("building-{}", part.id);
    let ends = part.ends;
    let now = part.block.high[2] - part.block.low[2];
    let off = busy.then_some(WAIT).or(((ends[1] - ends[0]) * METRES < STILL).then_some("Nothing repeats on the way up"));
    let metres = format!("{:.1} m", now * METRES);
    let tip = Tip::new("Floor height", "The distance from this floor to the next").note(&metres);
    let mut asked = None;
    mark(ui, &part.id, marked, || {
        land::property(ui, &id, tip, None, |w| {
            let field = format!("{id}-high");
            let field = Number::new(&field, tip, w).step(0.05, 1).ends(ends).unit("units").off(off);
            if let Some(high) = draft.show(ui, &now, |high| field.show(ui, high)) {
                asked = Some(Asked::Height(part.id.clone(), high));
            }
        });
    });
    asked
}

fn floor_detail(cx: &Cx<'_, '_>, hand: &InHand, floor: &Part, view: BuildingView, show_facts: bool) {
    let ui = cx.ui;
    let (low, high) = (floor.block.low, floor.block.high);
    if show_facts {
        let length = (high[0] - low[0]) * METRES;
        let width = (high[1] - low[1]) * METRES;
        let height = (high[2] - low[2]) * METRES;
        readout(ui, "building-floor-size", "Size", "The floor's length, width and height", &format!("{length:.1} × {width:.1} × {height:.1} m"));
        let openings = hand.parts.iter().filter(|p| p.kind == Kind::Opening && p.block.low[2] < high[2] && p.block.high[2] > low[2]).count();
        readout(ui, "building-floor-openings", "Openings", "Doorways, arches and windows on this floor", &openings.to_string());
    }
    if view != BuildingView::Outside {
        let room = ui.content_region_avail()[0];
        let heights = [hand.frame.point(low)[2], hand.frame.point(high)[2] - 0.001];
        crate::ui::kit::section_view::show(ui, "##building-section", [room, size::SCREEN_STRIP[0]], &hand.lines, heights, view == BuildingView::Cutaway);
    }
}

/// Open joints are the edges that another piece can close.
fn open_edges(ui: &Ui, hand: &InHand, busy: bool, fitting: Option<&str>, focused: bool) -> Option<Asked> {
    let mut asked = None;
    for handle in hand.handles.iter().filter(|h| h.pulls == Pulls::Joint) {
        let id = format!("building-edge-{}", handle.id);
        let name = hand.called(handle);
        let row = Row::new(&id, &name).tree(2, None).icon(Icon::Edge).selected(fitting == Some(handle.id.as_str()), focused)
            .does("Show pieces that fit this open edge").off(busy.then_some(WAIT));
        let hit = row.show(ui);
        if hit.clicked {
            asked = Some(Asked::Fits(handle.id.clone()));
        }
    }
    asked
}

/// What its file is called.
fn name(cx: &mut Cx<'_, '_>, draft: &mut Option<Draft<(u64, String)>>, files: &[String]) {
    let ui = cx.ui;
    let name = cx.app.building.name().to_owned();
    let id = (cx.app.session.world_rev(), name.clone());
    let existing = draft.take().filter(|draft| draft.of == id);
    let editing = existing.is_some();
    let mut pending = existing.unwrap_or_else(|| Draft::new(id, &name).unfocused());
    let tip = Tip::new("Name", "What the building's file in the map is called")
        .note("Small letters, digits and dashes").key(Bound::Own("F2"));
    land::property(ui, "building-name", tip, None, |w| {
        let field = TextField::new("building-name-field", tip, "A name", w);
        match pending.show_checked(ui, field, |name| {
            if !is_name(name) {
                return Err("Use up to 48 small letters, digits and dashes, starting with a letter or digit".into());
            }
            rename::unique(name, files.iter().map(String::as_str))
        }) {
            Some(Some(name)) => cx.app.building.rename(name),
            Some(None) => {}
            None => {
                let f2 = rename::focused(ui);
                if f2 {
                    pending.focus();
                }
                if editing || f2 || ui.is_item_active() {
                    *draft = Some(pending);
                }
            }
        }
    });
}

/// What is done with the building as a whole.
fn place(cx: &mut Cx<'_, '_>, seed: Option<u64>) -> bool {
    let ui = cx.ui;
    let tool = &cx.app.building;
    let (busy, stands, as_is) = (tool.is_busy(), tool.stands().is_some(), tool.is_as_it_stands());
    let off = if busy {
        Some(WAIT.to_owned())
    } else if as_is {
        Some("The level has it just as it is".into())
    } else if !is_name(tool.name()) {
        Some("Give it a name of small letters, digits and dashes".into())
    } else {
        cx.app.building_place_off()
    };
    let (words, does) = if stands {
        ("Update", "Builds the map again with the building as it is now")
    } else {
        ("Place", "Builds the map again with the building in it, and joins the ground to it")
    };
    let more = format!("Show {COUNT} more");
    let why = busy.then_some(WAIT).or(seed.is_none().then_some("Enter a whole number from zero upwards for Seed"));
    let like = Button::new("building-like", &more, "Makes other buildings that go on from this one").off(why);
    let place = Button::new("building-place", words, does).tone(Tone::Primary).off(off.as_deref());
    let width = like.natural(ui) + space::word() + place.natural(ui);
    let pad = Pad { top: space::GROUP, ..Pad::sides(space::EDGE + space::FIELD, 0.0) };
    let (others, stand) = layout::column(ui, |column| column.inset(pad, |body| {
        body.band(size::button(), |line| {
            line.stick(Stick::Right, [width, line.height()]).draw(ui, |_| {
                bar::action_group_spaced(ui, space::word(), |buttons| (buttons.show(like), buttons.show(place)))
            })
        })
    })).flatten().unwrap_or_default();
    if others && let Some(seed) = seed {
        let ask = Ask { seed, count: COUNT, like: Some(Like::Hand), ..Ask::default() };
        let done = cx.app.building_offer(None, ask);
        if told(cx.app, done).is_some() {
            cx.show_pane(OFFER);
            return true;
        }
    }
    if stand {
        let done = cx.app.building_stand();
        if let Some(why) = told(cx.app, done).and_then(|placed| placed.apart) {
            cx.app.info(format!("The ground does not meet the building: {why}"));
        }
    }
    false
}

fn acts(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let tool = &cx.app.building;
    let busy = tool.is_busy().then_some(WAIT);
    let save_off = busy.or((!is_name(tool.name())).then_some("Give it a name of small letters, digits and dashes"));
    let stands = tool.stands().is_some();
    pair(ui, |w, buttons| {
        if stands {
            if buttons.show(Button::new("building-another", "Place another", "Leaves this one in place and gives you another to put down").width(w).off(busy)) {
                cx.app.building.stand_another();
            }
        }
        let does = if cfg!(feature = "native") {
            "Writes the building's file into the map's package"
        } else {
            "Keeps the building's file in this browser, with the map's own"
        };
        if buttons.show(Button::new("building-save", "Save", does).width(w).off(save_off)) {
            let done = cx.app.building_save(None, false);
            if let Some(at) = told(cx.app, done) {
                cx.app.info(format!("Saved {}", at.display()));
            }
        }
    });
    #[cfg(not(feature = "native"))]
    pair(ui, |w, buttons| {
        let does = "Gives you the building's file. h2studio lists it once it is in a map's sources folder";
        if buttons.show(Button::new("building-download", "Download", does).width(w).off(save_off)) {
            let done = cx.app.building_download();
            told(cx.app, done);
        }
        let off = busy.or((!stands).then_some("It is not in the level yet")).or_else(|| cx.app.replace_structure_off());
        let does = "Builds the map again without the building. It stays in hand, and Undo puts it back";
        if buttons.show(Button::new("building-out", "Take it out", does).width(w).off(off)) {
            let done = cx.app.building_take_out();
            told(cx.app, done);
        }
    });
}

/// Asks what else fits at a handle or for a part, `w` wide.
fn fits_button(ui: &Ui, id: &str, w: f32, busy: bool) -> bool {
    let id = format!("building-{id}-fits");
    let fits = Button::new(&id, "What fits", "Shows what else of the style fits here");
    fits.width(w.max(1.0)).beside_field().off(busy.then_some(WAIT)).show(ui)
}

/// Draws the row of the part `id`, which is marked on the picture while the
/// pointer is on it.
fn mark(ui: &Ui, id: &str, marked: &mut Option<String>, draw: impl FnOnce()) {
    ui.group(draw);
    if ui.is_window_hovered() && ui.is_mouse_hovering_rect(ui.item_rect_min(), ui.item_rect_max()) {
        *marked = Some(id.to_owned());
    }
}

/// The two that add one: the next press on a wall of the building says where.
fn add(ui: &Ui, app: &mut App) {
    let tool = &mut app.building;
    let off = if tool.is_busy() {
        Some(WAIT)
    } else if tool.is_carried() || tool.ghost().is_none() {
        Some("Put the building down first")
    } else {
        None
    };
    pair(ui, |w, buttons| {
        for (puts, id, words, does) in [
            (Puts::Opening, "building-add-opening", "Add an opening", "Then press a wall: shows the doorways and windows that go in there"),
            (Puts::Stairs, "building-add-stairs", "Add stairs", "Then press a wall: shows the stairs and ramps that lead up there"),
        ] {
            let on = tool.adding() == Some(puts);
            let (words, tone) = if on { ("Cancel", Tone::Primary) } else { (words, Tone::Plain) };
            if buttons.show(Button::new(id, words, does).tone(tone).width(w).off(off)) {
                tool.add_next((!on).then_some(puts));
            }
        }
    });
}

/// A row for each opening and flight: take it away, and what else fits.
fn openings(ui: &Ui, hand: &InHand, busy: bool, marked: &mut Option<String>) -> Option<Asked> {
    let mut asked = None;
    for part in hand.parts.iter().filter(|p| matches!(p.kind, Kind::Opening | Kind::Stairs)) {
        let (name, id) = (hand.called_part(part), format!("building-{}", part.id));
        let size: [f32; 3] = std::array::from_fn(|k| (part.block.high[k] - part.block.low[k]) * METRES);
        let wide = part.wall.map_or(size[0].max(size[1]), |wall| size[1 - wall.axis.index()]);
        let does = format!("{wide:.1} m wide and {:.1} m high", size[2]);
        mark(ui, &part.id, marked, || {
            land::property(ui, &id, Tip::new(&name, &does), None, |w| {
                let close = format!("{id}-close");
                let does = "The wall beside it goes on there, as one step of Undo";
                let tool = Tool::new(&close, Icon::Remove, "Take it away", does).side(size::FIELD).off(busy.then_some(WAIT));
                let cells = [Len::Is(size::FIELD), Len::REST];
                let count = if part.kind == Kind::Opening { 2 } else { 1 };
                layout::across(ui, [w, size::FIELD], &cells[..count], space::ICON, |n, slot| {
                    if n == 0 {
                        if tool.show(ui) { asked = Some(Asked::Close(part.id.clone())); }
                    } else if fits_button(ui, &part.id, slot.width(), busy) {
                        asked = Some(Asked::Fits(part.id.clone()));
                    }
                });
            });
        });
    }
    asked
}

/// A row for each handle: less, more, and what else fits.
fn handles(ui: &Ui, hand: &InHand, busy: bool) -> Option<Asked> {
    let mut asked = None;
    for handle in hand.handles.iter().filter(|handle| handle.pulls != Pulls::Joint) {
        let (name, id) = (hand.called(handle), format!("building-{}", handle.id));
        let does = match handle.pulls {
            Pulls::Joint | Pulls::Nothing => "Nothing repeats here, but something else may fit",
            Pulls::Bay | Pulls::Storey | Pulls::Stretch => "Drag its arrow on the picture, or press here",
        };
        land::property(ui, &id, Tip::new(&name, does), None, |w| {
            let steps = [
                ("less", Icon::Remove, -1, handle.drops, "Nothing here can be left out"),
                ("more", Icon::Add, 1, handle.adds, "Nothing more fits here"),
            ];
            let cells = [Len::Is(size::FIELD), Len::Is(size::FIELD), Len::REST];
            let cells = if matches!(handle.pulls, Pulls::Joint | Pulls::Nothing) { &cells[2..] } else { &cells[..] };
            layout::across(ui, [w, size::FIELD], cells, space::ICON, |n, slot| {
                if n + 1 == cells.len() {
                    if fits_button(ui, &handle.id, slot.width(), busy) {
                        asked = Some(Asked::Fits(handle.id.clone()));
                    }
                } else {
                    let (way, icon, times, can, why) = steps[n];
                    let (part, words) = (format!("{id}-{way}"), pulled(handle, times));
                    let off = busy.then_some(WAIT).or((!can).then_some(why));
                    let tool = Tool::new(&part, icon, &words, "Changes the building here, as one step of Undo").side(size::FIELD).off(off);
                    if tool.show(ui) {
                        asked = Some(Asked::Pull(handle.id.clone(), times));
                    }
                }
            });
        });
    }
    asked
}
