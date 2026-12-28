//! Paint: what the ground is made of, in layers, and a brush that fills the
//! level with things from the palettes (docs/apps/studio/ground.md, "In the
//! editor"). What a layer or a thing does is `app::terrain::coat`'s.

#[cfg(feature = "native")]
mod things;

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use ground_edit::{By, Look, Paint as Coat, Rule, When};

use super::hand::Hand;
use super::land::{self, Draft};
use super::materials::Materials;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::terrain::coat::{LAYERS, material_words, rule_of};
use crate::app::terrain::{CoatTool, Under};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::field::Shown;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::kit::{bar, form, tabs};
use crate::ui::shell::{Cx, Pane, Place, Status};

const PANE: &str = "paint";
const SIDES: [(&str, &str); 2] = [("Ground", "What the ground is made of, in layers"), ("Things", "Rocks, plants, animals and the rest of the palettes")];
/// What the pictures' textures are kept under.
const PICTURES: &str = "paint:";

pub(super) struct Paint {
    /// Which of the pane's parts are open: the layers, the picked one, what
    /// lays it.
    open: [bool; 3],
    rule: Draft<Option<Rule>>,
    materials: Materials,
    plants: Option<fn(&mut Paint)>,
    /// The store the pictures on the GPU are of (`ObjectPictures::turn`).
    #[cfg(feature = "native")]
    turn: u32,
    #[cfg(feature = "native")]
    things: things::Things,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            open: [true; 3],
            rule: Draft::default(),
            materials: Materials::default(),
            plants: None,
            #[cfg(feature = "native")]
            turn: 0,
            #[cfg(feature = "native")]
            things: Default::default(),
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
        crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
            let half = ((w - space::icon()) * 0.5).floor();
            for (n, side) in ["from", "to"].into_iter().enumerate() {
                let tip = Tip::new(if n == 0 { "From" } else { "To" }, tip.does);
                changed |= row.item(half, |ui| land::maybe(ui, &format!("{id}-{side}"), tip, half, "Any", start[n], &mut value[n], |field| match ends {
                    Some(ends) => field.ends(ends).step(0.2, 0).unit(unit),
                    None => field.step(0.05, 1).unit(unit),
                }));
            }
        });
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

