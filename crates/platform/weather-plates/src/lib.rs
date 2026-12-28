//! How the sheets of a `weat` tag move in front of an eye: the original's
//! per-frame update `0x00037260`, its first state `0x00036f50` and the wind
//! that drives it (`0x0004b3d0`), as plain numbers
//! (docs/apps/studio/weather.md, "The sheets").
//!
//! ```text
//!  the tag's bytes ─► Tag ─┐
//!  the eye, the time ──────┴─► Moving::step ─► Sheet: scroll, size, seen
//! ```
//!
//! A sheet is as large as the view and has three layers, each a picture that
//! stands at a distance before the eye. What moves is where the world's air
//! was: the air falls and blows, and the eye goes through it.
//!
//! Two things are simpler than the original: the gusts keep the one way the
//! tag gives them, and the weather does not fade towards a doorway.

pub type Vec3 = [f32; 3];

/// The bytes of the tag's root and of one sheet.
pub const ROOT: usize = 0xb0;
pub const ELEMENT: usize = 0x3a8;
/// The original's frame: what it adds to a speed it adds this often a second.
const FRAMES: f32 = 30.0;
/// The longest step, in seconds: a pause does not throw the air about.
const LONGEST: f32 = 0.1;
/// A mass under this leaves the wind's push as it is.
const NO_MASS: f32 = 1e-4;
/// Where the layers stand in a sheet that spaces them itself.
const SPACED: [f32; 3] = [0.25, 0.5, 0.75];

/// The air of a weather tag.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Air {
    /// The way the wind blows, a unit vector, and how strong it is.
    pub wind: Vec3,
    pub least: f32,
    pub most: f32,
    pub changes: f32,
    pub gust: Vec3,
    pub gust_most: f32,
    pub gust_changes: f32,
    pub turbulence: Vec3,
    pub turbulence_changes: f32,
    pub gravity: f32,
}

/// One sheet, three of everything: its layers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plate {
    /// Where each layer stands, 0 at `near` and 1 at `far`.
    pub at: [f32; 3],
    /// World units a second.
    pub speed: [Vec3; 3],
    pub scale: [f32; 3],
    pub near: f32,
    pub far: f32,
    pub opacity: [f32; 3],
    pub mass: [f32; 3],
    /// The layers come nearer as the eye goes forward.
    pub forward: bool,
    /// A layer further off has more of its picture in the view.
    pub by_depth: bool,
}

/// What a weather tag says of its sheets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    pub air: Air,
    pub plates: Vec<Plate>,
}

impl Tag {
    /// From the tag's `root` and its sheets, one after another. `None` when
    /// either is cut short.
    pub fn read(root: &[u8], elements: &[u8]) -> Option<Tag> {
        let air = Air {
            wind: three(root, 0x14)?,
            least: float(root, 0x24)?,
            most: float(root, 0x28)?,
            changes: float(root, 0x20)?,
            gust: three(root, 0x3c)?,
            gust_most: float(root, 0x54)?,
            gust_changes: float(root, 0x4c)?,
            turbulence: three(root, 0x90)?,
            turbulence_changes: float(root, 0x8c)?,
            gravity: float(root, 0x9c)?,
        };
        if elements.len() % ELEMENT != 0 {
            return None;
        }
        let plates = elements.chunks_exact(ELEMENT).map(Plate::read).collect::<Option<_>>()?;
        Some(Tag { air, plates })
    }
}

impl Plate {
    fn read(of: &[u8]) -> Option<Plate> {
        let flags = float(of, 0x94)?.to_bits();
        Some(Plate {
            at: if flags & 2 != 0 { SPACED } else { three(of, 0x18)? },
            speed: [three(of, 0x24)?, three(of, 0x30)?, three(of, 0x3c)?],
            scale: three(of, 0x48)?,
            near: float(of, 0x78)?,
            far: float(of, 0x7c)?,
            opacity: three(of, 0x88)?,
            mass: three(of, 0xbc)?,
            forward: flags & 1 != 0,
            by_depth: flags & 4 != 0,
        })
    }
}

/// Where the weather is seen from. The ways are unit vectors, `up` square to
/// `forward`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub at: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    /// How high the view is, in radians.
    pub fov: f32,
}

/// One sheet as it is drawn now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sheet {
    /// How far each layer's picture is moved, in pictures.
    pub scroll: [[f32; 2]; 3],
    /// How many pictures there are from the middle of the view to its edge.
    pub size: [f32; 3],
    /// How much of each layer is seen, 0 to 1.
    pub seen: [f32; 3],
}

/// A weather tag's sheets in motion before one eye.
#[derive(Clone, Debug)]
pub struct Moving {
    dice: u32,
    /// How strong the wind and the gusts are, 0 to 1 of the tag's range.
    blows: f32,
    gusts: f32,
    plates: Vec<Motion>,
}

#[derive(Clone, Copy, Debug)]
struct Motion {
    speed: [Vec3; 3],
    /// How each layer is thrown about, -1 to 1 each way.
    thrown: [Vec3; 3],
    /// Where each layer's middle was in the world, and the eye.
    was: Option<([Vec3; 3], Vec3)>,
    /// How far the eye has gone through the layers, 0 to 1.
    through: f32,
    scroll: [[f32; 2]; 3],
    sheet: Sheet,
}

