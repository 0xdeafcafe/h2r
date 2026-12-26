//! The level check's findings over the viewport (docs/apps/studio/playtest.md,
//! "Level readiness"): while the Playtest tab shows the check, each finding
//! with a place is a dot in its kind's colour, and the one picked in the
//! panel is a larger ringed dot with its line beside it. Nothing draws on
//! the other tabs, or while a playtest result is on show.
use dear_imgui_rs::Ui;
use scenario_edit::geometry::Camera;

use super::desk::Desk;
use crate::app::level_tab::LevelTab;
use crate::app::playtest_static::Kind;
use crate::theme;

/// A finding's dot radius, and the picked one's, in points.
const DOT: f32 = 5.0;
const PICKED: f32 = 8.0;

/// A kind's colour, in the panel and the viewport alike: red for what
/// spoils a match from its first second, amber for what traps or
/// strands a player, blue for floor no one reaches (floor outside the map is a dimmer dot).
pub fn colour(kind: Kind) -> [f32; 4] {
    match kind {
        Kind::NoMesh | Kind::InSight => theme::ERROR,
        Kind::OffMesh | Kind::Unreachable | Kind::OneWay => theme::WARN,
        Kind::Island => theme::INFO,
    }
}

/// Whether the viewport marks the check now.
pub fn shown(desk: &Desk<'_>) -> bool {
    desk.level_tab == Some(LevelTab::Playtest) && !desk.playtest.is_shown()
}

/// The findings in world space, for the game to draw
/// (`super::world_marks`): a dot each, and the picked one larger and
/// ringed ([`overlay`]'s captions stay Studio's).
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    if !shown(desk) {
        return;
    }
    let Some(Ok(report)) = &desk.readiness.report else {
        return;
    };
    for p in &report.info {
        if let Some(at) = p.at {
            marks.dot(at, WORLD_DOT * 0.8, theme::faded(theme::INFO, 0.35));
        }
    }
    let focus = desk.readiness.focus;
    for (i, p) in report.problems.iter().enumerate() {
        let Some(at) = p.at else { continue };
        let c = colour(p.kind);
        if Some(i) == focus {
            marks.dot(at, WORLD_DOT * 1.6, c);
            marks.ring(at, WORLD_DOT * 3.0, c, 1.5);
        } else {
            marks.dot(at, WORLD_DOT, c);
        }
    }
}

/// A finding's dot radius in world units (a glyph: it grows with distance
/// to keep its size on screen).
const WORLD_DOT: f32 = 0.12;

/// Draw the findings over the viewport image at `rect` (origin and size).
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    if !shown(desk) {
        return;
    }
    let Some(Ok(report)) = &desk.readiness.report else {
        return;
    };
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: [f32; 3]| {
        cam.project(p, aspect)
            .map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]])
    };
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    // What the mesh shows by design (floor outside the map, ledges, drops):
    // dim blue dots, under the findings.
    for p in report.info.iter().filter(|_| !by_game) {
        if let Some(at) = p.at.and_then(&screen) {
            dl.add_circle(at, DOT - 1.0, theme::faded(theme::INFO, 0.35)).filled(true).build();
        }
    }
    let focus = desk.readiness.focus;
    // The picked one last, so it draws over the rest.
    let order = report
        .problems
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != focus)
        .chain(focus.and_then(|i| report.problems.get(i).map(|p| (i, p))));
    for (i, p) in order {
        let Some(at) = p.at.and_then(&screen) else {
            continue;
        };
        let c = colour(p.kind);
        if Some(i) == focus {
            if !by_game {
                dl.add_circle(at, PICKED + 2.0, theme::SHADOW).filled(true).build();
                dl.add_circle(at, PICKED, c).filled(true).build();
                dl.add_circle(at, PICKED + 5.0, c).thickness(1.5).build();
            }
            let text = p.plain.as_str();
            let size = ui.calc_text_size(text);
            let from = [at[0] + PICKED + 8.0, at[1] - size[1] * 0.5];
            dl.add_rect(
                [from[0] - 4.0, from[1] - 2.0],
                [from[0] + size[0] + 4.0, from[1] + size[1] + 2.0],
                theme::faded(theme::SHADOW, 0.85),
            )
            .rounding(theme::CONTROL_R)
            .filled(true)
            .build();
            dl.add_text(from, theme::TEXT, text);
        } else if !by_game {
            dl.add_circle(at, DOT + 1.5, theme::SHADOW).filled(true).build();
            dl.add_circle(at, DOT, c).filled(true).build();
        }
    }
}
