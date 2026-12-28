//! Sun and moon handles over the level, and the marks of its clouds while the
//! Clouds tab is worked in. The Sky pane and The day hold playback, cycle,
//! cloud cover and time controls.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};

use crate::app::clouds_hands::CloudGrip;
use crate::app::environment::{self as env, SkyPick};
use crate::app::level_tab::LevelTab;
use crate::app::sky_pick;
use crate::theme::{self, Paint};
use crate::ui::kit::marks::Over;
use scenario_edit::geometry::Camera;

use super::cloud_marks::{self, Placed};
use super::desk::Desk;
use super::stage::{Sky, Stage};

const SUN_R: f32 = 8.0;
const MOON_R: f32 = 6.5;
const SUN_COLOUR: [f32; 4] = [1.0, 0.84, 0.36, 1.0];
const MOON_COLOUR: [f32; 4] = [0.78, 0.86, 1.0, 1.0];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Sun { moon: bool },
}

/// A mark of the clouds that is held.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CloudDrag {
    grip: CloudGrip,
    /// It was refused, and does nothing until it is let go of.
    refused: bool,
}

#[derive(Default)]
pub struct Daylight {
    drag: Option<Drag>,
    clouds: Option<CloudDrag>,
    last_sun: Option<[f32; 2]>,
}

pub(crate) fn shown(desk: &Desk<'_>, size: [f32; 2]) -> bool {
    matches!(desk.level_tab, Some(LevelTab::Lighting | LevelTab::Environment))
        && size[0] >= 260.0 && size[1] >= 120.0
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

impl Daylight {
    /// Draws the sun and moon handles and returns whether they own the pointer.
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
            self.clouds = None;
            return (false, false);
        };
        let mouse = ui.io().mouse_pos();
        if !ui.is_mouse_down(MouseButton::Left) {
            self.drag = None;
            self.last_sun = None;
        }
        let (over_sun, using_sun) = self.sun_handle(ui, sky, origin, size, camera, mouse);
        let free = !over_sun && !using_sun;
        let (over_clouds, using_clouds) = self.cloud_marks(ui, sky, origin, size, camera, mouse, free);
        (over_sun || over_clouds, using_sun || using_clouds)
    }

    /// The marks round the clouds the picture looks at. Each is dragged, and
    /// Escape puts it back.
    #[allow(clippy::too_many_arguments)]
    fn cloud_marks(&mut self, ui: &Ui, sky: &mut dyn Sky, origin: [f32; 2], size: [f32; 2], camera: &Camera, mouse: [f32; 2], free: bool) -> (bool, bool) {
        let aspect = size[0] / size[1].max(1.0);
        let (eye, looks) = (camera.eye(), camera.ray(0.5, 0.5, aspect).dir);
        let Some(seen) = sky.cloud_marks(eye, looks) else {
            if self.clouds.take().is_some() {
                sky.clouds_let_go(false);
            }
            return (false, false);
        };
        // So far off that the way alone says where it is in the picture.
        let far = camera.near_far().1 * 0.5;
        let placed = Placed::new(&seen, |way| camera.project([0, 1, 2].map(|n| eye[n] + way[n] * far), aspect));
        let at = [mouse[0] - origin[0], mouse[1] - origin[1]];
        let inside = at[0] >= 0.0 && at[1] >= 0.0 && at[0] <= size[0] && at[1] <= size[1];
        let over = (free && inside && self.clouds.is_none()).then(|| placed.mark(size, at)).flatten();
        let way = camera.ray(at[0] / size[0].max(1.0), at[1] / size[1].max(1.0), aspect).dir;
        if let Some(grip) = over
            && ui.is_mouse_clicked(MouseButton::Left)
        {
            let held = sky.clouds_hold(grip, eye, way, looks);
            self.clouds = Some(CloudDrag { grip, refused: held.is_err() });
            if let Err(why) = held {
                sky.say(why);
            }
        }
        let using = self.clouds;
        if let Some(drag) = using {
            crate::perf::keep_drawing("clouds in the sky");
            let back = ui.is_key_pressed(Key::Escape);
            if back || !ui.is_mouse_down(MouseButton::Left) {
                sky.clouds_let_go(back);
                self.clouds = None;
            } else if !drag.refused && let Err(why) = sky.clouds_pull(way, ui.io().key_shift()) {
                sky.say(why);
                self.clouds = Some(CloudDrag { refused: true, ..drag });
            }
            ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
        }
        placed.draw(ui, &Over::new(origin, size), using.map(|d| d.grip).or(over));
        if let Some(grip) = over {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
            crate::ui::kit::tips::now(ui, cloud_marks::does(grip));
        }
        (over.is_some(), using.is_some())
    }

    /// The sun's handle in the sky, and the moon's at night.
    fn sun_handle(&mut self, ui: &Ui, sky: &mut dyn Sky, origin: [f32; 2], size: [f32; 2], camera: &Camera, mouse: [f32; 2]) -> (bool, bool) {
        let aspect = size[0] / size[1].max(1.0);
        // Where the handles stand and which the pointer is on: the shared
        // test `view.pick` answers with (`app::sky_pick`).
        let Some(lights) = sky.lights() else { return (false, false) };
        let scripted = lights.scripted;
        let handles = sky_pick::handles(camera, aspect, &lights, 1.0);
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
            crate::ui::kit::tips::now(ui, format!("{what} \u{b7} drag to move the sun, click to edit"));
        }
        (hover_sun || hover_moon, dragging)
    }

}
