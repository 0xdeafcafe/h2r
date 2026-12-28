//! The area of one flag: a hill, a goal or a territory has one, in the
//! shape a game type reads it in (docs/formats/game-markers/
//! gametype-markers.md, "Studio").

use dear_imgui_rs::Ui;
use scenario_edit::AreaFrom;
use scenario_edit::area_edit::{self, ShapeKind};
use scenario_edit::marker_view::game_markers::area::MIN_POINTS;
use scenario_edit::marker_view::game_markers::{Area, Shape};

use super::shown;
use crate::app::Action;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Change, Combo, Number, Vector};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// Changes to the area of flag `index` with this key are one step to undo: a
/// drag is one.
fn area_merge_key(index: usize) -> u64 {
    0xa7ea_0000_0000 | index as u64
}

fn shape_words(k: ShapeKind) -> &'static str {
    match k {
        ShapeKind::Radius => "Cylinder",
        ShapeKind::Box => "Box",
        ShapeKind::Sphere => "Ball",
        ShapeKind::Path => "Outline",
    }
}

fn number(ui: &Ui, id: &str, name: &str, does: &str, v: &mut f32) -> bool {
    let tip = Tip::new(name, does).note("World units");
    let mut changed = false;
    land::property(ui, id, tip, None, |w| changed = Number::new(id, tip, w).step(0.05, 2).unit("units").show(ui, v));
    changed
}

fn pair(ui: &Ui, id: &str, tip: Tip<'_>, width: f32, v: &mut [f32; 2]) -> bool {
    Vector { id, tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off: None }.show(ui, v).changed
}

/// The corners of an outline, each its X and Y and a cross. The one whose
/// cross was pressed.
fn corners(ui: &Ui, points: &mut [[f32; 2]], changed: &mut bool) -> Option<usize> {
    let mut gone = None;
    let off = (points.len() <= MIN_POINTS).then_some("An outline keeps at least 3 corners");
    for (i, p) in points.iter_mut().enumerate() {
        let (id, name) = (format!("area-corner-{i}"), format!("Corner {}", i + 1));
        let tip = Tip::new(&name, "Where it is, along X and Y from the middle").note("World units");
        land::property(ui, &id, tip, None, |w| {
            crate::ui::kit::bar::action_group_spaced(ui, 0.0, |row| {
                let field = (w - size::field()).max(1.0);
                *changed |= row.item(field, |ui| pair(ui, &id, tip, field, p));
                if row.item(size::field(), |ui| Tool::new(&format!("{id}-remove"), Icon::Close, "Remove", "Takes this corner out of the outline").side(size::field()).off(off).show(ui)) {
                    gone = Some(i);
                }
            });
        });
    }
    gone
}

/// Gives the flag `area` if a game can read it, and says why where not.
fn store(cx: &mut Cx<'_, '_>, index: usize, area: Result<Area, String>, merge: Option<u64>) -> bool {
    match area {
        Ok(area) => cx.actions.push(Action::SetArea { index, area: Some(area), merge }),
        Err(why) => {
            cx.app.error(why);
            return false;
        }
    }
    true
}

/// The rows. Whether a value is on its way: its step of Undo is still open.
pub(super) fn draw(cx: &mut Cx<'_, '_>, index: usize, open: &mut bool) -> bool {
    let ui = cx.ui;
    let hill = cx.app.session.hill_corners(index);
    if !hill.is_empty() {
        form::band(ui, "area", "Area", "", open);
        if *open {
            let at = hill.iter().position(|&i| i == index).map_or(0, |p| p + 1);
            let tip = Tip::new("Outline", "The corners of one hill and number are its outline together");
            shown(ui, "area-hill", tip, &format!("Corner {at} of {}", hill.len()));
            land::acts(ui, |w| {
                let convert = Button::new("area-convert", "Make it one area", "Puts one flag at their middle in place of the corners, with the outline as its area");
                if convert.width(w).show(ui) {
                    cx.actions.push(Action::ConvertHill(index));
                }
            });
        }
        return false;
    }
    let Some((_, area, from)) = cx.app.session.editable_area(index) else { return false };
    let own = from == AreaFrom::Stored;
    form::band(ui, "area", "Area", if own { "" } else { "as usual" }, open);
    if !*open {
        return false;
    }
    let now = ShapeKind::of(&area.shape);
    let words = ShapeKind::ALL.map(shape_words);
    let on = ShapeKind::ALL.iter().position(|k| *k == now).unwrap_or(0);
    let tip = Tip::new("Shape", "The shape of the ground it covers");
    let mut to = None;
    let back = land::property(ui, "area-shape", tip, own.then_some("as usual"), |w| {
        to = Combo::new("area-shape", tip, words[on], w).choose(ui, &words, on);
    });
    if back {
        cx.actions.push(Action::SetArea { index, area: None, merge: None });
        return false;
    }
    if let Some(k) = to.map(|n| ShapeKind::ALL[n]).filter(|k| *k != now) {
        let yaw = cx.app.session.flag_yaw(index);
        store(cx, index, area_edit::with_shape(&area, k, yaw).map_err(|e| e.to_string()), None);
        return false;
    }
    let mut next = area.clone();
    let mut changed = false;
    let mut gone = None;
    match &mut next.shape {
        Shape::Radius(r) | Shape::Sphere(r) => changed |= number(ui, "area-radius", "Radius", "How far it reaches from its middle", r),
        Shape::Box { half } => {
            let mut whole = half.map(|h| h * 2.0);
            let tip = Tip::new("Size", "How long it is along its own X and Y").note("World units");
            land::property(ui, "area-size", tip, None, |w| changed |= pair(ui, "area-size", tip, w, &mut whole));
            if changed {
                *half = whole.map(|w| w * 0.5);
            }
        }
        Shape::Path(points) => gone = corners(ui, points, &mut changed),
    }
    // A ball has no height: its radius is all of it.
    if !matches!(next.shape, Shape::Sphere(_)) {
        changed |= number(ui, "area-below", "Below", "How far it goes down from the flag", &mut next.below);
        changed |= number(ui, "area-above", "Above", "How far it goes up from the flag", &mut next.above);
    }
    ui.dummy([0.0, space::ICON]);
    if let Some(i) = gone {
        store(cx, index, area_edit::remove_point(&area, i).map_err(|e| e.to_string()), None);
        return false;
    }
    changed && store(cx, index, next.validate().map(|()| next).map_err(|e| e.to_string()), Some(area_merge_key(index)))
}
