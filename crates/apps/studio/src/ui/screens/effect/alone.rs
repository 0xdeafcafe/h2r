//! A particle, a decal, a flare or a light opened alone
//! (docs/apps/studio/design/effect.md): what is drawn of it, its one track,
//! and its values by name.

use effect_edit::{Kind, Line, Shape, keys, sample};
use map::{FourCC, TagId};
use tags::effects::function::Function;

use super::curve::{Curves, Did, Of};
use super::film;
use super::line::{OwnCurve, own_unit};
use super::plain::by_path;
use super::value::{STEPS, drawn};
use crate::app::effect_edit::{EffectAction, OWN_CURVES, own_carries};
use crate::app::fx::{self, Effect, Particle, Read, render};
use crate::app::{Action, App, NavAction};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::layout::Area;
use crate::ui::screens::parts::{Run, leaf, opens, words_in};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

const LIST_ROWS: usize = 12;
/// Places of a decal in the level before the rest are a count.
const PLACES: usize = 12;

/// A value to show: its path, what it is called and what it does.
type Say = (&'static str, &'static str, &'static str);

const DECAL: &[Say] = &[
    ("bitmap", "Picture", "What is seen on the wall"),
    ("radius", "Radius", "How far it goes from its middle, least and most"),
    ("lifetime_bounds", "Lasts", "Seconds before it starts to go, least and most"),
    ("decay_time_bounds", "Fades over", "Seconds it takes to go, least and most"),
    ("colour_lower", "Colour, from", "Each one has a colour between the two"),
    ("colour_upper", "Colour, to", "Each one has a colour between the two"),
];
const DECAL_MORE: &[Say] = &[
    ("max_overlapping", "Most in one place", "How many may lie over each other. None lets no decal be made"),
    ("radius_overlapping_rejection", "Keeps apart", "How near another may be, as a part of its radius"),
    ("next_decal", "Another with it", "A decal made in the same place"),
    ("maximum_sprite_extent", "Largest picture", "The most of the picture it draws, in points of the picture"),
    ("kind", "Kind", "What the numbers mean is not known"),
    ("layer", "Layer", "What the numbers mean is not known"),
];
const FLARE: &[Say] = &[
    ("bitmap", "Picture", "The light and its reflections are pictures of this"),
    ("falloff_angle", "Starts to go at", "How far to the side it is seen whole"),
    ("cutoff_angle", "Gone at", "How far to the side none of it is seen"),
    ("near_fade_distance", "Fades from", "Units away"),
    ("far_fade_distance", "Gone past", "Units away"),
    ("occlusion_radius", "Hidden by", "How big the light is to what comes in front of it"),
];
const FLARE_MORE: &[Say] = &[
    ("occlusion_offset_direction", "Its light is", "Which way the light is moved before the game looks for what is in front"),
    ("rotation_function", "Turns with", "What turns the picture"),
    ("rotation_function_scale", "Turns by", "Degrees"),
    ("corona_scale", "Stretched", "Across and up"),
    ("falloff_function", "Goes like", "The curve between seen whole and gone"),
    ("brightness_flags", "Options", "When it is left out"),
];
const REFLECTION: &[Say] = &[
    ("position", "At", "0 is at the light, 1 as far past the middle"),
    ("radius_bounds", "Radius", "By how bright the light is, least and most"),
    ("brightness_bounds", "Brightness", "By how bright the light is, least and most"),
    ("tint_colour", "Colour", "Coloured over the picture's own"),
    ("bitmap_index", "Which picture", "Of those in the bitmap"),
];
const LIGHT: &[Say] = &[
    ("kind", "Kind", "A ball of light, or a cone with a picture in it"),
    ("diffuse_colour_lower", "Colour, low", "While what it is on has no power"),
    ("diffuse_colour_upper", "Colour, full", "While what it is on has all its power"),
    ("specular_colour_lower", "Shine, low", "What shines back from smooth things"),
    ("specular_colour_upper", "Shine, full", "What shines back from smooth things"),
    ("brightness", "Brightness", "Least and most"),
    ("duration", "Lasts", "Seconds. Nought is for as long as it is there"),
];
const LIGHT_BALL: &[Say] = &[("radius", "Radius", "How far it reaches"), ("specular_radius", "Shine radius", "How far its shine reaches")];
const LIGHT_CONE: &[Say] = &[
    ("field_of_view", "How wide", "From one edge of the cone to the other"),
    ("near_width", "Width at the light", "Units"),
    ("falloff_distance", "Fades from", "Units away"),
    ("cutoff_distance", "Reaches", "Units away"),
    ("bitmap", "Picture in it", "What the light throws"),
];
const LIGHT_MORE: &[Say] = &[
    ("lens_flare", "Flare", "The flare that is seen when you look at it"),
    ("falloff_function", "Fades like", "How fast it goes with distance"),
    ("default_lightmap_setting", "Baked", "Whether the level's baked light has it"),
    ("illumination_fade", "Light left out", "How far away the game stops lighting with it"),
    ("shadow_fade", "Shadows left out", "How far away it stops casting them"),
    ("specular_fade", "Shine left out", "How far away its shine stops"),
];
const PARTICLE: &[Say] = &[
    ("shader_template", "Drawn as", "How its picture is laid over what is behind it"),
    ("first_sequence", "First picture", "Of the sets of pictures in the bitmap"),
    ("sequence_count", "How many sets", "Each particle has one of them"),
    ("collision_effect", "When it hits", "What plays where it meets something"),
    ("death_effect", "When it ends", "What plays where it goes"),
];

/// What a particle's own curve does, by its field.
fn curve_says(field: &str) -> (&'static str, &'static str) {
    match field {
        "color" => ("Colour", "Over its life"),
        "alpha" => ("Opacity", "Over its life"),
        "size" => ("Size", "In units, over its life"),
        "rotation" => ("Turned", "In whole turns, over its life"),
        _ => ("Picture", "Which of its pictures it has, from the first to the last"),
    }
}

/// One of a particle's own curves.
pub(super) struct Own {
    pub field: &'static str,
    shape: Shape,
    line: Line,
    /// What it was, for one that was changed.
    pub was: Option<Function>,
}

/// The tag in front, read.
pub(super) struct Alone {
    pub tag: TagId,
    pub read: Result<Read, String>,
    pub name: String,
    pub own: Vec<Own>,
}

impl Alone {
    pub(super) fn read(app: &App, tag: TagId) -> Self {
        let doc = app.shown_tags();
        let read = fx::read(doc, tag);
        let own = match &read {
            Ok(Read::Particle(p)) => {
                let before = app.own_curves_before(tag);
                OWN_CURVES.iter().filter_map(|(field, at)| own(p, field, *at, &before)).collect()
            }
            _ => Vec::new(),
        };
        Self { tag, read, name: doc.tag(tag).map_or_else(String::new, |t| leaf(&t.name).to_owned()), own }
    }

    pub(super) fn kind(&self) -> Kind {
        match self.read {
            Ok(Read::Decal(_)) => Kind::Decal,
            Ok(Read::Lens(_)) => Kind::Flare,
            Ok(Read::Light(_)) => Kind::Light,
            _ => Kind::Particles,
        }
    }

    /// How long the clock runs for it.
    pub(super) fn length(&self, side: &AloneSide) -> f32 {
        let long = match (&self.read, side.within()) {
            (_, Some(e)) => e.length(),
            (Ok(Read::Decal(d)), _) => (d.lifetime[0] + d.lifetime[1] + d.decay[0] + d.decay[1]) * 0.5,
            (Ok(Read::Light(l)), _) if l.duration > 0.0 => l.duration,
            _ => render::picture::ALONE_LIFE,
        };
        if long.is_finite() { long.max(0.1) } else { 1.0 }
    }

    pub(super) fn picture<'a>(&'a self, side: &'a AloneSide) -> Option<film::Of<'a>> {
        Some(match (self.read.as_ref().ok()?, side.within()) {
            (_, Some(e)) => film::Of::Within(e),
            (Read::Particle(p), None) => film::Of::Particle(self.tag, p),
            (Read::Decal(d), _) => film::Of::Decal(d),
            (Read::Lens(l), _) => film::Of::Lens(l),
            (Read::Light(l), _) => film::Of::Light(l),
            (Read::Effect(_) | Read::Sky(_), _) => return None,
        })
    }

    pub(super) fn curves(&self) -> Vec<OwnCurve<'_>> {
        self.own.iter().map(|o| OwnCurve { field: o.field, label: curve_says(o.field).0, shape: &o.shape, line: &o.line }).collect()
    }
}

