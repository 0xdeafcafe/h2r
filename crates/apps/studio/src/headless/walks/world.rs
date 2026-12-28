use std::{cell::Cell, time::Duration};

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::MouseButton;
use geometry_edit::mesh_edit::math::{Vec3, dot, length, sub};

use super::{Step, Walk, picture::Rect};
use crate::camera;

pub(super) fn point([x, y]: [f32; 2]) -> String {
    format!("{x},{y}")
}

/// A campaign level's first picture has all of it to read and upload.
const SETTLES: Duration = Duration::from_secs(180);

impl Walk<'_> {
    /// A frame of the right revision can still be from the previous eye.
    pub(super) fn settled(&mut self) -> Result<()> {
        ensure!(self.app.session.is_open(), "no open level");
        self.input(Step::Wait(3))?;
        let first = Cell::new(None);
        let wait = self.until_for(SETTLES, "World picture and camera", |w| {
            let view = &w.app.pairing.level_view;
            let vp = &w.h.studio.viewport;
            let want = w.app.session.camera();
            if view.failure().is_some() {
                return true;
            }
            let matches = |eye, forward| {
                length(sub(eye, want.eye())) < 0.001 && length(sub(forward, want.forward())) < 0.0001
            };
            let frame = view.picture().and_then(|p| p.frame());
            let Some(frame) = frame.filter(|f| f.camera.is_some_and(|c| matches(c.position, c.forward)))
                .filter(|_| vp.shown().is_some() && vp.drawn_by.is_some_and(|c| matches(c.eye(), c.forward())))
            else {
                first.set(None);
                return false;
            };
            let since = first.get().unwrap_or(frame.present);
            first.set(Some(since));
            view.settled_frame(w.app.session.world_rev(), since)
        });
        let view = &self.app.pairing.level_view;
        let info = view.json(self.app.session.world_rev());
        wait.with_context(|| {
            let frame = view.picture().and_then(|p| p.frame());
            let want = self.app.session.camera();
            format!("World settled={} reading={} first matching={:?} displayed={:?} wanted={:?} facing={:?} {info}",
                info["settled"], info["reading"], first.get(), frame.map(|f| (f.tick, f.present, f.camera)),
                want.eye(), want.forward())
        })?;
        ensure!(view.failure().is_none() && info["edits"]["state"] == "shown", "{info}");
        Ok(())
    }

    pub(super) fn view(&self) -> Result<Rect> {
        let [x, y, w, h] = self.h.studio.viewport.shown().context("World is not drawn")?;
        Ok([x, y, x + w, y + h])
    }

    pub(super) fn project(&self, p: Vec3) -> Result<[f32; 2]> {
        let [l, t, r, b] = self.view()?;
        let lens = self.h.studio.viewport.drawn_by.context("no World camera")?;
        let [u, v] = lens.project(p, (r - l) / (b - t)).context("point behind camera")?;
        ensure!((0.0..1.0).contains(&u) && (0.0..1.0).contains(&v), "{p:?} outside World at {u},{v}");
        Ok([l + u * (r - l), t + v * (b - t)])
    }

    /// Fly by right-dragging, then dolly on the wheel. The target camera
    /// is a scratch copy used only to calculate a distance in mouse points.
    fn face(&mut self, p: Vec3) -> Result<()> {
        let c = *self.app.session.camera();
        let mut to = c;
        camera::retarget(&mut to, p);
        let dx = ((c.yaw - camera::near_angle(c.yaw, to.yaw)) / camera::LOOK).round();
        let dy = ((to.pitch - c.pitch) / camera::LOOK).round();
        let [l, t, r, b] = self.view()?;
        let x = ((l + r - dx) * 0.5).clamp(l + 32., r - 32.).round();
        let y = ((t + b - dy) * 0.5).clamp(t + 32., b - 32.).round();
        self.h.aim(&point([x, y]))?;
        self.input(Step::Wait(2))?;
        if dx != 0. || dy != 0. {
            self.h.button(MouseButton::Right, true);
            self.input(Step::Wait(1))?;
            self.h.aim(&point([x + dx, y + dy]))?;
            self.input(Step::Wait(1))?;
            self.h.button(MouseButton::Right, false);
            self.input(Step::Wait(2))?;
        }
        self.h.aim(&point([(l + r) / 2., (t + b) / 2.]))?;
        self.input(Step::Wait(2))
    }

    pub(super) fn look(&mut self, eye: Vec3, at: Vec3) -> Result<()> {
        // Correct for the integer mouse grid, especially on the long
        // trip from a level's opening camera.
        for _ in 0..4 {
            let delta = sub(eye, self.app.session.camera().eye());
            if length(delta) < 0.001 {
                break;
            }
            self.face(eye)?;
            let c = self.app.session.camera();
            let step = c.distance.max(camera::MIN_DISTANCE) * camera::DOLLY_STEP;
            self.input(Step::Wheel(dot(delta, c.forward()) / step))?;
        }
        self.face(at)?;
        self.settled()?;
        let camera = self.app.session.camera();
        let got = camera.eye();
        ensure!(length(sub(got, eye)) < 0.01, "camera at {got:?}, expected {eye:?}");
        let target = sub(at, got);
        ensure!(dot(camera.forward(), target) > 0.9999 * length(target), "camera missed {at:?}");
        self.project(at)?;
        Ok(())
    }
}
