//! What Paint lays (docs/apps/studio/ground.md, "In the editor"): the
//! ground's layers, each the ground or the cliffs of one of the disc's levels
//! (`ground_edit::materials`) with, where one is asked for, a rule that lays
//! it by itself; and the things from the palettes a drag fills the level with
//! (`app::brush_tool`).

use std::sync::LazyLock;

use ground_edit::materials::{Biome, SOURCES, source};
use ground_edit::{Kind, Look, Material, Op, Paint, Repaint, Rule, lay};

use crate::app::App;
#[cfg(feature = "native")]
use crate::app::brush_tool::BrushTool;
#[cfg(feature = "native")]
use crate::app::place_tools::Item;
#[cfg(feature = "native")]
use crate::viewport::brush::Piece;

/// The most layers a ground has.
pub const LAYERS: usize = ground_edit::paint::MAX_MATERIALS;
/// The most things one brush lays.
pub const THINGS: usize = 32;
/// What a ground no one has painted is made of.
const PLAIN: &str = "dev";

/// What a ground can be made of, country by country. The running game reads
/// each from the level that has it, so it is not of the open level alone. A
/// plant's or a crate's shader is never one.
static OFFERS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let land = Biome::ALL.into_iter().flat_map(|b| SOURCES.iter().filter(move |s| s.biome == b).map(|s| s.name()));
    land.chain(["starter/forerunner_floor", "starter/forerunner_wall"].map(str::to_owned)).collect()
});

/// The things picked for the brush, by their ids in the catalogue, and the
/// level's state its pieces were found in.
#[derive(Clone, Debug, Default)]
pub struct Picked {
    pub ids: Vec<String>,
    found: Option<(u64, u64)>,
}

impl Picked {
    /// The pieces are found again on the next frame.
    pub(in crate::app) fn stale(&mut self) {
        self.found = None;
    }
}

/// Whether `id` of the palettes is a level's own rock, not a tag.
pub fn is_rock(id: &str) -> bool {
    id.starts_with("level:")
}

/// How many a brush lays in every [`DENSITY_FLOOR`](crate::viewport::scatter::DENSITY_FLOOR)
/// of ground and how far apart they stand, until it is told: plants are
/// thick.
pub const fn usual_room(plants: bool) -> (f32, f32) {
    if plants { (150.0, 0.3) } else { (2.0, 1.0) }
}

/// What a material is called on a page: its title in the list, or the end of
/// its path in words.
pub fn material_words(name: &str) -> String {
    if let Some(listed) = source(name) {
        return listed.title.to_owned();
    }
    let leaf = name.rsplit(['/', '\\', ':']).next().unwrap_or(name).replace('_', " ");
    let mut letters = leaf.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or(leaf)
}

/// What a layer can sound like.
pub const SOUNDS: [Kind; 5] = [Kind::Grass, Kind::Dirt, Kind::Sand, Kind::Snow, Kind::Rock];

/// What the material `name` sounds like when its layer does not say: what it
/// is a picture of, and stone for what is made.
pub fn usual_sound(name: &str) -> Kind {
    source(name).map(|s| s.kind).filter(|k| SOUNDS.contains(k)).unwrap_or(Kind::Rock)
}

/// `paint` without the layer at `at`, its rules with it. The rest keep theirs.
fn without(paint: &Paint, at: usize) -> Paint {
    let mut out = paint.clone();
    out.materials.remove(at);
    out.rules.retain(|r| r.material != at);
    for rule in &mut out.rules {
        if rule.material > at {
            rule.material -= 1;
        }
    }
    // The first is what shows where nothing else does.
    if let Some(first) = out.materials.first_mut() {
        first.shown = true;
    }
    out
}

