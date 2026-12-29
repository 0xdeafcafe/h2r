//! The picked water of the level's own: where it is, how it moves, and what
//! it is like to be in it.

use water_edit::{Body, Level as Everywhere, Note, Op, Shape, Under, Waters};

use super::Target;
use crate::app::{App, pools};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, TagField, TagHit, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::properties::shown;
use crate::ui::screens::world::{land, parts, swatch};
use crate::ui::shell::Cx;

/// Water that is deeper than this where there is no ground is as good as
/// bottomless.
const DEEPEST: f32 = 256.0;
const NOT_YET: &str = "The game does not do this yet: it is kept for when it does";
const FLOATS: &str = "Things float in Halo 3's water, on its waves, and are carried where it flows. Under it the view is fogged. Nothing floats in Halo 1's or Halo 2's";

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
    typed: Option<Draft<String>>,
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

impl Picked {
    /// Where `body` lies and how large it is, over its buttons.
    pub(super) fn place(&mut self, cx: &mut Cx<'_, '_>, body: &Body) -> bool {
        if self.name(cx, &body.id) {
            return true;
        }
        let mut next = body.clone();
        let mut changed = false;
        if let Some(mut z) = body.shape.z() {
            let tip = Tip::new("Height", "How high it stands. The arrow in the picture drags it").note("Shift and the wheel raise and lower it too");
            if number(cx, "water-height", tip, None, &mut z, [-1_000.0, 1_000.0], 0.02, "units") {
                next.shape = pools::at_height(&next.shape, z);
                changed = true;
            }
        }
        if changed {
            let done = cx.app.pool_put(next);
            super::told(cx.app, done);
        }
        self.found(cx, &body.id);
        false
    }

