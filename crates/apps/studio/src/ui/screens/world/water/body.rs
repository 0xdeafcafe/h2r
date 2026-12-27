//! The picked water of the level's own: where it is, how it moves, and what
//! it is like to be in it.

use water_edit::{Body, Level as Everywhere, Note, Op, Shape, Under, Waters};

use super::Target;
use crate::app::pools;
use crate::app::shortcuts::Command;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, TextField, Vector};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::properties::shown;
use crate::ui::screens::world::{land, parts, swatch};
use crate::ui::shell::Cx;

/// Water that is deeper than this where there is no ground is as good as
/// bottomless.
const DEEPEST: f32 = 256.0;
const NOT_YET: &str = "The game does not do this yet: it is kept for when it does";

/// What was found of the picked water where it lies.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    size: [f32; 2],
    depth: f32,
    notes: Vec<Note>,
}

#[derive(Default)]
pub(super) struct Picked {
    /// A name being typed, and whose it is.
    typed: Option<(String, String)>,
    /// The height of the low ground's water, on its way to the ground.
    level: land::Draft<Option<f32>>,
    /// The way still water would go.
    towards: f32,
    /// What it was found for: the water, its ground's revision, and which.
    found: Option<(Waters, Option<u64>, String, Found)>,
}

fn number(cx: &Cx<'_, '_>, id: &'static str, tip: Tip<'_>, usual: Option<f32>, value: &mut f32, ends: [f32; 2], step: f32, unit: &'static str) -> bool {
    let usual = usual.unwrap_or(*value);
    land::number(cx.ui, id, tip, usual, value, |n| n.ends(ends).step(step, 2).unit(unit))
}

fn pair(cx: &Cx<'_, '_>, id: &'static str, tip: Tip<'static>, value: &mut [f32; 2]) -> bool {
    let mut changed = false;
    land::property(cx.ui, id, tip, None, |width| {
        let field = Vector { id, tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off: None };
        changed = field.show(cx.ui, value).changed;
    });
    changed
}

fn check(cx: &Cx<'_, '_>, id: &'static str, name: &'static str, words: &'static str, does: &'static str, on: &mut bool) -> bool {
    let mut changed = false;
    land::property(cx.ui, id, Tip::new(name, does), None, |_| changed = button::check(cx.ui, id, &Tip::new(words, does), on, false, None));
    changed
}

impl Picked {
    /// Where `body` lies and how large it is, over its buttons.
    pub(super) fn place(&mut self, cx: &mut Cx<'_, '_>, body: &Body) {
        let ui = cx.ui;
        self.name(cx, &body.id);
        let mut next = body.clone();
        let mut changed = false;
        if let Some(mut z) = body.shape.z() {
            let tip = Tip::new("Height", "How high it stands. The arrow in the picture drags it").note("Shift and the wheel raise and lower it too");
            if number(cx, "water-height", tip, None, &mut z, [-1_000.0, 1_000.0], 0.02, "units") {
                next.shape = pools::at_height(&next.shape, z);
                changed = true;
            }
        }
        match &mut next.shape {
            Shape::Rectangle { at, size, turn, .. } => {
                let tip = Tip::new("Size", "How far it goes along X and along Y. A corner in the picture drags it").note("World units");
                if pair(cx, "water-size", tip, size) {
                    *size = size.map(|side| side.max(pools::LEAST));
                    changed = true;
                }
                changed |= pair(cx, "water-middle", Tip::new("Middle", "Where its middle is. Drag the water in the picture to move it").note("World units"), at);
                let tip = Tip::new("Turned", "How far it is turned, seen from above");
                changed |= number(cx, "water-turn", tip, Some(0.0), turn, [-360.0, 360.0], 0.5, "\u{b0}");
            }
            Shape::Outline { points, .. } => {
                let words = format!("{} corners", points.len());
                let does = "A double click on an edge in the picture adds one. Delete takes the picked one out";
                shown(ui, "water-corners", Tip::new("Shape", does), &words);
            }
            Shape::Lake { at, .. } => {
                let tip = Tip::new("Fills from", "The ground round this place that is lower than the water is under it").note("World units");
                changed |= pair(cx, "water-from", tip, at);
            }
            Shape::River { path, deep, speed } => {
                changed |= number(cx, "water-deep", Tip::new("Depth", "How deep it is where nothing holds it up"), None, deep, [0.05, 16.0], 0.01, "units");
                changed |= number(
                    cx,
                    "water-speed",
                    Tip::new("Speed", "How fast it is at its source. It is faster where it is narrow"),
                    None,
                    speed,
                    [0.0, 20.0],
                    0.02,
                    "units a second",
                );
                changed |= widths(cx, path);
            }
        }
        if body.shape.z().is_some() && !matches!(body.shape, Shape::Lake { .. }) {
            let tip = Tip::new("Depth", "How deep it is where it has no ground under it, as in a building");
            changed |= number(cx, "water-deep", tip, Some(4.0), &mut next.deep, [0.0, DEEPEST], 0.05, "units");
        }
        if changed {
            let done = cx.app.pool_put(next);
            super::told(cx.app, done);
        }
        self.found(cx, &body.id);
        let at = {
            let [x, y] = pools::middle(&body.shape);
            [x, y, body.shape.z().or_else(|| cx.app.terrain.on_ground([x, y]).map(|p| p[2])).unwrap_or(0.0)]
        };
        land::acts(ui, |w| {
            let half = land::half(w);
            if Button::new("water-go", "Go to it", "Brings it to the middle of the picture").width(half).show(ui) {
                parts::go_to(cx.app, at, pools::across(&body.shape));
            }
            ui.same_line_with_spacing(0.0, space::WORD);
            let remove = Button::new("water-remove", "Remove", "Takes this water out of the level").key(Bound::Shell(Command::Delete)).tone(Tone::Danger);
            if remove.width(half).show(ui) {
                let done = cx.app.pool_remove_whole(&body.id);
                super::told(cx.app, done);
            }
        });
    }