/// The rule of the layer at `at`, the last one when a look gave it several.
pub fn rule_of(paint: &Paint, at: usize) -> Option<&Rule> {
    paint.rules.iter().rev().find(|r| r.material == at)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What the ground can be made of, as a layer names it.
    pub fn coat_offers(&self) -> &'static [String] {
        &OFFERS
    }

    /// The ground's layers, once there is a ground.
    pub fn coat(&self) -> Option<&Paint> {
        self.terrain.sheet().map(|s| s.ground().paint())
    }

    fn coat_set(&mut self, name: &str, paint: Paint, swap: Vec<[String; 2]>) -> Result<(), String> {
        self.desk_mut().terrain_do(name, vec![Op::Paint(Repaint { paint, swap })])?;
        let last = self.coat().map_or(0, |p| p.materials.len().saturating_sub(1));
        self.terrain.layer = self.terrain.layer.min(last);
        Ok(())
    }

    fn coat_now(&mut self) -> Result<Paint, String> {
        self.desk_mut().terrain_ready()?;
        Ok(self.coat().cloned().unwrap_or_default())
    }

    /// The layer at `at` of the ground, or why there is none.
    fn coat_layer(&mut self, at: usize) -> Result<Paint, String> {
        let paint = self.coat_now()?;
        match paint.materials.get(at) {
            Some(_) => Ok(paint),
            None => Err(format!("there is no layer {}: the ground has {}", at + 1, paint.materials.len())),
        }
    }

    /// Adds `material` over the layers there are, and picks it.
    pub fn coat_add(&mut self, material: &str) -> Result<(), String> {
        let mut paint = self.coat_now()?;
        // The first one is laid over all of a ground that has none.
        if let [only] = &paint.materials[..]
            && only.name == PLAIN
            && paint.rules.is_empty()
        {
            return self.coat_set("Layer", Paint::new([material]), vec![[PLAIN.to_owned(), material.to_owned()]]);
        }
        if paint.materials.len() >= LAYERS {
            return Err(format!("the ground has {LAYERS} layers, the most the game draws: take one off first"));
        }
        paint.materials.push(Material::new(material));
        let at = paint.materials.len() - 1;
        self.coat_set("Layer", paint, Vec::new())?;
        self.terrain.layer = at;
        Ok(())
    }

    /// Takes the layer at `at` off, with what was painted in it.
    pub fn coat_remove(&mut self, at: usize) -> Result<(), String> {
        let paint = self.coat_layer(at)?;
        if paint.materials.len() == 1 {
            return Err("the ground is made of something: change this layer's material instead".into());
        }
        self.coat_set("Take a layer off", without(&paint, at), Vec::new())
    }

    /// Shows the layer at `at`, or the ground as if it had none.
    pub fn coat_show(&mut self, at: usize, shown: bool) -> Result<(), String> {
        let mut paint = self.coat_layer(at)?;
        paint.materials[at].shown = shown;
        self.coat_set(if shown { "Show a layer" } else { "Hide a layer" }, paint, Vec::new())
    }

    /// Makes the layer at `at` of `material`. What is painted in it stays.
    pub fn coat_material(&mut self, at: usize, material: &str) -> Result<(), String> {
        let mut paint = self.coat_layer(at)?;
        if paint.materials[at].name == material {
            return Ok(());
        }
        let was = std::mem::replace(&mut paint.materials[at].name, material.to_owned());
        self.coat_set("Material", paint, vec![[was, material.to_owned()]])
    }

    /// Takes the material off the layer at `at`: it is drawn plain. What is
    /// painted in it stays.
    pub fn coat_clear(&mut self, at: usize) -> Result<(), String> {
        let paint = self.coat_layer(at)?;
        match paint.find(PLAIN) {
            Some(other) if other != at => Err("another layer has no material already".into()),
            _ => self.coat_material(at, PLAIN),
        }
    }

    /// Changes how the layer at `at` lies or sounds, as one step called
    /// `name`.
    fn coat_change(&mut self, at: usize, name: &str, change: impl FnOnce(&mut Material)) -> Result<(), String> {
        let mut paint = self.coat_layer(at)?;
        let was = paint.materials[at].clone();
        change(&mut paint.materials[at]);
        if paint.materials[at] == was {
            return Ok(());
        }
        self.coat_set(name, paint, Vec::new())
    }

    /// Has the picture of the layer at `at` repeat about every `units`: a
    /// whole number of times in a square of ground, so its edges meet.
    pub fn coat_size(&mut self, at: usize, units: f32) -> Result<(), String> {
        let times = lay::times(units);
        self.coat_change(at, "Texture size", |m| m.times = (times > 1).then_some(times))
    }

    /// Turns the picture of the layer at `at` to the quarter turn nearest
    /// `degrees`.
    pub fn coat_turn(&mut self, at: usize, degrees: f32) -> Result<(), String> {
        let turns = (degrees / 90.0).round().rem_euclid(4.0) as u8;
        self.coat_change(at, "Turn a texture", |m| m.turns = turns)
    }

    /// Has the layer at `at` sound like `kind` underfoot, or with `None`
    /// like what it is a picture of.
    pub fn coat_sound(&mut self, at: usize, kind: Option<Kind>) -> Result<(), String> {
        self.coat_change(at, "Sounds like", |m| m.sounds = kind)
    }

    /// Lays the layer at `at` by `rule`, or by hand alone.
    pub fn coat_rule(&mut self, at: usize, rule: Option<Rule>) -> Result<(), String> {
        let mut paint = self.coat_layer(at)?;
        let old = paint.rules.iter().rposition(|r| r.material == at);
        match (old, rule) {
            (Some(k), Some(rule)) => paint.rules[k] = Rule { material: at, ..rule },
            (None, Some(rule)) => paint.rules.push(Rule { material: at, ..rule }),
            (_, None) => paint.rules.retain(|r| r.material != at),
        }
        self.coat_set("Lies on its own", paint, Vec::new())
    }

    /// Dresses the whole ground in `look`, from its own country's ground
    /// first. Answers what the look would use as well and nothing has.
    pub fn coat_look(&mut self, look: Look) -> Result<Vec<&'static str>, String> {
        self.desk_mut().terrain_ready()?;
        let Some(sheet) = self.terrain.sheet() else { return Ok(Vec::new()) };
        let dress = look.dress(sheet.ground(), &look.offers()).map_err(|e| e.to_string())?;
        self.coat_set("Look", dress.paint.paint, dress.paint.swap)?;
        Ok(dress.missing.into_iter().map(ground_edit::Kind::words).collect())
    }

}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Picks `id` of the palettes for the brush, or takes it out. A thing
    /// of another map comes in with what it needs (`App::bring_named`); a
    /// rock is cut from its level when it is built in (`app::rocks`).
    pub fn paint_pick(&mut self, id: &str, on: bool) -> Result<(), String> {
        if !on {
            self.terrain.picked.ids.retain(|have| have != id);
            self.terrain.picked.found = None;
            return Ok(());
        }
        if self.terrain.picked.ids.iter().any(|have| have == id) {
            return Ok(());
        }
        if self.terrain.picked.ids.len() >= THINGS {
            return Err(format!("the brush lays up to {THINGS} things at once"));
        }
        if !is_rock(id) {
            self.bring_named(id)?;
        }
        self.paint_piece(id)?;
        self.terrain.picked.ids.push(id.to_owned());
        self.terrain.picked.found = None;
        Ok(())
    }

    fn paint_piece(&mut self, id: &str) -> Result<(Item, Piece), String> {
        let item = if is_rock(id) { self.rock_item(id)? } else { self.brush_item(self.placing_tag(id)?)? };
        let radius = self.thing_radius(&item);
        Ok((item, Piece { radius, ..Piece::default() }))
    }

    /// The picked things as the brush's pieces, found again when the level
    /// changed: a stroke may have given one of them its place in a palette.
    /// One the level no longer holds is no longer picked.
    pub(crate) fn paint_pieces(&mut self) {
        let now = Some((self.session.world_rev(), self.session.placement_rev()));
        if self.terrain.picked.found == now || self.place_tools.scatter.brush.painting() {
            return;
        }
        self.sync_tags();
        let mut picked = std::mem::take(&mut self.terrain.picked);
        let mut pieces = Vec::new();
        picked.ids.retain(|id| self.paint_piece(id).map(|p| pieces.push(p)).is_ok());
        picked.found = now;
        self.terrain.picked = picked;
        // With nothing picked a drag lays nothing: without this the brush
        // would lay the Scatter section's own item.
        let erase = self.place_tools.scatter.brush.erase;
        self.place_tools.scatter.armed = (erase || !pieces.is_empty()) && self.paints_things();
        let brush: &mut BrushTool = &mut self.place_tools.scatter.brush;
        brush.pieces = pieces;
        let plants = self.paints_plants();
        self.usual_room_for(plants);
    }

    /// Whether the brush lays nothing but plants.
    pub fn paints_plants(&self) -> bool {
        let pieces = &self.place_tools.scatter.brush.pieces;
        !pieces.is_empty() && pieces.iter().all(|(item, _)| self.desk().plant_set(item).is_some())
    }

    /// The usual room for plants or for the rest, unless the person changed
    /// it from the usual.
    fn usual_room_for(&mut self, plants: bool) {
        let scatter = &mut self.place_tools.scatter;
        if (scatter.density, scatter.spec.spacing) == usual_room(!plants) {
            (scatter.density, scatter.spec.spacing) = usual_room(plants);
        }
    }

    /// Takes the eraser of plants up, or the brush again.
    pub fn paint_eraser(&mut self, on: bool) {
        let brush = &mut self.place_tools.scatter.brush;
        brush.put_away();
        brush.erase = on;
        self.terrain.picked.stale();
        self.paint_pieces();
    }

    /// The brush of things goes back to the Scatter section as it was.
    pub(super) fn paint_things_away(&mut self) {
        let scatter = &mut self.place_tools.scatter;
        scatter.armed = false;
        scatter.brush.put_away();
        scatter.brush.erase = false;
        self.usual_room_for(false);
    }
}