impl Moving {
    pub fn new(tag: &Tag) -> Moving {
        let mut out = Moving { dice: 1, blows: 0.5, gusts: 0.5, plates: Vec::new() };
        for plate in &tag.plates {
            let thrown = std::array::from_fn(|_| std::array::from_fn(|_| out.toss()));
            out.plates.push(Motion { speed: plate.speed, thrown, was: None, through: 0.0, scroll: [[0.0; 2]; 3], sheet: Sheet::default() });
        }
        out
    }

    /// -1 to 1, the game's own generator.
    fn toss(&mut self) -> f32 {
        self.dice = self.dice.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
        (self.dice >> 16) as f32 / 65535.0 * 2.0 - 1.0
    }

    /// The sheets `dt` seconds later, seen from `eye`, in the tag's order.
    pub fn step(&mut self, tag: &Tag, eye: &Eye, dt: f32) -> impl Iterator<Item = Sheet> + '_ {
        if self.plates.len() != tag.plates.len() {
            *self = Moving::new(tag);
        }
        let dt = if dt.is_finite() { dt.clamp(0.0, LONGEST) } else { 0.0 };
        let air = &tag.air;
        self.blows = (self.blows + self.toss() * air.changes * dt).clamp(0.0, 1.0);
        self.gusts = (self.gusts + self.toss() * air.gust_changes * dt).clamp(0.0, 1.0);
        let strong = air.least + (air.most - air.least) * self.blows;
        let gust = air.gust_most * self.gusts;
        let wind: Vec3 = std::array::from_fn(|i| air.wind[i] * strong + air.gust[i] * gust);
        for (n, plate) in tag.plates.iter().enumerate() {
            for layer in 0..3 {
                for axis in 0..3 {
                    let by = self.toss() * air.turbulence_changes * dt;
                    let thrown = &mut self.plates[n].thrown[layer][axis];
                    *thrown = (*thrown + by).clamp(-1.0, 1.0);
                }
            }
            self.plates[n].step(plate, air, wind, eye, dt);
        }
        self.plates.iter().map(|m| m.sheet)
    }
}

impl Motion {
    fn step(&mut self, plate: &Plate, air: &Air, wind: Vec3, eye: &Eye, dt: f32) {
        let right = cross(eye.forward, eye.up);
        let deep = plate.far - plate.near;
        let (was, eye_was) = self.was.unwrap_or(([[f32::NAN; 3]; 3], eye.at));
        if plate.forward && deep.abs() > 1e-6 {
            let gone = dot(sub(eye.at, eye_was), eye.forward);
            self.through = fraction(self.through + gone / deep);
        }
        let mut now = [[0.0; 3]; 3];
        for i in 0..3 {
            let (at, seen) = if plate.forward {
                let at = plate.at[i] + if plate.at[i] < self.through { 1.0 } else { 0.0 } - self.through;
                let off = 2.0 * at - 1.0;
                (at, (1.0 - off * off) * plate.opacity[i])
            } else {
                (plate.at[i], plate.opacity[i])
            };
            let depth = at * deep + plate.near;
            now[i] = std::array::from_fn(|k| eye.at[k] + eye.forward[k] * depth);
            self.push(plate, i, air, wind, dt);
            // Where the air that was in the middle of the layer is now.
            if was[i][0].is_finite() {
                let air_at: Vec3 = std::array::from_fn(|k| was[i][k] + self.speed[i][k] * dt - eye.at[k]);
                self.scroll[i][0] -= dot(air_at, right);
                self.scroll[i][1] += dot(air_at, eye.up);
            }
            let scale = plate.scale[i];
            // A whole picture further is where it was.
            for v in &mut self.scroll[i] {
                *v = if scale.abs() > 1e-6 && v.is_finite() { v.rem_euclid(1.0 / scale.abs()) } else { 0.0 };
            }
            let size = if plate.by_depth { scale * (eye.fov / 2.0).tan() * depth } else { scale };
            self.sheet.scroll[i] = self.scroll[i].map(|v| v * scale);
            self.sheet.size[i] = size;
            self.sheet.seen[i] = seen.clamp(0.0, 1.0);
        }
        self.was = Some((now, eye.at));
    }

    /// The wind, the turbulence and the weight on one layer. It never goes
    /// faster than the tag says it starts.
    fn push(&mut self, plate: &Plate, i: usize, air: &Air, wind: Vec3, dt: f32) {
        let mass = if plate.mass[i] > NO_MASS { plate.mass[i] } else { 1.0 };
        let speed = &mut self.speed[i];
        for k in 0..3 {
            let weight = if k == 2 { air.gravity } else { 0.0 };
            speed[k] += (air.turbulence[k] * self.thrown[i][k] + wind[k] - weight) / mass * dt * FRAMES;
        }
        let (most, now) = (long(plate.speed[i]), long(*speed));
        if now > most {
            *speed = speed.map(|v| v / now * most);
        }
    }
}

fn float(of: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(of.get(at..at + 4)?.try_into().ok()?))
}

fn three(of: &[u8], at: usize) -> Option<Vec3> {
    Some([float(of, at)?, float(of, at + 4)?, float(of, at + 8)?])
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] - b[k])
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn long(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

/// What of a number is over a whole one, from 0 up to 1.
fn fraction(v: f32) -> f32 {
    let f = v.rem_euclid(1.0);
    if f.is_finite() && f < 1.0 { f } else { 0.0 }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
