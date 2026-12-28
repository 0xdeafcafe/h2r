//! Paint: what the ground is made of, in layers, and a brush that fills the
//! level with things from the palettes (docs/apps/studio/ground.md, "In the
//! editor"). What a layer or a thing does is `app::terrain::coat`'s.

#[cfg(feature = "native")]
mod grass;
#[cfg(feature = "native")]
mod things;

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use ground_edit::lay;
use ground_edit::materials::source;
use ground_edit::{By, Kind, Look, Material, Op, Paint as Coat, Repaint, Rule, When};
use level_objects::ground::TILE;

use super::hand::Hand;
use super::land::{self, Draft};
use super::materials::Materials;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::terrain::coat::{LAYERS, SOUNDS, material_words, rule_of, usual_sound};
use crate::app::terrain::{CoatTool, Tally, Under};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, TagField, TagHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::layout::{self, Len};
use crate::ui::kit::tile::Layer;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, form};
use crate::ui::shell::{Cx, Pane, Place, Status};

const PANE: &str = "paint";
/// What the pictures' textures are kept under.
const PICTURES: &str = "paint:";

pub(super) struct Paint {
    /// Layers, the picked layer, its automatic rules and the plant brush.
    open: [bool; 4],
    show_strength: bool,
    rule: Draft<Option<Rule>>,
    /// The picked layer's texture size and turn while they are dragged.
    size: Draft<f32>,
    turned: Draft<f32>,
    materials: Materials,
    plants: Option<fn(&mut Paint)>,
    /// The store the pictures on the GPU are of (`ObjectPictures::turn`).
    #[cfg(feature = "native")]
    turn: u32,
    #[cfg(feature = "native")]
    things: things::Things,
    #[cfg(feature = "native")]
    grass: grass::Grass,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            open: [true; 4],
            show_strength: false,
            rule: Draft::default(),
            size: Draft::default(),
            turned: Draft::default(),
            materials: Materials::default(),
            plants: None,
            #[cfg(feature = "native")]
            turn: 0,
            #[cfg(feature = "native")]
            things: Default::default(),
            #[cfg(feature = "native")]
            grass: Default::default(),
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

/// A tool's icon, name, what it does, and its key as `app::shortcuts` has it.
const fn coat_tool(tool: CoatTool) -> (Icon, &'static str, &'static str, &'static str) {
    match tool {
        CoatTool::Brush => (Icon::Paint, "Brush", "Paints the picked layer along a drag", "Paint: the bar's first tool, and Water's"),
        CoatTool::Eraser => (Icon::Eraser, "Eraser", "Takes paint off, back to what lies there on its own", "Paint: the bar's second tool, and Water's"),
        CoatTool::Fill => (Icon::Fill, "Fill", "Lays the picked layer over the whole ground", "Paint: the bar's third tool, and Water's"),
        CoatTool::Blend => (Icon::Smooth, "Blend", "Runs the layers under the brush into each other", "Paint: the bar's fourth tool, and Water's"),
        CoatTool::Stamp => (Icon::Clone, "Stamp", "Copies the paint of one place onto another", "Paint: the bar's fifth tool, and Water's"),
        CoatTool::Pick => (Icon::Eyedrop, "Pick", "Picks the layer under the pointer", "Paint: the bar's sixth tool"),
    }
}

fn switch_brush(cx: &mut Cx<'_, '_>, things: bool) {
    let (icon, name, does) = if things {
        (Icon::Ground, "Paint ground", "Opens the material layers")
    } else {
        (Icon::Scenery, "Paint things", "Opens the palettes of things to place with a brush")
    };
    if Tool::new("paint-other-brush", icon, name, does).show(cx.ui)
        && let Err(why) = cx.app.paint_hold(Some(!things))
    {
        cx.app.info(why);
    }
}

fn layer_share(tally: &Tally, at: usize) -> String {
    tally.paint.get(at).filter(|_| tally.whole).map_or_else(String::new, |&part| land::percent(part))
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
            if words.is_empty() { "Everywhere".into() } else { capital(&words) }
        }
    }
}