/// `picture` on the GPU, once it is drawn.
pub(super) fn texture(cx: &mut Cx<'_, '_>, id: &str, picture: Option<Arc<Picture>>) -> Option<TextureId> {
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
        let shares = cx.app.terrain.tally();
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
                let share = shares.paint.get(at).copied().filter(|_| shares.whole)
                    .map(land::percent).unwrap_or_else(|| "Counting".into());
                let detail = format!("{note}. Select to paint this layer. {}", material.name);
                let width = ui.content_region_avail()[0];
                let (eye, pick) = bar::action_group_spaced(ui, 0.0, |row| {
                    let side = size::ROW;
                    let eye = row.item(side, |ui| {
                        let action = if material.shown { "Hide layer" } else { "Show layer" };
                        Tool::new(&format!("paint-layer-{at}-eye"), Icon::Show, action, "Keeps its strokes and automatic rules")
                            .side(side).switch(material.shown).off((at == 0).then_some("The base layer fills all unpainted ground")).show(ui)
                    });
                    let room = (width - side).max(1.0);
                    let pick = row.item(room, |ui| Row::new(&format!("paint-layer-{at}"), &name)
                        .icon(Icon::Material).picture(picture).list().selected(at == picked, cx.focused)
                        .dim(!material.shown).note(&share).does(&detail).show_width(ui, room).clicked);
                    (eye, pick)
                });
                if eye {
                    asked = cx.app.coat_show(at, !material.shown);
                } else if pick {
                    cx.app.terrain.layer = at;
                    self.rule = Draft::default();
                }
            }
            let picked = cx.app.terrain.layer;
            let done = self.change_layers(cx, &coat, picked);
            asked = asked.and(done);
        }
        // What was asked above may have changed the layers.
        let Some(coat) = cx.app.coat().cloned() else { return };
        let picked = cx.app.terrain.layer.min(coat.materials.len() - 1);
        let name = material_words(&coat.materials[picked].name);
        form::band(ui, "paint-layer", &name, &lays(&coat, picked), &mut self.open[1]);
        if self.open[1] {
            let offers: Vec<_> = cx.app.coat_offers().iter().filter(|name| coat.find(name).is_none_or(|at| at == picked)).cloned().collect();
            let tip = Tip::new("Material", "What the layer is made of: the ground and cliffs of the disc's levels");
            let off = offers.is_empty().then_some("This level has no materials of its own to paint with");
            let mut to = None;
            land::property(ui, "paint-material", tip, None, |w| {
                let field = Combo::new("paint-material", tip, &name, w).icon(Icon::Material).off(off);
                to = self.materials.pick(cx, "paint-material", &field, &offers, Some(&coat.materials[picked].name));
            });
            if let Some(n) = to {
                asked = asked.and(cx.app.coat_material(picked, &offers[n]));
            }
            // The renderer derives UVs from one scale and world axes for
            // the entire material set. There are no per-layer UV overrides.
            let repeat = level_objects::ground::units_per_repeat(coat.materials.iter().map(|m| &m.name));
            for (id, label, value, does) in [
                ("paint-repeat", "Tile size", format!("{repeat} units"), "The whole set repeats at this distance. Individual textures may repeat inside the tile"),
                ("paint-turn", "Turn", "World axes".into(), "All layers use the same world axes. A layer has no separate rotation"),
                ("paint-sound", "Footsteps", "Dominant material".into(), "The strongest material at each point sets the surface for footsteps and impacts"),
            ] {
                let tip = Tip::new(label, does);
                land::property(ui, id, tip, None, |w| {
                    Shown::new(&format!("{id}-field"), tip, &value, w).show(ui);
                });
            }
            let plants = self.plants;
            land::property(ui, "paint-plants", Tip::new("Plants", "Plants are placed separately from the ground material"), None, |w| {
                let off = plants.is_none().then_some("Plant palettes need the desktop editor and the disc maps");
                if Button::new("paint-plant-brush", "Paint plants", "Opens Things with the Plants palette and keeps the brush mixture")
                    .off(off).beside_field().width(w).show(ui)
                    && let Some(open) = plants
                {
                    match cx.app.paint_hold(Some(true)) {
                        Ok(()) => open(self),
                        Err(why) => asked = Err(why),
                    }
                }
            });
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
            cx.app.log_only(format!("Paint: {why}"));
            land::say(ui, Level::Error, "The layer could not be changed");
            crate::ui::kit::tips::says(ui, why);
        }
    }

    /// Under the layers: a new one, one less, and a look over all of them.
    fn change_layers(&mut self, cx: &mut Cx<'_, '_>, coat: &Coat, picked: usize) -> Result<(), String> {
        let ui = cx.ui;
        let mut asked = Ok(());
        let offers: Vec<String> = cx.app.coat_offers().iter().filter(|n| coat.find(n).is_none()).cloned().collect();
        let full = format!("The ground has {LAYERS} layers, the most the game draws");
        let off = match (coat.materials.len() >= LAYERS, offers.is_empty()) {
            (true, _) => Some(full.as_str()),
            (_, true) => Some("This level has no other materials to paint with"),
            _ => None,
        };
        let last = (coat.materials.len() == 1).then_some("The ground is made of something: change its material");
        land::action_row(ui, |room, row| {
            let half = ((room - space::word()) * 0.5).floor();
            let tip = Tip::new("New layer", "Lays another material over the ones there are");
            let field = Combo::new("paint-add", tip, "New layer", half).icon(Icon::Add).off(off);
            if let Some(n) = row.item(half, |_| self.materials.pick(cx, "paint-add", &field, &offers, None)) {
                asked = cx.app.coat_add(&offers[n]);
            }
            let remove = Button::new("paint-remove", "Take off", "Takes the picked layer off the ground, and what was painted in it");
            if row.show(remove.width(half).beside_field().off(last)) {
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
            #[cfg(feature = "native")]
            things::options(cx);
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
        #[cfg(feature = "native")]
        {
            self.plants = Some(|paint| paint.things.plants());
            let turn = cx.app.object_thumbnails.turn();
            if std::mem::replace(&mut self.turn, turn) != turn {
                cx.studio.map_list.forget(cx.gpu, PICTURES);
            }
        }
        self.sides(cx);
        scroll(ui, "##paint-pane", [room[0], (room[1] - size::PANE_TOOLS).max(1.0)], || {
            if !cx.app.paints_things() {
                return self.layers(cx);
            }
            #[cfg(feature = "native")]
            self.things.draw(cx);
            #[cfg(not(feature = "native"))]
            land::say(ui, Level::Info, "Not in the browser: the palettes are read from every map of the disc. Place puts down what is in this level");
        });
        #[cfg(feature = "native")]
        if cx.app.object_thumbnails.waiting() {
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
            #[cfg(feature = "native")]
            let hint = things::hint(app);
            #[cfg(not(feature = "native"))]
            let hint = "Painting with things is not in the browser.".to_owned();
            hint
        } else {
            land::not_ready(app).unwrap_or_else(|| {
                let layer = app.coat().and_then(|c| c.materials.get(app.terrain.layer)).map_or_else(String::new, |m| material_words(&m.name));
                match app.terrain.coat {
                    CoatTool::Brush => format!("Drag or Return paints {layer}. Hold Ctrl to take it off, Option click picks the layer under the pointer."),
                    CoatTool::Eraser => "Drag or Return takes paint off. What lies there on its own comes back.".into(),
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
}
