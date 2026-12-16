//! The Camera track's property lanes on the Cinematics timeline
//! (docs/apps/studio/cinematics.md, "Camera lanes"): the track's fold-out
//! arrow opens a lane each for the camera's position, rotation, lens and
//! the screen's fade, with the value drawn inline as a curve
//! (`app::cinematics::lanes`) and the script's keys as glyphs by how the
//! value leaves them ([`key_glyph`]: a square holds, a diamond moves along
//! a line, a circle eases). A key under the pointer grows and shows its
//! move as a handle to where it lands; a click puts the playhead on it.
//! The values are the script's: the lanes read, they do not edit.
use std::cell::Cell;

use dear_imgui_rs::{DrawListMut, MouseButton, Ui};

use crate::app::cinematics::lanes::{self, Ease, Lane};
use crate::app::cinematics::timeline::{self, View};
use crate::app::cinematics::{CinematicAction, CinematicsTool};
use crate::app::Action;
use crate::theme;

/// One property lane's height.
pub const LANE_H: f32 = 22.0;
/// How far apart (points) the curve is sampled.
const STEP: f32 = 3.0;
/// How near (points) the pointer must come to a key.
const NEAR: f32 = 6.0;

/// The colours of a three-value lane's x, y and z (or yaw, pitch and
/// roll), as the gizmo's axes; a one-value lane's.
const AXES: [[f32; 4]; 3] = [theme::ERROR, theme::OK, theme::ACCENT];
const ONE: [f32; 4] = theme::WARN;

thread_local! {
    /// Whether the Camera track's lanes are open (the panel's own, for the
    /// session).
    static OPEN: Cell<bool> = const { Cell::new(false) };
}

/// Whether the Camera track's lanes are open.
pub fn open() -> bool {
    OPEN.with(Cell::get)
}

/// The room the lanes take under the Camera track.
pub fn height(open: bool) -> f32 {
    if open { LANE_H * Lane::ALL.len() as f32 } else { 0.0 }
}

/// A key's glyph at `c`, `r` across from its middle: a square for a key
/// that holds (a cut), a diamond for one that moves along a line, a circle
/// for one that eases. Filled in `colour`, outlined in the canvas's ink.
pub fn key_glyph(dl: &DrawListMut<'_>, c: [f32; 2], ease: Ease, r: f32, colour: [f32; 4]) {
    let ink = theme::TIMELINE_INK;
    match ease {
        Ease::Hold => {
            dl.add_rect([c[0] - r, c[1] - r], [c[0] + r, c[1] + r], colour).filled(true).build();
            dl.add_rect([c[0] - r, c[1] - r], [c[0] + r, c[1] + r], ink).build();
        }
        Ease::Linear => {
            let pts = vec![[c[0], c[1] - r - 1.0], [c[0] + r + 1.0, c[1]], [c[0], c[1] + r + 1.0], [c[0] - r - 1.0, c[1]]];
            dl.add_polyline(pts.clone(), colour).filled(true).build();
            dl.add_polyline(pts, ink).build();
        }
        Ease::Smooth => {
            dl.add_circle(c, r + 0.5, colour).filled(true).build();
            dl.add_circle(c, r + 0.5, ink).build();
        }
    }
}

/// The ease of a recording channel's key, for its glyph.
pub fn ease_of(interp: hs::recording_curves::Interp) -> Ease {
    match interp {
        hs::recording_curves::Interp::Step => Ease::Hold,
        hs::recording_curves::Interp::Linear => Ease::Linear,
        hs::recording_curves::Interp::Smooth => Ease::Smooth,
    }
}

