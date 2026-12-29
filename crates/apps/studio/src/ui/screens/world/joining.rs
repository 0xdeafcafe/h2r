//! What letting go of a structure carried over the level does: the opening
//! it joins stands out in the picture with its size, and both are named
//! (docs/apps/studio/structure-pack.md, "In Studio's Library").

use super::metres::METRES;
use crate::app::App;
use crate::app::structure_shelf::Coming;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::marks::Over;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;
use scenario_edit::geometry::Vec3;

/// Carries on what is said of structure `key` over `at`, or puts it away.
pub(super) fn follow(cx: &mut Cx<'_, '_>, picture: Area, over: Option<(String, Vec3)>) {
    if over.is_none() {
        cx.app.nothing_coming();
    }
    let coming = over.and_then(|(key, at)| cx.app.structure_coming(&key, at));
    if let Some(coming) = &coming {
        draw(cx, picture, coming);
    }
    cx.app.structure_shelf.coming = coming;
}

fn draw(cx: &Cx<'_, '_>, picture: Area, coming: &Coming) {
    let Some((seam, to)) = &coming.joins else { return };
    let ui = cx.ui;
    let ((min, max), room) = (picture.corners(), picture.size());
    let marks = Over::new(min, room);
    let camera = cx.app.session.camera();
    let seen = |p: Vec3| camera.project(p, room[0] / room[1].max(1.0));
    let corners = seam.frame.map(seen);
    let round: Vec<_> = corners.iter().copied().chain([corners[0]]).collect();
    marks.trace(&round, t::OK, false);
    // Its width over its head, its height at the side it is seen from first.
    let point = |p: [f32; 2]| [min[0] + p[0] * room[0], min[1] + p[1] * room[1]];
    let between = |a: usize, b: usize| {
        let [a, b] = [point(corners[a]?), point(corners[b]?)];
        Some([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5])
    };
    let [w, h] = seam.size.map(|v| format!("{:.1} m", v * METRES));
    picture.overlay(ui, |_| {
        if let Some([x, y]) = between(2, 3) {
            marks.chip(ui, [x - size::TOOL, y - size::TOOL - space::WORD], &w, t::TEXT);
        }
        let left = if corners[0].zip(corners[1]).is_some_and(|(a, b)| a[0] <= b[0]) { (0, 3) } else { (1, 2) };
        if let Some([x, y]) = between(left.0, left.1) {
            let wide = ui.calc_text_size(&h)[0] + 2.0 * space::WORD;
            marks.chip(ui, [x - wide - space::WORD, y - size::TOOL * 0.5], &h, t::TEXT);
        }
        marks.chip_of(ui, [min[0] + space::WORD, min[1] + space::WORD], Some(Icon::Building), &format!("{to} / {}", seam.opening), t::TEXT);
        let foot = [min[0] + space::WORD, max[1] - size::TOOL - space::WORD];
        marks.chip_of(ui, foot, Some(Icon::Done), &fits(coming), t::TEXT);
    });
}

/// What is known of the two openings before it is let go.
fn fits(coming: &Coming) -> String {
    let Some((seam, _)) = &coming.joins else { return String::new() };
    // `Doorway 2` is a doorway.
    let kind = seam.opening.split(' ').next().unwrap_or("Opening");
    format!("{kind}s match in size{}", if seam.shut { " and outline" } else { ". Their outlines differ" })
}

/// How large the whole level carried is: `79 × 91 × 98 m`.
pub(super) fn size(app: &App) -> Option<String> {
    let [x, y, z] = app.structure_shelf.coming.as_ref()?.size?.map(|v| v * METRES);
    Some(format!("{x:.0} × {y:.0} × {z:.0} m"))
}

/// The status line while one is carried.
pub(super) fn hint(app: &App) -> Option<String> {
    let coming = app.structure_shelf.coming.as_ref()?;
    Some(match &coming.joins {
        Some((seam, to)) => format!("Release to join {} to {to} at {}. Escape puts it back.", coming.name, seam.opening),
        None => format!("Release to place {}. Escape puts it back.", coming.name),
    })
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::structure_shelf::Seam;
    use structure_pack::Stand;

    #[test]
    fn a_structure_carried_over_an_opening_says_what_it_joins() {
        let mut app = App::new();
        assert_eq!(hint(&app), None, "nothing is carried");
        let seam = Seam {
            stand: Stand { at: [0.0; 3], turn: 0.0 }, to: 1, opening: "Doorway 1".into(),
            frame: [[0.0; 3]; 4], size: [1.0, 1.5], shut: false,
        };
        let mut coming = Coming { name: "West walkway".into(), joins: None, size: None };
        app.structure_shelf.coming = Some(coming.clone());
        assert_eq!(hint(&app).unwrap(), "Release to place West walkway. Escape puts it back.");
        assert_eq!(size(&app), None, "it is not read yet");
        app.structure_shelf.coming.as_mut().unwrap().size = Some([26.0, 30.0, 32.0]);
        assert_eq!(size(&app).unwrap(), "79 × 91 × 98 m");
        coming.joins = Some((seam.clone(), "West tower".into()));
        assert_eq!(fits(&coming), "Doorways match in size. Their outlines differ");
        app.structure_shelf.coming = Some(coming);
        assert_eq!(hint(&app).unwrap(), "Release to join West walkway to West tower at Doorway 1. Escape puts it back.");
        let shut = Coming { name: String::new(), joins: Some((Seam { shut: true, ..seam }, String::new())), size: None };
        assert_eq!(fits(&shut), "Doorways match in size and outline");
    }
}
