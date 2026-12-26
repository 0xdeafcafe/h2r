//! Water: sheets drawn on the ground, and the style of the water a level
//! came with (docs/apps/studio/water.md). The picked one is in the pane at
//! the right, over the list of them all.

use super::hand::Hand;
use super::land::{self, Draft};
use super::parts;
use crate::app::shortcuts::Command;
use crate::app::water::{self as state, BuiltIn, Reload, STYLES};
use crate::app::world_tool::WorldTool;
use crate::app::{App, tag_api};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, TagField, TagHit, Vector};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::{Cx, Pane, Place, Status};
use level_packs::water_authored::{PLAIN, Placed};

const STYLE_W: f32 = 84.0;
const NOT_LISTED: &str = "The game has not listed this level's own water yet";

/// What a placed sheet is called: `water-3` is Water 3.
pub(super) fn sheet_words(id: &str) -> String {
    match id.strip_prefix("water-") {
        Some(n) => format!("Water {n}"),
        None => id.to_owned(),
    }
}

/// What the `n`th of the level's own waters is called.
pub(super) fn own_words(n: usize) -> String {
    format!("Level water {}", n + 1)
}

/// A look in words: its shader's name, or the plain one every level has.
pub(super) fn look_words(look: &str) -> String {
    if look == PLAIN {
        return "Plain".to_owned();
    }
    tag_api::path_leaf(look).unwrap_or(look).to_owned()
}

fn style_at(style: &str) -> usize {
    STYLES.iter().position(|(id, _)| *id == style).unwrap_or(0)
}

fn style_words(style: &str) -> &str {
    STYLES.iter().find(|(id, _)| *id == style).map_or(style, |(_, words)| words)
}

/// How many waters the level has, and what that number leaves out.
pub(super) fn count(app: &App) -> (usize, Option<&'static str>) {
    let n = app.water.doc().surfaces.len() + app.water.built_in.len();
    (n, (!app.water.listed).then_some(NOT_LISTED))
}

pub(super) struct Water {
    open: [bool; 2],
    /// The sheet the values below are on their way to.
    of: Option<String>,
    height: Draft<f32>,
    size: Draft<[f32; 2]>,
    middle: Draft<[f32; 2]>,
}

impl Default for Water {
    fn default() -> Self {
        Self { open: [true; 2], of: None, height: Draft::default(), size: Draft::default(), middle: Draft::default() }
    }
}

fn told(app: &mut App, done: Result<(), String>) {
    if let Err(why) = done {
        app.error(why);
    }
}

/// The looks the level offers. Picking one is for the picked sheet, and for
/// the next one drawn.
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

/// Which Halo's water it is drawn as.
fn style(cx: &mut Cx<'_, '_>, on: &str) -> Option<&'static str> {
    let words = STYLES.map(|(_, words)| words);
    let tip = Tip::new("Style", "Which game's water it is drawn as. Original leaves it as it was made");
    land::choice(cx.ui, "water-style", tip, &words, style_at(on)).map(|n| STYLES[n].0)
}

impl Water {
    fn sheet(&mut self, cx: &mut Cx<'_, '_>, s: &Placed) {
        let ui = cx.ui;
        if self.of.as_ref() != Some(&s.id) {
            *self = Self { open: self.open, of: Some(s.id.clone()), ..Self::default() };
        }
        look(cx, &s.look);
        let on = cx.app.water.style_of(&state::placed_key(&s.id)).to_owned();
        if let Some(to) = style(cx, &on) {
            let done = cx.app.desk_mut().water_set_style(to);
            told(cx.app, done);
        }
        let tip = Tip::new("Height", "How high the water stands. The ring in the picture drags it").note("World units");
        let height = self.height.show(ui, &s.height, |v| {
            let mut changed = false;
            land::property(ui, "water-height", tip, None, |w| changed = Number::new("water-height", tip, w).step(0.05, 2).unit("units").show(ui, v));
            changed
        });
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
        if height.is_some() || rect.is_some() {
            let done = cx.app.desk_mut().water_set(&s.id, rect, height, None);
            told(cx.app, done);
        }
        land::acts(ui, |w| {
            let half = ((w - space::WORD) * 0.5).floor();
            if Button::new("water-go", "Go to it", "Brings it to the middle of the picture").width(half).show(ui) {
                parts::go_to(cx.app, s.centre(), (x1 - x0).max(y1 - y0));
            }
            ui.same_line_with_spacing(0.0, space::WORD);
            let remove = Button::new("water-remove", "Remove", "Takes this water out of the level").key(Bound::Shell(Command::Delete)).tone(Tone::Danger);
            if remove.width(half).show(ui) {
                cx.app.desk_mut().water_remove_selected();
            }
        });
    }