/// The Camera track's fold-out arrow at `(a, z)` of its header: shown
/// while open or while the header is under the pointer.
pub(super) fn toggle(ui: &Ui, dl: &DrawListMut<'_>, at: [f32; 2], h: f32, head: f32, (a, z): (f32, f32)) {
    let on = open();
    let (x, y) = (at[0] + a, at[1] + (h - 14.0) * 0.5);
    ui.set_cursor_screen_pos([x, y]);
    ui.invisible_button("##tl-camera-lanes", [(z - a).max(1.0), 14.0]);
    let hot = ui.is_item_hovered();
    let row_hot = ui.is_mouse_hovering_rect(at, [at[0] + head, at[1] + h]);
    let c = if hot { theme::TEXT } else { theme::DIM };
    let mx = x + (z - a) * 0.5;
    if on {
        dl.add_triangle([mx - 4.0, y + 4.0], [mx + 4.0, y + 4.0], [mx, y + 11.0], c).filled(true).build();
    } else if hot || row_hot {
        dl.add_triangle([mx - 3.0, y + 3.0], [mx - 3.0, y + 11.0], [mx + 4.0, y + 7.0], c).filled(true).build();
    }
    if hot {
        ui.set_item_tooltip(if on { "Hide the camera's lanes" } else { "Show the camera's position, rotation, lens and fade as lanes" });
    }
    if ui.is_item_clicked() {
        OPEN.with(|o| o.set(!on));
    }
}

/// The values a lane shows in its header at the playhead.
fn readout(lane: Lane, v: &[f32]) -> String {
    match (lane, v) {
        (Lane::Lens, [f]) => format!("{f:.1}\u{b0}"),
        (Lane::Fade, [f]) => format!("{:.0}%", f * 100.0),
        (Lane::Position, [x, y, z]) => format!("{x:.1} {y:.1} {z:.1}"),
        (Lane::Rotation, [a, b, c]) => format!("{a:.0}\u{b0} {b:.0}\u{b0} {c:.0}\u{b0}"),
        _ => String::new(),
    }
}

