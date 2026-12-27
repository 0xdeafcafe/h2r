//! Pieces: scenery that is a shape and not paint. A mountain, a cliff, a
//! ring, a planet, a ship or a sheet of cloud, standing far off.
//!
//! A piece of the game's is written down as the name of a [`Cut`], never as
//! its shape: whoever builds the sky cuts it from their own disc.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::doc::{Kind, Layer, Sky, none, one};
use crate::{Number, Result, Vec3, bad, cross, day, dot, scaled, unit, within};

/// The most pieces a sky has: the game numbers a group's parts in a byte,
/// and the painted dome is one.
pub const MAX_PIECES: usize = 254;
/// As far as a piece may stand from the eye along one way.
const FURTHEST: f32 = 1e6;

/// Where a piece's shape comes from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// Some of a sky model of the game's.
    Game(GameCut),
    /// A mesh of the map's own: `sky/<name>.glb` in its package.
    Own { mesh: String },
}

/// Some of a sky model of the game's, by name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameCut {
    /// The map that has it, as its file is called without `.map`.
    pub map: String,
    /// The `mode` tag's path.
    pub model: String,
    pub section: u16,
    pub part: u16,
    /// Which of the part's separate bits, the largest first; all of it when
    /// not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit: Option<u16>,
    /// The shader the part had where it was cut. Another disc whose part has
    /// a different one is told apart by it.
    pub shader: String,
}

impl fmt::Display for Cut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cut::Game(cut) => {
                let name = cut.shader.rsplit('\\').next().unwrap_or(&cut.shader);
                write!(f, "{name} of {}", cut.map)?;
                cut.bit.map_or(Ok(()), |bit| write!(f, ", bit {}", bit + 1))
            }
            Cut::Own { mesh } => f.write_str(mesh),
        }
    }
}

/// A piece where it stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub from: Cut,
    /// Where its middle is, in world units from the eye.
    pub at: [Number; 3],
    /// Degrees about z, then y, then x, each counter-clockwise as seen from
    /// that axis's far end.
    #[serde(default = "level")]
    pub turn: [Number; 3],
    /// It turns to the eye wherever it is put: its turn is then from where
    /// its own x points away from the eye and its z up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub faces: bool,
    #[serde(default, skip_serializing_if = "Held::is_eye")]
    pub held: Held,
    #[serde(default = "one")]
    pub size: Number,
    /// Times along each of its own sides, before it is turned.
    #[serde(default = "even")]
    pub stretch: [f32; 3],
    /// A picture of the map's own in place of the one it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
    /// How much of it is lost in the colour of the air at the horizon behind
    /// it, 0 to 1.
    #[serde(default = "none")]
    pub haze: Number,
    /// How much more of it is at its foot, 0 to 1: at 1 the foot is all air.
    #[serde(default = "none")]
    pub foot: Number,
}

/// What a piece stays with when the one who looks goes about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// It moves with the eye as the whole sky does ([`Sky::follows`]).
    #[default]
    Eye,
    /// It stands on the level, and one may come nearer to it.
    Level,
}

impl Held {
    fn is_eye(&self) -> bool {
        *self == Held::Eye
    }
}

fn level() -> [Number; 3] {
    [0.0; 3].map(Number::from)
}

fn even() -> [f32; 3] {
    [1.0; 3]
}

impl Piece {
    /// `from`, upright and as large as it is, with its middle at `at`.
    pub fn new(from: Cut, at: [f32; 3]) -> Piece {
        Piece {
            from,
            at: at.map(Number::from),
            turn: level(),
            faces: false,
            held: Held::Eye,
            size: one(),
            stretch: even(),
            art: None,
            haze: none(),
            foot: none(),
        }
    }

    /// It turning to the eye, or no longer, and standing at `hour` as it did.
    /// Keys on its turn are lost: they would be from another start.
    pub fn facing(&self, on: bool, hour: f32) -> Piece {
        let mut next = self.clone();
        if on != self.faces {
            let was = self.stands(0.0, hour);
            next.turn = if on { seen_from(looks(was.at), was.axes) } else { turn_of(was.axes) }.map(Number::from);
            next.faces = on;
        }
        next
    }

    /// How it stands at `hour` with the whole sky turned by `turned` degrees.
    fn stands(&self, turned: f32, hour: f32) -> Stands {
        let of = |n: &Number| day::at(n, hour);
        let [x, y, z] = [0, 1, 2].map(|i| of(&self.at[i]));
        let mut turn = [0, 1, 2].map(|i| of(&self.turn[i]));
        let at = if turned == 0.0 {
            [x, y, z]
        } else {
            let (s, c) = turned.to_radians().sin_cos();
            [x * c - y * s, x * s + y * c, z]
        };
        let axes = if self.faces {
            // Its place has the turn of the sky already.
            let looks = looks(at);
            axes(turn).map(|a| std::array::from_fn(|i| (0..3).map(|k| looks[k][i] * a[k]).sum()))
        } else {
            turn[0] += turned;
            axes(turn)
        };
        let size = of(&self.size);
        Stands { at, axes, times: self.stretch.map(|v| v * size) }
    }

    pub(crate) fn check(&self, id: &str) -> Result<()> {
        let named = |what: &str, name: &str| {
            if name.trim().is_empty() { Err(bad(format!("{id}'s {what}"), "it needs a name")) } else { Ok(()) }
        };
        match &self.from {
            Cut::Game(cut) => {
                named("map", &cut.map)?;
                named("model", &cut.model)?;
                named("shader", &cut.shader)?;
            }
            Cut::Own { mesh } => named("mesh", mesh)?,
        }
        self.art.as_ref().map_or(Ok(()), |a| named("picture", a))?;
        self.stretch.iter().try_for_each(|&v| within(&format!("{id}'s stretch"), v, 0.001, 1000.0))
    }

