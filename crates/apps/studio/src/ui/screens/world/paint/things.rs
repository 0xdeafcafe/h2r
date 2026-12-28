//! The other side of Paint: the things of the palettes on the brush, and how
//! they lie (docs/apps/studio/ground.md, "In the editor"). The palettes are
//! read from every map of the disc.

use std::collections::HashSet;

use dear_imgui_rs::Ui;
use level_palettes::{Catalogue, Entry, Filter, Palette, Route, Within};
use map::FourCC;

use super::super::{entries, land};
use super::{span, texture};
use crate::app::App;
use crate::app::terrain::coat::{THINGS, material_words, usual_room};
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{self, Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::{bar, form};
use crate::ui::shell::Cx;
use crate::viewport::scatter::{MAX_JITTER, Yaw};

/// The things listed until the rest are asked for.
const FEW: usize = 60;
/// The least and most a height limit is, in world units.
const DEEP: f32 = 4_096.0;

/// A thing of the palettes, as the list shows it.
struct Thing {
    id: String,
    name: String,
    /// The level it is from.
    from: String,
    does: String,
    /// Its palette's.
    icon: Icon,
    /// Why the brush cannot lay it, if it cannot.
    off: Option<&'static str>,
}

/// What a list of things was made from.
#[derive(Clone, PartialEq)]
struct Key {
    /// Why this level takes no rocks.
    rocks: Option<&'static str>,
    /// Why it takes nothing of another map.
    brings: Option<&'static str>,
    palette: Option<usize>,
    find: String,
    level: (u64, usize),
    entries: usize,
}

/// The things of Paint's pane.
pub(super) struct Things {
    /// Which parts are open: the picked, the palettes, how they lie.
    open: [bool; 3],
    /// The palette listed; every one when `None`.
    palette: Option<usize>,
    find: String,
    all: bool,
    /// The things as words, not as pictures.
    words: bool,
    listed: Option<(Key, Vec<Thing>)>,
    /// Why the disc was not read, until it is tried again.
    unread: Option<String>,
}

impl Default for Things {
    fn default() -> Self {
        Self { open: [true, true, false], palette: Some(0), find: String::new(), all: false, words: true, listed: None, unread: None }
    }
}

/// The bar over the picture: the brush or the eraser, and its size.
pub(super) fn options(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let on = cx.app.place_tools.scatter.brush.erase;
    for (n, (erase, icon, name, does)) in [
        (false, Icon::Paint, "Brush", "Lays what is picked along a drag. Return lays it under the pointer"),
        (true, Icon::Eraser, "Eraser", "Takes the plants you laid off again. Other things are picked and deleted"),
    ]
    .into_iter()
    .enumerate()
    {
        if n > 0 {
            bar::next(ui);
        }
        if Tool::new(if erase { "paint-things-eraser" } else { "paint-things-brush" }, icon, name, does)
            .switch(on == erase)
            .show(ui)
        {
            cx.app.paint_eraser(erase);
        }
    }
    bar::gap(ui);
    bar::word(ui, "Size");
    let tip = Tip::new("Size", "How far the brush reaches from its middle");
    let reach = Number::new("paint-size", tip, size::PAINT_BRUSH[0]).ends([0.25, 25.0]).step(0.05, 1).unit("units");
    bar::centred(ui, size::FIELD, || reach.show(ui, &mut cx.app.place_tools.scatter.brush.radius));
}

/// What the next drag would do.
pub(super) fn hint(app: &App) -> String {
    let brush = &app.place_tools.scatter.brush;
    match (app.terrain.picked.ids.len(), brush.problem()) {
        _ if brush.erase => "Drag takes the plants you laid off again. Escape leaves them.".into(),
        (0, _) => "Pick what to paint with in the pane.".into(),
        (_, Some(why)) => why.to_owned(),
        (1, _) => "Drag or Return lays it. Escape gives up a stroke.".into(),
        (n, _) => format!("Drag or Return lays {n} things, mixed. Escape gives up a stroke."),
    }
}

/// Why the brush cannot lay a thing whose way into the level is `route`.
/// One of another level comes in as it is picked. `rocks` is why a rock of
/// another level's ground cannot, and `brings` why nothing else of one can.
fn cannot(route: &Route<'_>, rocks: Option<&'static str>, brings: Option<&'static str>) -> Option<&'static str> {
    match route {
        Route::Here { .. } => None,
        Route::Bring { .. } => brings,
        Route::Structure(_) => rocks,
        Route::No(why) => Some(why),
    }
}

fn thing(catalogue: &Catalogue, entry: &Entry, held: &HashSet<(FourCC, &str)>, rocks: Option<&'static str>, brings: Option<&'static str>) -> Thing {
    let holds = |group: &str, path: &str| tags::defs::parse_fourcc(group).is_some_and(|g| held.contains(&(g, path)));
    Thing {
        id: entry.id(),
        name: entry.own_name().to_owned(),
        from: catalogue.from(entry),
        does: entries::does(entry),
        icon: entries::icon_of(entry),
        off: cannot(&entry.route(holds), rocks, brings),
    }
}

impl Things {
    pub(super) fn plants(&mut self) {
        self.palette = Palette::ALL.iter().position(|p| *p == Palette::Plants);
        self.find.clear();
        self.all = false;
        self.open[1] = true;
        self.open[2] = false;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut asked: Option<(String, bool)> = None;
        let picked = cx.app.terrain.picked.ids.clone();
        form::band(ui, "paint-picked", "On the brush", &picked.len().to_string(), &mut self.open[0]);
        if self.open[0] {
            for id in &picked {
                let name = cx.app.palettes.known().and_then(|c| c.get(id)).map_or_else(|| material_words(id), |e| e.name.clone());
                let row = Row::new(&format!("on-{id}"), &name).icon(Icon::Done).list().does(id).trail(Icon::Close, "Take off the brush", "The brush lays it no more").show(ui);
                if row.trail {
                    asked = Some((id.clone(), false));
                }
            }
        }
        rocks(ui, cx.app);
        #[cfg(not(feature = "native"))]
        plants_wait(ui, cx.app);
        form::band(ui, "paint-how", "How they lie", "", &mut self.open[2]);
        if self.open[2] {
            lie(ui, cx.app);
        }
        form::band(ui, "paint-palettes", "Palettes", "", &mut self.open[1]);
        if self.open[1] {
            asked = self.palettes(cx, &picked).or(asked);
        }
        if let Some((id, on)) = asked
            && let Err(why) = cx.app.paint_pick(&id, on)
        {
            cx.app.info(why);
        }
    }

    /// The palettes, with the things on the brush marked. What was pressed,
    /// and whether it goes on the brush.
    fn palettes(&mut self, cx: &mut Cx<'_, '_>, picked: &[String]) -> Option<(String, bool)> {
        let ui = cx.ui;
        if cx.app.palettes.known().is_none() && !self.read(cx) {
            return None;
        }
        let titles: Vec<&str> = std::iter::once("Every palette").chain(Palette::ALL.into_iter().map(Palette::title)).collect();
        let on = self.palette.map_or(0, |n| n + 1);
        let tip = Tip::new("Palette", "Which things are listed");
        land::property(ui, "paint-palette", tip, None, |w| {
            if let Some(n) = Combo::new("paint-palette", tip, titles[on], w).choose(ui, &titles, on) {
                (self.palette, self.all) = (n.checked_sub(1), false);
            }
        });
        let views = [
            ("paint-tiles", Icon::Tiles, "Pictures", "Shows each thing by its picture"),
            ("paint-list", Icon::List, "List", "Shows the things by name, one under another"),
        ];
        let cells = [Len::REST, Len::Is(size::TOOL), Len::Is(size::TOOL)];
        layout::across(ui, [ui.content_region_avail()[0], size::SEARCH], &cells, space::ICON, |n, slot| {
            if n == 0 {
                let tip = Tip::new("Find a thing", "By its name, what it is made of, or its tag");
                field::search(ui, "paint-find", tip, "Find a thing", &mut self.find, slot.width());
            } else {
                let (id, icon, name, does) = views[n - 1];
                if Tool::new(id, icon, name, does).switch(self.words == (n == 2)).show(ui) {
                    self.words = n == 2;
                }
            }
        });
        self.list(cx.app);
        let Some((_, things)) = &self.listed else { return None };
        if things.is_empty() {
            land::say(ui, Level::Info, "No thing by that name in this palette");
        }
        let full = format!("The brush lays up to {THINGS} things at once");
        let shown = if self.all { things.len() } else { things.len().min(FEW) };
        let mut asked = None;
        let mut pick = |thing: &Thing, tile: Option<layout::Area>| {
            let on = picked.contains(&thing.id);
            let off = thing.off.or((picked.len() >= THINGS && !on).then_some(full.as_str()));
            let clicked = if let Some(tile) = tile {
                // Only what is on screen is drawn off the disc.
                let picture = if ui.is_rect_visible(tile.size()) { cx.app.object_picture(&thing.id) } else { None };
                let picture = texture(cx, &thing.id, picture);
                let tip = Tip::new(&thing.name, &thing.does);
                Card { id: &thing.id, tip, note: &thing.from, picture, icon: thing.icon, selected: on, off }.small(ui, tile.width(), "").clicked
            } else {
                let icon = if on { Icon::Done } else { thing.icon };
                Row::new(&thing.id, &thing.name).icon(icon).note(&thing.from).list().selected(on, cx.focused).does(&thing.does).off(off).show(ui).clicked
            };
            if clicked && off.is_none() {
                asked = Some((thing.id.clone(), !on));
            }
        };
        if self.words {
            for thing in &things[..shown] {
                pick(thing, None);
            }
        } else {
            layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |body| {
                body.put(|width| layout::tiles(ui, width, SMALL, space::ICON, shown, |n, tile| pick(&things[n], Some(tile))));
            }));
        }
        if shown < things.len() {
            let words = format!("Show all {}", things.len());
            if Row::new("paint-all", &words).list().dim(true).does("Shows the rest of them here").show(ui).clicked {
                self.all = true;
            }
        }
        asked
    }

    /// The disc is being read for the palettes, or could not be. Whether
    /// there is something to list.
    fn read(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        let ui = cx.ui;
        if self.unread.is_none() {
            match cx.app.palettes_stand() {
                Ok((Some(_), _)) => return true,
                Ok((None, reading)) => {
                    let reading = reading.unwrap_or_default();
                    land::say(ui, Level::Info, "Reading what the disc has to paint with");
                    land::progress(ui, (reading.of > 0).then(|| reading.done as f32 / reading.of as f32));
                    crate::perf::keep_drawing("palettes");
                    return false;
                }
                Err(why) => self.unread = Some(why),
            }
        }
        if let Some(why) = &self.unread {
            land::say(ui, Level::Error, why);
        }
        land::acts(ui, |_| {
            if Button::new("paint-read", "Try again", "Reads the disc again").show(ui) {
                self.unread = None;
            }
        });
        false
    }

    /// Lists the things again when what they were listed for changed. Those
    /// the brush can lay come first.
    fn list(&mut self, app: &mut App) {
        app.sync_tags();
        let (rocks, brings) = (app.rocks_refusal(), app.brings_nothing());
        let Some(catalogue) = app.palettes.known() else { return };
        let level = (app.session.world_rev(), app.tags.tags().len());
        let key = Key { rocks, brings, palette: self.palette, find: self.find.trim().to_owned(), level, entries: catalogue.entries.len() };
        if self.listed.as_ref().is_some_and(|(was, _)| *was == key) {
            return;
        }
        let within = self.palette.map_or(Within::Palettes, |n| Within::One(Palette::ALL[n]));
        let filter = Filter { within, text: key.find.clone(), ..Filter::default() };
        let held: HashSet<(FourCC, &str)> = app.tags.tags().iter().map(|t| (t.group, t.name.as_str())).collect();
        let mut things: Vec<Thing> = catalogue.entries.iter().filter(|e| filter.takes(e)).map(|e| thing(catalogue, e, &held, rocks, brings)).collect();
        things.sort_by_key(|t| t.off.is_some());
        self.listed = Some((key, things));
    }
}