/// The curve `field` of a particle, and what it was in the last of the
/// states `before` that has it another way.
fn own(p: &Particle, field: &'static str, at: u32, before: &[Vec<(&'static str, Function)>]) -> Option<Own> {
    let f = p.prop(at)?.function.as_ref().ok()?;
    let carries = own_carries(field);
    let mut states = before.iter().filter_map(|all| all.iter().find(|(name, _)| *name == field));
    let was = states.find(|(_, was)| was.to_bytes() != f.to_bytes()).map(|(_, was)| was.clone());
    Some(Own { field, shape: keys(f, carries), line: sample(f, carries, STEPS), was })
}

/// The pane beside it, and which effect a particle is seen in.
pub(super) struct AloneSide {
    curves: Curves,
    run: Run,
    pick: Pick,
    open: [bool; 4],
    /// The effects of the level that have it, once they were asked for.
    uses: Option<Vec<(TagId, String)>>,
    within: Option<(TagId, u64, Option<Effect>)>,
}

impl Default for AloneSide {
    fn default() -> Self {
        Self { curves: Curves::default(), run: Run::default(), pick: Pick::default(), open: [true, true, false, true], uses: None, within: None }
    }
}

impl AloneSide {
    pub(super) fn clear(&mut self) {
        (self.uses, self.within) = (None, None);
    }

