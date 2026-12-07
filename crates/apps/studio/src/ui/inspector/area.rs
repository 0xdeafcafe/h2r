//! The inspector's **Area** rows for a netgame flag
//! (docs/formats/game-markers/gametype-markers.md, "Studio"), in the
//! Properties column (`ui/props.rs`): the shape (Radius, Box, Sphere or
//! Path), the radius or half lengths, Below and Above (a sphere has none),
//! the path's points as typed numbers, Clear, and for a retail hill's
//! corners one line with **Convert to area** on it. Every edit goes
//! through [`Action::SetArea`] as one undo step (a drag is one step), and
//! an area `Area::validate` refuses goes to the status line with its
//! sentence and leaves the document as it was.
use crate::ui::{controls, props};
use dear_imgui_rs::Ui;
use scenario_edit::AreaFrom;
use scenario_edit::area_edit::{self, ShapeKind};
use scenario_edit::marker_view::game_markers::area::MIN_POINTS;
use scenario_edit::marker_view::game_markers::{Area, Shape};

use crate::app::{Action, App};
use crate::theme::{self, icon};

/// The merge key of area edits to flag `index`: a drag is one undo step.
pub(crate) fn merge_key(index: usize) -> u64 {
    0xa7ea_0000_0000 | index as u64
}

/// Stores `next` for flag `index` when it validates, else says why not.
fn store(app: &mut App, index: usize, next: Result<Area, String>, merge: bool) {
    match next {
        Ok(area) => app.dispatch(Action::SetArea {
            index,
            area: Some(area),
            merge: merge.then(|| merge_key(index)),
        }),
        Err(why) => app.error(why),
    }
}

/// The rows, for the one selected flag `index`.
pub(super) fn rows(ui: &Ui, app: &mut App, index: usize) {
    let corners = app.session.hill_corners(index);
    if !corners.is_empty() {
        theme::section(ui, "Area");
        let at = corners.iter().position(|&i| i == index).map_or(0, |p| p + 1);
        props::label(ui, "area", &props::Label {
            text: "Area",
            unit: "",
            help: "A hill's corners have no area of their own: three or more corners of one hill and number outline it",
            mixed: false,
            shipped: None,
        });
        ui.align_text_to_frame_padding();
        ui.text_colored(theme::DIM, format!("Corner {at} of {}", corners.len()));
        ui.same_line_with_spacing(0.0, 8.0);
        if controls::ghost(ui, "Convert to area", "convert-hill") {
            app.dispatch(Action::ConvertHill(index));
        }
        ui.set_item_tooltip(
            "Replace the corners with one flag at their middle, its area their hull (one undo step)",
        );
        return;
    }
    let Some((_, area, from)) = app.session.editable_area(index) else {
        return;
    };
    theme::section(ui, "Area");
    let _id = ui.push_id(index);

    // Shape: one segmented row, the default cylinder said in its tooltip.
    let kind = ShapeKind::of(&area.shape);
    let help = if from == AreaFrom::Default {
        "Not shaped: the default cylinder. An edit stores an area"
    } else {
        "The area's shape"
    };
    props::label(ui, "shape", &props::Label { text: "Shape", unit: "", help, mixed: false, shipped: None });
    let names: Vec<&str> = ShapeKind::ALL.iter().map(|k| k.name()).collect();
    let now = ShapeKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
    if let Some(picked) = controls::segmented(ui, &names, "area-shape", now)
        && let Some(&k) = ShapeKind::ALL.get(picked)
        && k != kind
    {
        let yaw = app.session.flag_yaw(index);
        let next = area_edit::with_shape(&area, k, yaw).map_err(|e| e.to_string());
        store(app, index, next, false);
    }

    let mut next = area.clone();
    let mut changed = false;
    let mut done = false;
    match &mut next.shape {
        Shape::Radius(r) | Shape::Sphere(r) => {
            changed |= number(ui, "Radius", r, &mut done);
        }
        Shape::Box { half } => {
            for (i, name) in ["Half X", "Half Y"].into_iter().enumerate() {
                changed |= number(ui, name, &mut half[i], &mut done);
            }
        }
        Shape::Path(_) => {}
    }
    // A ball has no height: its radius is all of it.
    if !matches!(next.shape, Shape::Sphere(_)) {
        changed |= number(ui, "Below", &mut next.below, &mut done);
        changed |= number(ui, "Above", &mut next.above, &mut done);
    }

    let mut remove = None;
    if let Shape::Path(points) = &mut next.shape {
        let n = points.len();
        for (i, p) in points.iter_mut().enumerate() {
            let _row = ui.push_id(i);
            let text = format!("Point {}", i + 1);
            props::label(ui, &format!("point-{i}"), &props::Label { text: &text, unit: "wu", help: "A corner of the path, X and Y", mixed: false, shipped: None });
            let each = ((ui.content_region_avail()[0] - theme::control_h() - 8.0) * 0.5).max(24.0);
            for (k, axis) in ["x", "y"].into_iter().enumerate() {
                if k > 0 {
                    ui.same_line_with_spacing(0.0, 4.0);
                }
                changed |= theme::number_f32(ui, &format!("##{axis}"), &mut p[k], each, 0.05, 2);
                done |= ui.is_item_deactivated_after_edit();
            }
            ui.same_line_with_spacing(0.0, 4.0);
            let off = ui.begin_disabled_with_cond(n <= MIN_POINTS);
            if controls::tool(ui, icon::CLOSE, "remove-point", false, false) {
                remove = Some(i);
            }
            off.end();
            ui.set_item_tooltip(if n <= MIN_POINTS { "A path keeps at least 3 points" } else { "Remove this point" });
        }
    }
    if let Some(i) = remove {
        let r = area_edit::remove_point(&area, i).map_err(|e| e.to_string());
        store(app, index, r, false);
        return;
    }
    if changed {
        let valid = next.validate().map(|()| next).map_err(|e| e.to_string());
        store(app, index, valid, true);
    }
    if from == AreaFrom::Stored {
        props::indent(ui);
        if controls::ghost(ui, "Clear area", "clear-area") {
            app.dispatch(Action::SetArea {
                index,
                area: None,
                merge: None,
            });
        }
        ui.set_item_tooltip("Back to the type's default area");
    }
    if done {
        app.dispatch(Action::SealEdit);
    }
}

/// A labelled number row in world units; `done` is set when an edit ends.
fn number(ui: &Ui, label: &str, v: &mut f32, done: &mut bool) -> bool {
    props::label(ui, label, &props::Label { text: label, unit: "wu", help: "", mixed: false, shipped: None });
    let changed = theme::number_f32(ui, &format!("##{label}"), v, ui.content_region_avail()[0], 0.05, 2);
    *done |= ui.is_item_deactivated_after_edit();
    changed
}