/// `words` with a capital first.
fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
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
        layout::across(ui, [w, size::field()], &[Len::REST; 2], space::icon(), |n, cell| {
            let side = ["from", "to"][n];
            let tip = Tip::new(if n == 0 { "From" } else { "To" }, tip.does);
            changed |= land::maybe(ui, &format!("{id}-{side}"), tip, cell.width(), "Any", start[n], &mut value[n], |field| match ends {
                Some(ends) => field.ends(ends).step(0.2, 0).unit(unit),
                None => field.step(0.05, 1).unit(unit),
            });
        });
    });
    if put_back {
        *value = [None; 2];
    }
    changed || put_back
}

/// The rule of the picked layer. Whether it changed.
fn own(ui: &Ui, rule: &mut Option<Rule>, show_strength: bool) -> bool {
    let mut changed = false;
    let parts = [
        (By::Slope, "Slope", "How steep the ground is where the layer lies", [0.0, 22.0], Some([0.0, 90.0]), "\u{b0}", 4.0, [0.0, 45.0]),
        (By::Height, "Height", "How high the ground is where the layer lies", [0.0, 8.0], None, "", 0.6, [0.0, 16.0]),
    ];
    for (by, name, does, start, ends, unit, soft, _) in parts {
        let (mut value, edge) = limits(rule, by).unwrap_or(([None; 2], soft));
        let id = format!("paint-{}", name.to_lowercase());
        if span(ui, &id, Tip::new(name, does), start, ends, unit, &mut value) {
            limit(rule, by, value, edge);
            changed = true;
        }
    }
    let both = limits(rule, By::Slope).is_some() && limits(rule, By::Height).is_some();
    for (by, name, _, _, _, unit, soft, softest) in parts {
        let Some((value, mut edge)) = limits(rule, by) else { continue };
        let label = match (both, by) {
            (true, By::Slope) => "Slope edge",
            (true, _) => "Height edge",
            _ => "Edge",
        };
        let tip = Tip::new(label, "How far the layer fades out past this limit");
        let unit = if unit.is_empty() { "units" } else { unit };
        let id = format!("paint-{}-edge", name.to_lowercase());
        if land::number(ui, &id, tip, soft, &mut edge, |n| n.ends(softest).unit(unit)) {
            limit(rule, by, value, edge);
            changed = true;
        }
    }
    let Some(have) = rule else {
        return changed;
    };
    let mut ragged = have.ragged * 100.0;
    if land::number(ui, "paint-ragged", Tip::new("Broken up", "How uneven its edges are"), 0.0, &mut ragged, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%")) {
        have.ragged = ragged / 100.0;
        changed = true;
    }
    if !show_strength {
        return changed;
    }
    let mut strength = have.strength * 100.0;
    if land::number(ui, "paint-strength", Tip::new("Covers", "How much of what is under it shows no more"), 100.0, &mut strength, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%")) {
        have.strength = strength / 100.0;
        changed = true;
    }
    changed
}

/// The path of the shader a material's name says; "" for a plain layer.
fn shader(name: &str) -> &str {
    match source(name) {
        Some(listed) => listed.shader,
        None if name == "dev" => "",
        None => name.strip_prefix("shad:").unwrap_or(name),
    }
}

/// Opens a material's shader in a tab, or says which level has it.
fn open_shader(cx: &mut Cx<'_, '_>, name: &str, path: &str) {
    let here = cx.app.tag_named(path, Some(*b"shad")).is_some();
    match source(name).filter(|_| !here) {
        Some(listed) => {
            let level = cx.app.name_of_map(listed.map);
            cx.app.info(format!("{} is a shader of {level}. Open that level to open it", listed.title));
        }
        None => super::parts::open_tag(cx, path, Some(*b"shad")),
    }
}