/// The rocks laid that are not in the ground yet, and what puts them there.
fn rocks(ui: &Ui, app: &mut App) {
    let waiting = app.place_tools.rocks.waiting();
    if app.place_tools.rocks.building() {
        land::say(ui, Level::Info, "Building the rocks into the ground. The level opens again when they are in");
        land::progress(ui, None);
        crate::perf::keep_drawing("rocks");
        return;
    }
    if waiting == 0 {
        return;
    }
    let words = match waiting {
        1 => "A rock is laid and not in the ground yet".to_owned(),
        n => format!("{n} rocks are laid and not in the ground yet"),
    };
    land::say(ui, Level::Info, &words);
    land::action_row(ui, |room, row| {
        let half = land::half(room);
        let build = Button::new("paint-rocks-build", "Build them in", "Saves the level, builds the rocks into its ground and opens it again as you see it");
        if row.show(build.width(half).beside_field())
            && let Err(why) = app.rocks_build()
        {
            app.info(why);
        }
        let back = Button::new("paint-rocks-back", "Take back", "Takes up every rock that is not in the ground yet");
        if row.show(back.width(half).beside_field()) {
            app.place_tools.rocks.clear();
        }
    });
}

/// The saved plants of a map made here that no build has put in it yet.
#[cfg(not(feature = "native"))]
fn plants_wait(ui: &Ui, app: &mut App) {
    if !app.plants_wait() || app.new_map_running().is_some() {
        return;
    }
    land::say(ui, Level::Info, "The plants you saved are not in the built map yet");
    land::acts(ui, |_| {
        let build = Button::new("paint-plants-build", "Build them in", "Saves the level and builds it again with its plants, so the game has them");
        if build.show(ui)
            && let Err(why) = app.plants_build()
        {
            app.info(why);
        }
    });
}

