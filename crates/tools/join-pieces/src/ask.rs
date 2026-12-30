//! The question: what a model is told of the two sides, in the frame, and
//! what is done with its answer.

use mesh_edit::math::{Vec3, add, length, scale, sub};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::answer::{Answer, MAX_SHAPES, Shape, What, schema};
use crate::area::{Area, Skin, corners, nearest_between};
use crate::build::{MEETS, Made, ends, pieces, stops};
use crate::frame::{Frame, NoFrame};
use crate::lip::{Kind, Lip, find};
use crate::materials::Materials;
use crate::walk::{Player, Side, problem};

/// The most points of the edges that go with a question, and of what is near
/// them.
pub const MAX_EDGE_POINTS: usize = 240;
pub const MAX_AROUND: usize = 400;
/// The farthest from the edges a point that goes with one is.
pub const MAX_DISTANCE: f32 = 4.0;
/// Places this close are one.
const SAME: f32 = 0.01;
/// How thick what goes straight across is.
const THICK: f32 = 0.2;
/// The most it goes to each side.
const WIDEST: f32 = 6.0;

/// What each of the four answers is asked to do its own way.
pub const APPROACHES: [&str; 4] = [
    "Make the plainest thing the words allow: few shapes, clean lines, sized to the edges.",
    "Build it as the two sides are built: repeat how thick, how high and how often things stand there. Give it ribs, trims or corners cut off, whatever suits them.",
    "Make it light: thin posts, thin slabs, and open wherever the words let it be.",
    "Give it one strong part in the middle, such as a wider room, a bay that stands out or a landing on legs, with a plainer way to each side.",
];

/// What goes with a question, each a thing a person can leave out.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ticked {
    /// A picture of the view. This crate never has it.
    pub picture: bool,
    /// The points of the two edges.
    pub edges: bool,
    /// The points this near them, in world units.
    pub around: Option<f32>,
    /// The names of the level's materials.
    pub materials: bool,
}

impl Default for Ticked {
    fn default() -> Ticked {
        Ticked { picture: true, edges: true, around: Some(2.0), materials: true }
    }
}

/// How much of each would go.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub edges: usize,
    pub around: usize,
    pub materials: usize,
}

