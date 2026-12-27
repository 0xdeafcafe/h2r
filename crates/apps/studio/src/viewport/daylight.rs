//! The level viewport's time of day (docs/apps/studio/light-lens.md,
//! "Time of day"): a slim bar along the picture's foot and the sun's (and at
//! night the moon's) handle in the sky, while a lighting tool is open
//! ([`wanted`]).
//!
//! ```text
//!  [▶] |▒▒▒░░░░░░◐░░░░░▒▒▒▒▒▒▒☀▒▒▒▒▒▒▒░░░░| 17:30  Dawn Noon Dusk Night  Day = 24 min ▾  Static ▾  ☁ ──●── 40%
//! ```
//!
//! The track is the 24-hour day, night dark and day light, the sun's and
//! the moon's icons riding it where they are up. Dragging the track
//! scrubs: each frame the hour changes it goes to `environment::set_hour`
//! (the viewport's preview and a paired game follow that frame). Play runs
//! the cycle from the hour shown at the chosen speed; the cycle type and
//! speed are menus (Real time is the map's world's day,
//! `environment::speeds`). The cloud slider sets the cover of the map's
//! `clds` tag from clear to overcast (`app::clouds::set_cover`), live while
//! it drags; a map with no cloud layer reads None. Grabbing the
//! sun moves it over the dome (`environment::set_sun`): on the world's
//! day path the bar follows its hour, off it the bar reads "Custom sun"
//! with Reset. A scripted map's bar says which script moves the sun.
//! The state is `app::environment`'s; this only draws and reads the mouse.
use timeline::host_clock::Instant;

use dear_imgui_rs::{MouseButton, MouseCursor, Ui};

use crate::app::environment::{self as env, CycleKind, PRESETS, SkyPick, SunAt};
use crate::app::level_tab::LevelTab;
use crate::app::sky_pick;
use super::desk::Desk;
use super::stage::{Sky, Stage};
use scenario_edit::geometry::Camera;
use crate::theme::{self, Face, Paint, Press};
use crate::ui::controls::CHEVRON;

/// The bar's height and its inset from the picture's edges, points.
const HEIGHT: f32 = 30.0;
const INSET: f32 = 8.0;
/// A control's height in the bar.
pub(super) const CONTROL: f32 = 22.0;
/// Whether the bar has the cloud cover, which is a tag of the map's that the
/// running game draws.
const CLOUDS: bool = cfg!(feature = "native");
/// The cover slider's width.
const COVER_WIDTH: f32 = 84.0;
/// The sun's and the moon's drawn radius, points.
const SUN_R: f32 = 8.0;
const MOON_R: f32 = 6.5;

const SUN_COLOUR: [f32; 4] = [1.0, 0.84, 0.36, 1.0];
const MOON_COLOUR: [f32; 4] = [0.78, 0.86, 1.0, 1.0];
const NIGHT_FILL: [f32; 4] = [0.07, 0.09, 0.16, 0.92];
const DAY_FILL: [f32; 4] = [0.36, 0.52, 0.74, 0.92];
const DUSK_FILL: [f32; 4] = [0.78, 0.47, 0.30, 0.92];

/// What the clock says of a time of day no file has. The browser keeps one as
/// the drag ends.
const UNSAVED: &str = if cfg!(feature = "native") {
    "Not saved: Save environment keeps it; a map switch or Quit asks first"
} else {
    "Not kept yet: the browser keeps it once you let go"
};

/// What a drag holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Track,
    Cover,
    /// The sun, or the moon (`true`), whose opposite the sun takes.
    Sun { moon: bool },
}

/// The bar's and the handle's state between frames.
#[derive(Default)]
pub struct Daylight {
    drag: Option<Drag>,
    /// The last value a drag sent, so an unmoved pointer sends nothing.
    last: Option<f32>,
    last_sun: Option<[f32; 2]>,
}

/// One frame's layout of the bar.
struct Bar {
    a: [f32; 2],
    b: [f32; 2],
}

/// Whether the open tool is about light: Lighting, or Environment, which
/// owns the time of day. The other tools keep the picture clear of it.
pub(crate) fn wanted(desk: &Desk<'_>) -> bool {
    matches!(desk.level_tab, Some(LevelTab::Lighting | LevelTab::Environment))
}

