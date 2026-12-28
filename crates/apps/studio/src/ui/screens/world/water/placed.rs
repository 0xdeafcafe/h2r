//! The waters of `app::water` in the pane: a rectangle `water.add` placed,
//! and one the level came with, which has a style
//! and a shore to change.

use level_packs::water_authored::{Placed, usual_style};

use super::shore::Edge;
use super::{look_words, sheet_words, told};
use crate::app::water::{self as state, BuiltIn, STYLES, placed_key};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, Combo, Number, TagField, TagHit, Vector};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::land::{self, Draft};
use crate::ui::screens::world::{parts, properties::shown};
use crate::ui::shell::Cx;

pub(super) fn style_at(style: &str) -> usize {
    STYLES.iter().position(|(id, _)| *id == style).unwrap_or(0)
}

pub(super) fn style_words(style: &str) -> &str {
    STYLES.iter().find(|(id, _)| *id == style).map_or(style, |(_, words)| words)
}

/// The looks the level offers. Picking one is for the picked sheet.
fn look(cx: &mut Cx<'_, '_>, on: &str) {
    let ui = cx.ui;
    let looks = cx.app.desk().water_looks();
    let words: Vec<String> = looks.iter().map(|l| look_words(l)).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let at = looks.iter().position(|l| l == on);
    let shown = look_words(on);
    let tip = Tip::new("Look", "What the water looks like. The level's own looks come first").note(on);
    let open = std::mem::take(&mut cx.app.water.picker);
    let mut picked = None;
    land::property(ui, "water-look", tip, None, |w| {
        picked = Combo::new("water-look", tip, &shown, w).icon(Icon::Water).open(open).choose(ui, &words, at.unwrap_or(usize::MAX));
    });
    if let Some(n) = picked {
        let done = cx.app.desk_mut().water_pick_look(&looks[n]);
        told(cx.app, done);
    }
}

/// Which Halo's water a placed one is drawn as, or its look as it is. The style
/// that was picked.
pub(super) fn style(cx: &Cx<'_, '_>, on: &str) -> Option<&'static str> {
    let usual = cx.app.water_usual_of().id();
    let names = STYLES.map(|(id, words)| if id == usual { format!("{words} (default)") } else { words.to_owned() });
    let words = names.each_ref().map(String::as_str);
    let tip = Tip::new("Water of", "Which Halo's water it is drawn as. Original draws its look as it is");
    land::one_of(cx.ui, "water-style", tip, &words, style_at(on)).map(|n| STYLES[n].0)
}

/// The choices for water the level came with, as nobody chose first: each
/// style and its words.
pub(super) fn own_styles(look: &str) -> [(&'static str, String); 5] {
    let usual = match usual_style(look) {
        state::ORIGINAL => "as it was made",
        style => style_words(style),
    };
    let [a, b, c, d] = STYLES.map(|(id, words)| (id, words.to_owned()));
    [(state::DEFAULT, format!("Default ({usual})")), a, b, c, d]
}

/// What the default is, in a tip.
pub(super) fn own_does(look: &str) -> &'static str {
    if usual_style(look) == state::ORIGINAL {
        "Which Halo's water it is drawn as. The default is as its own game made it"
    } else {
        "Which Halo's water it is drawn as. The default is Halo 3's under Evolve, and as it was made under Retail"
    }
}

/// Whose water one the level came with is drawn as. The style that was picked.
pub(super) fn own_style(cx: &Cx<'_, '_>, look: &str, on: &str) -> Option<&'static str> {
    let styles = own_styles(look);
    let words = styles.each_ref().map(|(_, words)| words.as_str());
    let at = styles.iter().position(|(id, _)| *id == on).unwrap_or(0);
    land::choice(cx.ui, "water-style", Tip::new("Water of", own_does(look)), &words, at).map(|n| styles[n].0)
}

/// A placed rectangle's values on their way to it.
#[derive(Default)]
pub(super) struct Sheet {
    of: Option<String>,
    height: Draft<f32>,
    size: Draft<[f32; 2]>,
    middle: Draft<[f32; 2]>,
    shape_open: bool,
}