/// Why two areas cannot be joined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The area of side 0 or 1 holds no face.
    Nothing(usize),
    Words(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Nothing(_) => f.write_str("Nothing to join to here"),
            Problem::Words(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Problem {}

/// Two sides, and the frame from one to the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Join {
    pub names: [String; 2],
    pub lips: [Lip; 2],
    pub frame: Frame,
    pub materials: Materials,
    pub player: Player,
    /// The points of both edges, in the frame.
    edges: Vec<Vec3>,
    /// What is near them: how near, and where. The nearest first.
    around: Vec<(f32, Vec3)>,
}

fn middle([a, b]: [Vec3; 2]) -> Vec3 {
    scale(add(a, b), 0.5)
}

fn put(out: &mut Vec<Vec3>, p: Vec3) {
    if !out.iter().any(|q| length(sub(*q, p)) < SAME) {
        out.push(p);
    }
}

impl Join {
    /// What `areas` of `skins` are joined at. The areas are rough: only one
    /// that holds no face at all is refused.
    pub fn new(skins: [&Skin; 2], areas: [&Area; 2], names: [String; 2]) -> Result<Join, Problem> {
        let at = [0, 1].map(|i| areas[i].touched(skins[i]).map(|t| t.middle));
        let first = at[0].ok_or(Problem::Nothing(0))?;
        let second = at[1].ok_or(Problem::Nothing(1))?;
        // Each side is the one that faces the other's edge, not its area, so
        // that how large the areas are changes nothing.
        let lip = |i: usize, towards: Vec3| find(skins[i], areas[i], Some(towards)).ok_or(Problem::Nothing(i));
        let mut lips = [lip(0, second)?, lip(1, first)?];
        for _ in 0..2 {
            lips = [lip(0, middle(lips[1].line))?, lip(1, middle(lips[0].line))?];
        }
        let frame = Frame::new([&lips[0], &lips[1]]).map_err(|why| {
            let [a, b] = &names;
            Problem::Words(match why {
                NoFrame::Touching => format!("{a} and {b} meet there already"),
                NoFrame::Above(by) => format!("One is {by:.1} straight above the other: there is no way across"),
                NoFrame::Far(by) => format!("They are {by:.0} units apart: 100 is the most"),
            })
        })?;
        let materials = Materials::new(skins, [&lips[0], &lips[1]]);
        let mut edges = Vec::new();
        for lip in &lips {
            // Each side has its half of them, the ones it is joined at first.
            let mut of = Vec::new();
            lip.outline.iter().flatten().for_each(|p| put(&mut of, frame.local(*p)));
            edges.extend(of.into_iter().take(MAX_EDGE_POINTS / 2));
        }
        let around = around(skins, &lips, &frame, &edges);
        Ok(Join { names, lips, frame, materials, player: Player::USUAL, edges, around })
    }

    fn near(&self, distance: f32) -> impl Iterator<Item = Vec3> + '_ {
        let distance = distance.min(MAX_DISTANCE);
        self.around.iter().take_while(move |(far, _)| *far <= distance).map(|(_, p)| *p)
    }

    /// How much goes with a question that has `ticked`.
    pub fn counts(&self, ticked: &Ticked) -> Counts {
        Counts {
            edges: if ticked.edges { self.edges.len() } else { 0 },
            around: ticked.around.map_or(0, |d| self.near(d).count()),
            materials: if ticked.materials { self.materials.names.len() } else { 0 },
        }
    }

    /// The points that go with one, in the map: what is drawn as sent.
    pub fn points(&self, ticked: &Ticked) -> Vec<Vec3> {
        let edges = self.edges.iter().copied().filter(|_| ticked.edges);
        let around = ticked.around.into_iter().flat_map(|d| self.near(d));
        edges.chain(around).map(|p| self.frame.world(p)).collect()
    }

    /// What an answer has to look like.
    pub fn schema(&self, ticked: &Ticked) -> Value {
        schema(ticked.materials.then_some(self.materials.names.as_slice()))
    }

    /// The question for one answer. `words` are the person's own, and
    /// `approach` one of [`APPROACHES`]. Only what is ticked is in it, with
    /// the sizes.
    pub fn question(&self, words: &str, approach: usize, ticked: &Ticked) -> String {
        let f = &self.frame;
        let [min, max] = f.bounds();
        let p = &self.player;
        let mut out = String::from(
            "Design what goes between two parts of a Halo 2 level, as a list of solid shapes. \
             Answer with the JSON alone: no other words, and use no tools.\n",
        );
        let words = words.trim();
        if !words.is_empty() {
            out += &format!("\nThe person who makes the level asks for this:\n{words}\n");
        }
        out += &format!("\nYour way to do it: {}\n", APPROACHES[approach % APPROACHES.len()]);
        out += &format!(
            "\nThe space\n\
             - x goes from the first side (x 0) to the second (x {:.2}), y to the left and z up. One unit is 3 metres.\n\
             - A player is {} high and {} wide, steps up {} and walks slopes of 45 degrees at most.\n",
            f.length, p.height, 2.0 * p.radius, p.step,
        );
        for (which, end) in ["first", "second"].into_iter().zip(&f.ends) {
            let kind = match end.kind {
                Kind::Edge if end.is_walkable => "an open floor edge",
                Kind::Edge => "an opening with no floor",
                Kind::Rim => "the side of a floor",
                Kind::Wall => "a wall",
                Kind::Ground => "the ground",
            };
            out += &format!("- The {which} side is {kind} at x {:.2}, z {:.2}, from y {:.2} to {:.2}", end.x, end.z, end.y[0], end.y[1]);
            if end.skew.abs() > 0.02 {
                out += &format!(". It is not square: its x is {:.2} more for each unit of y", end.skew);
            }
            if let Some(high) = end.ceiling {
                out += &format!(". Its opening is {high:.2} high");
            }
            out += ".\n";
        }
        out += &format!(
            "\nThe shapes\n\
             - floor, ramp: \"from\" and \"to\" run along the middle of its top. size is [width, thickness].\n\
             - roof: they run along the middle of its underside. size is [width, thickness].\n\
             - wall, window: they run along the middle of its foot. size is [thickness, height]. A window is glass; one in a wall opens the wall round it.\n\
             - beam: they run along its middle, upright for a post. size is [width, height].\n\
             - slope leans a wall or tips a roof by that many degrees, its top to the left. It is 0 for everything else.\n\
             - Every shape is a straight bar. Use several for a curve or a corner cut off. At most {MAX_SHAPES}.\n\
             - Stay within x {:.1} to {:.1}, y {:.1} to {:.1}, z {:.1} to {:.1}.\n",
            min[0], max[0], min[1], max[1], min[2], max[2],
        );
        out += "\nWhat it must do\n\
                - Begin at the first side's edge and end at the second's. What goes past an edge is cut off along it.\n";
        if self.is_walked() {
            out += "- Let a player walk from one edge to the other: a floor all the way, level with each edge or up to it by a ramp, and nothing in the way.\n";
        }
        if !self.materials.has_glass() {
            out += "- This level has no glass: leave its openings open and use no windows.\n";
        }
        if ticked.materials {
            out += &format!("- Take each \"material\" from this list, by its exact name: {}.\n", self.materials.names.join(", "));
        } else {
            out += "- Leave each \"material\" empty.\n";
        }
        if ticked.edges {
            out += &format!("\nThe points of both edges, as [x, y, z]:\n{}\n", listed(self.edges.iter().copied()));
        }
        if let Some(distance) = ticked.around {
            out += &format!("\nPoints of the level near them:\n{}\n", listed(self.near(distance)));
        }
        if ticked.picture {
            out += "\nThe picture is the same place as the person sees it: the first side is blue and the second orange.\n";
        }
        out += "\nThe name is two to five plain words for what you made.\n";
        out
    }

    /// What is said to a model whose answer was refused for `why`.
    pub fn again(why: &str) -> String {
        format!("That cannot be used: {why}. Put that right and give all of it again, as the same JSON.")
    }

    /// Both edges can be walked on.
    pub fn is_walked(&self) -> bool {
        self.frame.ends.iter().all(|e| e.is_walkable)
    }

    /// Reads an answer to a question that had `ticked`, checks it and makes
    /// it. What is wrong is one plain sentence.
    pub fn read(&self, text: &str, ticked: &Ticked) -> Result<Made, String> {
        self.make(Answer::read(text)?, ticked.materials)
    }

    /// Checks `answer` and makes it. `named` holds it to the names of the
    /// materials.
    pub fn make(&self, answer: Answer, named: bool) -> Result<Made, String> {
        if let Some(why) = answer.problem(&self.frame, &self.materials, named) {
            return Err(why);
        }
        let pieces = pieces(&answer, &self.frame, &self.materials);
        if pieces.is_empty() {
            return Err("Nothing of it is between the two edges".into());
        }
        if self.is_walked() {
            let [first, second] = ends(&pieces, &self.frame);
            let sides = [Side { name: &self.names[0], meets: first }, Side { name: &self.names[1], meets: second }];
            if let Some(why) = problem(&pieces, &self.frame, sides, &self.player) {
                return Err(why);
            }
        }
        Ok(Made::new(answer, &pieces, &self.frame, &self.materials))
    }

    /// `made` with its floor taken on to each edge it stops short of.
    pub fn filled(&self, made: &Made) -> Result<Made, String> {
        let now = pieces(&made.answer, &self.frame, &self.materials);
        let mut answer = made.answer.clone();
        for (n, meets) in made.ends.iter().enumerate().filter(|(_, meets)| meets.short > MEETS) {
            let (across, high, shape) = stops(&now, &self.frame, n).ok_or("It has no floor to take on to the edge")?;
            let end = &self.frame.ends[n];
            let (y, wide) = (0.5 * (across[0] + across[1]), across[1] - across[0]);
            let edge = end.x + end.skew * y;
            // The gap is square to the edge, and the shapes go along x.
            let far = meets.short * 1.0f32.hypot(end.skew);
            let stops = [edge + if n == 0 { far } else { -far }, y, high];
            let of = &answer.shapes[shape];
            let (thick, material) = (of.size[1], of.material.clone());
            let what = if meets.step.abs() > 0.02 { What::Ramp } else { What::Floor };
            answer.shapes.push(Shape { what, from: [edge, y, end.z], to: stops, size: [wide, thick], slope: 0.0, material });
        }
        self.make(answer, false)
    }

    /// What goes straight across, with no model asked: a floor from edge to
    /// edge, and walls and a roof where both openings have them.
    pub fn straight(&self) -> Result<Made, String> {
        let f = &self.frame;
        let [right, left] = f.shared();
        let (right, left) = (right.max(-WIDEST), left.min(WIDEST));
        let (middle, wide) = (0.5 * (left + right), left - right);
        let line = |y: f32, up: f32| {
            let rise = f.rise / f.length;
            // Each end is where the edge is at that `y`.
            let at = |x: f32| [x, y, rise * x + up];
            [at(f.ends[0].x + f.ends[0].skew * y), at(f.ends[1].x + f.ends[1].skew * y)]
        };
        let mut shapes = Vec::new();
        let mut add = |what: What, [from, to]: [Vec3; 2], size: [f32; 2]| {
            shapes.push(Shape { what, from, to, size, slope: 0.0, material: String::new() });
        };
        let floor = if f.rise.abs() > 0.02 { What::Ramp } else { What::Floor };
        add(floor, line(middle, 0.0), [wide, THICK]);
        if let [Some(a), Some(b)] = f.ends.map(|e| e.ceiling) {
            let high = a.min(b);
            for y in [right + 0.5 * THICK, left - 0.5 * THICK] {
                add(What::Wall, line(y, 0.0), [THICK, high]);
            }
            add(What::Roof, line(middle, high), [wide, THICK]);
        }
        self.make(Answer { name: "Straight across".into(), shapes }, false)
    }
}

