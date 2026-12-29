//! How the picked light shines, and what the next one is made with.

use scenario_edit::BlockKind;

use crate::app::light_hand::placement;
use crate::app::lighting::{self, Bake, Edit, LightKind, Row};
use crate::app::map_pack::Picture;
use crate::app::new_light::{Flicker, PRESETS, SPHERE, STYLES, Spec};
use crate::app::{Action, tag_api};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{self, Change, TextField};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::model::parts::{Names, Picking};
use crate::ui::screens::world::properties::shown;
use crate::ui::screens::world::{land, swatch};
use crate::ui::shell::Cx;

const LIGHT: BlockKind = BlockKind::LightFixtures;
const UNITS: &str = "units";
const TIMES: &str = "\u{d7}";
/// What a light lights, by when it is drawn.
const LIGHTS: [(Bake, &str); 3] = [(Bake::Both, "Moving things and the level"), (Bake::Dynamic, "Moving things"), (Bake::Baked, "The level, once baked")];

fn lights_words(bake: Bake) -> &'static str {
    LIGHTS.iter().find(|l| l.0 == bake).map_or("", |l| l.1)
}

/// A light's numbers, whoever's they are. None is one it does not have.
struct Numbers {
    colour: Option<[f32; 3]>,
    strength: Option<f32>,
    reach: Option<f32>,
    fades: Option<f32>,
    cone: Option<f32>,
}

impl Numbers {
    /// Draws them. The one that was changed.
    fn draw(&mut self, cx: &Cx<'_, '_>, note: &str, sun: bool) -> Option<Edit> {
        let ui = cx.ui;
        let mut edit = Edit::default();
        if let Some(c) = &mut self.colour {
            let tip = Tip::new("Colour", "The colour of its light").note(note);
            let mut moved = false;
            land::property(ui, "light-colour", tip, None, |w| moved = field::colour(ui, "light-colour", tip, c, w, Change::None, None));
            edit.colour = moved.then_some(*c);
        }
        let number = |id: &'static str, name: &'static str, does: &'static str, value: &mut Option<f32>, ends: [f32; 2], step: f32, unit: &'static str| {
            let v = value.as_mut()?;
            let decimals = if step >= 0.1 { 1 } else { 2 };
            land::number(ui, id, Tip::new(name, does).note(note), *v, v, |n| n.ends(ends).step(step, decimals).unit(unit)).then_some(*v)
        };
        let most = if sun { 4.0 } else { 20.0 };
        edit.intensity = number("light-strength", "Strength", "How bright it is", &mut self.strength, [0.0, most], 0.01, TIMES);
        edit.radius = number("light-reach", "Reaches", "How far its light goes", &mut self.reach, [0.05, 200.0], 0.05, UNITS);
        edit.falloff = number("light-fades", "Fades from", "How far off it begins to fade", &mut self.fades, [0.0, 200.0], 0.05, UNITS);
        edit.cone = number("light-cone", "Cone", "How wide it opens", &mut self.cone, [1.0, 179.0], 0.5, "\u{b0}");
        (!edit.is_empty()).then_some(edit)
    }
}

/// A wall with `spec`'s light on it, for the picture of a kind of light.
fn picture(spec: &Spec) -> Picture {
    const WALL: f32 = 0.22;
    const NIGHT: f32 = 0.006;
    let spot = spec.shape != SPHERE;
    let half = (spec.cone * 0.5).to_radians().tan().max(0.05);
    // A brighter one is seen brighter, without all of the rest going black.
    let bright = spec.brightness.max(0.05).sqrt();
    swatch::paint(|x, y| {
        let (dx, dy) = ((x - 0.5) * 1.7, if spot { y - 0.08 } else { y - 0.45 });
        let far = dx.hypot(dy);
        let mut lit = (1.0 - far / 0.95).max(0.0).powi(2);
        if spot {
            let out = if dy > 0.0 { (dx / dy).abs() / half } else { 9.0 };
            lit = (1.0 - dy / 1.1).max(0.0) * (1.0 - ((out - 0.75) / 0.35).clamp(0.0, 1.0)) * if dy > 0.0 { 1.0 } else { 0.0 };
        }
        let lamp = (1.0 - far / 0.07).clamp(0.0, 1.0);
        spec.colour.map(|c| NIGHT + c * (lit * WALL * 2.5 * bright + lamp * 1.5))
    })
}

/// The tag fields of the picked light, and the kinds of light to begin with.
pub(super) struct Looks {
    tag: Picking,
    pattern: Picking,
    flare: Picking,
    like: Picking,
    kinds: swatch::Made<Spec>,
    presets_open: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            tag: Picking::default(),
            pattern: Picking::default(),
            flare: Picking::default(),
            like: Picking::default(),
            kinds: swatch::Made::new("light-kind-"),
            presets_open: false,
        }
    }
}

