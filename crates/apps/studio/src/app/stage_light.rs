//! The Pose stage's light (docs/apps/studio/pose-studio.md, "Lighting"):
//! a rig of a key, a fill, a rim and a sky-and-ground ambient, its ten
//! fixed [`PRESETS`] and the rigs saved under the data root
//! (`studio/pose-lights.json`), and the rig made into the lighting record
//! the game's object shaders read ([`Rig::object_light`]), with no guest.
//!
//! ```text
//!  Rig { key, fill, rim, ambient, follow camera, exposure }
//!        |  each lamp toward (yaw, pitch) in the camera's frame or the stage's
//!        v
//!  candidates: key, fill, rim, the ambient's sky-minus-ground from above
//!        |  the two strongest -> primary, secondary; the rest -> ambient / 4
//!        v
//!  ObjectLight { ambient, primary + direction, secondary + direction }
//!        x 2^exposure, the record clamps each colour to 0..1
//! ```

use level_objects::host::ObjectLight;
use scenario_edit::geometry::Camera;
use serde::{Deserialize, Serialize};

use super::App;
use super::pose_background::Background;

/// Where saved rigs are kept, under the data root.
pub const LIGHTS_FILE: &str = "studio/pose-lights.json";

/// The strongest each lamp, the ambient and the exposure go.
pub const KEY_MAX: f32 = 4.0;
pub const FILL_MAX: f32 = 2.0;
pub const RIM_MAX: f32 = 4.0;
pub const AMBIENT_MAX: f32 = 2.0;
pub const EXPOSURE: [f32; 2] = [-3.0, 3.0];

/// The record's colour for a lamp of strength 1 facing the surface: at 2
/// a lamp alone draws the base map whole (the record's 0.5), as the 3D
/// sky's far models are lit.
pub const LAMP_SCALE: f32 = 0.25;
/// The record's ambient for an ambient of strength 1: the base map whole
/// at 1, so Flat is the reference with no shading.
pub const AMBIENT_SCALE: f32 = 0.5;

/// One light of the rig: toward it (`yaw` round, `pitch` up, degrees, as
/// `crate::ui::kit::adjust::direction_ball` sets them: yaw 0 from the right, 90 from
/// behind the character, 180 from the left, 270 from the camera), its
/// colour and strength.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lamp {
    pub yaw: f32,
    pub pitch: f32,
    pub colour: [f32; 3],
    pub strength: f32,
}

/// Light from everywhere: `sky` from above, `ground` from below.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ambient {
    pub sky: [f32; 3],
    pub ground: [f32; 3],
    pub strength: f32,
}

/// The stage's light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rig {
    pub key: Lamp,
    pub fill: Lamp,
    pub rim: Lamp,
    pub ambient: Ambient,
    /// The lamps' directions are the camera's (an orbit keeps the look);
    /// off, the stage's (as a camera in front of the character sees it).
    pub follow_camera: bool,
    /// Stops, [`EXPOSURE`]: the record's colours times `2^exposure`.
    pub exposure: f32,
}

/// A fixed rig, by its id.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub tip: &'static str,
    pub rig: Rig,
}

const fn lamp(yaw: f32, pitch: f32, colour: [f32; 3], strength: f32) -> Lamp {
    Lamp { yaw, pitch, colour, strength }
}

const OFF: Lamp = lamp(270.0, 0.0, [1.0; 3], 0.0);
const WHITE: [f32; 3] = [1.0; 3];
const NEUTRAL: ([f32; 3], [f32; 3]) = ([0.92, 0.93, 0.95], [0.72, 0.70, 0.67]);

const fn rig(key: Lamp, fill: Lamp, rim: Lamp, ambient: ([f32; 3], [f32; 3]), strength: f32, follow_camera: bool) -> Rig {
    Rig { key, fill, rim, ambient: Ambient { sky: ambient.0, ground: ambient.1, strength }, follow_camera, exposure: 0.0 }
}