/// Points as they are written in a question.
fn listed(points: impl Iterator<Item = Vec3>) -> String {
    // Without a minus before a nought.
    let short = |v: f32| (v * 100.0).round() / 100.0 + 0.0;
    let one = |p: Vec3| format!("[{},{},{}]", short(p[0]), short(p[1]), short(p[2]));
    points.map(one).collect::<Vec<_>>().join(" ")
}

/// The corners of both sides near the edges, but the edges' own, the nearest
/// first.
fn around(skins: [&Skin; 2], lips: &[Lip; 2], frame: &Frame, edges: &[Vec3]) -> Vec<(f32, Vec3)> {
    let mut all: Vec<(f32, Vec3)> = Vec::new();
    for (skin, lip) in skins.into_iter().zip(lips) {
        for p in skin.faces.iter().flat_map(corners) {
            let far = lip.outline.iter().map(|e| length(sub(nearest_between(*e, p), p)));
            let far = far.fold(f32::MAX, f32::min);
            if far <= MAX_DISTANCE {
                all.push((far, frame.local(p)));
            }
        }
    }
    all.sort_by(|(a, p), (b, q)| a.total_cmp(b).then_with(|| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal)));
    let mut out: Vec<(f32, Vec3)> = Vec::new();
    for (far, p) in all {
        if out.len() == MAX_AROUND {
            break;
        }
        let is_same = |q: &Vec3| length(sub(*q, p)) < SAME;
        if !edges.iter().any(is_same) && !out.iter().any(|(_, q)| is_same(q)) {
            out.push((far, p));
        }
    }
    out
}