/// A change of `row`'s look. A drag of one number is one step of Undo.
fn edit(cx: &mut Cx<'_, '_>, row: &Row, edit: &Edit) {
    let held = cx.ui.is_mouse_down(dear_imgui_rs::MouseButton::Left);
    cx.app.light_edit(&row.id, edit, held);
}

/// Who else a change of its look is for.
fn shared(row: &Row) -> &'static str {
    if row.placed > 1 { "Every light that uses its tag changes with it" } else { "" }
}

/// Its name: a placed light's own to type, any other's as it comes.
fn name(cx: &mut Cx<'_, '_>, row: &Row) {
    let ui = cx.ui;
    let tip = Tip::new("Name", "The light’s name in Level. Clear it to go by its tag");
    let place = row.placement.filter(|_| row.kind() == LightKind::Placed);
    let Some((index, mut own)) = place.zip(cx.app.session.scenario()).filter(|(_, s)| {
            let def = s.block(LIGHT).def;
            def.object_type.is_some() && def.field("name index").is_some()
        })
        .map(|(i, s)| (i, tag_api::placement_name(s, LIGHT, i).unwrap_or_default().to_owned()))
    else {
        return shown(ui, "light-name", Tip::new("Name", "The light’s name in Level"), &row.name);
    };
    let _entry = ui.push_id(&format!("{}-{index}", cx.app.session.world_rev()));
    let mut typed = false;
    land::property(ui, "light-name", tip, None, |w| {
        typed = TextField::new("light-name", tip, &row.name, w).on_return().select_all().show(ui, &mut own);
    });
    if typed {
        let new = own.trim();
        cx.actions.push(Action::NameObject { block: LIGHT, index, name: (!new.is_empty()).then(|| new.to_owned()) });
    }
}

impl Looks {
    /// Which light it is.
    pub(super) fn which(&mut self, cx: &mut Cx<'_, '_>, row: &Row) {
        let ui = cx.ui;
        name(cx, row);
        let tip = Tip::new("Tag", "The light it is: its colour, how far it reaches and when it shines");
        if row.kind() == LightKind::Emitter || row.to_come {
            shown(ui, "light-tag", tip, row.tag.as_deref().unwrap_or(&row.source));
        } else if let Some(i) = row.placement.filter(|_| row.kind() == LightKind::Placed) {
            let now = row.tag.as_deref().unwrap_or_default();
            let mut hit = None;
            land::property(ui, "light-tag", tip, None, |w| {
                hit = self.tag.field(cx, Names { id: "light-tag", tip, now, takes: &["ligh"], off: None }, w);
            });
            match hit {
                Some(Some(tag)) => {
                    let done = lighting::give_tag(cx.app, i, &tag);
                    super::told(cx.app, done);
                }
                Some(None) => cx.app.info("A light is always one of a tag. Remove it to have none here"),
                None => {}
            }
        } else {
            shown(ui, "light-tag", tip, row.tag.as_deref().unwrap_or(&row.source));
        }
        if row.to_come {
            land::say(ui, Level::Info, "Its tag is the level's own: a game has it the next time it loads the level");
        }
    }

    pub(super) fn numbers(&mut self, cx: &mut Cx<'_, '_>, row: &Row) {
        let sun = row.kind() == LightKind::Sun;
        let mut n = Numbers {
            colour: row.colour,
            strength: row.intensity,
            reach: row.radius.filter(|_| !sun),
            fades: row.falloff.filter(|_| !sun && row.cone.is_some()),
            cone: row.cone.filter(|_| !sun),
        };
        if let Some(e) = n.draw(cx, shared(row), sun) {
            edit(cx, row, &e);
        }
        if sun {
            return;
        }
        if row.cone.is_none() && row.shape.as_deref() == Some("sphere") {
            let tip = Tip::new("Fades from", "A point light fades all the way from its middle to where it reaches. Only one with a cone keeps a distance of its own");
            shown(cx.ui, "light-fades-all", tip, "Its middle");
            shown(cx.ui, "light-no-cone", Tip::new("Cone", "A point light shines in all directions"), "No cone");
        }
        let tip = Tip::new("Pattern", "A picture its light shines through, as a window's bars").note(shared(row));
        if let Some(to) = picked(cx, &mut self.pattern, "light-pattern", tip, row.gel.as_deref(), "bitm") {
            edit(cx, row, &Edit { gel: Some(to), ..Edit::default() });
        }
    }