/// Ambient alone, white all round: no shading.
const FLAT: Rig = rig(OFF, OFF, OFF, (WHITE, WHITE), 1.0, true);

/// The fixed rigs, Studio first (the stage's default).
pub const PRESETS: [Preset; 11] = [
    Preset {
        id: "studio",
        label: "Studio",
        tip: "Warm key 45\u{b0} left and above, a cool fill opposite, a rim behind; turns with the camera",
        rig: rig(lamp(225.0, 40.0, [1.0, 0.95, 0.86], 1.6), lamp(315.0, 15.0, [0.80, 0.88, 1.0], 0.5), lamp(90.0, 35.0, WHITE, 1.2), NEUTRAL, 0.6, true),
    },
    Preset {
        id: "soft_front",
        label: "Soft front",
        tip: "A broad key over the camera and a strong fill: little shadow, for reading detail",
        rig: rig(lamp(270.0, 25.0, [1.0, 0.98, 0.95], 1.4), lamp(270.0, -10.0, WHITE, 0.9), OFF, NEUTRAL, 0.8, true),
    },
    Preset {
        id: "rim",
        label: "Rim",
        tip: "No key: two lights behind, left and right, over a low ambient; a silhouette with edges",
        rig: rig(OFF, lamp(135.0, 20.0, WHITE, 2.0), lamp(45.0, 20.0, WHITE, 2.4), NEUTRAL, 0.15, true),
    },
    Preset {
        id: "top_down",
        label: "Top down",
        tip: "One light straight above over a low ambient",
        rig: rig(lamp(270.0, 90.0, WHITE, 2.0), OFF, OFF, NEUTRAL, 0.3, true),
    },
    Preset {
        id: "noon",
        label: "Noon",
        tip: "A high white sun, a sky-blue ambient and a warm bounce from the ground; fixed to the stage",
        rig: rig(lamp(200.0, 70.0, [1.0, 0.98, 0.94], 2.2), OFF, OFF, ([0.55, 0.70, 1.0], [0.80, 0.64, 0.45]), 0.8, false),
    },
    Preset {
        id: "dusk",
        label: "Dusk",
        tip: "A low orange sun under a violet sky; fixed to the stage",
        rig: rig(lamp(160.0, 8.0, [1.0, 0.55, 0.25], 1.8), OFF, OFF, ([0.58, 0.44, 0.80], [0.36, 0.26, 0.22]), 0.5, false),
    },
    Preset {
        id: "night",
        label: "Night",
        tip: "A pale blue moon from the front, a cold rim on the silhouette and a dark blue sky; fixed to the stage",
        rig: rig(lamp(215.0, 45.0, [0.70, 0.80, 1.0], 1.4), OFF, lamp(60.0, 25.0, [0.55, 0.65, 1.0], 1.6), ([0.40, 0.48, 0.72], [0.14, 0.14, 0.20]), 0.45, false),
    },
    Preset {
        id: "covenant",
        label: "Covenant",
        tip: "A magenta-violet key, a deep blue fill and a cyan rim",
        rig: rig(lamp(215.0, 35.0, [0.85, 0.35, 1.0], 1.8), lamp(320.0, 10.0, [0.15, 0.20, 0.85], 0.9), lamp(80.0, 30.0, [0.30, 1.0, 1.0], 1.6), ([0.35, 0.25, 0.50], [0.15, 0.10, 0.25]), 0.3, true),
    },
    Preset {
        id: "forerunner",
        label: "Forerunner",
        tip: "A cool white key from above, a teal fill and a hard white rim",
        rig: rig(lamp(260.0, 70.0, [0.85, 0.92, 1.0], 1.8), lamp(330.0, 5.0, [0.30, 0.85, 0.80], 0.7), lamp(95.0, 20.0, WHITE, 2.6), ([0.60, 0.70, 0.75], [0.40, 0.45, 0.45]), 0.35, true),
    },
    Preset {
        id: "flat",
        label: "Flat",
        tip: "Ambient alone: the base maps with no shading, a reference",
        rig: FLAT,
    },
    Preset {
        id: "cold",
        label: "Cold",
        tip: "A cool blue key to the left and a muted blue-grey ambient",
        rig: rig(lamp(230.0, 35.0, [0.72, 0.85, 1.0], 1.4), lamp(320.0, 15.0, [0.55, 0.65, 0.90], 0.5), OFF, ([0.50, 0.58, 0.76], [0.28, 0.34, 0.52]), 0.4, true),
    },
];