/// Whether a picture `size` points across shows the bar (and the handles).
pub(crate) fn shown(desk: &Desk<'_>, size: [f32; 2]) -> bool {
    wanted(desk) && size[0] >= 260.0 && size[1] >= 120.0
}

/// How far above a picture's foot the status rows start: the time-of-day
/// bar's room when it is drawn (`bar`, [`shown`]), else the plain inset
/// (`viewport::status_rows`).
pub(crate) fn foot_clearance(bar: bool) -> f32 {
    if bar { HEIGHT + INSET + 4.0 } else { INSET }
}

/// The bar's top on a picture `height` points high, as a share of the
/// height: the sun's and the moon's handles stand above it, and a click
/// below it is the bar's (`view.pick`).
pub(crate) fn foot(height: f32) -> f32 {
    1.0 - (HEIGHT + INSET) / height.max(1.0)
}

fn inside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    p[0] >= a[0] && p[0] <= b[0] && p[1] >= a[1] && p[1] <= b[1]
}

/// The day's fill at `hour`, as the preview's sky would take it.
fn fill_of(hour: f32) -> [f32; 4] {
    let p = native_render::sun_cycle::pose(hour);
    let day = native_render::day_cycle::smoothstep(-10.0, 12.0, p.pitch);
    let dusk = (1.0 - (p.pitch / 20.0).abs()).clamp(0.0, 1.0);
    let mix = |a: [f32; 4], b: [f32; 4], t: f32| -> [f32; 4] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) };
    mix(mix(NIGHT_FILL, DAY_FILL, day), DUSK_FILL, dusk * 0.7)
}

fn sun_icon(dl: &Paint, c: [f32; 2], r: f32, colour: [f32; 4], hot: bool) {
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::FRAC_PI_4;
        let (s, co) = a.sin_cos();
        dl.add_line([c[0] + co * (r + 2.0), c[1] + s * (r + 2.0)], [c[0] + co * (r + 5.0), c[1] + s * (r + 5.0)], colour)
            .thickness(1.5)
            .build();
    }
    dl.add_circle(c, r, colour).build();
    if hot {
        dl.add_circle(c, r + 8.0, theme::TEXT).filled(false).build();
    }
}

fn moon_icon(dl: &Paint, c: [f32; 2], r: f32, behind: [f32; 4], hot: bool) {
    dl.add_circle(c, r, MOON_COLOUR).build();
    dl.add_circle([c[0] + r * 0.45, c[1] - r * 0.3], r * 0.85, behind).build();
    if hot {
        dl.add_circle(c, r + 8.0, theme::TEXT).filled(false).build();
    }
}

fn cloud_icon(dl: &Paint, c: [f32; 2], colour: [f32; 4]) {
    dl.add_circle([c[0] - 3.5, c[1] + 1.0], 3.5, colour).build();
    dl.add_circle([c[0] + 1.0, c[1] - 1.5], 4.5, colour).build();
    dl.add_circle([c[0] + 5.0, c[1] + 1.5], 3.0, colour).build();
    dl.add_rect([c[0] - 3.5, c[1] + 1.0], [c[0] + 5.0, c[1] + 4.5], colour).filled(true).build();
}

/// A bar command: its face, its text, and whether it was clicked.
pub(super) fn command(ui: &Ui, dl: &Paint, a: [f32; 2], text: &str, selected: bool, mouse: [f32; 2], enabled: bool) -> (bool, [f32; 2]) {
    let w = ui.calc_text_size(text)[0] + 12.0;
    let b = [a[0] + w, a[1] + CONTROL];
    let hovered = enabled && inside(mouse, a, b);
    let held = hovered && ui.is_mouse_down(MouseButton::Left);
    theme::paint_face(dl, a, b, Face::Bare, Press { selected, hovered, held });
    let ink = if enabled { theme::TEXT } else { theme::faded(theme::TEXT, 0.45) };
    dl.add_text([a[0] + 6.0, a[1] + (CONTROL - ui.text_line_height()) * 0.5], ink, text);
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
    }
    (hovered && ui.is_mouse_clicked(MouseButton::Left), b)
}