    pub(super) fn flare(&mut self, cx: &mut Cx<'_, '_>, row: &Row) {
        let tip = Tip::new("Flare", "The glints a camera sees when it looks at the light").note(shared(row));
        if let Some(to) = picked(cx, &mut self.flare, "light-flare-tag", tip, row.flare.as_deref(), "lens") {
            edit(cx, row, &Edit { flare: Some(to), ..Edit::default() });
        }
    }

    /// What a press on the picture puts down.
    pub(super) fn next(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(why) = cx.app.light_next_off() {
            land::say(ui, Level::Info, why);
        }
        let like = cx.app.lighting_tool.next.like.clone();
        let tip = Tip::new("Same as", "Uses a light the level has. With none, the new one gets a look of its own");
        if let Some(to) = picked(cx, &mut self.like, "light-like", tip, like.as_deref(), "ligh") {
            cx.app.lighting_tool.next.like = to;
        }
        if cx.app.light_next_off().is_some() {
            return;
        }
        let next = &cx.app.lighting_tool.next;
        let hint = if next.spot && next.like.is_none() { "Click what the new spot should light." } else { "Click the picture to place a light." };
        land::say(ui, Level::Info, hint);
        if next.like.is_some() {
            return;
        }
        let spec = *next.spec();
        if let Some(to) = next_numbers(cx, spec) {
            cx.app.lighting_tool.next.set(to);
        }
        form::band(ui, "light-presets", "Light presets", "", &mut self.presets_open);
        if !self.presets_open {
            return;
        }
        let mut pictures = Vec::new();
        for p in PRESETS {
            pictures.push(self.kinds.show(cx, p.name, &p.spec, picture));
        }
        let ids: Vec<String> = PRESETS.iter().map(|p| format!("light-kind-{}", p.name)).collect();
        let cards: Vec<Card<'_>> = PRESETS
            .iter()
            .zip(&ids)
            .zip(pictures)
            .map(|((p, id), picture)| Card { id, tip: Tip::new(p.label, p.place), note: "", picture, icon: Icon::Light, selected: p.spec == spec, off: None })
            .collect();
        if let Some(n) = swatch::cards(ui, &cards) {
            cx.app.lighting_tool.next.set(PRESETS[n].spec);
        }
    }
}

pub(super) fn actions(cx: &mut Cx<'_, '_>, row: &Row) {
    let ui = cx.ui;
    let mut go = false;
    let mut place = false;
    land::action_row(ui, |w, buttons| {
        let half = land::half(w);
        let off = row.position.is_none().then_some("It has no place in the level");
        go = buttons.show(Button::new("light-go", "Go to it", "Brings the camera round to it").width(half).off(off));
        if row.kind() == LightKind::Tag {
            place = buttons.show(Button::new("light-place", "Put one down", "The next press on the picture puts this light there").width(half));
        }
    });
    if go {
        let done = lighting::frame(cx.app, row);
        super::told(cx.app, done);
    }
    if place {
        cx.app.lighting_tool.next.like = row.tag.clone();
        cx.app.light_pick(None);
    }
}

/// The field of a tag that may be none. What it was changed to.
fn picked(cx: &mut Cx<'_, '_>, picking: &mut Picking, id: &str, tip: Tip<'_>, now: Option<&str>, class: &str) -> Option<Option<String>> {
    let ui = cx.ui;
    let mut hit = None;
    land::property(ui, id, tip, None, |w| hit = picking.field(cx, Names { id, tip, now: now.unwrap_or_default(), takes: &[class], off: None }, w));
    hit
}