impl Default for Rig {
    fn default() -> Self {
        PRESETS[0].rig
    }
}

/// A rig of one's own, kept in [`LIGHTS_FILE`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedRig {
    pub name: String,
    pub rig: Rig,
}

/// Where the stage's rig came from: a fixed preset (by index into
/// [`PRESETS`]) or a saved rig (by name); the rig may have changed since.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Preset(usize),
    Saved(String),
}

impl Default for Source {
    fn default() -> Self {
        Source::Preset(0)
    }
}

/// The stage's light on the Pose page.
#[derive(Clone, Debug, Default)]
pub struct StageLight {
    pub rig: Rig,
    pub from: Source,
    /// Read from the data root on first use.
    saved: Option<Result<Vec<SavedRig>, String>>,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let n = dot(v, v).sqrt();
    if n.is_finite() && n > 1e-6 { v.map(|c| c / n) } else { fallback }
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

impl Lamp {
    /// Toward the lamp in the frame `x` (right), `y` (away from the
    /// viewer), up.
    fn toward(&self, x: [f32; 3], y: [f32; 3]) -> [f32; 3] {
        let (yaw, pitch) = (self.yaw.to_radians(), self.pitch.clamp(-90.0, 90.0).to_radians());
        let (h, z) = (pitch.cos(), pitch.sin());
        let (c, s) = (yaw.cos() * h, yaw.sin() * h);
        unit([x[0] * c + y[0] * s, x[1] * c + y[1] * s, x[2] * c + y[2] * s + z], [0.0, 0.0, 1.0])
    }

    /// The light it gives a surface facing it, in the record's units.
    fn light(&self) -> [f32; 3] {
        self.colour.map(|c| c.max(0.0) * self.strength.max(0.0) * LAMP_SCALE)
    }
}

/// The frame the lamps' directions are in: the camera's right and forward
/// along the ground with `follow`, else those of a camera in front of the
/// character (Halo models face +x, their left +y).
fn frame(follow: bool, camera: &Camera) -> ([f32; 3], [f32; 3]) {
    if !follow {
        return ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]);
    }
    let [f, r, _] = camera.basis();
    let y = unit([f[0], f[1], 0.0], [-1.0, 0.0, 0.0]);
    let x = unit([r[0], r[1], 0.0], [y[1], -y[0], 0.0]);
    (x, y)
}

impl Rig {
    /// Toward the strongest lamp at `camera`: the preview's one key light.
    pub fn main_toward(&self, camera: &Camera) -> [f32; 3] {
        let (x, y) = frame(self.follow_camera, camera);
        [self.key, self.fill, self.rim]
            .into_iter()
            .max_by(|a, b| luma(a.light()).total_cmp(&luma(b.light())))
            .filter(|l| luma(l.light()) > 0.0)
            .map_or([0.0, 0.0, 1.0], |l| l.toward(x, y))
    }

    /// The rig that shows base maps with no shading: the Flat preset's, and
    /// every stage's when the 3D views are not lit (`App::stage_lit`).
    pub fn flat() -> Self {
        FLAT
    }