/// What grows on a layer, where there is no disc to read plants from.
#[cfg(not(feature = "native"))]
fn no_grass(ui: &Ui) {
    let off = Some("Plant palettes need the desktop editor and the disc maps");
    let tip = Tip::new("Grass blades", "The small plants that grow where this layer lies");
    land::property(ui, "paint-grass", tip, None, |width| {
        let field = TagField {
            id: "paint-grass", tip, icon: Icon::Scenery, path: "", class: "DECR", missing: false, takes: &["DECR"],
            width, change: Change::None, off,
        };
        field.show(ui);
    });
    let tip = Tip::new("How thick", "How close the plants stand");
    land::number(ui, "paint-grass-thick", tip, 0.0, &mut 0.0, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%").off(off));
}

/// `picture` on the GPU, once it is drawn.
pub(super) fn texture(cx: &mut Cx<'_, '_>, id: &str, picture: Option<Arc<Picture>>) -> Option<TextureId> {
    cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}{id}"), &picture?)
}

impl Paint {
    fn layers(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.terrain.sheet().is_none() {
            self.rule = Draft::default();
            if cx.app.terrain.problem().is_none() && cx.app.terrain.opening().is_none() {
                let context = super::ground::structure_facts(cx.app);
                let hint = context.as_deref().unwrap_or("Lay a ground sheet to paint layers");
                let action = Some(("Open Ground", "Opens Ground, where you can lay a sheet"));
                let room = [ui.content_region_avail()[0], 7.0 * size::ROW];
                if feedback::empty(ui, "paint-no-sheet", Icon::Paint, "No ground sheet", hint, action, room)
                    && let Err(why) = cx.app.take_world_tool(WorldTool::Ground)
                {
                    cx.app.info(why);
                }
                return;
            }
        }
        if !land::ready(cx) {
            return;
        }
        let Some(coat) = cx.app.coat().cloned() else { return };
        let shares = cx.app.terrain.tally();
        let picked = cx.app.terrain.layer.min(coat.materials.len().saturating_sub(1));
        cx.app.terrain.layer = picked;
        let mut asked = self.layer_controls(cx, &coat, picked, shares.whole);
        let Some(current) = cx.app.coat().cloned() else { return };
        let shares = if current != coat { cx.app.terrain.tally() } else { shares };
        let coat = current;
        let picked = cx.app.terrain.layer.min(coat.materials.len().saturating_sub(1));
        if self.open[0] {
            // The last lies over the rest, so it is first in the list.
            for (at, material) in coat.materials.iter().enumerate().rev() {
                let (name, note) = (material_words(&material.name), lays(&coat, at));
                let picture = cx.app.material_picture(&material.name);
                let picture = texture(cx, &material.name, picture);
                let share = layer_share(&shares, at);
                let detail = format!("{note}. {}", material.name);
                let hint = if at == 0 { "The base layer fills all unpainted ground" } else { "Keeps its strokes and automatic rules" };
                let layer = Layer {
                    id: &format!("paint-layer-{at}"),
                    tip: Tip::new(&name, &detail).note(hint),
                    note: &note,
                    share: &share,
                    picture,
                    icon: Icon::Material,
                    selected: at == picked,
                    focused: cx.focused,
                    shown: Some(at == 0 || material.shown),
                };
                let hit = if at == 0 { layer.fixed_layer(ui, hint) } else { layer.show(ui) };
                if hit.eye && material.shown && ui.io().key_alt() {
                    // The eye's Option action is one edit. The base still fills gaps.
                    let mut paint = coat.clone();
                    for (n, layer) in paint.materials.iter_mut().enumerate().skip(1) {
                        layer.shown = n == at;
                    }
                    if paint != coat {
                        let op = Op::Paint(Repaint { paint, swap: Vec::new() });
                        asked = asked.and(cx.app.desk_mut().terrain_do("Hide other layers", vec![op]));
                    }
                } else if hit.eye {
                    asked = asked.and(cx.app.coat_show(at, !material.shown));
                } else if hit.clicked {
                    cx.app.terrain.layer = at;
                    self.rule = Draft::default();
                }
            }
        }
        let picked = cx.app.terrain.layer.min(coat.materials.len().saturating_sub(1));
        let Some(material) = coat.materials.get(picked) else {
            land::say(ui, Level::Info, "Add a material to start painting");
            if let Err(why) = asked {
                cx.app.error(why);
            }
            return;
        };
        let name = material_words(&material.name);
        form::band(ui, "paint-layer", &name, "", &mut self.open[1]);
        if self.open[1] {
            let offers: Vec<_> = cx.app.coat_offers().iter().filter(|name| coat.find(name).is_none_or(|at| at == picked)).cloned().collect();
            let tip = Tip::new("Material", "What the layer is made of: the ground and cliffs of the disc's levels");
            let off = offers.is_empty().then_some("No other material is available for this layer");
            let path = shader(&material.name);
            let (mut hit, mut to) = (None, None);
            land::property(ui, "paint-material", tip, None, |width| {
                let field = TagField {
                    id: "paint-material", tip, icon: Icon::Material, path, class: "shad", missing: false, takes: &["shad"],
                    width, change: Change::None, off,
                };
                (hit, to) = self.materials.browse(cx, &field, &name, &offers, &material.name);
            });
            if let Some(n) = to {
                self.rule = Draft::default();
                asked = asked.and(cx.app.coat_material(picked, &offers[n]));
            }
            match hit {
                Some(TagHit::Open) => open_shader(cx, &material.name, path),
                Some(TagHit::Clear) => asked = asked.and(cx.app.coat_clear(picked)),
                Some(TagHit::Drop(path)) => {
                    let listed = offers.iter().find(|n| shader(n) == path).cloned();
                    asked = asked.and(cx.app.coat_material(picked, &listed.unwrap_or_else(|| format!("shad:{path}"))));
                }
                Some(TagHit::Pick) | None => {}
            }
            asked = asked.and(self.lies(cx, picked, material));
        }
        if picked > 0 {
            let mut more_pressed = false;
            form::band_with(ui, "paint-own", "Lies on its own", "", &mut self.open[2], size::TOOL, || {
                let more = Tool::new("paint-more-rules", Icon::More, "More rules", "Shows how much the rule covers when it has a limit");
                more_pressed = more.switch(self.show_strength).show(ui);
            });
            if more_pressed {
                self.show_strength = !self.open[2] || !self.show_strength;
                self.open[2] = true;
            }
            if self.open[2] {
                let now = rule_of(&coat, picked).cloned();
                if let Some(rule) = self.rule.show(ui, &now, |rule| own(ui, rule, self.show_strength)) {
                    asked = asked.and(cx.app.coat_rule(picked, rule));
                }
            }
        }
        form::band(ui, "paint-plants", "Plants on this layer", "", &mut self.open[3]);
        if self.open[3] {
            #[cfg(feature = "native")]
            {
                asked = asked.and(self.grass.draw(cx, picked));
            }
            #[cfg(not(feature = "native"))]
            no_grass(ui);
            let plants = self.plants;
            let off = plants.is_none().then_some("Plant palettes need the desktop editor and the disc maps");
            let mut paint_plants = false;
            land::acts(ui, |w| {
                paint_plants = Button::new("paint-plant-brush", "Paint plants", "Opens the Plants palette and keeps the brush mixture")
                    .off(off).width(w).show(ui);
            });
            if paint_plants && let Some(open) = plants {
                match cx.app.paint_hold(Some(true)) {
                    Ok(()) => open(self),
                    Err(why) => asked = Err(why),
                }
            }
        }
        if let Err(why) = asked {
            cx.app.log_only(format!("Paint: {why}"));
            land::say(ui, Level::Error, "The layer could not be changed");
            crate::ui::kit::tips::says(ui, why);
        }
    }

