//! Paint: what the ground is made of, in layers, and a brush that fills the
//! level with things from the palettes (docs/apps/studio/ground.md, "In the
//! editor"). What a layer or a thing does is `app::terrain::coat`'s.

use std::collections::HashSet;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use ground_edit::{By, Look, Paint as Coat, Rule, When};
use level_palettes::{Catalogue, Entry, Filter, Palette, Route, Within};
use map::FourCC;

use super::hand::Hand;
use super::land::{self, Draft};
use super::pieces;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::terrain::coat::{LAYERS, THINGS, material_words, rule_of, usual_room};
use crate::app::terrain::{CoatTool, Under};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{self, Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tile::Layer;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::kit::{bar, form, tabs};
use crate::ui::shell::{Cx, Pane, Place, Status};
use crate::viewport::scatter::{MAX_JITTER, Yaw};

const PANE: &str = "paint";
const SIDES: [(&str, &str); 2] = [("Ground", "What the ground is made of, in layers"), ("Things", "Rocks, plants, animals and the rest of the palettes")];
/// The things listed until the rest are asked for.
const FEW: usize = 60;
/// Tiles beside each other in the pane, and the room between them.
const ACROSS: usize = 3;
const GAP: f32 = space::ICON;
/// What the pictures' textures are kept under.
const PICTURES: &str = "paint:";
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
    palette: Option<usize>,
    find: String,
    level: (u64, usize),
    entries: usize,
}

pub(super) struct Paint {
    /// Which of the pane's parts are open: the layers, the picked one, what
    /// lays it; and for things the picked, the palettes, how they lie.
    open: [bool; 6],
    rule: Draft<Option<Rule>>,
    /// The palette listed; every one when `None`.
    palette: Option<usize>,
    find: String,
    all: bool,
    /// The things as words, not as pictures.
    words: bool,
    /// The store the pictures on the GPU are of (`ThingPictures::turn`).
    turn: u32,
    listed: Option<(Key, Vec<Thing>)>,
    /// Why the disc was not read, until it is tried again.
    unread: Option<String>,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            open: [true; 6],
            rule: Draft::default(),
            palette: Some(0),
            find: String::new(),
            all: false,
            words: false,
            turn: 0,
            listed: None,
            unread: None,
        }
    }
}

const fn look(look: Look) -> &'static str {
    match look {
        Look::GrassAndRock => "Grass and rock",
        Look::Island => "Delta Halo",
        Look::Sand => "Beach",
        Look::Desert => "Desert",
        Look::Snow => "Snow",
        Look::ForerunnerFloor => "Forerunner floor",
    }
}

const fn coat_tool(tool: CoatTool) -> (Icon, &'static str, &'static str) {
    match tool {
        CoatTool::Brush => (Icon::Paint, "Brush", "Paints the picked layer along a drag"),
        CoatTool::Eraser => (Icon::Eraser, "Eraser", "Takes paint off, back to what lies there on its own"),
        CoatTool::Fill => (Icon::Fill, "Fill", "Lays the picked layer over the whole ground"),
        CoatTool::Pick => (Icon::Eyedrop, "Pick", "Picks the layer under the pointer"),
    }
}

/// What a test of a rule says: `slopes over 38°`.
fn test_words(when: &When) -> String {
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    let between = |what: &str, over: &str, under: &str, unit: &str| match (when.from.map(tenth), when.to.map(tenth)) {
        (Some(a), Some(b)) => format!("{what} {a}{unit} to {b}{unit}"),
        (Some(a), None) => format!("{over} {a}{unit}"),
        (None, Some(b)) => format!("{under} {b}{unit}"),
        (None, None) => "everywhere".into(),
    };
    match when.by {
        By::Slope => between("slopes", "slopes over", "slopes under", "\u{b0}"),
        By::Height => between("from", "above", "below", " units"),
        By::Water => "near water".into(),
        By::Curve { .. } if when.from.is_some() => "on ridges".into(),
        By::Curve { .. } => "in hollows".into(),
        By::Noise { .. } => "in patches".into(),
        By::Facing { .. } => "facing one way".into(),
    }
}