    /// The lighting record of the rig at `camera` (`HostPlacement::light`).
    /// The record holds an ambient and two lights, each a colour and the
    /// direction it travels: the two strongest of the key, the fill, the
    /// rim and the ambient's sky over its ground (a light from above, or
    /// from below when the ground is the brighter) are the two; the rest
    /// join the ambient at a quarter, the mean a lamp gives a sphere.
    pub fn object_light(&self, camera: &Camera) -> ObjectLight {
        let (x, y) = frame(self.follow_camera, camera);
        let a = &self.ambient;
        let s = a.strength.max(0.0) * AMBIENT_SCALE;
        let mut ambient: [f32; 3] = std::array::from_fn(|i| s * (a.sky[i] + a.ground[i]).max(0.0) * 0.5);
        let half: [f32; 3] = std::array::from_fn(|i| s * (a.sky[i] - a.ground[i]) * 0.5);
        let (sky, toward_sky) =
            if luma(half) >= 0.0 { (half.map(|c| c.max(0.0)), [0.0, 0.0, 1.0]) } else { (half.map(|c| (-c).max(0.0)), [0.0, 0.0, -1.0]) };
        let mut lights: Vec<([f32; 3], [f32; 3])> =
            [self.key, self.fill, self.rim].iter().map(|l| (l.light(), l.toward(x, y))).collect();
        lights.push((sky, toward_sky));
        lights.sort_by(|p, q| luma(q.0).total_cmp(&luma(p.0)));
        for (c, _) in &lights[2..] {
            for i in 0..3 {
                ambient[i] += c[i] * 0.25;
            }
        }
        let gain = 2f32.powf(self.exposure.clamp(EXPOSURE[0], EXPOSURE[1]));
        let g = |c: [f32; 3]| c.map(|v| v * gain);
        let (p, q) = (lights[0], lights[1]);
        ObjectLight {
            ambient: g(ambient),
            primary: g(p.0),
            primary_direction: p.1.map(|c| -c),
            secondary: g(q.0),
            secondary_direction: q.1.map(|c| -c),
        }
    }

    /// The rig with every value in its range.
    pub fn clamped(mut self) -> Self {
        let lamp = |l: &mut Lamp, hi: f32| {
            l.strength = l.strength.clamp(0.0, hi);
            l.pitch = l.pitch.clamp(-90.0, 90.0);
            l.yaw = l.yaw.rem_euclid(360.0);
            l.colour = l.colour.map(|c| c.clamp(0.0, 1.0));
        };
        lamp(&mut self.key, KEY_MAX);
        lamp(&mut self.fill, FILL_MAX);
        lamp(&mut self.rim, RIM_MAX);
        self.ambient.strength = self.ambient.strength.clamp(0.0, AMBIENT_MAX);
        self.ambient.sky = self.ambient.sky.map(|c| c.clamp(0.0, 1.0));
        self.ambient.ground = self.ambient.ground.map(|c| c.clamp(0.0, 1.0));
        self.exposure = self.exposure.clamp(EXPOSURE[0], EXPOSURE[1]);
        self
    }
}

/// The light `record` gives a surface of normal `n`, as the object
/// shaders take it: the ambient, and each light's colour by how much the
/// surface faces it. What a preset's sphere shows.
pub fn lit(record: &ObjectLight, n: [f32; 3]) -> [f32; 3] {
    let face = |d: [f32; 3]| (-dot(n, unit(d, [0.0, 0.0, -1.0]))).max(0.0);
    let (p, q) = (face(record.primary_direction), face(record.secondary_direction));
    std::array::from_fn(|i| {
        let c = |v: [f32; 3]| v[i].clamp(0.0, 1.0);
        c(record.ambient) + c(record.primary) * p + c(record.secondary) * q
    })
}

/// A preset by id.
pub fn preset(id: &str) -> Option<usize> {
    PRESETS.iter().position(|p| p.id == id)
}