    fn name(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let ui = cx.ui;
        let mut text = self.typed.take().filter(|(of, _)| of == id).map_or_else(|| pools::words(id), |(_, text)| text);
        let tip = Tip::new("Name", "What it is called here and in the level's list");
        let mut asked = None;
        land::property(ui, "water-name", tip, None, |w| {
            TextField::new("water-name", tip, "", w).show(ui, &mut text);
            if ui.is_item_active() {
                self.typed = Some((id.to_owned(), text.clone()));
            } else if ui.is_item_deactivated_after_edit() {
                asked = Some(text);
            }
        });
        if let Some(words) = asked {
            let done = cx.app.pool_rename(&words);
            super::told(cx.app, done);
        }
    }

    /// The water all low ground is under. Its height is the ground's.
    pub(super) fn everywhere(&mut self, cx: &mut Cx<'_, '_>, waters: &Waters) {
        let ui = cx.ui;
        let Some(sheet) = cx.app.terrain.sheet() else { return };
        let (now, start) = (sheet.ground().water(), sheet.recipe().z);
        let tip = Tip::new("Height", "All ground lower than this is under water").note("It is the Ground tool's Fills below");
        // The ground takes a step of its own for each height: it is asked
        // once the number is let go of.
        let asked = self.level.show(ui, &now, |v| land::optional(ui, "water-everywhere", tip, "No water", start, v, |n| n.step(0.02, 2).unit("units")));
        if let Some(level) = asked {
            let done = cx.app.pool_set_level(level);
            super::told(cx.app, done);
        }
        if now.is_none() {
            return;
        }
        let usual = Everywhere::default();
        let mut next = waters.level.clone();
        let tip = Tip::new("Goes on for", "How far it reaches past the level, so that a sea has a horizon");
        let mut changed = number(cx, "water-past", tip, Some(usual.past), &mut next.past, [0.0, 4_096.0], 1.0, "units");
        if next.past > 0.0 {
            changed |= number(cx, "water-deep", Tip::new("Depth", "How deep it is out there"), Some(usual.deep), &mut next.deep, [0.0, DEEPEST], 0.05, "units");
        }
        if changed {
            let done = cx.app.pools_do(&[Op::Level { level: next }]);
            super::told(cx.app, done);
        }
        self.found(cx, water_edit::LEVEL);
    }