    /// How large the picked layer's picture is, which way it lies and what
    /// it sounds like.
    fn lies(&mut self, cx: &mut Cx<'_, '_>, at: usize, material: &Material) -> Result<(), String> {
        let ui = cx.ui;
        let mut asked = Ok(());
        // A plain layer has no picture to size or turn.
        let plain = shader(&material.name).is_empty().then_some("The layer has no material");
        let tip = Tip::new("Texture size", "How far one repeat of its picture reaches. Its edges always meet");
        let now = lay::across(material.times.unwrap_or(1));
        let size = self.size.show(ui, &now, |v| land::number(ui, "paint-repeat", tip, TILE, v, |n| n.ends([1.0, TILE]).step(0.05, 1).unit("units").off(plain)));
        if let Some(units) = size {
            asked = asked.and(cx.app.coat_size(at, units));
        }
        let tip = Tip::new("Turn", "Turns its picture, a quarter at a time so its edges still meet");
        let now = 90.0 * f32::from(material.turns);
        let turn = self.turned.show(ui, &now, |v| land::number(ui, "paint-turn", tip, 0.0, v, |n| n.ends([0.0, 270.0]).step(1.0, 0).unit("\u{b0}").off(plain)));
        if let Some(degrees) = turn {
            asked = asked.and(cx.app.coat_turn(at, degrees));
        }
        let usual = usual_sound(&material.name);
        let words: Vec<String> = SOUNDS.iter().map(|k| capital(k.words())).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let place = |kind: Kind| SOUNDS.iter().position(|k| *k == kind).unwrap_or(0);
        let on = place(material.sounds.unwrap_or(usual));
        let tip = Tip::new("Sounds like", "What feet, wheels and shots sound like on it in the built level");
        let was = material.sounds.map(|_| words[place(usual)]);
        let mut to = None;
        if land::property(ui, "paint-sound", tip, was, |w| to = Combo::new("paint-sound", tip, words[on], w).choose(ui, &words, on)) {
            asked = asked.and(cx.app.coat_sound(at, None));
        } else if let Some(n) = to {
            asked = asked.and(cx.app.coat_sound(at, Some(SOUNDS[n]).filter(|k| *k != usual)));
        }
        asked
    }