impl Daylight {
    /// Draws the bar and the sun's handle over the picture at `origin`,
    /// `size`, and runs their mouse. Returns whether the pointer is over
    /// either and whether one is being dragged, so picking and the camera
    /// leave the mouse alone. Nothing shows with no level open, or outside
    /// the lighting tools ([`wanted`]).
    pub(crate) fn run(&mut self, ui: &Ui, stage: &mut dyn Stage, origin: [f32; 2], size: [f32; 2], camera: &Camera) -> (bool, bool) {
        let level = stage.sky_mut().is_some_and(|sky| {
            let level = sky.ensure();
            // A day that plays goes on under any tool.
            if level && sky.state().playing() {
                crate::perf::keep_drawing("time of day");
            }
            level
        });
        let shown = level && shown(&stage.desk(), size);
        let Some(sky) = stage.sky_mut().filter(|_| shown) else {
            self.drag = None;
            return (false, false);
        };
        let mouse = ui.io().mouse_pos();
        if !ui.is_mouse_down(MouseButton::Left) {
            self.drag = None;
            self.last = None;
            self.last_sun = None;
        }
        let (over_sun, using_sun) = self.sun_handle(ui, sky, origin, size, camera, mouse);
        let (over_bar, using_bar) = self.bar(ui, sky, origin, size, mouse);
        (over_sun || over_bar, using_sun || using_bar)
    }

    /// The sun's handle in the sky, and the moon's at night.
    fn sun_handle(&mut self, ui: &Ui, sky: &mut dyn Sky, origin: [f32; 2], size: [f32; 2], camera: &Camera, mouse: [f32; 2]) -> (bool, bool) {
        let aspect = size[0] / size[1].max(1.0);
        // Where the handles stand and which the pointer is on: the shared
        // test `view.pick` answers with (`app::sky_pick`).
        let Some(lights) = sky.lights() else { return (false, false) };
        let scripted = lights.scripted;
        let handles = sky_pick::handles(camera, aspect, &lights, foot(size[1]));
        let px = |uv: Option<[f32; 2]>| uv.map(|uv| [origin[0] + uv[0] * size[0], origin[1] + uv[1] * size[1]]);
        let (sun_px, moon_px) = (px(handles.sun), px(handles.moon));
        let mouse_uv = [(mouse[0] - origin[0]) / size[0].max(1.0), (mouse[1] - origin[1]) / size[1].max(1.0)];
        let on = (self.drag.is_none() && !scripted).then(|| sky_pick::light_at(&handles, mouse_uv, size)).flatten();
        let hover_sun = on == Some(sky_pick::Light::Sun);
        let hover_moon = on == Some(sky_pick::Light::Moon);
        if (hover_sun || hover_moon) && ui.is_mouse_clicked(MouseButton::Left) {
            self.drag = Some(Drag::Sun { moon: hover_moon });
            sky.pick(Some(SkyPick::Sun));
        }
        let dragging = matches!(self.drag, Some(Drag::Sun { .. }));
        if let Some(Drag::Sun { moon }) = self.drag {
            let uv = [(mouse[0] - origin[0]) / size[0], (mouse[1] - origin[1]) / size[1]];
            let dir = camera.ray(uv[0], uv[1], aspect).dir;
            let dir = if moon { dir.map(|c| -c) } else { dir };
            let [yaw, pitch] = env::angles_of(dir);
            let moved = self.last_sun.is_none_or(|[y, p]| (y - yaw).abs() > 0.05 || (p - pitch).abs() > 0.05);
            if moved {
                self.last_sun = Some([yaw, pitch]);
                if let Err(why) = sky.set_sun(yaw, pitch) {
                    sky.say(why);
                }
            }
            ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
        }
        let dl = theme::paint();
        let night_behind = [0.10, 0.12, 0.18, 1.0];
        if let Some(p) = sun_px {
            sun_icon(&dl, p, SUN_R, SUN_COLOUR, hover_sun || (dragging && self.drag == Some(Drag::Sun { moon: false })));
        }
        if let Some(p) = moon_px {
            moon_icon(&dl, p, MOON_R, night_behind, hover_moon || self.drag == Some(Drag::Sun { moon: true }));
        }
        if hover_sun || hover_moon {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
            let what = if hover_moon { "Moon" } else { "Sun" };
            ui.tooltip_text(format!("{what} \u{b7} drag to move the sun, click to edit"));
        }
        (hover_sun || hover_moon, dragging)
    }