    /// Its dials: where it stands, its turn and size, and the air before it.
    pub(crate) fn dials(&mut self) -> Vec<(&'static str, &mut Number, [f32; 2], &'static str)> {
        let far = [-FURTHEST, FURTHEST];
        let round = [-360.0, 360.0];
        let [x, y, z] = &mut self.at;
        let [heading, tip, roll] = &mut self.turn;
        vec![
            ("x", x, far, "units"),
            ("y", y, far, "units"),
            ("z", z, far, "units"),
            ("heading", heading, round, "degrees"),
            ("tip", tip, round, "degrees"),
            ("roll", roll, round, "degrees"),
            ("size", &mut self.size, [0.001, 1000.0], "times"),
            ("haze", &mut self.haze, [0.0, 1.0], ""),
            ("foot", &mut self.foot, [0.0, 1.0], ""),
        ]
    }
}

/// How a piece stands at one hour: what takes a point of its shape, from
/// the shape's own middle, to where it is seen from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stands {
    pub at: Vec3,
    /// Where its own x, y and z point.
    pub axes: [Vec3; 3],
    /// Times along each of them.
    pub times: Vec3,
}

impl Stands {
    /// A point of the shape as it is seen.
    pub fn point(&self, p: Vec3) -> Vec3 {
        let along: Vec3 = std::array::from_fn(|i| p[i] * self.times[i]);
        std::array::from_fn(|i| self.at[i] + (0..3).map(|a| self.axes[a][i] * along[a]).sum::<f32>())
    }

    /// The way a face of the shape looks: a stretched side turns it.
    pub fn normal(&self, n: Vec3) -> Vec3 {
        let along: Vec3 = std::array::from_fn(|i| n[i] / self.times[i]);
        crate::unit(std::array::from_fn(|i| (0..3).map(|a| self.axes[a][i] * along[a]).sum::<f32>()))
    }
}

/// The axes of a turn about z, then y, then x, in degrees.
pub fn axes(turn: [f32; 3]) -> [Vec3; 3] {
    if turn == [0.0; 3] {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let [(sz, cz), (sy, cy), (sx, cx)] = turn.map(|d| d.to_radians().sin_cos());
    [
        [cz * cy, sz * cy, -sy],
        [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx],
        [cz * sy * cx + sz * sx, sz * sy * cx - cz * sx, cy * cx],
    ]
}

/// The axes of what looks straight at the eye from `at`: x away from it, and
/// z as near to up as that lets it. Right over the eye it has no way round,
/// and has the north's.
pub fn looks(at: Vec3) -> [Vec3; 3] {
    let far = dot(at, at).sqrt();
    if far < 1e-6 {
        return axes([0.0; 3]);
    }
    let x = scaled(at, 1.0 / far);
    let y = if x[0].hypot(x[1]) > 1e-4 { unit([-x[1], x[0], 0.0]) } else { [0.0, 1.0, 0.0] };
    [x, y, cross(x, y)]
}

/// The turn that takes the axes `from` to `to`.
pub fn seen_from(from: [Vec3; 3], to: [Vec3; 3]) -> [f32; 3] {
    turn_of(to.map(|a| from.map(|f| dot(a, f))))
}

/// The turn, in degrees, whose [`axes`] these are.
pub fn turn_of(axes: [Vec3; 3]) -> [f32; 3] {
    let [x, y, z] = axes;
    let flat = x[0].hypot(x[1]);
    let tip = (-x[2]).atan2(flat);
    let (heading, roll) = if flat > 1e-6 {
        (x[1].atan2(x[0]), y[2].atan2(z[2]))
    } else {
        // Straight up or down: a heading and a roll are one turn.
        ((-y[0]).atan2(y[1]), 0.0)
    };
    [heading, tip, roll].map(f32::to_degrees)
}

impl Sky {
    /// How `piece` stands at `hour`, with the turn of the whole sky.
    pub fn stands(&self, piece: &Piece, hour: f32) -> Stands {
        piece.stands(self.turn, hour)
    }

    /// The pieces that are not hidden, the furthest first, as they are drawn.
    pub fn pieces(&self) -> impl Iterator<Item = (&Layer, &Piece)> {
        self.layers.iter().filter(|l| !l.hidden).filter_map(|l| match &l.kind {
            Kind::Piece(piece) => Some((l, piece)),
            _ => None,
        })
    }

    /// Whether anything of it is painted at `hour`, so that it needs a dome:
    /// a sky of pieces over one plain colour does not.
    pub fn is_painted(&self, hour: f32) -> bool {
        !matches!(self.backdrop, crate::Backdrop::Plain(_))
            || (day::at(&self.sun.strength, hour) > 0.0
                && (day::at(&self.sun.size, hour) > 0.0 || day::at(&self.sun.glow, hour) > 0.0))
            || self.layers.iter().any(|l| {
                !l.hidden && !matches!(l.kind, Kind::Piece(_)) && day::at(&l.strength, hour) > 0.0
            })
    }

    /// The painted layers that come after a piece in the order: they are
    /// drawn behind every piece all the same.
    pub fn behind_all_the_same(&self) -> Vec<&str> {
        let seen = || self.layers.iter().filter(|l| !l.hidden);
        let painted = |l: &&Layer| !matches!(l.kind, Kind::Piece(_));
        seen().skip_while(painted).filter(painted).map(|l| &*l.id).collect()
    }
}