/// The lanes from `y`, `origin_x` the headers' left edge and `x0` the
/// canvas's: each lane's name and its value at the shown tick, the curve
/// and the keys. The room they took.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    tool: &CinematicsTool,
    view: &View,
    [origin_x, x0, width]: [f32; 3],
    head: f32,
    y: f32,
    ticks: u32,
    actions: &mut Vec<Action>,
) -> f32 {
    let Some(row) = tool.row() else {
        return 0.0;
    };
    let tl = &row.timeline;
    let points = tool.shown_points();
    let keys = lanes::keys(tl);
    let at = |tick: f32| x0 + view.x(tick);
    // The visible columns, a sample each STEP points.
    let (a, z) = (at(0.0).max(x0), at(ticks as f32).min(x0 + width));
    let mut samples = Vec::new();
    let mut x = a;
    while x <= z {
        samples.push(view.tick(x - x0).round().clamp(0.0, ticks as f32) as u32);
        x += STEP;
    }
    let shown = tool.shown_tick();
    let mouse = ui.io().mouse_pos();
    let mut hot_key = None;
    for (li, lane) in Lane::ALL.into_iter().enumerate() {
        let ly = y + li as f32 * LANE_H;
        let (top, bot) = (ly + 3.0, ly + LANE_H - 3.0);
        // The header: the lane's name and its value at the shown tick.
        dl.add_rect([origin_x, ly], [x0, ly + LANE_H], theme::CANVAS).filled(true).build();
        dl.add_text([origin_x + 38.0, ly + (LANE_H - ui.text_line_height()) * 0.5], theme::DIM, lane.name());
        if let Some(v) = lanes::value_at(lane, tl, &points, shown) {
            let text = readout(lane, &v);
            let w = ui.calc_text_size(&text)[0];
            if 38.0 + ui.calc_text_size(lane.name())[0] + 8.0 + w <= head - 4.0 {
                dl.add_text([origin_x + head - 4.0 - w, ly + (LANE_H - ui.text_line_height()) * 0.5], theme::FAINT, &text);
            }
        }
        dl.add_line([origin_x, ly + LANE_H], [x0 + width, ly + LANE_H], theme::faded(theme::RULE, 0.6)).build();
        let _clip = dl.push_clip_rect([x0, ly], [x0 + width, ly + LANE_H], true);
        if z > a {
            dl.add_rect([a, ly], [z, ly + LANE_H], theme::INPUT).filled(true).build();
        }
        // The curve: one line a value, broken where the camera has none.
        let s = lanes::sample(lane, tl, &points, &samples);
        for (k, range) in s.range.iter().enumerate() {
            let colour = if lane.width() == 1 { ONE } else { AXES[k] };
            let mut run: Vec<[f32; 2]> = Vec::new();
            for (tick, v) in &s.at {
                match v.as_ref().and_then(|v| v.get(k)) {
                    Some(&v) => run.push([at(*tick as f32), bot - lanes::share(v, *range) * (bot - top)]),
                    None => {
                        if run.len() > 1 {
                            dl.add_polyline(std::mem::take(&mut run), theme::faded(colour, 0.85)).thickness(1.25).build();
                        }
                        run.clear();
                    }
                }
            }
            if run.len() > 1 {
                dl.add_polyline(run, theme::faded(colour, 0.85)).thickness(1.25).build();
            }
        }
        // The keys, on the lane's middle line.
        let my = (top + bot) * 0.5;
        for (ki, k) in keys.iter().enumerate().filter(|(_, k)| k.lane == lane) {
            let kx = at(k.tick as f32);
            if kx < x0 - 8.0 || kx > x0 + width + 8.0 {
                continue;
            }
            let hot = (mouse[0] - kx).abs() <= NEAR && mouse[1] >= ly && mouse[1] < ly + LANE_H;
            if hot {
                hot_key = Some(ki);
                // The handle: the move from the key to where it lands.
                if k.ticks > 0 {
                    let end = at(k.tick.saturating_add(k.ticks) as f32);
                    dl.add_line([kx, my], [end, my], theme::faded(theme::TEXT, 0.7)).thickness(1.5).build();
                    dl.add_circle([end, my], 2.5, theme::TEXT).filled(true).build();
                }
            }
            key_glyph(dl, [kx, my], k.ease, if hot { 5.0 } else { 3.5 }, if hot { theme::TEXT } else { theme::faded(theme::TEXT, 0.8) });
        }
    }
    // A key under the pointer: what it is, and a click goes to it.
    let h = height(true);
    if let Some(ki) = hot_key
        && ui.is_window_hovered()
    {
        let k = keys[ki];
        let how = match (k.ease, k.ticks) {
            (Ease::Hold, _) => "a cut: it holds".to_owned(),
            (Ease::Linear, t) => format!("along a line over {}", timeline::seconds(t)),
            (Ease::Smooth, t) => format!("eased over {}", timeline::seconds(t)),
        };
        ui.set_tooltip(format!("{} key at {}: {how}. Click to put the playhead on it", k.lane.name(), timeline::time_in(k.tick, tool.view.time)));
        if ui.is_mouse_clicked(MouseButton::Left) {
            actions.push(Action::Cinematic(CinematicAction::Scrub(k.tick)));
            actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lanes_take_room_only_while_open() {
        assert_eq!(height(false), 0.0);
        assert_eq!(height(true), LANE_H * 4.0);
    }

    #[test]
    fn a_lane_reads_its_value_in_its_header() {
        assert_eq!(readout(Lane::Lens, &[52.26]), "52.3\u{b0}");
        assert_eq!(readout(Lane::Fade, &[0.5]), "50%");
        assert_eq!(readout(Lane::Position, &[1.0, 2.26, -3.0]), "1.0 2.3 -3.0");
        assert_eq!(readout(Lane::Lens, &[]), "");
    }

    #[test]
    fn a_recording_key_draws_by_its_interpolation() {
        use hs::recording_curves::Interp;
        assert_eq!(ease_of(Interp::Step), Ease::Hold);
        assert_eq!(ease_of(Interp::Linear), Ease::Linear);
        assert_eq!(ease_of(Interp::Smooth), Ease::Smooth);
    }
}
