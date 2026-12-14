//! JMA, the Halo animation source text (docs/apps/studio/camera-tracks.md,
//! "JMA"): the version, the frame count and rate, the actors, the nodes
//! and, for every frame, each node's translation, rotation and scale.
//! [`parse`] reads versions 16390 to 16395; [`camera_track`] turns one
//! node's frames into `trak` control points.
//!
//! The layout by version, as Halo's exporters write it:
//!
//! ```text
//! version                      16390..=16395
//! node list checksum           16394 and later only
//! frame count
//! frame rate
//! actor count, then one actor name a line
//! node count
//! node list checksum           before 16394 only
//! per node: name               every version
//!           first child, next sibling (indices, -1 for none)   16391 to 16393
//!           parent (index, -1 for none)                        16394 and later
//! per frame, per node: x y z / i j k w / scale
//! ```
//!
//! Anything after the last frame (16395's biped controller frames) is
//! not read. A name is a whole line and may hold spaces; a number may
//! share its line with others. Lines starting with `;` are comments.

pub mod camera_track;

use std::collections::VecDeque;
use std::fmt;
use std::ops::RangeInclusive;

/// The versions [`parse`] reads.
pub const VERSIONS: RangeInclusive<u32> = 16390..=16395;

/// The first version whose nodes name a parent (and whose checksum comes
/// first); earlier ones name a first child and a next sibling.
pub const PARENT_VERSION: u32 = 16394;

/// World units per JMA unit: a JMA, as a JMS, writes 100 to the world
/// unit.
pub const WORLD_PER_UNIT: f32 = 0.01;

/// One node of the skeleton.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    /// The parent's index, `None` for a root.
    pub parent: Option<usize>,
}

/// One node at one frame, relative to its parent, as the file has it:
/// the translation in JMA units, the rotation `(i, j, k, w)` and the
/// scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: f32,
}

/// A parsed JMA.
#[derive(Clone, Debug, PartialEq)]
pub struct Jma {
    pub version: u32,
    pub node_checksum: i64,
    pub frame_rate: u32,
    pub actors: Vec<String>,
    pub nodes: Vec<Node>,
    /// `frames[f][n]`: node `n` at frame `f`.
    pub frames: Vec<Vec<Transform>>,
}

/// Why a JMA did not parse: the line (1-based) and the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub why: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.why)
    }
}

impl std::error::Error for Error {}

/// The file's lines as names and numbers.
struct Reader<'a> {
    lines: std::iter::Enumerate<std::str::Lines<'a>>,
    /// The line the last value came from, 1-based.
    line: usize,
    /// What is left of that line, split at whitespace.
    tokens: VecDeque<&'a str>,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Reader { lines: text.lines().enumerate(), line: 0, tokens: VecDeque::new() }
    }

    fn fail(&self, why: impl Into<String>) -> Error {
        Error { line: self.line, why: why.into() }
    }

    /// The next line that is neither empty nor a comment, trimmed.
    fn next_line(&mut self, what: &str) -> Result<&'a str, Error> {
        for (n, l) in self.lines.by_ref() {
            let l = l.trim();
            if l.is_empty() || l.starts_with(';') {
                continue;
            }
            self.line = n + 1;
            return Ok(l);
        }
        Err(Error { line: self.line, why: format!("the file ends before {what}") })
    }

    /// A whole line: what is left of the current one, else the next.
    fn text(&mut self, what: &str) -> Result<String, Error> {
        if !self.tokens.is_empty() {
            let rest: Vec<&str> = self.tokens.drain(..).collect();
            return Ok(rest.join(" "));
        }
        Ok(self.next_line(what)?.to_owned())
    }

    fn token(&mut self, what: &str) -> Result<&'a str, Error> {
        while self.tokens.is_empty() {
            let l = self.next_line(what)?;
            self.tokens.extend(l.split_whitespace());
        }
        Ok(self.tokens.pop_front().expect("a token"))
    }

    fn int(&mut self, what: &str) -> Result<i64, Error> {
        let t = self.token(what)?;
        t.parse().map_err(|_| self.fail(format!("{what}: {t:?} is not a whole number")))
    }

    fn count(&mut self, what: &str) -> Result<usize, Error> {
        let n = self.int(what)?;
        usize::try_from(n).map_err(|_| self.fail(format!("{what}: {n} is below zero")))
    }

    fn float(&mut self, what: &str) -> Result<f32, Error> {
        let t = self.token(what)?;
        match t.parse::<f32>() {
            Ok(v) if v.is_finite() => Ok(v),
            _ => Err(self.fail(format!("{what}: {t:?} is not a finite number"))),
        }
    }

    fn floats<const N: usize>(&mut self, what: &str) -> Result<[f32; N], Error> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = self.float(what)?;
        }
        Ok(out)
    }

    /// An index into `n` things, or `None` for -1.
    fn index(&mut self, what: &str, n: usize) -> Result<Option<usize>, Error> {
        let i = self.int(what)?;
        if i == -1 {
            return Ok(None);
        }
        match usize::try_from(i) {
            Ok(i) if i < n => Ok(Some(i)),
            _ => Err(self.fail(format!("{what}: {i} is not -1 or a node below {n}"))),
        }
    }
}