    fn within(&self) -> Option<&Effect> {
        self.within.as_ref().and_then(|(_, _, e)| e.as_ref())
    }

    /// Reads the effect it is seen in again when the tags are others.
    pub(super) fn follow(&mut self, app: &App) {
        let doc = app.shown_tags();
        if let Some((effect, rev, read)) = &mut self.within
            && *rev != doc.rev()
        {
            (*rev, *read) = (doc.rev(), effect_of(app, *effect));
        }
    }

    /// Which effect a particle is seen in, `width` wide at the cursor.
    /// Whether another was picked.
    pub(super) fn played_in(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, width: f32) -> bool {
        let ui = cx.ui;
        let doc = cx.app.shown_tags();
        let now = self.within.as_ref().map(|(id, ..)| *id);
        let shown = now.and_then(|id| doc.tag(id)).map_or("Alone, one life", |t| leaf(&t.name)).to_owned();
        let tip = Tip::new("Seen in", "Alone from birth to death, or in an effect of the level that has it");
        let mut to = None;
        let uses = &mut self.uses;
        Combo::new("effect-within", tip, &shown, width).bar().icon(Icon::Effect).list(ui, || {
            if MenuRow::new("effect-within-none", "Alone, one life").does("Side by side, from birth at the left to death").check(now.is_none()).show(ui) {
                to = Some(None);
            }
            // Every effect of the level is read for it, so not before it is asked for.
            let uses = uses.get_or_insert_with(|| used_by(cx.app, tag));
            menu::group(ui, "Effects that have it");
            let rows = uses.len().clamp(1, LIST_ROWS);
            let list = Area::here(ui, [size::ADD_MENU_MIN, rows as f32 * size::dialog_row()]);
            list.scroll(ui, "##effect-within-rows", |column| {
                column.put(|_| {
                    if uses.is_empty() {
                        menu::group(ui, "None in this level");
                    }
                    for (id, name) in uses.iter() {
                        if MenuRow::new(&format!("effect-within-{:x}", id.0), leaf(name)).does(name).icon(Icon::Effect).check(now == Some(*id)).show(ui) {
                            to = Some(Some(*id));
                        }
                    }
                });
            });
            if to.is_some() {
                ui.close_current_popup();
            }
        });
        let Some(to) = to else { return false };
        self.within = to.map(|id| (id, doc.rev(), effect_of(cx.app, id)));
        true
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, alone: &Alone) {
        let ui = cx.ui;
        self.run.settle(ui);
        self.curves.settle(ui);
        let tag = alone.tag;
        match &alone.read {
            Err(why) => words_in(ui, why),
            Ok(Read::Particle(p)) => {
                if opens(ui, "effect-life", "Over its life", "", &mut self.open[0]) {
                    self.own(cx, alone);
                }
                if opens(ui, "effect-pictures", "Pictures and values", "", &mut self.open[1]) {
                    for x in &p.parameters {
                        let part = match x {
                            x if x.bitmap != TagId::NULL => "bitmap",
                            x if x.colour != [0.0; 3] => "color",
                            _ => "value",
                        };
                        by_path(cx, tag, &mut self.pick, &format!("parameters[{}].{part}", x.index), &super::plain::said(&x.name), "What its picture is drawn from");
                    }
                }
                self.say(cx, tag, "effect-particle", "The particle", PARTICLE, 3);
                if !p.systems.is_empty() {
                    words_in(ui, &format!("It sends out {} of its own. The form has their values", crate::app::frame::plural(p.systems.len(), "system", "systems")));
                }
            }
            Ok(Read::Decal(_)) => {
                self.say(cx, tag, "effect-decal", "Decal", DECAL, 0);
                self.say(cx, tag, "effect-more", "More", DECAL_MORE, 2);
                self.places(cx, tag);
            }
            Ok(Read::Lens(l)) => {
                self.say(cx, tag, "effect-flare", "Flare", FLARE, 0);
                self.say(cx, tag, "effect-more", "More", FLARE_MORE, 2);
                for r in &l.reflections {
                    if opens(ui, &format!("effect-reflection-{}", r.index), &format!("Reflection {}", r.index + 1), "", &mut self.open[1]) {
                        for (path, words, does) in REFLECTION {
                            by_path(cx, tag, &mut self.pick, &format!("reflections[{}].{path}", r.index), words, does);
                        }
                    }
                }
            }
            Ok(Read::Light(l)) => {
                self.say(cx, tag, "effect-light", "Light", LIGHT, 0);
                self.say(cx, tag, "effect-reach", "Reach", if l.kind == 0 { LIGHT_BALL } else { LIGHT_CONE }, 1);
                self.say(cx, tag, "effect-more", "More", LIGHT_MORE, 2);
            }
            Ok(_) => {}
        }
    }