impl StageLight {
    /// The name the rig shows: its preset's or saved rig's, `(changed)`
    /// after it when the rig is no longer that.
    pub fn name(&self) -> String {
        let (name, same) = match &self.from {
            Source::Preset(i) => (PRESETS[*i].label.to_owned(), PRESETS[*i].rig == self.rig),
            Source::Saved(n) => {
                let same = self.saved.as_ref().and_then(|s| s.as_ref().ok()).and_then(|s| s.iter().find(|r| &r.name == n)).is_some_and(|r| r.rig == self.rig);
                (n.clone(), same)
            }
        };
        if same { name } else { format!("{name} (changed)") }
    }

    /// Whether the rig differs from where it came from.
    pub fn changed(&self) -> bool {
        self.name().ends_with(" (changed)")
    }

    /// The fixed preset the rig is, unchanged.
    pub fn preset_shown(&self) -> Option<usize> {
        match self.from {
            Source::Preset(i) if PRESETS[i].rig == self.rig => Some(i),
            _ => None,
        }
    }

    pub fn pick(&mut self, i: usize) {
        self.from = Source::Preset(i.min(PRESETS.len() - 1));
        self.rig = PRESETS[i.min(PRESETS.len() - 1)].rig;
    }

    /// The next fixed preset after the one the rig came from (`back`: the
    /// one before), round the ten: what `L` and `⇧L` step.
    pub fn step(&mut self, back: bool) {
        let at = match self.from {
            Source::Preset(i) => i,
            Source::Saved(_) => 0,
        };
        let n = PRESETS.len();
        self.pick(if back { (at + n - 1) % n } else { (at + 1) % n });
    }

    /// Back to where the rig came from.
    pub fn reset(&mut self) {
        match self.from.clone() {
            Source::Preset(i) => self.rig = PRESETS[i].rig,
            Source::Saved(n) => match self.saved.as_ref().and_then(|s| s.as_ref().ok()).and_then(|s| s.iter().find(|r| r.name == n)) {
                Some(r) => self.rig = r.rig,
                None => self.pick(0),
            },
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `rig` and `background` as a posed character's picture takes them: not
    /// lit, the flat rig, with the level's light under the spot left off.
    pub fn stage_lit(&self, rig: Rig, background: Background) -> (Rig, Background) {
        if self.lit() { (rig, background) } else { (Rig::flat(), Background { level_light: false, ..background }) }
    }

    /// The saved rigs' file under the data root. A test that set no data
    /// root gets one of its own under the temp folder, so no test reads or
    /// writes the user's rigs.
    fn lights_path(&self) -> std::path::PathBuf {
        #[cfg(all(test, feature = "native"))]
        if self.data_root.is_none() {
            let root = std::env::temp_dir().join(format!("h2studio-test-data-{}", std::process::id()));
            return root.join(LIGHTS_FILE);
        }
        self.data_root().join(LIGHTS_FILE)
    }

    /// The saved rigs, read from the data root the first time.
    pub fn pose_lights_saved(&mut self) -> Result<&[SavedRig], String> {
        if self.pose.light.saved.is_none() {
            let path = self.lights_path();
            let read = match hostfs::read(&path) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(e) => Err(format!("{}: {e}", path.display())),
            };
            self.pose.light.saved = Some(read);
        }
        match self.pose.light.saved.as_ref().expect("read") {
            Ok(s) => Ok(s.as_slice()),
            Err(e) => Err(e.clone()),
        }
    }

    /// Keep the stage's rig as `name` (one of that name, any case, is
    /// replaced; a fixed preset's name is refused) and write the file. The
    /// rig then comes from it.
    pub fn pose_light_save(&mut self, name: &str) -> Result<std::path::PathBuf, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a light needs a name".into());
        }
        if PRESETS.iter().any(|p| p.label.eq_ignore_ascii_case(name) || p.id.eq_ignore_ascii_case(name)) {
            return Err(format!("{name} is a fixed preset's name"));
        }
        let mut saved = self.pose_lights_saved()?.to_vec();
        saved.retain(|r| !r.name.eq_ignore_ascii_case(name));
        saved.push(SavedRig { name: name.to_owned(), rig: self.pose.light.rig });
        saved.sort_by_key(|r| r.name.to_lowercase());
        let path = self.lights_path();
        if let Some(dir) = path.parent() {
            hostfs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?;
        hostfs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.pose.light.saved = Some(Ok(saved));
        self.pose.light.from = Source::Saved(name.to_owned());
        Ok(path)
    }