/// Reads a JMA from its text.
pub fn parse(text: &str) -> Result<Jma, Error> {
    let mut r = Reader::new(text);
    let version = r.int("the version")?;
    let version = u32::try_from(version)
        .ok()
        .filter(|v| VERSIONS.contains(v))
        .ok_or_else(|| r.fail(format!("version {version}: this reader takes {} to {}", VERSIONS.start(), VERSIONS.end())))?;
    let mut node_checksum = 0;
    if version >= PARENT_VERSION {
        node_checksum = r.int("the node list checksum")?;
    }
    let frame_count = r.count("the frame count")?;
    let frame_rate = r.count("the frame rate")?;
    let frame_rate = u32::try_from(frame_rate).map_err(|_| r.fail("the frame rate is too large"))?;
    let actor_count = r.count("the actor count")?;
    let mut actors = Vec::new();
    for _ in 0..actor_count {
        actors.push(r.text("an actor's name")?);
    }
    let node_count = r.count("the node count")?;
    if node_count == 0 {
        return Err(r.fail("the file has no nodes"));
    }
    if version < PARENT_VERSION {
        node_checksum = r.int("the node list checksum")?;
    }
    let mut nodes = Vec::with_capacity(node_count);
    let mut links = Vec::with_capacity(node_count);
    for _ in 0..node_count {
        let name = r.text("a node's name")?;
        let mut parent = None;
        if version >= PARENT_VERSION {
            parent = r.index("a node's parent", node_count)?;
        } else if version > *VERSIONS.start() {
            let child = r.index("a node's first child", node_count)?;
            let sibling = r.index("a node's next sibling", node_count)?;
            links.push((child, sibling));
        }
        nodes.push(Node { name, parent });
    }
    if !links.is_empty() {
        parents_from_links(&mut nodes, &links).map_err(|why| r.fail(why))?;
    }
    if let Some(i) = (0..node_count).find(|&i| cycles(&nodes, i)) {
        return Err(r.fail(format!("node {i} ({}) is its own ancestor", nodes[i].name)));
    }
    let mut frames = Vec::with_capacity(frame_count);
    for f in 0..frame_count {
        let mut frame = Vec::with_capacity(node_count);
        for n in 0..node_count {
            let what = format!("frame {f}, node {n}");
            let translation = r.floats::<3>(&format!("{what}'s translation"))?;
            let rotation = r.floats::<4>(&format!("{what}'s rotation"))?;
            let scale = r.float(&format!("{what}'s scale"))?;
            frame.push(Transform { translation, rotation, scale });
        }
        frames.push(frame);
    }
    Ok(Jma { version, node_checksum, frame_rate, actors, nodes, frames })
}

/// The parents a first-child and next-sibling list gives.
fn parents_from_links(nodes: &mut [Node], links: &[(Option<usize>, Option<usize>)]) -> Result<(), String> {
    for (i, &(child, _)) in links.iter().enumerate() {
        let mut next = child;
        let mut steps = 0;
        while let Some(c) = next {
            if nodes[c].parent.is_some_and(|p| p != i) {
                return Err(format!("node {c} ({}) has two parents", nodes[c].name));
            }
            nodes[c].parent = Some(i);
            next = links[c].1;
            steps += 1;
            if steps > nodes.len() {
                return Err(format!("node {i}'s children loop"));
            }
        }
    }
    Ok(())
}

/// Whether walking up from `i` comes back to it.
fn cycles(nodes: &[Node], i: usize) -> bool {
    let mut at = nodes[i].parent;
    for _ in 0..nodes.len() {
        match at {
            None => return false,
            Some(p) if p == i => return true,
            Some(p) => at = nodes[p].parent,
        }
    }
    true
}

impl Jma {
    /// Whether the file's rotations are the conjugates of the ones the
    /// node turns by (`v' = q v q*`): the default for a version before
    /// [`PARENT_VERSION`] (docs/apps/studio/camera-tracks.md, "Not
    /// verified").
    pub fn conjugated(&self) -> bool {
        self.version < PARENT_VERSION
    }

    /// The node named `name`, case-blind.
    pub fn node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name.eq_ignore_ascii_case(name))
    }

    /// Node `node` at frame `frame` in the model's space: its position in
    /// world units and the rotation it turns by, composed from the root
    /// down. `conjugate` reads every stored rotation as its conjugate.
    pub fn model(&self, frame: usize, node: usize, conjugate: bool) -> ([f32; 3], [f32; 4]) {
        let mut chain = vec![node];
        let mut at = self.nodes[node].parent;
        while let Some(p) = at {
            if chain.len() > self.nodes.len() {
                break;
            }
            chain.push(p);
            at = self.nodes[p].parent;
        }
        let mut position = [0.0f32; 3];
        let mut rotation = [0.0, 0.0, 0.0, 1.0];
        for &n in chain.iter().rev() {
            let t = &self.frames[frame][n];
            let local = if conjugate { conj(t.rotation) } else { t.rotation };
            let step = rotate(rotation, t.translation.map(|v| v * WORLD_PER_UNIT));
            position = [position[0] + step[0], position[1] + step[1], position[2] + step[2]];
            rotation = normalise(mul(rotation, local));
        }
        (position, rotation)
    }
}

/// The conjugate of `(i, j, k, w)`.
pub fn conj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// The Hamilton product `a b` of two `(i, j, k, w)` quaternions: `b`'s
/// turn, then `a`'s.
pub fn mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// `v` turned by the unit quaternion `q`: `q v q*`.
pub fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let t = [2.0 * (y * v[2] - z * v[1]), 2.0 * (z * v[0] - x * v[2]), 2.0 * (x * v[1] - y * v[0])];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

/// `q` scaled to unit length (the identity for a zero quaternion).
pub fn normalise(q: [f32; 4]) -> [f32; 4] {
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if n > 0.0 && n.is_finite() { q.map(|v| v / n) } else { [0.0, 0.0, 0.0, 1.0] }
}

#[cfg(test)]
mod tests;