impl Sheet {
    /// `edge` is its shore, and `whole` whether a change of that is for all of
    /// the level's water.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &Placed, edge: &mut Edge, whole: bool) {
        let ui = cx.ui;
        if self.of.as_ref() != Some(&s.id) {
            *self = Self { of: Some(s.id.clone()), ..Self::default() };
        }
        shown(ui, "water-name", Tip::new("Name", "The placed water’s name"), &sheet_words(&s.id));
        let tip = Tip::new("Height", "How high the water stands. The ring in the picture drags it").note("World units");
        let height = self.height.show(ui, &s.height, |v| {
            let mut changed = false;
            land::property(ui, "water-height", tip, None, |w| changed = Number::new("water-height", tip, w).step(0.05, 2).unit("units").show(ui, v));
            changed
        });
        if let Some(height) = height {
            let done = cx.app.desk_mut().water_set(&s.id, None, Some(height), None);
            told(cx.app, done);
        }
        look(cx, &s.look);
        edge.draw(cx, &placed_key(&s.id), whole);
        form::band(ui, "water-sheet-shape", "Shape", "", &mut self.shape_open);
        if self.shape_open {
            self.shape(cx, s);
        }
    }

    fn shape(&mut self, cx: &mut Cx<'_, '_>, s: &Placed) {
        let ui = cx.ui;
        let [x0, y0, x1, y1] = s.rect;
        let pair = |id: &'static str, tip: Tip<'static>, v: &mut [f32; 2]| {
            let mut changed = false;
            land::property(ui, id, tip, None, |width| {
                let field = Vector { id, tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off: None };
                changed = field.show(ui, v).changed;
            });
            changed
        };
        let tip = Tip::new("Size", "How far it goes along X and along Y. A corner in the picture drags it").note("World units");
        let across = self.size.show(ui, &[x1 - x0, y1 - y0], |v| {
            let changed = pair("water-size", tip, v);
            *v = v.map(|side| side.max(state::SNAP));
            changed
        });
        let tip = Tip::new("Middle", "Where its middle is. Drag the water in the picture to move it").note("World units");
        let middle = self.middle.show(ui, &[(x0 + x1) * 0.5, (y0 + y1) * 0.5], |v| pair("water-middle", tip, v));
        let rect = match (across, middle) {
            (None, None) => None,
            (size, at) => {
                let [w, d] = size.unwrap_or([x1 - x0, y1 - y0]).map(|side| side * 0.5);
                let [x, y] = at.unwrap_or([(x0 + x1) * 0.5, (y0 + y1) * 0.5]);
                Some([x - w, y - d, x + w, y + d])
            }
        };
        if let Some(rect) = rect {
            let done = cx.app.desk_mut().water_set(&s.id, Some(rect), None, None);
            told(cx.app, done);
        }
        land::acts(ui, |w| {
            if Button::new("water-go", "Go to it", "Brings it to the middle of the picture").width(w).show(ui) {
                parts::go_to(cx.app, s.centre(), (x1 - x0).max(y1 - y0));
            }
        });
    }
}

/// A water the level came with. `edge` and `whole` are as [`Sheet::draw`] has
/// them.
pub(super) fn own(cx: &mut Cx<'_, '_>, b: &BuiltIn, name: &str, edge: &mut Edge, whole: bool) {
    let ui = cx.ui;
    shown(ui, "water-name", Tip::new("Name", "The level’s water"), name);
    cx.app.water.picker = false;
    let tip = Tip::new("Look", "The material the level draws this water with").note(&b.look);
    let mut open = false;
    land::property(ui, "water-own-look", tip, None, |width| {
        let field = TagField {
            id: "water-own-look",
            tip,
            icon: Icon::Water,
            path: &b.look,
            class: "shad",
            missing: false,
            takes: &[],
            width,
            change: Change::None,
            off: Some("It is part of the level: its material is changed in the material's own tab"),
        };
        open = field.show_named(ui, &look_words(&b.look)) == Some(TagHit::Open);
    });
    if open {
        parts::open_tag(cx, &b.look, Some(*b"shad"));
    }
    edge.draw(cx, &b.id, whole);
    if let Some(loaded) = b.loaded_style.as_deref()
        && style_at(loaded) != style_at(cx.app.water_drawn_as(b))
    {
        land::say(ui, Level::Info, &format!("The game loaded it as {}", style_words(loaded)));
    }
    land::acts(ui, |w| {
        if Button::new("water-go", "Go to it", "Brings it to the middle of the picture").width(w).show(ui) {
            parts::go_to(cx.app, b.centre, 0.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_is_named_and_one_the_pane_has_no_name_for_is_said_as_it_is() {
        assert_eq!((style_words("halo3"), style_words("freshwater"), style_at("freshwater")), ("Halo 3", "freshwater", 0));
    }

    #[test]
    fn the_default_of_the_level_s_own_water_is_first_and_says_what_it_is() {
        let words = |look: &str| own_styles(look).map(|(_, words)| words);
        assert_eq!(words("scenarios\\shaders\\lake"), ["Default (Halo 3)", "Original", "Halo 1", "Halo 2", "Halo 3"]);
        assert_eq!(words("halo1\\levels\\swat")[0], "Default (as it was made)");
        assert_eq!(own_styles("")[0].0, state::DEFAULT);
    }
}
