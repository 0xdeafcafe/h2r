//! The panes at the foot: every point in a table, what is wrong with the
//! track, and the file it is written as.

use dear_imgui_rs::{Key, StyleVar};
use jma::camera_track::{self as ct, Severity};

use super::{CameraTrack, Does, MENU, Now, change, pick, point_menu, run};
use crate::app::assets::SourceView;
use crate::app::assets::camera_track::PointEdit;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::findings::{self, Finding, FindingHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{scroll, still};
use crate::ui::kit::{code, menu};
use crate::ui::shell::Cx;

const VALUE_W: f32 = 104.0;
const LINE_H: f32 = 16.0;

impl CameraTrack {
    pub(super) fn points(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let (ui, room) = (cx.ui, cx.room);
        let value = |title| Column { title, width: VALUE_W, right: true };
        let columns = [Column { title: "Point", width: 0.0, right: false }, value("Pitch"), value("Forward"), value("Left"), value("Up")];
        still(ui, "##track-points-head", [room[0], size::BAND], || {
            if let Some(by) = row::table_head(ui, "track-by", &columns, self.sorted) {
                row::sort_by(&mut self.sorted, by);
            }
        });
        let mut order: Vec<usize> = (0..now.points.len()).collect();
        if let Some((by, down)) = self.sorted.filter(|(by, _)| *by > 0) {
            let value = |i: usize| match by {
                1 => now.points[i].pitch(),
                _ => now.points[i].position[by - 2],
            };
            order.sort_by(|a, b| value(*a).total_cmp(&value(*b)));
            if !down {
                order.reverse();
            }
        } else if self.sorted == Some((0, false)) {
            order.reverse();
        }
        scroll(ui, "##track-points", [room[0], (room[1] - size::BAND).max(size::ROW)], || {
            for i in order {
                let p = &now.points[i];
                let values = p.position.map(|v| format!("{v:.3}"));
                let name = i.to_string();
                let pitch = format!("{:.1}\u{b0}", p.pitch().to_degrees());
                let cells = [name.as_str(), &pitch, &values[0], &values[1], &values[2]];
                let hit = row::table_row_with(ui, &format!("track-point-{i}"), Some(Icon::Point), &columns, &cells, now.on == Some(i), cx.focused, None);
                let asks = hit.asks_menu(ui);
                if hit.clicked || asks {
                    pick(Some(i));
                }
                if asks {
                    menu::open_at(ui, MENU, Some(crate::ui::controls::popup_anchor::Rect { min: hit.min, max: hit.max }));
                }
                if hit.key(ui, Key::Delete) {
                    pick(Some(i));
                    run(cx.app, &now.asset, Does::Remove);
                }
            }
            point_menu(ui, cx.app, &now.asset, MENU);
        });
    }
}

/// What puts `f` right, and what its link says of that.
fn fix(now: &Now, f: &ct::Finding) -> Option<(PointEdit, &'static str, &'static str)> {
    match (f.code, f.point) {
        ("order", _) if ct::falls(&now.points) => Some((PointEdit::Flip, "Flip every point", "Turns every pitch over, so they rise")),
        ("unit" | "pitch_only", Some(index)) => {
            let pitch = Some(now.points.get(index)?.pitch().to_degrees()).filter(|v| v.is_finite())?;
            let edit = PointEdit::One { index, position: None, pitch: Some(pitch), orientation: None };
            Some((edit, "Keep its pitch alone", "Takes out every other turn"))
        }
        _ => None,
    }
}

pub(super) fn check(cx: &mut Cx<'_, '_>, now: &Now) {
    let (ui, room) = (cx.ui, cx.room);
    if now.findings.is_empty() {
        let hint = "Points out of order, a turn that is more than pitch and ends that stop short are listed here";
        feedback::empty(ui, "track-clean", Icon::Done, "Nothing is wrong with it", hint, None, room);
        return;
    }
    let top = ui.cursor_screen_pos()[1];
    findings::head(ui, "track-check", None);
    let high = (room[1] - (ui.cursor_screen_pos()[1] - top)).max(1.0);
    let mut asked = None;
    scroll(ui, "##track-check", [room[0], high], || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        for (n, f) in now.findings.iter().enumerate() {
            let id = format!("track-check-{n}");
            let level = if f.severity == Severity::Error { Level::Error } else { Level::Warning };
            let place = f.point.map_or_else(|| "The whole track".to_owned(), |i| format!("point {i}"));
            let on = f.point.is_some() && f.point == now.on;
            let mut row = Finding::new(&id, level, &f.why, &place).selected(on, cx.focused);
            if let Some((_, words, does)) = fix(now, f) {
                row = row.fix(words, does);
            }
            if let Some(hit) = row.show(ui).0 {
                asked = Some((n, hit == FindingHit::Fix));
            }
        }
    });
    let Some((f, fixes)) = asked.and_then(|(n, fixes)| Some((now.findings.get(n)?, fixes))) else { return };
    if f.point.is_some() {
        pick(f.point);
    }
    if let Some((edit, ..)) = fix(now, f).filter(|_| fixes) {
        change(cx.app, &now.asset, &edit);
    }
}

/// The file the track is written as, to read.
pub(super) fn source(cx: &mut Cx<'_, '_>, now: &Now) {
    let (ui, room) = (cx.ui, cx.room);
    let Some(SourceView::Tag(yaml)) = cx.app.source_asset(now.doc).map(|s| &s.view) else { return };
    scroll(ui, "##track-source", room, || {
        let [x, y] = ui.cursor_screen_pos();
        let lines = yaml.split('\n').count();
        let gutter = code::gutter_width(ui, lines, space::ICON);
        code::line_numbers(ui, yaml, 0, &[], [x, y], gutter, space::ICON, LINE_H);
        code::paint(ui, yaml, &[], [x + gutter + space::ICON, y], LINE_H);
        ui.dummy([room[0] * 0.5, lines as f32 * LINE_H]);
    });
}