    /// Put a fixed preset (by id or label) or a saved rig (by name, any
    /// case) on the stage.
    pub fn pose_light_pick(&mut self, name: &str) -> Result<(), String> {
        let (rig, from) = self.pose_light_named(name)?;
        self.pose.light.rig = rig;
        self.pose.light.from = from;
        Ok(())
    }

    /// A fixed preset (by id or label) or a saved rig (by name, any case),
    /// and where it is from.
    pub fn pose_light_named(&mut self, name: &str) -> Result<(Rig, Source), String> {
        if let Some(i) = PRESETS.iter().position(|p| p.id == name || p.label.eq_ignore_ascii_case(name)) {
            return Ok((PRESETS[i].rig, Source::Preset(i)));
        }
        let saved = self.pose_lights_saved()?;
        let Some(r) = saved.iter().find(|r| r.name.eq_ignore_ascii_case(name)) else {
            let ids: Vec<&str> = PRESETS.iter().map(|p| p.id).collect();
            return Err(format!("no light {name:?}: a preset ({}) or a saved light's name", ids.join(", ")));
        };
        Ok((r.rig, Source::Saved(r.name.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Camera {
        // Looking along -x at the origin, as at a character's front.
        let mut c = Camera::default();
        c.yaw = 0.0;
        c.pitch = 0.0;
        c
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn a_lamp_from_the_camera_travels_away_from_it_and_one_above_travels_down() {
        let cam = camera();
        let [f, _, _] = cam.basis();
        let r = Rig { key: lamp(270.0, 0.0, WHITE, 2.0), fill: OFF, rim: OFF, ambient: Ambient { sky: [0.0; 3], ground: [0.0; 3], strength: 0.0 }, follow_camera: true, exposure: 0.0 };
        let l = r.object_light(&cam);
        let along = unit([f[0], f[1], 0.0], [0.0; 3]);
        assert!(near(l.primary_direction, along), "{:?} against {along:?}", l.primary_direction);
        assert!(near(l.primary, [0.5; 3]), "strength 2 is the record's 0.5: {:?}", l.primary);
        let top = Rig { key: lamp(0.0, 90.0, WHITE, 2.0), ..r };
        assert!(near(top.object_light(&cam).primary_direction, [0.0, 0.0, -1.0]));
    }

    #[test]
    fn follow_camera_turns_the_lamps_with_the_orbit_and_off_keeps_them() {
        let (a, mut b) = (camera(), camera());
        b.yaw += 1.0;
        let on = PRESETS[0].rig;
        assert!(!near(on.object_light(&a).primary_direction, on.object_light(&b).primary_direction));
        let off = Rig { follow_camera: false, ..on };
        assert!(near(off.object_light(&a).primary_direction, off.object_light(&b).primary_direction));
    }

    #[test]
    fn the_two_strongest_are_the_record_s_lights_and_the_rest_join_the_ambient() {
        let cam = camera();
        let studio = PRESETS[0].rig.object_light(&cam);
        // Studio: the key (1.6) then the rim (1.2); the fill (0.5) joins the ambient.
        assert!(near(studio.primary, [1.6 * 0.25, 0.95 * 1.6 * 0.25, 0.86 * 1.6 * 0.25]), "{:?}", studio.primary);
        assert!(near(studio.secondary, [1.2 * 0.25; 3]), "{:?}", studio.secondary);
        let base: f32 = 0.6 * 0.5 * (0.92 + 0.72) * 0.5;
        assert!(studio.ambient[0] > base + 0.8 * 0.5 * 0.25 * 0.25 - 1e-3, "{:?}", studio.ambient);
        // Flat: ambient alone, the base map whole, nothing directional.
        let flat = PRESETS[9].rig.object_light(&cam);
        assert!(near(flat.ambient, [0.5; 3]) && near(flat.primary, [0.0; 3]) && near(flat.secondary, [0.0; 3]), "{flat:?}");
        // A sky over a dark ground is a light from above.
        let noon = PRESETS[4].rig.object_light(&cam);
        assert!(near(noon.secondary_direction, [0.0, 0.0, -1.0]) && noon.secondary[2] > noon.secondary[0], "{noon:?}");
    }

    #[test]
    fn exposure_scales_the_record_by_stops() {
        let cam = camera();
        let r = PRESETS[0].rig;
        let (a, b) = (r.object_light(&cam), Rig { exposure: -1.0, ..r }.object_light(&cam));
        assert!(near(b.primary, a.primary.map(|c| c * 0.5)) && near(b.ambient, a.ambient.map(|c| c * 0.5)));
    }

    #[test]
    fn every_preset_lights_a_sphere_its_own_way() {
        let cam = camera();
        let normals: Vec<[f32; 3]> = (0..64)
            .map(|k| {
                let (a, z) = (k as f32 * 2.399_963, 1.0 - 2.0 * (k as f32 + 0.5) / 64.0);
                let h = (1.0 - z * z).sqrt();
                [a.cos() * h, a.sin() * h, z]
            })
            .collect();
        let shade = |r: &Rig| -> Vec<[f32; 3]> {
            let l = r.object_light(&cam);
            normals.iter().map(|&n| lit(&l, n)).collect()
        };
        let all: Vec<_> = PRESETS.iter().map(|p| (p.id, shade(&p.rig))).collect();
        for (i, (a, sa)) in all.iter().enumerate() {
            for (b, sb) in &all[i + 1..] {
                let d: f32 = sa.iter().zip(sb).map(|(x, y)| x.iter().zip(y).map(|(p, q)| (p - q).abs()).sum::<f32>()).sum::<f32>() / (64.0 * 3.0);
                assert!(d > 0.02, "{a} and {b} light the sphere alike ({d:.3})");
            }
        }
    }

    #[test]
    fn a_changed_preset_says_so_and_reset_and_step_go_back_and_round() {
        let mut s = StageLight::default();
        assert_eq!(s.name(), "Studio");
        assert_eq!(s.preset_shown(), Some(0));
        s.rig.key.strength = 3.0;
        assert_eq!(s.name(), "Studio (changed)");
        assert!(s.changed() && s.preset_shown().is_none());
        s.reset();
        assert_eq!(s.name(), "Studio");
        s.step(true);
        assert_eq!(s.from, Source::Preset(PRESETS.len() - 1));
        s.step(false);
        s.step(false);
        assert_eq!(s.from, Source::Preset(1));
        assert_eq!(preset("dusk"), Some(5));
        let wild = Rig { exposure: 9.0, key: Lamp { strength: -2.0, yaw: -90.0, ..s.rig.key }, ..s.rig }.clamped();
        assert_eq!((wild.exposure, wild.key.strength, wild.key.yaw), (3.0, 0.0, 270.0));
    }
}

#[cfg(all(test, feature = "native"))]
mod file_tests {
    use super::*;

    #[test]
    fn a_test_with_no_data_root_never_touches_the_user_s_rigs() {
        let app = App::new();
        let user = content::store::default_data_root().join(LIGHTS_FILE);
        let path = app.lights_path();
        assert_ne!(path, user, "a test with no data root has a rigs file of its own");
        assert!(path.starts_with(std::env::temp_dir()), "{}", path.display());
    }
}