    /// A band of values by name.
    fn say(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, id: &str, words: &str, rows: &[Say], n: usize) {
        if opens(cx.ui, id, words, "", &mut self.open[n]) {
            for (path, words, does) in rows {
                by_path(cx, tag, &mut self.pick, path, words, does);
            }
        }
    }

    fn own(&mut self, cx: &mut Cx<'_, '_>, alone: &Alone) {
        let off = cx.app.shown_tags().refusal(alone.tag);
        for own in &alone.own {
            let (words, does) = curve_says(own.field);
            let id = format!("effect-own-{}", own.field);
            let (tag, field, unit) = (alone.tag, own.field, own_unit(own.field));
            let was = own.was.as_ref().map(|f| {
                let carries = own_carries(field);
                drawn(&keys(f, carries), &sample(f, carries, STEPS), unit, None).shown
            });
            let of = Of { id: &id, tip: Tip::new(words, does), shape: &own.shape, line: &own.line, unit, drive: None, off, was: was.as_deref(), wide: false };
            match (self.curves.row(cx.ui, &mut self.run, &of), &own.was) {
                (Some(Did::Shape(shape, run)), _) => cx.actions.push(Action::Effect(EffectAction::Curve { tag, field, shape, run })),
                (Some(Did::Back), Some(was)) => cx.actions.push(Action::Effect(EffectAction::CurveBack { tag, field, bytes: was.to_bytes() })),
                _ => {}
            }
        }
    }