    /// Actions in the Layers heading, with the layer list free for picking.
    fn layer_controls(&mut self, cx: &mut Cx<'_, '_>, coat: &Coat, picked: usize, counted: bool) -> Result<(), String> {
        let ui = cx.ui;
        let mut asked = Ok(());
        let offers: Vec<String> = cx.app.coat_offers().iter().filter(|n| coat.find(n).is_none()).cloned().collect();
        let full = format!("The ground has {LAYERS} layers, the most the game draws");
        let off = match (coat.materials.len() >= LAYERS, offers.is_empty()) {
            (true, _) => Some(full.as_str()),
            (_, true) => Some("All available materials are already layers"),
            _ => None,
        };
        let last = (coat.materials.len() <= 1).then_some("The ground needs one layer");
        let count = format!("{} of {LAYERS}{}", coat.materials.len(), if counted { "" } else { " · Counting" });
        let picker_w = 2.0 * size::TOOL;
        let side = size::TOOL;
        let mut add = None;
        let mut remove = false;
        let mut start = None;
        form::band_with(ui, "paint-layers", "Layers", &count, &mut self.open[0], picker_w + 2.0 * side + 3.0 * space::ICON, || {
            bar::action_group_spaced(ui, space::icon(), |row| {
                let tip = Tip::new("Add layer", "Lays another material over the ones there are");
                let field = Combo::new("paint-add", tip, "", picker_w).bar().icon(Icon::Add).off(off);
                add = row.item(picker_w, |_| self.materials.pick(cx, "paint-add", &field, &offers, None));
                remove = row.item(side, |ui| {
                    Tool::new("paint-remove", Icon::Delete, "Remove layer", "Removes the picked layer and its strokes").off(last).show(ui)
                });
                row.item(side, |ui| {
                    let more = Tool::new("paint-look", Icon::Down, "Start from a look", "Sets up layers for a kind of land").show(ui);
                    button::fly_out(ui, "paint-look", more, || {
                        for preset in Look::ALL {
                            if MenuRow::new(look(preset), look(preset)).does("Sets up layers and keeps the strokes").show(ui) {
                                start = Some(preset);
                            }
                        }
                    });
                });
            });
        });
        if let Some(n) = add {
            self.rule = Draft::default();
            asked = cx.app.coat_add(&offers[n]);
        } else if remove {
            self.rule = Draft::default();
            asked = cx.app.coat_remove(picked);
        } else if let Some(preset) = start {
            self.rule = Draft::default();
            match cx.app.coat_look(preset) {
                Ok(missing) if !missing.is_empty() => cx.app.info(format!("{}: there is no {}", look(preset), missing.join(" or "))),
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
            {
                things::options(cx);
                bar::gap(ui);
            }
            switch_brush(cx, true);
            return;
        }
        if cx.app.coat().is_none_or(|coat| coat.materials.is_empty()) {
            switch_brush(cx, false);
            return;
        }
        let tool = &mut cx.app.terrain;
        for (n, coat) in CoatTool::ALL.into_iter().enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            let (icon, name, does, key) = coat_tool(coat);
            if Tool::new(coat.id(), icon, name, does).key(Bound::Panel(key)).switch(tool.coat == coat).show(ui) {
                tool.coat = coat;
            }
        }
        if tool.coat.brushes() {
            bar::gap(ui);
            land::bristles(cx, size::PAINT_BRUSH, Some("Flow"), true);
        }
        bar::gap(ui);
        switch_brush(cx, false);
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
        land::inspector(ui, "##paint-pane", room, || {
            if !cx.app.paints_things() {
                return self.layers(cx);
            }
            #[cfg(feature = "native")]
            self.things.draw(cx);
            #[cfg(not(feature = "native"))]
            {
                let area = [ui.content_region_avail()[0], 7.0 * size::ROW];
                let action = Some(("Open Place", "Place objects from the open level"));
                if feedback::empty(ui, "paint-no-palettes", Icon::Scenery, "Disc palettes need desktop Studio", "", action, area)
                    && let Err(why) = cx.app.take_world_tool(WorldTool::Place)
                {
                    cx.app.info(why);
                }
            }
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
            let hint = String::new();
            hint
        } else {
            land::not_ready(app).unwrap_or_else(|| {
                let layer = app.coat().and_then(|coat| coat.materials.get(app.terrain.layer)).map(|m| material_words(&m.name));
                match app.terrain.coat {
                    CoatTool::Brush => layer.map_or_else(String::new, |layer| {
                        format!("Drag or Return paints {layer}. Hold Ctrl to erase, or Option click to pick a layer.")
                    }),
                    CoatTool::Eraser => "Drag or Return takes paint off. What lies there on its own comes back.".into(),
                    CoatTool::Fill => layer.map_or_else(String::new, |layer| format!("Click to fill the whole ground with {layer}.")),
                    CoatTool::Blend => "Drag or Return runs the layers there into each other.".into(),
                    CoatTool::Stamp if app.terrain.stamp_from.is_none() => "Click the place to copy the paint of.".into(),
                    CoatTool::Stamp => "Drag or Return lays the copied paint. Ctrl click picks another place to copy.".into(),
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
    fn coverage_waits_for_the_whole_sheet() {
        let mut tally = Tally { paint: [0.82, 0.18, 0.0, 0.0], ..Tally::default() };
        assert_eq!(layer_share(&tally, 1), "");
        tally.whole = true;
        assert_eq!(layer_share(&tally, 1), "18%");
        assert_eq!(layer_share(&tally, 2), "0%");
        assert_eq!(layer_share(&tally, 4), "");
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