    /// How large it came out, and what its author should know.
    fn found(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let ui = cx.ui;
        let still = !ui.is_any_item_active() && cx.app.water.pools.drag.is_none();
        let rev = cx.app.terrain.sheet().map(crate::app::terrain::sheet::Sheet::rev);
        let same = self.found.as_ref().is_some_and(|(w, r, of, _)| of == id && *r == rev && cx.app.level_water() == Some(w));
        if !same && still {
            let waters = cx.app.level_water().cloned().unwrap_or_default();
            let found = cx.app.level_water_laid().ok().and_then(|on| {
                let laid = on.pools.get(id)?;
                let extent = laid.extent(&on.ground);
                Some(Found { size: extent.size, depth: extent.depth, notes: laid.notes.clone() })
            });
            self.found = Some((waters, rev, id.to_owned(), found.unwrap_or_default()));
        }
        let Some((_, _, _, found)) = self.found.as_ref().filter(|(_, _, of, _)| of == id) else { return };
        if found.size != [0.0; 2] {
            let [w, d] = found.size;
            let words = format!("{w:.1} \u{d7} {d:.1} units, {:.2} deep", found.depth);
            shown(ui, "water-extent", Tip::new("Covers", "How far it reaches, and how deep it is at its deepest"), &words);
        }
        let mut dig = false;
        for note in &found.notes {
            land::say(ui, Level::Warning, says(note));
            dig |= matches!(note, Note::LowBank { .. });
        }
        if dig {
            land::acts(ui, |w| {
                let does = "Cuts the ground under it into a bed that goes down all the way, with both banks over the water. One step of Undo";
                if Button::new("water-dig", "Dig its bed", does).width(w).show(ui) {
                    let done = cx.app.pool_dig();
                    super::told(cx.app, done);
                }
            });
        }
    }

    /// The way it goes, for water that does not run by itself.
    pub(super) fn moves(&mut self, cx: &mut Cx<'_, '_>, on: &Target, flow: [f32; 2]) {
        let mut speed = flow[0].hypot(flow[1]);
        if speed > 0.0 {
            self.towards = flow[1].atan2(flow[0]).to_degrees().rem_euclid(360.0);
        }
        let mut towards = self.towards;
        let tip = Tip::new("Flows", "How fast its pattern goes, for water that drifts");
        let mut changed = number(cx, "water-flow", tip, Some(0.0), &mut speed, [0.0, 20.0], 0.01, "units a second");
        let tip = Tip::new("Towards", "The way it goes: 0 is along X, 90 along Y");
        changed |= number(cx, "water-towards", tip, None, &mut towards, [0.0, 360.0], 1.0, "\u{b0}");
        if changed {
            self.towards = towards;
            let (s, c) = towards.to_radians().sin_cos();
            on.flow(cx, [c * speed, s * speed]);
        }
    }
}

/// One width for the whole stream, or the picked bend's.
fn widths(cx: &Cx<'_, '_>, path: &mut [water_edit::Bend]) -> bool {
    let picked = cx.app.water.pools.corner.filter(|n| *n < path.len());
    let Some(first) = path.get(picked.unwrap_or(0)) else { return false };
    let mut width = first.width;
    let (name, does) = match picked {
        Some(_) => ("Width here", "How wide it is at the picked bend"),
        None => ("Width", "How wide it is all the way. Pick a bend in the picture to change it there alone"),
    };
    if !number(cx, "water-width", Tip::new(name, does), None, &mut width, [0.25, 64.0], 0.02, "units") {
        return false;
    }
    match picked {
        Some(n) => path[n].width = width,
        None => path.iter_mut().for_each(|bend| bend.width = width),
    }
    true
}

fn says(note: &Note) -> &'static str {
    match note {
        Note::Dry => "It is under the ground everywhere: raise it, or dig",
        Note::RunsOff { .. } => "It runs off the edge of the level: lower it, or raise the ground there",
        Note::LowBank { .. } => "The ground beside it is lower than its water in places",
        Note::TightBend { .. } => "It bends more sharply than it is wide",
    }
}

/// What it is like in the water.
pub(super) fn under(cx: &mut Cx<'_, '_>, on: &Target, was: &Under, floats: bool) {
    let usual = Under::default();
    let mut next = was.clone();
    let mut floats = floats;
    land::say(cx.ui, Level::Info, NOT_YET);
    let mut changed = check(cx, "water-floats", "Things", "Float on it", "Whether what can float does", &mut floats);
    let tip = Tip::new("See for", "How far one sees with one's head under it");
    changed |= number(cx, "water-fog", tip, Some(usual.fog), &mut next.fog, [0.1, 100.0], 0.05, "units");
    changed |= swatch::colour(cx.ui, "water-under", Tip::new("Colour", "What it fades to under water"), &mut next.colour);
    changed |= check(cx, "water-drown", "A player", "Drowns in it", "Whether one who stays under dies. Otherwise they swim", &mut next.drown);
    if changed {
        on.under(cx, next, floats);
    }
}