    /// Where the level has a decal of its own.
    fn places(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        if cx.app.browsing().is_some() {
            return;
        }
        let ui = cx.ui;
        let here: Vec<_> = fx::level_decals(&cx.app.tags).into_iter().filter(|p| p.decal == tag).collect();
        if !opens(ui, "effect-places", "In this level", &here.len().to_string(), &mut self.open[3]) {
            return;
        }
        let level = cx.app.tags.tags().iter().find(|t| t.group == fx::SCNR && t.size != 0).map(|t| t.id);
        if here.is_empty() {
            words_in(ui, "The level itself has none. An effect or a weapon may make it");
        }
        for p in here.iter().take(PLACES) {
            let at = p.position.map(|v| format!("{v:.2}")).join(", ");
            let hit = Row::new(&format!("effect-place-{}", p.index), &format!("Decal {}", p.index)).icon(Icon::Decal).note(&at).does("Shows it among the level's decals").show(ui);
            if let (true, Some(level)) = (hit.clicked, level) {
                crate::ui::tags::go_to_tag(cx.app, level, cx.actions);
                cx.actions.push(Action::Navigate(NavAction::Go { tag: level, path: Some(format!("decals[{}]", p.index)), element: None }));
            }
        }
        if here.len() > PLACES {
            words_in(ui, &format!("and {} more", here.len() - PLACES));
        }
    }
}

fn effect_of(app: &App, id: TagId) -> Option<Effect> {
    match fx::read(app.shown_tags(), id) {
        Ok(Read::Effect(e)) => Some(e),
        _ => None,
    }
}

/// The effects of the level that have a particle, by name.
fn used_by(app: &App, particle: TagId) -> Vec<(TagId, String)> {
    let doc = app.shown_tags();
    let effects = doc.tags().iter().filter(|t| t.group == fx::EFFE);
    let effects: Vec<(TagId, Effect)> = effects.filter_map(|t| Some((t.id, effect_of(app, t.id)?))).collect();
    let mut out: Vec<(TagId, String)> = Vec::new();
    for used in render::uses(particle, &effects) {
        if !out.iter().any(|(id, _)| *id == used.effect)
            && let Some(t) = doc.tag(used.effect)
        {
            out.push((used.effect, t.name.clone()));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// Whether a tag of `group` opens alone: a particle, a decal, a flare or a
/// light.
pub(super) fn opens_alone(group: FourCC) -> bool {
    matches!(&group.0, b"prt3" | b"deca" | b"lens" | b"ligh")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every value a pane names is one of its tag's definition, so none is
    /// left out for a name that is not there.
    #[test]
    fn every_value_that_is_named_is_in_the_definition() {
        let registry = tags::registry::Registry::builtin();
        for (group, lists) in [
            (*b"deca", vec![DECAL, DECAL_MORE]),
            (*b"lens", vec![FLARE, FLARE_MORE]),
            (*b"ligh", vec![LIGHT, LIGHT_BALL, LIGHT_CONE, LIGHT_MORE]),
            (*b"prt3", vec![PARTICLE]),
        ] {
            let layout = registry.group(FourCC(group)).expect("a definition");
            for (path, ..) in lists.into_iter().flatten() {
                assert!(layout.fields.iter().any(|f| f.name == *path), "{}: {path}", FourCC(group));
            }
        }
    }
}