/// What lays the layer at `at`, under its name.
fn lays(coat: &Coat, at: usize) -> String {
    match rule_of(coat, at).filter(|r| r.on) {
        None if at == 0 => "Everywhere else".into(),
        None => "Painted by hand".into(),
        Some(rule) => {
            let words = rule.when.iter().map(test_words).collect::<Vec<_>>().join(", ");
            let mut letters = words.chars();
            letters.next().map_or_else(|| "Everywhere".into(), |c| c.to_uppercase().chain(letters).collect())
        }
    }
}

/// The limits `rule` has on `by`, and how soft they are.
fn limits(rule: &Option<Rule>, by: By) -> Option<([Option<f32>; 2], f32)> {
    rule.as_ref()?.when.iter().find(|w| w.by == by).map(|w| ([w.from, w.to], w.soft))
}

/// Sets them. A rule left with no test is no rule: it would lie everywhere.
fn limit(rule: &mut Option<Rule>, by: By, [from, to]: [Option<f32>; 2], soft: f32) {
    let have = rule.get_or_insert_with(|| Rule::new(0, Vec::new()));
    // Two limits the wrong way round would never pass.
    let (from, to) = match (from, to) {
        (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
        both => both,
    };
    let at = have.when.iter().position(|w| w.by == by);
    match (at, from.is_some() || to.is_some()) {
        (Some(at), true) => have.when[at] = When { by, from, to, soft },
        (None, true) => have.when.push(When { by, from, to, soft }),
        (Some(at), false) => {
            have.when.remove(at);
        }
        (None, false) => {}
    }
    if have.when.is_empty() {
        *rule = None;
    }
}

/// Two limits beside each other, either of which may be left out.
fn span(ui: &Ui, id: &str, tip: Tip<'_>, start: [f32; 2], ends: Option<[f32; 2]>, unit: &'static str, value: &mut [Option<f32>; 2]) -> bool {
    let was = value.iter().any(Option::is_some).then_some("any");
    let mut changed = false;
    let put_back = land::property(ui, id, tip, was, |w| {
        let half = ((w - space::ICON) * 0.5).floor();
        for (n, side) in ["from", "to"].into_iter().enumerate() {
            if n > 0 {
                ui.same_line_with_spacing(0.0, space::ICON);
            }
            let tip = Tip::new(if n == 0 { "From" } else { "To" }, tip.does);
            changed |= land::maybe(ui, &format!("{id}-{side}"), tip, half, "Any", start[n], &mut value[n], |field| match ends {
                Some(ends) => field.ends(ends).step(0.2, 0).unit(unit),
                None => field.step(0.05, 1).unit(unit),
            });
        }
    });
    if put_back {
        *value = [None; 2];
    }
    changed || put_back
}

/// The rule of the picked layer. Whether it changed.
fn own(ui: &Ui, rule: &mut Option<Rule>) -> bool {
    let mut changed = false;
    let parts = [
        (By::Slope, "Slope", "How steep the ground is where the layer lies", [0.0, 22.0], Some([0.0, 90.0]), "\u{b0}", 4.0, [0.0, 45.0]),
        (By::Height, "Height", "How high the ground is where the layer lies", [0.0, 8.0], None, "", 0.6, [0.0, 16.0]),
    ];
    for (by, name, does, start, ends, unit, soft, softest) in parts {
        let (mut value, mut edge) = limits(rule, by).unwrap_or(([None; 2], soft));
        let id = format!("paint-{}", name.to_lowercase());
        let mut touched = span(ui, &id, Tip::new(name, does), start, ends, unit, &mut value);
        if value.iter().any(Option::is_some) {
            let tip = Tip::new("Edge", "How far the layer takes to fade out there");
            let unit = if unit.is_empty() { "units" } else { unit };
            touched |= land::number(ui, &format!("{id}-edge"), tip, soft, &mut edge, |n| n.ends(softest).unit(unit));
        }
        if touched {
            limit(rule, by, value, edge);
            changed = true;
        }
    }
    let Some(have) = rule else {
        land::say(ui, Level::Info, "Only where you paint it. Set a limit to lay it by itself");
        return changed;
    };
    for other in have.when.iter().filter(|w| !matches!(w.by, By::Slope | By::Height)) {
        land::say(ui, Level::Info, &format!("And only {}", test_words(other)));
    }
    let mut ragged = have.ragged * 100.0;
    if land::number(ui, "paint-ragged", Tip::new("Broken up", "How uneven its edges are"), 0.0, &mut ragged, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%")) {
        have.ragged = ragged / 100.0;
        changed = true;
    }
    let mut strength = have.strength * 100.0;
    if land::number(ui, "paint-strength", Tip::new("Covers", "How much of what is under it shows no more"), 100.0, &mut strength, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%")) {
        have.strength = strength / 100.0;
        changed = true;
    }
    changed
}

/// Why the brush cannot lay a thing whose way into the level is `route`.
/// One of another level comes in as it is picked. `rocks` is why a rock of
/// another level's ground cannot.
fn cannot(route: &Route<'_>, rocks: Option<&'static str>) -> Option<&'static str> {
    match route {
        Route::Here { .. } | Route::Bring { .. } => None,
        Route::Structure(_) => rocks,
        Route::No(why) => Some(why),
    }
}