/// How the things of a stroke lie: how thick, how far apart, where.
fn lie(ui: &Ui, app: &mut App) {
    let plants = app.paints_plants();
    let scatter = &mut app.place_tools.scatter;
    let usual = crate::app::place_tools::ScatterTool::default();
    let (density, spacing) = usual_room(plants);
    let most = if plants { 1_000.0 } else { 100.0 };
    let tip = Tip::new("How many", "Things in every 10 by 10 units of ground");
    land::number(ui, "paint-density", tip, density, &mut scatter.density, |n| n.ends([0.0, most]).step(0.1, 1));
    let tip = Tip::new("Apart", "The least distance between two of them");
    land::number(ui, "paint-spacing", tip, spacing, &mut scatter.spec.spacing, |n| n.ends([0.0, 25.0]).step(0.05, 2).unit("units"));
    let tip = Tip::new("Keep clear", "How far they stay from everything already placed");
    land::number(ui, "paint-avoid", tip, usual.spec.avoid, &mut scatter.spec.avoid, |n| n.ends([0.0, 25.0]).step(0.05, 1).unit("units"));
    let mut jitter = scatter.spec.scale_jitter * 100.0;
    let tip = Tip::new("Size differs", "How much larger or smaller each one may be, where the game lets it");
    if land::number(ui, "paint-jitter", tip, 0.0, &mut jitter, |n| n.ends([0.0, MAX_JITTER * 100.0]).step(0.5, 0).unit("%")) {
        scatter.spec.scale_jitter = jitter / 100.0;
    }
    let mut turns = scatter.spec.yaw == Yaw::Random;
    let does = "Each one faces its own way";
    land::property(ui, "paint-turn", Tip::new("Turn", does), None, |_| {
        if button::check(ui, "paint-turn", &Tip::new("Any way", does), &mut turns, false, None) {
            scatter.spec.yaw = if turns { Yaw::Random } else { Yaw::Fixed(0.0) };
        }
    });
    let does = "Each one stands at a right angle to the ground, not upright";
    land::property(ui, "paint-lean", Tip::new("Lean", does), None, |_| {
        button::check(ui, "paint-lean", &Tip::new("With the ground", does), &mut scatter.spec.align, false, None);
    });
    let sides = |limits: Option<[f32; 2]>, [lo, hi]: [f32; 2]| limits.map_or([None; 2], |[a, b]| [(a > lo).then_some(a), (b < hi).then_some(b)]);
    let whole = |[a, b]: [Option<f32>; 2], [lo, hi]: [f32; 2]| {
        let (a, b) = (a.unwrap_or(lo), b.unwrap_or(hi));
        ((a, b) != (lo, hi)).then_some([a.min(b), a.max(b)])
    };
    let brush = &mut scatter.brush;
    let mut slope = sides(brush.slope, [0.0, 90.0]);
    if span(ui, "paint-on-slope", Tip::new("Slope", "How steep the ground is where they lie"), [0.0, 30.0], Some([0.0, 90.0]), "\u{b0}", &mut slope) {
        brush.slope = whole(slope, [0.0, 90.0]);
    }
    let mut height = sides(brush.height, [-DEEP, DEEP]);
    if span(ui, "paint-at-height", Tip::new("Height", "How high the ground is where they lie"), [0.0, 8.0], None, "", &mut height) {
        brush.height = whole(height, [-DEEP, DEEP]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plant_brush_keeps_the_layer_and_hiding_is_one_edit() {
        use crate::app::shell_tests::{Temp, level_app};
        use crate::app::terrain::sheet::Recipe;
        use crate::app::world_tool::WorldTool;
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button as Mouse, Step};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = Temp::new("paint-layer-plant");
        let mut app = level_app(&t.0);
        app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: vec![], pools: vec![] }).unwrap();
        for _ in 0..200 { app.desk_mut().terrain_tick(); }
        app.coat_add("starter/grass").unwrap();
        app.coat_add("starter/rock").unwrap();
        app.open_world().unwrap();
        app.take_world_tool(WorldTool::Paint).unwrap();
        app.paint_hold(Some(false)).unwrap();
        let mut h = Headless::new([1440., 1000.], 1.).unwrap();
        h.frames(&mut app, 4).unwrap();
        let base = h.scene.find("##paint-layer-0-eye").unwrap().0;
        let eye = h.scene.find("##paint-layer-1-eye").unwrap().0;
        assert_eq!(base[0], eye[0]);
        assert_eq!(base[1] - eye[1], crate::ui::kit::tile::LAYER);
        h.step(&mut app, &Step::Click("##paint-layer-1-eye".into(), Mouse::Left)).unwrap();
        assert!(!app.coat().unwrap().materials[1].shown);
        app.desk_mut().terrain_undo_redo(true);
        assert!(app.coat().unwrap().materials[1].shown);
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Click("###paint-layer-0".into(), Mouse::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Click("##paint-repeat-press".into(), Mouse::Left)).unwrap();
        h.step(&mut app, &Step::Type("4".into())).unwrap();
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.coat().unwrap().materials[0].times, Some(4));
        h.step(&mut app, &Step::Click("##paint-material-clear".into(), Mouse::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.coat().unwrap().materials[0].name, "dev");
        app.desk_mut().terrain_undo_redo(true);
        app.desk_mut().terrain_undo_redo(true);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.coat().unwrap().materials[0], ground_edit::Material::new("starter/grass"));
        h.step(&mut app, &Step::Click("###paint-plant-brush".into(), Mouse::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(app.paints_things());
        assert_eq!(app.terrain.layer, 0);
        assert!(h.scene.find("###paint-picked").is_ok());
    }

    #[test]
    fn a_thing_of_another_level_can_be_picked() {
        assert_eq!(cannot(&Route::Here { group: "scen", path: "a" }, Some("no rocks"), Some("no brings")), None);
        assert_eq!(cannot(&Route::Bring { group: "scen", path: "a" }, Some("no rocks"), None), None);
        assert_eq!(cannot(&Route::Bring { group: "scen", path: "a" }, None, Some("no brings")), Some("no brings"));
        assert_eq!(cannot(&Route::No("why not"), None, None), Some("why not"));
    }
}