    pub(super) fn shape(&mut self, cx: &mut Cx<'_, '_>, body: &Body) {
        let ui = cx.ui;
        let mut next = body.clone();
        let mut changed = false;
        match &mut next.shape {
            Shape::Rectangle { at, size, turn, .. } => {
                let tip = Tip::new("Size", "How far it goes along X and along Y. A corner in the picture drags it").note("World units");
                if land::pair(cx.ui, "water-size", tip, size) {
                    *size = size.map(|side| side.max(pools::LEAST));
                    changed = true;
                }
                changed |= land::pair(
                    cx.ui,
                    "water-middle",
                    Tip::new("Middle", "Where its middle is. Drag the water in the picture to move it").note("World units"),
                    at,
                );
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
                changed |= land::pair(cx.ui, "water-from", tip, at);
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
        let [x, y] = pools::middle(&body.shape);
        let z = body.shape.z().or_else(|| cx.app.terrain.on_ground([x, y]).map(|p| p[2])).unwrap_or(0.0);
        land::acts(ui, |w| {
            if Button::new("water-go", "Go to it", "Brings it to the middle of the picture").width(w).show(ui) {
                parts::go_to(cx.app, [x, y, z], pools::across(&body.shape));
            }
        });
    }

    fn name(&mut self, cx: &mut Cx<'_, '_>, id: &str) -> bool {
        let ui = cx.ui;
        if self.typed.as_ref().is_none_or(|draft| draft.of != id) {
            self.typed = Some(Draft::new(id.to_owned(), &pools::words(id)).unfocused());
        }
        let tip = Tip::new("Name", "What it is called here and in the level's list");
        let mut finished = None;
        land::property(ui, "water-name", tip, None, |w| {
            if let Some(draft) = &mut self.typed {
                let field = TextField::new("water-name", tip, "", w);
                finished = draft.show_checked(ui, field, |name| cx.app.pool_rename(name));
            }
        });
        if finished.is_some() {
            self.typed = None;
        }
        matches!(finished, Some(Some(_)))
    }

    /// The water all low ground is under. Its height is the ground's.
    pub(super) fn everywhere(&mut self, cx: &mut Cx<'_, '_>, waters: &Waters) {
        let ui = cx.ui;
        let Some(sheet) = cx.app.terrain.sheet() else {
            return;
        };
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
        let Some((_, _, _, found)) = self.found.as_ref().filter(|(_, _, of, _)| of == id) else {
            return;
        };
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

    /// Dimensions from the current water and ground, never from a previous pick.
    pub(super) fn extent(&self, app: &App, id: &str) -> Option<String> {
        let (waters, rev, of, found) = self.found.as_ref()?;
        let current = app.terrain.sheet().map(crate::app::terrain::sheet::Sheet::rev);
        if of != id || *rev != current || app.level_water() != Some(waters) {
            return None;
        }
        extent_words(found.size, found.depth)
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
    let Some(first) = path.get(picked.unwrap_or(0)) else {
        return false;
    };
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

/// A looping sound of the open level. Whether it is another.
pub(in crate::ui::screens::world) fn looping_sound(cx: &mut Cx<'_, '_>, id: &str, tip: Tip<'_>, now: &mut Option<String>) -> bool {
    let ui = cx.ui;
    let mut paths: Vec<String> = cx.app.shown_tags().tags().iter().filter(|t| t.group.0 == *b"lsnd").map(|t| t.name.to_string()).collect();
    paths.sort_unstable();
    let names: Vec<&str> = paths.iter().map(|path| leaf(path)).collect();
    let path = now.clone().unwrap_or_default();
    let on = paths.iter().position(|p| p.eq_ignore_ascii_case(&path)).unwrap_or(usize::MAX);
    let off = (paths.is_empty() && path.is_empty()).then_some("The open level has no looping sounds");
    let (mut hit, mut to) = (None, None);
    land::property(ui, id, tip, None, |width| {
        let field = TagField {
            id, tip, icon: Icon::Sound, path: &path, class: "lsnd", missing: false, takes: &["lsnd"],
            width, change: Change::None, off,
        };
        (hit, to) = field.choose_named(ui, leaf(&path), &names, on);
    });
    let next = match (to, hit) {
        (Some(n), _) => paths.get(n).cloned(),
        (None, Some(TagHit::Drop(path))) => Some(path),
        (None, Some(TagHit::Clear)) => None,
        (None, Some(TagHit::Open)) => {
            parts::open_tag(cx, &path, Some(*b"lsnd"));
            return false;
        }
        (None, Some(TagHit::Pick) | None) => return false,
    };
    let changed = next != *now;
    *now = next;
    changed
}

fn leaf(path: &str) -> &str {
    crate::app::tag_api::path_leaf(path).unwrap_or(path)
}

/// What it is like in the water.
pub(super) fn under(cx: &mut Cx<'_, '_>, on: &Target, was: &Under, floats: bool) {
    let usual = Under::default();
    let mut next = was.clone();
    let mut floats = floats;
    let mut changed = false;
    let tip = Tip::new("Fog", "How far one sees with one's head under it");
    changed |= number(cx, "water-fog", tip, Some(usual.fog), &mut next.fog, [0.1, 100.0], 0.05, "units");
    changed |= swatch::colour(cx.ui, "water-under", Tip::new("Colour", "What it fades to under water"), &mut next.colour, 1.0);
    let tip = Tip::new("Sound", "What is heard under water. It is kept: the game does not play it yet");
    changed |= looping_sound(cx, "water-sound", tip, &mut next.sound);
    let tip = Tip::new("Swim or drown", NOT_YET);
    if let Some(n) = land::choice(cx.ui, "water-drown", tip, &["Swim", "Drown"], usize::from(next.drown)) {
        next.drown = n == 1;
        changed |= next.drown != was.drown;
    }
    changed |= land::tick(cx.ui, "water-floats", "Things", "Float on it", FLOATS, &mut floats);
    if changed {
        on.under(cx, next, floats);
    }
}

fn extent_words([width, length]: [f32; 2], depth: f32) -> Option<String> {
    ([width, length] != [0.0; 2]).then(|| format!("{width:.1} × {length:.1} units, up to {depth:.1} deep"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_extent_omits_dry_geometry() {
        assert_eq!(extent_words([0.0; 2], 0.0), None);
        assert_eq!(extent_words([118.0, 96.0], 9.2).as_deref(), Some("118.0 × 96.0 units, up to 9.2 deep"));
    }
}