fn thing(catalogue: &Catalogue, entry: &Entry, held: &HashSet<(FourCC, &str)>, rocks: Option<&'static str>) -> Thing {
    let holds = |group: &str, path: &str| tags::defs::parse_fourcc(group).is_some_and(|g| held.contains(&(g, path)));
    Thing {
        id: entry.id(),
        name: entry.own_name().to_owned(),
        from: catalogue.from(entry),
        does: pieces::does(entry),
        icon: pieces::icon_of(entry),
        off: cannot(&entry.route(holds), rocks),
    }
}

/// `picture` on the GPU, once it is drawn.
fn texture(cx: &mut Cx<'_, '_>, id: &str, picture: Option<Arc<Picture>>) -> Option<TextureId> {
    cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}{id}"), &picture?)
}

impl Paint {
    /// The switch between the ground's layers and the things.
    fn sides(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
        let on = usize::from(cx.app.paints_things());
        if let Some(n) = tabs::switch(ui, "paint-side", &SIDES, on)
            && let Err(why) = cx.app.paint_hold(Some(n == 1))
        {
            cx.app.info(why);
        }
        end_at(ui, [x, y + size::PANE_TOOLS]);
    }

    fn layers(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !land::ready(cx) {
            return;
        }
        let Some(coat) = cx.app.coat().cloned() else { return };
        let shares = cx.app.terrain.tally().paint;
        let picked = cx.app.terrain.layer.min(coat.materials.len() - 1);
        cx.app.terrain.layer = picked;
        let mut asked = Ok(());
        let count = format!("{} of {LAYERS}", coat.materials.len());
        form::band(ui, "paint-layers", "Layers", &count, &mut self.open[0]);
        if self.open[0] {
            // The last lies over the rest, so it is first in the list.
            for (at, material) in coat.materials.iter().enumerate().rev() {
                let (name, note) = (material_words(&material.name), lays(&coat, at));
                let picture = cx.app.material_picture(&material.name);
                let picture = texture(cx, &material.name, picture);
                let hit = Layer {
                    id: &format!("paint-layer-{at}"),
                    tip: Tip::new(&name, "A stroke paints the picked layer").note(&material.name),
                    note: &note,
                    share: &land::percent(shares.get(at).copied().unwrap_or(0.0)),
                    picture,
                    icon: Icon::Material,
                    selected: at == picked,
                    focused: cx.focused,
                    shown: (at > 0).then_some(material.shown),
                }
                .show(ui);
                if hit.eye {
                    asked = cx.app.coat_show(at, !material.shown);
                } else if hit.clicked {
                    cx.app.terrain.layer = at;
                    self.rule = Draft::default();
                }
            }
            let done = self.change_layers(cx, &coat, picked);
            asked = asked.and(done);
        }
        // What was asked above may have changed the layers.
        let Some(coat) = cx.app.coat().cloned() else { return };
        let picked = cx.app.terrain.layer.min(coat.materials.len() - 1);
        let name = material_words(&coat.materials[picked].name);
        form::band(ui, "paint-layer", &name, "", &mut self.open[1]);
        if self.open[1] {
            let offers = cx.app.coat_offers().to_vec();
            let words: Vec<String> = offers.iter().map(|n| material_words(n)).collect();
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let on = offers.iter().position(|n| *n == coat.materials[picked].name).unwrap_or(offers.len());
            let tip = Tip::new("Material", "What the layer is made of: the ground and cliffs of the disc's levels");
            let off = offers.is_empty().then_some("This level has no materials of its own to paint with");
            let mut to = None;
            land::property(ui, "paint-material", tip, None, |w| {
                to = Combo::new("paint-material", tip, &name, w).icon(Icon::Material).off(off).choose(ui, &words, on);
            });
            if let Some(n) = to {
                asked = asked.and(cx.app.coat_material(picked, &offers[n]));
            }
        }
        form::band(ui, "paint-own", "Lies on its own", "", &mut self.open[2]);
        if self.open[2] {
            if picked == 0 {
                land::say(ui, Level::Info, "It is under the rest: it lies wherever no other does");
            } else {
                let now = rule_of(&coat, picked).cloned();
                if let Some(rule) = self.rule.show(ui, &now, |rule| own(ui, rule)) {
                    asked = asked.and(cx.app.coat_rule(picked, rule));
                }
            }
        }
        if let Err(why) = asked {
            cx.app.info(why);
        }
    }