/// The numbers of the next light, when one was changed.
fn next_numbers(cx: &Cx<'_, '_>, spec: Spec) -> Option<Spec> {
    let ui = cx.ui;
    let spot = spec.shape != SPHERE;
    let mut to = spec;
    let mut n = Numbers {
        colour: Some(spec.colour),
        strength: Some(spec.brightness),
        reach: Some(spec.reach),
        fades: spot.then_some(spec.falloff),
        cone: spot.then_some(spec.cone),
    };
    if n.draw(cx, "", false).is_some() {
        to.colour = n.colour.unwrap_or(to.colour).map(|c| c.clamp(0.0, 1.0));
        to.brightness = n.strength.unwrap_or(to.brightness);
        to.reach = n.reach.unwrap_or(to.reach);
        to.falloff = n.fades.unwrap_or(to.falloff).min(to.reach);
        to.cone = n.cone.unwrap_or(to.cone);
    }
    let on = LIGHTS.iter().position(|l| l.0 == spec.bake).unwrap_or(0);
    let tip = Tip::new("Lights", "What it lights. The level itself is lit by it once it is baked, unless it lights moving things alone");
    if let Some(n) = land::choice(ui, "light-lights", tip, &LIGHTS.map(|l| l.1), on).filter(|n| *n != on) {
        to.bake = LIGHTS[n].0;
    }
    let mut words = vec!["Steady"];
    words.extend(STYLES.iter().map(|s| s.label));
    let on = spec.flicker.map_or(0, |f| 1 + STYLES.iter().position(|s| s == f.style).unwrap_or(0));
    if let Some(n) = land::one_of(ui, "light-flicker", Tip::new("Flicker", "How its brightness changes"), &words, on) {
        to.flicker = n.checked_sub(1).map(|n| match spec.flicker {
            Some(f) => Flicker { style: &STYLES[n], ..f },
            None => Flicker { style: &STYLES[n], hertz: 1.0, low: 0.4, high: 1.0 },
        });
    }
    if let Some(f) = &mut to.flicker {
        let tip = Tip::new("How often", "How many times a second it goes round");
        land::number(ui, "light-flicker-speed", tip, f.hertz, &mut f.hertz, |n| n.ends([0.02, 30.0]).step(0.02, 2).unit("a second"));
        let tip = Tip::new("Between", "The parts of its strength it goes between");
        let mut ends = [f.low, f.high];
        if land::pair(ui, "light-flicker-ends", tip, &mut ends) {
            (f.low, f.high) = (ends[0].max(0.0), ends[1].max(ends[0]).max(0.0));
        }
    }
    let tip = "Things it lights throw shadows of its light";
    land::tick(ui, "light-shadow", "Shadows", "Throws them", tip, &mut to.shadow);
    (to != spec).then_some(to)
}

/// What it lights, and whether it flickers.
pub(super) fn shines(cx: &mut Cx<'_, '_>, row: &Row) {
    let ui = cx.ui;
    if let Some(bake) = row.bake {
        let on = LIGHTS.iter().position(|l| l.0 == bake).unwrap_or(0);
        let tip = Tip::new("Lights", "What it lights. What is baked does not move or change while the level is played");
        if let Some(n) = land::one_of(ui, "light-lights", tip, &LIGHTS.map(|l| l.1), on) {
            // One light's own where it is placed, its tag's else.
            cx.app.light_edit(&row.id, &Edit { bake: Some(LIGHTS[n].0), ..Edit::default() }, false);
        }
    }
    let flickers = row.flicker == Some(true);
    let does = "How its brightness or its colour changes";
    shown(ui, "light-flicker", Tip::new("Flicker", does), if flickers { "It changes, as its tag says" } else { "Steady" });
    if flickers {
        let mut steady = false;
        land::action_row(ui, |w, buttons| steady = buttons.show(Button::new("light-steady", "Make it steady", "Takes the change out of its tag").width(land::half(w))));
        if steady {
            cx.app.light_edit(&row.id, &Edit { flicker: Some(false), ..Edit::default() }, false);
        }
    }
}

/// The words at the right of a light in the list.
pub(super) fn note(row: &Row) -> String {
    let strength = row.intensity.map(|i| format!("{i:.2}{TIMES}"));
    let lights = row.bake.filter(|_| row.kind() == LightKind::Placed).map(|b| if b == Bake::Baked { "baked" } else { "" }).filter(|w| !w.is_empty());
    [strength.as_deref(), lights].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Its tooltip in the list.
pub(super) fn does(row: &Row) -> String {
    match (row.placement.is_some() && placement(&row.id).is_some(), row.bake) {
        (true, Some(b)) => format!("{}. Lights {}", row.source, lights_words(b).to_lowercase()),
        _ => row.source.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_in_the_list_says_how_strong_it_is_and_if_it_waits_for_a_bake() {
        let row =
            Row { id: "placed:0".into(), kind: Some(LightKind::Placed), placement: Some(0), intensity: Some(2.0), bake: Some(Bake::Baked), ..Row::default() };
        assert_eq!(note(&row), "2.00\u{d7}, baked");
        assert_eq!(note(&Row { bake: Some(Bake::Both), ..row.clone() }), "2.00\u{d7}");
        assert!(does(&row).ends_with("Lights the level, once baked"));
    }

    #[test]
    fn the_picture_of_a_light_is_lit_where_it_shines() {
        let light = |p: &Picture, x: u32, y: u32| p.rgba[((y * p.width + x) * 4) as usize];
        let ball = picture(&Spec::plain(SPHERE));
        let (mid, low) = (ball.width / 2, ball.height - 4);
        assert!(light(&ball, mid, ball.height * 45 / 100) > light(&ball, 2, 2));
        let spot = picture(&Spec::plain(crate::app::new_light::FRUSTUM));
        assert!(light(&spot, mid, spot.height / 2) > light(&spot, 4, spot.height / 2), "beside its cone it is dark");
        assert!(light(&spot, mid, spot.height / 3) > light(&spot, mid, low));
    }
}