#[cfg(test)]
mod tests {
    use ground_edit::{By, When};
    use scenario_edit::BlockKind;

    use super::super::sheet::Recipe;
    use super::*;
    use crate::app::shell_tests::{Temp, level_app};

    fn on_ground(t: &Temp) -> App {
        let mut app = level_app(&t.0);
        app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: Vec::new(), pools: Vec::new() }).unwrap();
        for _ in 0..200 {
            app.desk_mut().terrain_tick();
        }
        assert!(app.terrain.sheet().is_some());
        app
    }

    fn names(app: &App) -> Vec<String> {
        app.coat().unwrap().materials.iter().map(|m| m.name.clone()).collect()
    }

    fn steep() -> Rule {
        Rule::new(0, vec![When { by: By::Slope, from: Some(30.0), to: None, soft: 4.0 }])
    }

    #[test]
    fn the_first_layer_is_the_whole_ground_and_the_rest_lie_over_it() {
        let t = Temp::new("coat-layers");
        let mut app = on_ground(&t);
        for name in ["starter/grass", "starter/dirt", "starter/rock", "starter/sand"] {
            app.coat_add(name).unwrap();
        }
        assert_eq!(names(&app), ["starter/grass", "starter/dirt", "starter/rock", "starter/sand"]);
        assert_eq!(app.terrain.layer, 3, "the new one is picked");
        assert!(app.coat_add("starter/snow").unwrap_err().contains("4 layers"));
        assert!(app.coat_material(1, "starter/rock").is_err(), "a material is there once");
        app.coat_rule(2, Some(steep())).unwrap();
        app.coat_remove(1).unwrap();
        assert_eq!(names(&app), ["starter/grass", "starter/rock", "starter/sand"]);
        let paint = app.coat().unwrap();
        assert!(rule_of(paint, 1).is_some(), "the rule went with its layer");
        assert!(rule_of(paint, 2).is_none());
        assert_eq!(app.terrain.layer, 2);
        app.desk_mut().terrain_undo_redo(true);
        assert_eq!(names(&app).len(), 4);
    }

    #[test]
    fn a_layer_is_hidden_changed_and_let_lie_by_hand_again() {
        let t = Temp::new("coat-change");
        let mut app = on_ground(&t);
        app.coat_add("starter/grass").unwrap();
        app.coat_add("starter/dirt").unwrap();
        app.coat_show(1, false).unwrap();
        assert!(!app.coat().unwrap().materials[1].shown);
        assert!(app.coat_show(0, false).is_err(), "something has to show");
        app.coat_material(1, "starter/sand").unwrap();
        assert_eq!(names(&app)[1], "starter/sand");
        app.coat_rule(1, Some(steep())).unwrap();
        app.coat_rule(1, Some(Rule { strength: 0.5, ..steep() })).unwrap();
        assert_eq!(app.coat().unwrap().rules.len(), 1, "a layer has one rule here");
        app.coat_rule(1, None).unwrap();
        assert!(app.coat().unwrap().rules.is_empty());
        app.coat_remove(1).unwrap();
        assert!(app.coat_remove(0).is_err());
        assert!(app.coat_remove(7).unwrap_err().contains("no layer 8"));
    }

    #[test]
    fn a_layers_size_turn_and_sound_are_a_step_each_and_stay_with_another_material() {
        let t = Temp::new("coat-lie");
        let mut app = on_ground(&t);
        app.coat_add("ground/coagulation_grass").unwrap();
        app.coat_add("starter/dirt").unwrap();
        app.coat_size(0, 4.2).unwrap();
        app.coat_turn(0, 100.0).unwrap();
        app.coat_sound(0, Some(Kind::Snow)).unwrap();
        let layer = |app: &App| app.coat().unwrap().materials[0].clone();
        assert_eq!((layer(&app).times, layer(&app).turns, layer(&app).sounds), (Some(4), 1, Some(Kind::Snow)));
        assert_eq!(layer(&app).drawn(), "ground/coagulation_grass?times=4&turns=1");
        app.coat_size(0, 3.9).unwrap();
        app.desk_mut().terrain_undo_redo(true);
        assert_eq!((layer(&app).turns, layer(&app).sounds), (1, None), "the same size again is no step");
        app.coat_clear(0).unwrap();
        assert_eq!((names(&app)[0].as_str(), layer(&app).drawn().as_str(), layer(&app).turns), ("dev", "dev", 1));
        assert!(app.coat_clear(1).is_err(), "one layer at most has none");
        app.desk_mut().terrain_undo_redo(true);
        assert_eq!(names(&app)[0], "ground/coagulation_grass");
        app.coat_size(0, 16.0).unwrap();
        assert_eq!(layer(&app).times, None);
        assert_eq!([usual_sound("ground/coagulation_grass"), usual_sound("dev")], [Kind::Grass, Kind::Rock]);
    }

    #[test]
    fn the_brush_lays_what_is_picked_and_only_what_the_level_holds() {
        let t = Temp::new("coat-things");
        let mut app = level_app(&t.0);
        app.sync_tags();
        let listed = app.session.scenario().unwrap().block(BlockKind::Weapons).palette[0].id;
        let id = format!("tag:weap:{}", app.tags.tag(listed).unwrap().name);
        app.paint_pick(&id, true).unwrap();
        app.paint_pick(&id, true).unwrap();
        assert!(app.paint_pick("tag:weap:objects\\nothing", true).unwrap_err().contains("nothing is not in this level"));
        app.paint_pieces();
        assert_eq!(app.terrain.picked.ids, [id.clone()], "picked once");
        let pieces = &app.place_tools.scatter.brush.pieces;
        assert_eq!((pieces.len(), pieces[0].0.block), (1, BlockKind::Weapons));
        app.paint_pick(&id, false).unwrap();
        app.paint_pieces();
        assert!(app.place_tools.scatter.brush.pieces.is_empty());
        assert!(!app.place_tools.scatter.armed, "with nothing picked a drag lays nothing");
    }

    #[test]
    fn a_ground_is_offered_ground_and_cliffs_and_no_plants() {
        let app = App::new();
        assert!(app.coat_offers().iter().any(|n| material_words(n) == "Coagulation grass"));
        for name in app.coat_offers() {
            assert!(name.starts_with("ground/") || name.starts_with("starter/forerunner_"), "{name}");
        }
    }

    #[test]
    fn a_material_is_called_by_the_end_of_its_path() {
        assert_eq!(material_words("shad:scenarios\\shaders\\wet_sand"), "Wet sand");
        assert_eq!(material_words("starter/grass"), "Grass");
        assert_eq!(material_words("dev"), "Dev");
    }
}