    fn own(cx: &mut Cx<'_, '_>, b: &BuiltIn) {
        let ui = cx.ui;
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
            open = field.show(ui) == Some(TagHit::Open);
        });
        if open {
            parts::open_tag(cx, &b.look, Some(*b"shad"));
        }
        let on = cx.app.water.style_of(&b.id).to_owned();
        if let Some(to) = style(cx, &on) {
            let done = cx.app.desk_mut().water_set_style(to);
            told(cx.app, done);
        }
        if style_at(&b.loaded_style) != style_at(cx.app.water.style_of(&b.id)) {
            land::say(ui, Level::Info, &format!("The game loaded it as {}", style_words(&b.loaded_style)));
        }
        land::acts(ui, |w| {
            if Button::new("water-go", "Go to it", "Brings it to the middle of the picture").width(w).show(ui) {
                parts::go_to(cx.app, b.centre, 0.0);
            }
        });
    }

    /// What the next sheet is drawn with.
    fn next(cx: &mut Cx<'_, '_>) {
        let on = cx.app.desk().water_look();
        look(cx, &on);
        let on = cx.app.water.new_style();
        if let Some(to) = style(cx, on) {
            let done = cx.app.desk_mut().water_set_new_style(to);
            told(cx.app, done);
        }
    }

    fn list(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let sheets = cx.app.water.doc().surfaces.clone();
        for s in &sheets {
            let on = cx.app.water.selected.as_ref() == Some(&s.id);
            let note = format!("{:.2} high", s.height);
            let does = look_words(&s.look);
            let hit = Row::new(&format!("waters-{}", s.id), &sheet_words(&s.id))
                .icon(Icon::Water)
                .note(&note)
                .list()
                .selected(on, cx.focused)
                .does(&does)
                .trail_on_hover(Icon::Delete, "Remove", "Takes this water out of the level")
                .show(ui);
            if hit.trail {
                let done = cx.app.desk_mut().water_remove(&s.id);
                told(cx.app, done);
            } else if hit.opened {
                parts::go_to(cx.app, s.centre(), (s.rect[2] - s.rect[0]).max(s.rect[3] - s.rect[1]));
            } else if hit.clicked {
                cx.app.water.select_placed(Some(s.id.clone()));
            }
        }
        for (n, b) in cx.app.water.built_in.clone().iter().enumerate() {
            let on = cx.app.water.builtin_selected.as_ref() == Some(&b.id);
            let note = style_words(cx.app.water.style_of(&b.id)).to_owned();
            let does = format!("{}: part of the level, to style but not to move", look_words(&b.look));
            let hit = Row::new(&format!("waters-{}", b.id), &own_words(n)).icon(Icon::Water).note(&note).list().selected(on, cx.focused).does(&does).show(ui);
            if hit.opened {
                parts::go_to(cx.app, b.centre, 0.0);
            } else if hit.clicked
                && let Err(why) = cx.app.water_select_builtin(&b.id)
            {
                cx.app.info(why);
            }
        }
        if !cx.app.water.listed {
            land::say(ui, Level::Info, "The level's own water is listed once the game is on this level");
        } else if sheets.is_empty() && cx.app.water.built_in.is_empty() {
            land::say(ui, Level::Info, "No water yet. Drag on the ground to draw some");
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(why) = cx.app.water_off() {
            feedback::empty(ui, "water-off", Icon::Water, "No water here", &why, None, cx.room);
            return;
        }
        if let Reload::Refused(why) = &cx.app.water.reload {
            land::say(ui, Level::Warning, &format!("The game does not show it: {why}"));
        }
        let water = &cx.app.water;
        let sheet = water.selected.as_deref().and_then(|id| water.doc().get(id)).cloned();
        let own = water.builtin_selected.as_deref().and_then(|id| water.built_in.iter().position(|b| b.id == id)).map(|n| (n, water.built_in[n].clone()));
        let (words, note) = match (&sheet, &own) {
            (Some(s), _) => (sheet_words(&s.id), "Sheet"),
            (None, Some((n, _))) => (own_words(*n), "The level's own"),
            (None, None) => ("The next sheet".to_owned(), ""),
        };
        form::band(ui, "water-picked", &words, note, &mut self.open[0]);
        if self.open[0] {
            match (&sheet, &own) {
                (Some(s), _) => self.sheet(cx, s),
                (None, Some((_, b))) => Self::own(cx, b),
                (None, None) => Self::next(cx),
            }
        }
        let (n, _) = count(cx.app);
        form::band(ui, "water-all", "In this level", &n.to_string(), &mut self.open[1]);
        if self.open[1] {
            Self::list(cx);
        }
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
        "Draws a sheet of water, and shapes what is there"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let words = STYLES.map(|(_, words)| words);
        bar::word(ui, "New water");
        let on = style_at(cx.app.water.new_style());
        let tip = Tip::new("New water", "Which game's water the next sheets are drawn as");
        if let Some(n) = Combo::new("water-new-style", tip, words[on], STYLE_W).bar().choose(ui, &words, on) {
            let done = cx.app.desk_mut().water_set_new_style(STYLES[n].0);
            told(cx.app, done);
        }
        bar::gap(ui);
        bar::word(ui, "The level's own");
        let off = match (cx.app.water.built_in.is_empty(), cx.app.water.listed) {
            (true, false) => Some(NOT_LISTED),
            (true, true) => Some("This level came with no water"),
            _ => None,
        };
        let own = &cx.app.water.built_in;
        let styles: Vec<usize> = own.iter().map(|b| style_at(cx.app.water.style_of(&b.id))).collect();
        let on = styles.first().copied().filter(|first| styles.iter().all(|s| s == first));
        let shown = match on {
            Some(n) => words[n],
            None if styles.is_empty() => words[0],
            None => "They differ",
        };
        let tip = Tip::new("The level's own water", "Draws all the water this part of the level came with as one game's. Sheets you drew stay as they are");
        if let Some(n) = Combo::new("water-own-style", tip, shown, STYLE_W).bar().off(off).choose(ui, &words, on.unwrap_or(usize::MAX)) {
            let done = cx.app.desk_mut().water_set_built_in_style(STYLES[n].0);
            told(cx.app, done);
        }
        bar::gap(ui);
        let off = cx.app.water.selected.is_none().then_some("Pick a sheet you drew first");
        let does = "Takes the picked sheet out of the level";
        if Tool::new("water-delete", Icon::Delete, "Remove", does).key(Bound::Shell(Command::Delete)).off(off).show(ui) {
            cx.app.desk_mut().water_remove_selected();
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("water", "Water", Icon::Water, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##water-pane", room, || self.draw(cx));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        if let Some(n) = app.water.builtin_selected.as_ref().and_then(|id| app.water.built_in.iter().position(|b| b.id == *id)) {
            return Some((own_words(n), look_words(&app.water.built_in[n].look)));
        }
        let id = app.water.selected.as_deref()?;
        let sheet = app.water.shown().into_iter().find(|s| s.id == id)?;
        let [w, d] = [(sheet.rect[2] - sheet.rect[0]).abs(), (sheet.rect[3] - sheet.rect[1]).abs()];
        Some((sheet_words(&sheet.id), format!("{w:.1} \u{d7} {d:.1} units, {:.2} high", sheet.height)))
    }

    fn status(&self, app: &App) -> Status {
        let hint = if app.water.selected.is_some() {
            "Drag it to move it, a corner to shape it, the ring for its height. Delete takes it away."
        } else if app.water.builtin_selected.is_some() {
            "This water came with the level: give it a style in the Water pane."
        } else {
            "Drag on the ground for a new sheet, or click water to pick it. Esc puts the tool away."
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waters_and_their_looks_are_named_as_a_person_would() {
        assert_eq!([sheet_words("water-3"), sheet_words("lake"), own_words(0)], ["Water 3", "lake", "Level water 1"]);
        assert_eq!([look_words(PLAIN), look_words(r"scenarios\shaders\lake")], ["Plain", "lake"]);
        assert_eq!((style_words("halo3"), style_words("freshwater"), style_at("freshwater")), ("Halo 3", "freshwater", 0));
    }
}