    /// Under the layers: a new one, one less, and a look over all of them.
    fn change_layers(&mut self, cx: &mut Cx<'_, '_>, coat: &Coat, picked: usize) -> Result<(), String> {
        let ui = cx.ui;
        let mut asked = Ok(());
        let offers: Vec<String> = cx.app.coat_offers().iter().filter(|n| coat.find(n).is_none()).cloned().collect();
        let words: Vec<String> = offers.iter().map(|n| material_words(n)).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let full = format!("The ground has {LAYERS} layers, the most the game draws");
        let off = match (coat.materials.len() >= LAYERS, offers.is_empty()) {
            (true, _) => Some(full.as_str()),
            (_, true) => Some("This level has no other materials to paint with"),
            _ => None,
        };
        let last = (coat.materials.len() == 1).then_some("The ground is made of something: change its material");
        land::acts(ui, |room| {
            let half = ((room - space::WORD) * 0.5).floor();
            let tip = Tip::new("New layer", "Lays another material over the ones there are");
            if let Some(n) = Combo::new("paint-add", tip, "New layer", half).icon(Icon::Add).off(off).choose(ui, &words, words.len()) {
                asked = cx.app.coat_add(&offers[n]);
            }
            ui.same_line_with_spacing(0.0, space::WORD);
            let remove = Button::new("paint-remove", "Take off", "Takes the picked layer off the ground, and what was painted in it");
            if remove.width(half).beside_field().off(last).show(ui) {
                asked = cx.app.coat_remove(picked);
                self.rule = Draft::default();
            }
        });
        let looks = Look::ALL.map(look);
        let tip = Tip::new("Start from", "Lays layers for a kind of land. Strokes stay");
        let mut to = None;
        land::property(ui, "paint-look", tip, None, |w| {
            to = Combo::new("paint-look", tip, "Pick a look", w).off(offers.is_empty().then_some("This level has no other materials to paint with")).choose(ui, &looks, looks.len());
        });
        if let Some(n) = to {
            self.rule = Draft::default();
            match cx.app.coat_look(Look::ALL[n]) {
                Ok(missing) if !missing.is_empty() => cx.app.info(format!("{}: there is no {}", looks[n], missing.join(" or "))),
                Ok(_) => {}
                Err(why) => asked = Err(why),
            }
        }
        asked
    }