    /// The time-of-day bar along the picture's foot.
    fn bar(&mut self, ui: &Ui, sky: &mut dyn Sky, origin: [f32; 2], size: [f32; 2], mouse: [f32; 2]) -> (bool, bool) {
        let bar = Bar {
            a: [origin[0] + INSET, origin[1] + size[1] - INSET - HEIGHT],
            b: [origin[0] + size[0] - INSET, origin[1] + size[1] - INSET],
        };
        let over = inside(mouse, bar.a, bar.b);
        let now = Instant::now();
        let scripted_by = sky.scripted_by();
        let speeds = sky.speeds();
        let cover_now = sky.cover();
        let state = sky.state();
        let kind = state.draft.kind;
        let scripted = kind == CycleKind::Scripted;
        let hour = state.hour_now(now);
        let custom = state.draft.sun.is_some();
        let own = matches!(state.sun_at(now), SunAt::Own) && !scripted;
        let playing = state.playing();
        let unsaved = state.dirty();
        let period = state.draft.period_minutes;
        let cover = cover_now.map(|(c, _)| c);
        let cover_set = cover_now.is_some_and(|(_, set)| set);
        let dl = theme::paint();
        dl.add_rect(bar.a, bar.b, theme::faded(theme::CANVAS, 0.88)).rounding(6.0).filled(true).build();
        let y = bar.a[1] + (HEIGHT - CONTROL) * 0.5;
        let mut said: Option<Result<(), String>> = None;

        // Play / Pause.
        let mut x = bar.a[0] + 4.0;
        let play_label = if playing { "||" } else { theme::icon::PLAY };
        let (clicked, b) = command(ui, &dl, [x, y], play_label, playing, mouse, !scripted);
        if clicked {
            said = Some(sky.set_playing(!playing));
        }
        if inside(mouse, [x, y], b) {
            ui.tooltip_text(if playing { "Pause the day here" } else { "Play the day from here" });
        }
        x = b[0] + 6.0;

        // The right side, measured first: the clock, presets, speed, cycle
        // type and the cloud cover.
        let clock = if custom { "Custom sun".to_owned() } else if own { "Sky's sun".to_owned() } else { env::clock(hour) };
        // A live change no file holds says so by the clock at once.
        let clock = if unsaved { format!("{clock} \u{b7} {}", env::UNSAVED) } else { clock };
        let speed_label = speeds
            .iter()
            .find(|(_, m)| (m - period).abs() < 1e-3)
            .map_or_else(|| format!("Day = {period:.0} min"), |(n, _)| (*n).to_owned());
        let width = |t: &str| ui.calc_text_size(t)[0] + 12.0;
        let presets_w: f32 = PRESETS.iter().map(|(n, _)| width(n) + 2.0).sum();
        let right_fixed = width(&clock) + 6.0 + width(&format!("{speed_label} {CHEVRON}")) + 6.0
            + width(&format!("{} {CHEVRON}", kind.label())) + 6.0 + if CLOUDS { 22.0 + COVER_WIDTH + 44.0 } else { 0.0 }
            + if custom { width("Reset") + 4.0 } else { 0.0 };
        let show_presets = bar.b[0] - x - right_fixed - presets_w > 160.0;
        let track_end = bar.b[0] - right_fixed - if show_presets { presets_w + 6.0 } else { 0.0 } - 6.0;
        let track = ([x, y], [track_end.max(x + 60.0), y + CONTROL]);

        // The track: night to day, the sun and the moon riding it.
        let tw = track.1[0] - track.0[0];
        let x_of = |h: f32| track.0[0] + tw * (h / 24.0);
        let slices = 48;
        for i in 0..slices {
            let h = (i as f32 + 0.5) * 24.0 / slices as f32;
            let a = [x_of(i as f32 * 24.0 / slices as f32), track.0[1]];
            let b = [x_of((i + 1) as f32 * 24.0 / slices as f32), track.1[1]];
            let mut c = fill_of(h);
            if scripted {
                c = theme::faded(c, 0.4);
            }
            dl.add_rect(a, b, c).filled(true).build();
        }
        dl.add_rect(track.0, track.1, theme::CONTROL_BORDER).rounding(4.0).build();
        for h in [6.0, 12.0, 18.0] {
            let tx = x_of(h);
            dl.add_line([tx, track.1[1] - 4.0], [tx, track.1[1]], theme::faded(theme::TEXT, 0.5)).build();
        }
        let track_hover = inside(mouse, track.0, track.1) && !scripted;
        if track_hover && self.drag.is_none() && ui.is_mouse_clicked(MouseButton::Left) {
            self.drag = Some(Drag::Track);
        }
        if self.drag == Some(Drag::Track) {
            let h = ((mouse[0] - track.0[0]) / tw * 24.0).clamp(0.0, 24.0);
            // Snap to the minute, and send once a frame at most.
            let h = (h * 60.0).round() / 60.0;
            if self.last.is_none_or(|l| (l - h).abs() > 1e-4) {
                self.last = Some(h);
                said = Some(sky.set_hour(h));
            }
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        if scripted {
            let text = match &scripted_by {
                Some(s) => format!("Scripted: {s} moves the sun"),
                None => "Scripted: the map's script moves the sun".to_owned(),
            };
            dl.add_text([track.0[0] + 8.0, track.0[1] + (CONTROL - ui.text_line_height()) * 0.5], theme::TEXT, text);
        } else {
            let hour = sky.state().hour_now(now);
            let cy = (track.0[1] + track.1[1]) * 0.5;
            let p = native_render::sun_cycle::pose(hour);
            let behind = fill_of(hour);
            if custom {
                dl.add_text([track.0[0] + 8.0, track.0[1] + (CONTROL - ui.text_line_height()) * 0.5], theme::TEXT, "Custom sun: off the day's path");
            } else if p.pitch > -10.0 {
                sun_icon(&dl, [x_of(hour), cy], 5.0, SUN_COLOUR, false);
            } else {
                moon_icon(&dl, [x_of(hour), cy], 5.0, behind, false);
            }
            if !custom {
                dl.add_line([x_of(hour), track.0[1]], [x_of(hour), track.1[1]], theme::faded(theme::TEXT, 0.6)).build();
            }
            if track_hover && self.drag.is_none() {
                let at = ((mouse[0] - track.0[0]) / tw * 24.0).clamp(0.0, 24.0);
                ui.tooltip_text(format!("{}: click or drag to set the time of day", env::clock(at)));
                ui.set_mouse_cursor(Some(MouseCursor::Hand));
            }
        }
        x = track.1[0] + 6.0;

        // The clock, or the custom sun's Reset.
        let (_, b) = command(ui, &dl, [x, y], &clock, false, [f32::NAN; 2], true);
        if unsaved && inside(mouse, [x, y], b) {
            ui.tooltip_text(UNSAVED);
        }
        x = b[0] + 4.0;
        if custom {
            let (clicked, b) = command(ui, &dl, [x, y], "Reset", false, mouse, true);
            if clicked {
                said = Some(sky.reset_sun());
            }
            x = b[0] + 6.0;
        }
        if show_presets {
            for (name, h) in PRESETS {
                let (clicked, b) = command(ui, &dl, [x, y], name, false, mouse, !scripted);
                if clicked {
                    said = Some(sky.set_hour(h));
                }
                x = b[0] + 2.0;
            }
            x += 4.0;
        }

        // The cycle's speed and type: menus.
        let (clicked, b) = command(ui, &dl, [x, y], &format!("{speed_label} {CHEVRON}"), false, mouse, !scripted);
        if clicked {
            crate::ui::controls::open_popup_from(ui, "##daylight-speed", crate::ui::controls::popup_anchor::Rect { min: [x, y], max: b });
        }
        if inside(mouse, [x, y], b) {
            ui.tooltip_text("How many real minutes one whole day lasts while it plays");
        }
        x = b[0] + 6.0;
        let (clicked, b) = command(ui, &dl, [x, y], &format!("{} {CHEVRON}", kind.label()), false, mouse, true);
        if clicked {
            crate::ui::controls::open_popup_from(ui, "##daylight-kind", crate::ui::controls::popup_anchor::Rect { min: [x, y], max: b });
        }
        if inside(mouse, [x, y], b) {
            ui.tooltip_text(kind.blurb());
        }
        x = b[0] + 8.0;

        // The cloud cover: clear to overcast.
        if CLOUDS {
            let icon_at = [x + 8.0, y + CONTROL * 0.5];
            let icon_hover = inside(mouse, [x, y], [x + 18.0, y + CONTROL]);
            cloud_icon(&dl, icon_at, if icon_hover { theme::TEXT } else { theme::DIM });
            if icon_hover {
                ui.tooltip_text(match (cover, cover_set) {
                    (None, _) => "Cloud cover: this scenario has no clds tag (the Environment tool's Add clouds)",
                    (Some(_), true) => "Cloud cover: changed, not saved; click for the saved tag's",
                    (Some(_), false) => "Cloud cover: the map's clds tag; drag the slider to change it",
                });
                if ui.is_mouse_clicked(MouseButton::Left) && cover_set {
                    said = Some(sky.set_cover(None, true));
                }
            }
            x += 22.0;
            let slider = ([x, y + CONTROL * 0.5 - 2.0], [x + COVER_WIDTH, y + CONTROL * 0.5 + 2.0]);
            dl.add_rect(slider.0, slider.1, theme::INPUT).rounding(2.0).filled(true).build();
            let shown = cover.unwrap_or(0.0);
            dl.add_rect(slider.0, [x + COVER_WIDTH * shown, slider.1[1]], theme::DIM).rounding(2.0).filled(true).build();
            let knob = [x + COVER_WIDTH * shown, y + CONTROL * 0.5];
            let slider_hover = inside(mouse, [x - 4.0, y], [x + COVER_WIDTH + 4.0, y + CONTROL]);
            dl.add_circle(knob, 5.0, if cover_set { theme::TEXT } else { theme::FAINT }).build();
            if slider_hover && self.drag.is_none() && ui.is_mouse_clicked(MouseButton::Left) {
                self.drag = Some(Drag::Cover);
                self.last = None;
            }
            if self.drag == Some(Drag::Cover) {
                let c = ((mouse[0] - x) / COVER_WIDTH).clamp(0.0, 1.0);
                let c = (c * 100.0).round() / 100.0;
                if self.last.is_none_or(|l| (l - c).abs() > 1e-4) {
                    let begin = self.last.is_none();
                    self.last = Some(c);
                    said = Some(sky.set_cover(Some(c), begin));
                }
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            } else if slider_hover {
                ui.set_mouse_cursor(Some(MouseCursor::Hand));
                ui.tooltip_text("Cloud cover: clear to overcast");
            }
            let label = cover.map_or_else(|| "None".to_owned(), |c| format!("{:.0}%", c * 100.0));
            dl.add_text([x + COVER_WIDTH + 8.0, y + (CONTROL - ui.text_line_height()) * 0.5], theme::FAINT, label);
        }

        // The menus.
        if let Some(_p) = crate::ui::controls::begin_popup_below(ui, "##daylight-speed") {
            for (name, minutes) in speeds {
                if ui.selectable_config(name).selected((minutes - period).abs() < 1e-3).build() {
                    said = Some(sky.set_speed(minutes));
                }
            }
        }
        if let Some(_p) = crate::ui::controls::begin_popup_below(ui, "##daylight-kind") {
            for k in CycleKind::ALL {
                if ui.selectable_config(k.label()).selected(k == kind).build() {
                    said = Some(sky.set_kind(k));
                }
                if ui.is_item_hovered() {
                    ui.set_item_tooltip(k.blurb());
                }
            }
        }

        if let Some(Err(why)) = said {
            sky.say(why);
        }
        let using = matches!(self.drag, Some(Drag::Track | Drag::Cover));
        (over, using)
    }
}
