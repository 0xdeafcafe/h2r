//! Playback's cameras, from the recorded state alone: a free camera, and
//! any player's third person. A player's first person is a playback-only
//! function of the recorded state too, [`FirstPersonSource`]; until one is
//! given (it waits on the seats port, S1) the rig answers
//! [`CameraGap::FirstPersonPending`] and the view keeps its last camera.

use film::state::{Frame, NONE};
use frame_scene::RenderCamera;

use crate::playback::Sample;

/// Which view the rig draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Free,
    /// Behind player `player` (its track id), looking along its aim.
    ThirdPerson { player: u32 },
    /// Through player `player`'s eyes ([`FirstPersonSource`]).
    FirstPerson { player: u32 },
}

/// Why the rig could not place the camera this frame. The rig keeps the
/// camera it last placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraGap {
    /// The player is not in the film at this tick.
    NoPlayer(u32),
    /// The player is between lives: no unit to follow.
    NoUnit(u32),
    /// First person needs a [`FirstPersonSource`], which the seats port (S1)
    /// provides.
    FirstPersonPending,
}

/// A player's first person from the recorded state: the eye and its
/// direction at `sample`, a playback-only function (no sim runs). The seats
/// port gives the game's own one.
pub trait FirstPersonSource {
    fn camera(&self, sample: &Sample<'_>, player: u32, base: &RenderCamera) -> Option<RenderCamera>;
}

/// The free camera: a place, a heading and a pitch, z up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Free {
    pub position: [f32; 3],
    /// Radians about z, 0 along +x.
    pub yaw: f32,
    /// Radians, positive up, held inside the poles.
    pub pitch: f32,
}

impl Free {
    pub fn forward(&self) -> [f32; 3] {
        let (cy, sy, cp, sp) = (self.yaw.cos(), self.yaw.sin(), self.pitch.cos(), self.pitch.sin());
        [cy * cp, sy * cp, sp]
    }

    /// Turn by `yaw` and `pitch` radians.
    pub fn look(&mut self, yaw: f32, pitch: f32) {
        self.yaw = (self.yaw + yaw).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + pitch).clamp(-1.55, 1.55);
    }

    /// Move `forward`, `right` and `up` world units, along the view.
    pub fn fly(&mut self, forward: f32, right: f32, up: f32) {
        let f = self.forward();
        let r = [self.yaw.sin(), -self.yaw.cos(), 0.0];
        for i in 0..3 {
            self.position[i] += f[i] * forward + r[i] * right;
        }
        self.position[2] += up;
    }

    /// The free camera at `camera`'s place, facing its way.
    pub fn at(camera: &RenderCamera) -> Self {
        let f = camera.forward;
        Self { position: camera.position, yaw: f[1].atan2(f[0]), pitch: f[2].clamp(-1.0, 1.0).asin() }
    }
}

/// The rig: the mode, the free camera and the lens.
pub struct Rig {
    pub mode: Mode,
    pub free: Free,
    /// World units behind a followed player.
    pub distance: f32,
    /// Vertical field of view, radians.
    pub fov: f32,
    pub viewport: [i16; 4],
    pub first_person: Option<Box<dyn FirstPersonSource + Send>>,
    last: Option<RenderCamera>,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            mode: Mode::Free,
            free: Free { position: [0.0, 0.0, 2.0], yaw: 0.0, pitch: 0.0 },
            distance: 2.5,
            fov: 70f32.to_radians(),
            viewport: [0, 0, 480, 640],
            first_person: None,
            last: None,
        }
    }
}

fn lens(rig: &Rig, position: [f32; 3], forward: [f32; 3]) -> RenderCamera {
    RenderCamera {
        position,
        forward,
        up: [0.0, 0.0, 1.0],
        fov: rig.fov,
        projection_xy: None,
        viewport: rig.viewport,
        near: 0.0625,
        far: 1024.0,
    }
}

impl Rig {
    /// The camera for `sample`. A gap keeps the last camera placed (the
    /// free camera's before any) and says why.
    pub fn camera(&mut self, sample: &Sample<'_>) -> (RenderCamera, Option<CameraGap>) {
        let placed = match self.mode {
            Mode::Free => Ok(lens(self, self.free.position, self.free.forward())),
            Mode::ThirdPerson { player } => self.third_person(sample, player),
            Mode::FirstPerson { player } => {
                let base = self.last.unwrap_or_else(|| lens(self, self.free.position, self.free.forward()));
                match &self.first_person {
                    Some(source) => source.camera(sample, player, &base).ok_or(CameraGap::NoUnit(player)),
                    None => Err(CameraGap::FirstPersonPending),
                }
            }
        };
        match placed {
            Ok(camera) => {
                self.last = Some(camera);
                (camera, None)
            }
            Err(gap) => (self.last.unwrap_or_else(|| lens(self, self.free.position, self.free.forward())), Some(gap)),
        }
    }

    fn third_person(&self, sample: &Sample<'_>, player: u32) -> Result<RenderCamera, CameraGap> {
        let unit = unit_of(sample.frame, player)?;
        let pose = sample.object(unit).ok_or(CameraGap::NoUnit(player))?;
        let aim = sample
            .frame
            .object(unit)
            .and_then(|o| o.unit)
            .map(|u| u.aim)
            .and_then(|a| {
                let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
                (l > 1e-6).then(|| a.map(|x| x / l))
            })
            .unwrap_or(pose.transform.forward);
        // The eye sits above the unit's origin; the camera backs off along
        // the aim from there.
        let eye = [pose.transform.position[0], pose.transform.position[1], pose.transform.position[2] + 0.6];
        let position = [0, 1, 2].map(|i| eye[i] - aim[i] * self.distance);
        Ok(lens(self, position, aim))
    }
}

/// Player `player`'s unit at `frame`.
pub fn unit_of(frame: &Frame, player: u32) -> Result<u32, CameraGap> {
    let p = frame.player(player).ok_or(CameraGap::NoPlayer(player))?;
    if p.unit == NONE {
        return Err(CameraGap::NoUnit(player));
    }
    Ok(p.unit)
}