    fn things(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut asked: Option<(String, bool)> = None;
        let picked = cx.app.terrain.picked.ids.clone();
        form::band(ui, "paint-picked", "On the brush", &picked.len().to_string(), &mut self.open[3]);
        if self.open[3] {
            if picked.is_empty() {
                land::say(ui, Level::Info, "Pick things below, then drag over the level");
            }
            for id in &picked {
                let name = cx.app.palettes.known().and_then(|c| c.get(id)).map_or_else(|| material_words(id), |e| e.name.clone());
                let row = Row::new(&format!("on-{id}"), &name).icon(Icon::Done).list().does(id).trail(Icon::Close, "Take off the brush", "The brush lays it no more").show(ui);
                if row.trail {
                    asked = Some((id.clone(), false));
                }
            }
        }
        rocks(ui, cx.app);
        form::band(ui, "paint-how", "How they lie", "", &mut self.open[5]);
        if self.open[5] {
            lie(ui, cx.app);
        }
        form::band(ui, "paint-palettes", "Palettes", "", &mut self.open[4]);
        if self.open[4] {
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
        let at = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * size::TOOL - space::ICON;
        field::search(ui, "paint-find", Tip::new("Find a thing", "By its name, what it is made of, or its tag"), "Find a thing", &mut self.find, w);
        for (n, (id, icon, name, does)) in [
            ("paint-tiles", Icon::Tiles, "Pictures", "Shows each thing by its picture"),
            ("paint-list", Icon::List, "List", "Shows the things by name, one under another"),
        ]
        .into_iter()
        .enumerate()
        {
            ui.set_cursor_screen_pos([at[0] + w + space::ICON + n as f32 * size::TOOL, mid(at[1], size::SEARCH, size::TOOL)]);
            if Tool::new(id, icon, name, does).switch(self.words == (n == 1)).show(ui) {
                self.words = n == 1;
            }
        }
        end_at(ui, [at[0], at[1] + size::SEARCH + space::ICON]);
        self.list(cx.app);
        let Some((_, things)) = &self.listed else { return None };
        if things.is_empty() {
            land::say(ui, Level::Info, "No thing by that name in this palette");
        }
        let full = format!("The brush lays up to {THINGS} things at once");
        let shown = if self.all { things.len() } else { things.len().min(FEW) };
        let mut asked = None;
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        let w = ((room - (ACROSS - 1) as f32 * GAP) / ACROSS as f32).floor().max(40.0);
        for (n, thing) in things[..shown].iter().enumerate() {
            let on = picked.contains(&thing.id);
            let off = thing.off.or((picked.len() >= THINGS && !on).then_some(full.as_str()));
            let clicked = if self.words {
                let icon = if on { Icon::Done } else { thing.icon };
                Row::new(&thing.id, &thing.name).icon(icon).note(&thing.from).list().selected(on, cx.focused).does(&thing.does).off(off).show(ui).clicked
            } else {
                ui.set_cursor_screen_pos([x + space::EDGE + (n % ACROSS) as f32 * (w + GAP), y + GAP + (n / ACROSS) as f32 * (SMALL[1] + GAP)]);
                // Only what is on screen is drawn off the disc.
                let picture = if ui.is_rect_visible([w, SMALL[1]]) { cx.app.thing_picture(&thing.id) } else { None };
                let picture = texture(cx, &thing.id, picture);
                let tip = Tip::new(&thing.name, &thing.does);
                Card { id: &thing.id, tip, note: &thing.from, picture, icon: thing.icon, selected: on, off }.small(ui, w, "").clicked
            };
            if clicked && off.is_none() {
                asked = Some((thing.id.clone(), !on));
            }
        }
        if !self.words && shown > 0 {
            end_at(ui, [x, y + 2.0 * GAP + shown.div_ceil(ACROSS) as f32 * (SMALL[1] + GAP)]);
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
        let rocks = app.rocks_refusal();
        let Some(catalogue) = app.palettes.known() else { return };
        let level = (app.session.world_rev(), app.tags.tags().len());
        let key = Key { rocks, palette: self.palette, find: self.find.trim().to_owned(), level, entries: catalogue.entries.len() };
        if self.listed.as_ref().is_some_and(|(was, _)| *was == key) {
            return;
        }
        let within = self.palette.map_or(Within::Palettes, |n| Within::One(Palette::ALL[n]));
        let filter = Filter { within, text: key.find.clone(), ..Filter::default() };
        let held: HashSet<(FourCC, &str)> = app.tags.tags().iter().map(|t| (t.group, t.name.as_str())).collect();
        let mut things: Vec<Thing> = catalogue.entries.iter().filter(|e| filter.takes(e)).map(|e| thing(catalogue, e, &held, rocks)).collect();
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
    land::acts(ui, |room| {
        let half = ((room - space::WORD) * 0.5).floor();
        let build = Button::new("paint-rocks-build", "Build them in", "Saves the level, builds the rocks into its ground and opens it again as you see it");
        if build.width(half).beside_field().show(ui)
            && let Err(why) = app.rocks_build()
        {
            app.info(why);
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        let back = Button::new("paint-rocks-back", "Take back", "Takes up every rock that is not in the ground yet");
        if back.width(half).beside_field().show(ui) {
            app.place_tools.rocks.clear();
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

/// The layer under the pointer, then what else lies there.
fn here(names: &[String], under: &Under) -> Option<(String, String)> {
    let mut parts: Vec<(f32, &String)> = under.paint.iter().copied().zip(names).filter(|(p, _)| *p >= 0.005).collect();
    parts.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (most, rest) = parts.split_first()?;
    let rest: Vec<String> = rest.iter().map(|(p, name)| format!("  {name} {}", land::percent(*p))).collect();
    Some((most.1.clone(), format!("{} here{}", land::percent(most.0), rest.concat())))
}

impl Hand for Paint {
    fn tool(&self) -> WorldTool {
        WorldTool::Paint
    }

    fn icon(&self) -> Icon {
        Icon::Paint
    }

    fn name(&self) -> &'static str {
        "Paint"
    }

    fn does(&self) -> &'static str {
        "Paints what the ground is made of, and fills the level with rocks, plants and animals"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.paints_things() {
            let on = cx.app.place_tools.scatter.brush.erase;
            for (n, (erase, icon, name, does)) in [
                (false, Icon::Paint, "Brush", "Lays what is picked along a drag"),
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
            let reach = Number::new("paint-size", tip, 104.0).ends([0.25, 25.0]).step(0.05, 1).unit("units");
            bar::centred(ui, size::FIELD, || reach.show(ui, &mut cx.app.place_tools.scatter.brush.radius));
            return;
        }
        if cx.app.terrain.sheet().is_none() {
            return;
        }
        let tool = &mut cx.app.terrain;
        for (n, coat) in CoatTool::ALL.into_iter().enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            let (icon, name, does) = coat_tool(coat);
            if Tool::new(coat.id(), icon, name, does).switch(tool.coat == coat).show(ui) {
                tool.coat = coat;
            }
        }
        if matches!(tool.coat, CoatTool::Brush | CoatTool::Eraser) {
            bar::gap(ui);
            land::bristles(cx, Some("Flow"), true);
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(PANE, "Paint", Icon::Paint, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let turn = cx.app.thing_pictures.turn();
        if std::mem::replace(&mut self.turn, turn) != turn {
            cx.studio.map_list.forget(cx.gpu, PICTURES);
        }
        self.sides(cx);
        scroll(ui, "##paint-pane", [room[0], (room[1] - size::PANE_TOOLS).max(1.0)], || {
            if cx.app.paints_things() { self.things(cx) } else { self.layers(cx) }
        });
        if cx.app.thing_pictures.waiting() {
            crate::perf::keep_drawing("paint pictures");
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        if app.paints_things() {
            return None;
        }
        let names: Vec<String> = app.coat()?.materials.iter().map(|m| material_words(&m.name)).collect();
        here(&names, app.terrain.under()?)
    }

    fn status(&self, app: &App) -> Status {
        let hint = if app.paints_things() {
            let brush = &app.place_tools.scatter.brush;
            match (app.terrain.picked.ids.len(), brush.problem()) {
                _ if brush.erase => "Drag takes the plants you laid off again. Escape leaves them.".into(),
                (0, _) => "Pick what to paint with in the pane.".into(),
                (_, Some(why)) => why.to_owned(),
                (1, _) => "Drag lays it over the level. Escape gives up a stroke.".into(),
                (n, _) => format!("Drag lays {n} things over the level, mixed. Escape gives up a stroke."),
            }
        } else {
            land::not_ready(app).unwrap_or_else(|| {
                let layer = app.coat().and_then(|c| c.materials.get(app.terrain.layer)).map_or_else(String::new, |m| material_words(&m.name));
                match app.terrain.coat {
                    CoatTool::Brush => format!("Drag paints {layer}. Hold Ctrl to take it off, Option click picks the layer under the pointer."),
                    CoatTool::Eraser => "Drag takes paint off. What lies there on its own comes back.".into(),
                    CoatTool::Fill => format!("Press lays {layer} over the whole ground."),
                    CoatTool::Pick => "Press picks the layer under the pointer.".into(),
                }
            })
        };
        Status { hint, cells: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(by: By, from: f32) -> When {
        When { by, from: Some(from), to: None, soft: 1.0 }
    }

    #[test]
    fn a_layer_says_what_lays_it() {
        let mut coat = Coat::new(["starter/grass", "starter/dirt", "starter/rock"]);
        coat.rules.push(Rule::new(2, vec![over(By::Slope, 38.0), When { by: By::Height, from: None, to: Some(0.5), soft: 1.0 }]));
        assert_eq!([0, 1, 2].map(|at| lays(&coat, at)), ["Everywhere else", "Painted by hand", "Slopes over 38\u{b0}, below 0.5 units"]);
        coat.rules[0].on = false;
        assert_eq!(lays(&coat, 2), "Painted by hand");
        coat.rules[0] = Rule::new(2, Vec::new());
        assert_eq!(lays(&coat, 2), "Everywhere");
    }

    #[test]
    fn a_limit_comes_and_goes_and_leaves_the_rules_other_tests() {
        let mut rule = None;
        limit(&mut rule, By::Slope, [Some(30.0), Some(10.0)], 2.0);
        assert_eq!(limits(&rule, By::Slope), Some(([Some(10.0), Some(30.0)], 2.0)), "the right way round");
        limit(&mut rule, By::Slope, [None; 2], 2.0);
        assert_eq!(rule, None, "a rule with no test would lie everywhere");
        let mut rule = Some(Rule::new(1, vec![over(By::Water, 1.0), over(By::Slope, 20.0)]));
        limit(&mut rule, By::Slope, [None; 2], 2.0);
        assert_eq!(rule.unwrap().when, [over(By::Water, 1.0)]);
    }

    #[test]
    fn the_facts_put_what_there_is_most_of_first() {
        let names = ["Grass", "Dirt", "Rock"].map(str::to_owned);
        let under = Under { paint: [0.38, 0.62, 0.0, 0.0], ..Under::default() };
        assert_eq!(here(&names, &under), Some(("Dirt".into(), "62% here  Grass 38%".into())));
        assert_eq!(here(&names, &Under::default()), None);
    }

    #[test]
    fn a_thing_of_another_level_can_be_picked() {
        assert_eq!(cannot(&Route::Here { group: "scen", path: "a" }, Some("no rocks")), None);
        assert_eq!(cannot(&Route::Bring { group: "scen", path: "a" }, Some("no rocks")), None);
        assert_eq!(cannot(&Route::No("why not"), None), Some("why not"));
    }
}
