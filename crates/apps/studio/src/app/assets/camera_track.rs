//! Camera tracks (`trak`, docs/apps/studio/camera-tracks.md): a track read
//! from a package source, the open map or the tag repository; a package
//! track written back; a new one seeded from the default unit track
//! (flipped); a JMA imported; a track assigned to a unit or a vehicle seat
//! through an edit line; and the editor's state (the open track, the
//! selected point, the scrubbed pitch, the placement it rides on, the
//! paired game's track it is previewed on).
//!
//! The points, the pitch and the checks are `jma::camera_track`'s. A
//! package track is the `tag` builder's YAML (block lines adding the
//! control points, then each point's fields), so the package builds it
//! as any other tag source ([`source_text`], [`parse_source`]).
//!
//! The browser has no tag repository and starts no game: a track there is a
//! package's or the open map's, and nothing follows it. An import and an
//! assign are the agent API's, which h2studio alone has.
//!
//! The editor's state is a thread-local ([`with`]) rather than a field
//! of `App`: the window and the agent API run on the app's thread, and
//! the state is the editor's alone.

use std::cell::RefCell;

#[cfg(feature = "native")]
use ::workspace::SetLine;
use ::workspace::{Loaded, added_tag};
use content::package::{Kind as ItemKind, Maps};
use jma::camera_track::{self as ct, Finding, Point};
use serde_json::{Value, json};
#[cfg(feature = "native")]
use tags::defs::Val;
use tags::defs::fourcc_text;
use tags::repo::TagKey;
#[cfg(feature = "native")]
use tags::repo::{TagRepo, TagSource};

#[cfg(feature = "native")]
use super::tag_id;
use super::{CopyRefusal, group_ref, write_tag_item};
use crate::app::camera_keys::KeyHistory;
use crate::app::into_package::package_dir;
use crate::app::package_set::read_set;
use crate::app::{App, tag_api};

/// The group.
pub const TRAK: map::FourCC = map::FourCC(*b"trak");

/// The track a new camera track starts from (`matg` `default_unit_camera_track`).
pub const DEFAULT_TRACK: &str = "globals\\default_unit_camera_track";

/// A track: the root's flags and the control points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub flags: u32,
    pub points: Vec<Point>,
}

/// Where a track was read from.
#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    /// A package's `tag` item, which the editor writes.
    Package { package: String, index: usize, source: String },
    /// The open map's tag (`tag.set` edits it).
    Map,
    /// The tag repository (`asset.copy` or `camera_track.new {from}` makes
    /// an editable copy).
    Repository,
}

impl Origin {
    pub fn json(&self) -> Value {
        match self {
            Origin::Package { package, index, source } => {
                json!({"kind": "package", "package": package, "item": index, "source": source, "asset": format!("item:{package}:{index}")})
            }
            Origin::Map => json!({"kind": "map"}),
            Origin::Repository => json!({"kind": "repository"}),
        }
    }

    /// The package item's asset id, for a package track.
    pub fn asset(&self) -> Option<String> {
        match self {
            Origin::Package { package, index, .. } => Some(format!("item:{package}:{index}")),
            _ => None,
        }
    }
}

/// A track found by name.
#[derive(Clone, Debug)]
pub struct Found {
    pub key: TagKey,
    pub origin: Origin,
    pub track: Track,
}

impl Found {
    /// `camera_track.read`'s answer.
    pub fn json(&self) -> Value {
        json!({
            "track": format!("{}:{}", fourcc_text(self.key.group), self.key.path),
            "origin": self.origin.json(),
            "editable": matches!(self.origin, Origin::Package { .. }),
            "flags": self.track.flags,
            "points": points_json(&self.track.points),
            "check": check_json(&self.track.points),
        })
    }
}

/// Each point with its index and pitch in degrees.
pub fn points_json(points: &[Point]) -> Value {
    Value::Array(
        points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!({
                    "index": i,
                    "position": p.position,
                    "orientation": p.orientation,
                    "pitch": p.pitch().to_degrees(),
                })
            })
            .collect(),
    )
}

/// `{ok, findings}`: `ok` when no finding is an error.
pub fn check_json(points: &[Point]) -> Value {
    let found = ct::check(points);
    json!({
        "ok": !ct::has_error(&found),
        "findings": found.iter().map(finding_json).collect::<Vec<_>>(),
    })
}

pub fn finding_json(f: &Finding) -> Value {
    json!({"severity": f.severity.id(), "code": f.code, "point": f.point, "why": f.why})
}

// ---- The package source ----

/// A float as YAML reads it back as a float: always a point or exponent.
fn num(v: f32) -> String {
    let s = format!("{v}");
    if s.contains(['.', 'e', 'E', 'N', 'i']) { s } else { format!("{s}.0") }
}

fn list(v: &[f32]) -> String {
    v.iter().map(|x| num(*x)).collect::<Vec<_>>().join(", ")
}

/// The `tag` builder's YAML for `track`: one block line a point, then
/// each point's position and orientation.
pub fn source_text(track: &Track) -> String {
    let mut s = String::from(
        "# A camera track (trak) written by ick's camera track editor\n\
         # (docs/apps/studio/camera-tracks.md): the control points in order, the\n\
         # pitch rising from straight down to straight up.\n",
    );
    if track.points.is_empty() && track.flags == 0 {
        s.push_str("fields: {}\n");
        return s;
    }
    if !track.points.is_empty() {
        s.push_str("block:\n");
        for _ in &track.points {
            s.push_str("- {path: control_points, op: add}\n");
        }
    }
    s.push_str("fields:\n");
    if track.flags != 0 {
        s.push_str(&format!("  flags: {}\n", track.flags));
    }
    for (i, p) in track.points.iter().enumerate() {
        s.push_str(&format!("  \"control_points[{i}].position\": [{}]\n", list(&p.position)));
        s.push_str(&format!("  \"control_points[{i}].orientation\": [{}]\n", list(&p.orientation)));
    }
    s
}

/// One block line of a source.
#[derive(Clone, Debug, PartialEq)]
enum BlockOp {
    /// Add an element: a copy of `like`, else the defaults.
    Add(Option<usize>),
    Remove(usize),
}

/// What a source says, before its `like` is read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    pub like: Option<String>,
    ops: Vec<BlockOp>,
    flags: Option<u32>,
    /// (point, orientation rather than position, values).
    sets: Vec<(usize, bool, Vec<f32>)>,
}

/// Reads a camera track's `tag` source: `like`, block lines on
/// `control_points` and fields of the points (`flags`, and
/// `control_points[i].position` or `.orientation`).
pub fn parse_source(text: &str) -> Result<Parts, String> {
    use serde_yaml_ng::Value as Y;
    let doc: Y = serde_yaml_ng::from_str(text).map_err(|e| format!("the source is not YAML: {e}"))?;
    let mut parts = Parts::default();
    let map = match &doc {
        Y::Null => return Ok(parts),
        Y::Mapping(m) => m,
        _ => return Err("the source is not a mapping of like, block and fields".into()),
    };
    for (k, v) in map {
        let k = k.as_str().ok_or("a key of the source is not text")?;
        match k {
            "like" => parts.like = Some(v.as_str().ok_or("like: a tag such as trak:camera\\x")?.to_owned()),
            "block" => {
                let lines = match v {
                    Y::Null => continue,
                    Y::Sequence(s) => s,
                    _ => return Err("block: a list of {path, op}".into()),
                };
                for line in lines {
                    if line.get("path").and_then(Y::as_str) != Some("control_points") {
                        return Err("a block line names a block other than control_points".into());
                    }
                    let at = |name: &str| line.get(name).and_then(Y::as_u64).map(|n| n as usize);
                    match line.get("op").and_then(Y::as_str) {
                        Some("add") => parts.ops.push(BlockOp::Add(at("like"))),
                        Some("remove") => parts
                            .ops
                            .push(BlockOp::Remove(at("index").ok_or("a remove line names no index")?)),
                        _ => return Err("a block line's op is add or remove".into()),
                    }
                }
            }
            "fields" => {
                let fields = match v {
                    Y::Null => continue,
                    Y::Mapping(m) => m,
                    _ => return Err("fields: a mapping of path to value".into()),
                };
                for (fk, fv) in fields {
                    let path = fk.as_str().ok_or("a field path is not text")?;
                    if path == "flags" {
                        let n = fv.as_u64().ok_or("flags: a whole number")?;
                        parts.flags = Some(u32::try_from(n).map_err(|_| "flags: too large".to_owned())?);
                        continue;
                    }
                    let (index, field) = point_field(path)?;
                    let values = fv
                        .as_sequence()
                        .ok_or_else(|| format!("{path}: a list of numbers"))?
                        .iter()
                        .map(|x| x.as_f64().map(|f| f as f32))
                        .collect::<Option<Vec<f32>>>()
                        .ok_or_else(|| format!("{path}: a list of numbers"))?;
                    let want = if field { 4 } else { 3 };
                    if values.len() != want {
                        return Err(format!("{path}: {want} numbers, not {}", values.len()));
                    }
                    parts.sets.push((index, field, values));
                }
            }
            other => {
                return Err(format!(
                    "{other}: the camera track editor reads a source of like, block and fields only"
                ));
            }
        }
    }
    Ok(parts)
}

/// `control_points[i].position` (false) or `.orientation` (true).
fn point_field(path: &str) -> Result<(usize, bool), String> {
    let bad = || format!("{path}: not a field of a control point (control_points[i].position or .orientation)");
    let rest = path.strip_prefix("control_points[").ok_or_else(bad)?;
    let (index, field) = rest.split_once("].").ok_or_else(bad)?;
    let index: usize = index.parse().map_err(|_| bad())?;
    match field {
        "position" => Ok((index, false)),
        "orientation" => Ok((index, true)),
        _ => Err(bad()),
    }
}

/// `parts` over the points of the track its `like` names (`base`).
pub fn build(parts: &Parts, base: Track) -> Result<Track, String> {
    let mut t = base;
    for op in &parts.ops {
        match *op {
            BlockOp::Add(like) => {
                let p = match like {
                    Some(i) => *t.points.get(i).ok_or_else(|| format!("a block line copies point {i}, which is not there"))?,
                    None => Point { position: [0.0; 3], orientation: [0.0; 4] },
                };
                t.points.push(p);
            }
            BlockOp::Remove(i) => {
                if i >= t.points.len() {
                    return Err(format!("a block line removes point {i}, which is not there"));
                }
                t.points.remove(i);
            }
        }
    }
    if let Some(f) = parts.flags {
        t.flags = f;
    }
    let n = t.points.len();
    for (i, orientation, v) in &parts.sets {
        let p = t
            .points
            .get_mut(*i)
            .ok_or_else(|| format!("control_points[{i}] is set, and the track has {n} points"))?;
        if *orientation {
            p.orientation = [v[0], v[1], v[2], v[3]];
        } else {
            p.position = [v[0], v[1], v[2]];
        }
    }
    Ok(t)
}

/// A track from a decoded `trak` record.
#[cfg(feature = "native")]
fn from_record(r: &tags::defs::Record) -> Result<Track, String> {
    let floats = |v: Option<&Val>| -> Option<Vec<f32>> {
        match v? {
            Val::List(l) => l
                .iter()
                .map(|x| match x {
                    Val::Float(f) => Some(*f),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    };
    let flags = match r.get("flags") {
        Some(Val::Int(n)) => *n as u32,
        Some(Val::Word(w)) | Some(Val::Flags(w)) => *w,
        _ => 0,
    };
    let mut points = Vec::new();
    if let Some(Val::Block(rows)) = r.get("control_points") {
        for (i, row) in rows.iter().enumerate() {
            let (Some(p), Some(q)) = (floats(row.get("position")), floats(row.get("orientation"))) else {
                return Err(format!("control point {i} has no position and orientation"));
            };
            if p.len() != 3 || q.len() != 4 {
                return Err(format!("control point {i} is not 3 and 4 floats"));
            }
            points.push(Point { position: [p[0], p[1], p[2]], orientation: [q[0], q[1], q[2], q[3]] });
        }
    }
    Ok(Track { flags, points })
}

/// A track from `tag.read`'s fields of an open map's `trak`.
fn from_fields(fields: &Value) -> Result<Track, String> {
    let floats = |v: &Value| -> Option<Vec<f32>> {
        v.as_array()?.iter().map(|x| x.as_f64().map(|f| f as f32)).collect()
    };
    let mut points = Vec::new();
    for (i, row) in fields["control_points"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
        let (Some(p), Some(q)) = (floats(&row["position"]), floats(&row["orientation"])) else {
            return Err(format!("control point {i} has no position and orientation"));
        };
        if p.len() != 3 || q.len() != 4 {
            return Err(format!("control point {i} is not 3 and 4 floats"));
        }
        points.push(Point { position: [p[0], p[1], p[2]], orientation: [q[0], q[1], q[2], q[3]] });
    }
    Ok(Track { flags: fields["flags"].as_u64().unwrap_or(0) as u32, points })
}

/// The key a name gives: `trak:<path>`, `tag:trak:<path>` or a bare path.
pub fn key_of(name: &str) -> Result<TagKey, String> {
    let s = name.trim().strip_prefix("tag:").unwrap_or(name.trim());
    let key = if s.contains(':') {
        group_ref(s).ok_or_else(|| format!("{name:?} is not a tag (trak:<path>)"))?
    } else {
        TagKey::new(TRAK, s.replace('/', "\\"))
    };
    if key.group != TRAK {
        return Err(format!("{name:?} is a {} tag, not a camera track (trak)", fourcc_text(key.group)));
    }
    if key.path.is_empty() {
        return Err("a camera track's path is empty".into());
    }
    Ok(key)
}

// ---- The editor's state ----

/// What the camera track rides on in World: a position (the camera
/// marker's) and the unit's facing, radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub position: [f32; 3],
    pub yaw: f32,
}

impl Anchor {
    /// A track offset (forward, left, up in the unit's look frame) in world
    /// space.
    pub fn world(&self, offset: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.yaw.sin_cos();
        [
            self.position[0] + c * offset[0] - s * offset[1],
            self.position[1] + s * offset[0] + c * offset[1],
            self.position[2] + offset[2],
        ]
    }

    /// [`Self::world`]'s inverse.
    pub fn offset(&self, world: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.yaw.sin_cos();
        let d = [world[0] - self.position[0], world[1] - self.position[1], world[2] - self.position[2]];
        [c * d[0] + s * d[1], -s * d[0] + c * d[1], d[2]]
    }
}

/// The camera track editor's state.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    /// The open track's package item (`item:<package>:<n>`) and its tag.
    pub open: Option<(String, TagKey)>,
    /// The open track as last read or edited (a drag's points while it runs).
    pub track: Track,
    pub selected: Option<usize>,
    /// The scrubbed pitch, degrees.
    pub pitch: f32,
    pub anchor: Option<Anchor>,
    /// The paired game's loaded track each committed edit is previewed on.
    pub live: Option<String>,
    /// The open track's history and the drag in progress: the shared
    /// camera keys' ([`KeyHistory`]), at most [`HISTORY`] steps each way.
    pub keys: Keys,
    /// The last thing a commit or preview said.
    pub said: Option<String>,
    /// Each other track's anchor, live preview and history, kept while
    /// another is open and given back when it opens again.
    pub kept: Vec<Kept>,
}

/// Undo steps kept for each track.
const HISTORY: usize = 64;

/// What [`Edit::switch`] says when a track's kept history no longer fits
/// its file.
const HISTORY_CLEARED: &str =
    "The track's file changed outside the editor since it was last open: its undo history was cleared";

/// A track's anchor, live preview and history while another track is open.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    /// The track's package item.
    pub asset: String,
    pub anchor: Option<Anchor>,
    pub live: Option<String>,
    pub keys: Keys,
    /// The points the history ends at: a file that reads otherwise when the
    /// track opens again was changed elsewhere, and the history is dropped.
    pub at: Vec<Point>,
}

/// A track's history: the camera keys' own, [`HISTORY`] steps deep.
pub type Keys = KeyHistory<Point, HISTORY>;

impl Edit {
    /// Track `id`, read as `points`, opens over the one open: that one's
    /// anchor, live preview and history are kept for when it opens again,
    /// and `id`'s come back. History kept from before its file changed
    /// elsewhere is dropped, and said.
    fn switch(&mut self, id: &str, points: &[Point]) {
        let was = self.open.as_ref().map(|(o, _)| o.clone());
        // A drag that did not end is not written: the history ends before it.
        let at = self.keys.take_drag().unwrap_or_else(|| self.track.points.clone());
        self.selected = None;
        self.said = None;
        let (anchor, live) = (self.anchor.take(), self.live.take());
        let keys = std::mem::take(&mut self.keys);
        if let Some(asset) = was {
            self.kept.retain(|k| k.asset != asset);
            if anchor.is_some() || live.is_some() || keys.can() != (false, false) {
                self.kept.push(Kept { asset, anchor, live, keys, at });
            }
        }
        if let Some(i) = self.kept.iter().position(|k| k.asset == id) {
            let back = self.kept.remove(i);
            self.anchor = back.anchor;
            self.live = back.live;
            if back.at == points {
                self.keys = back.keys;
            } else if back.keys.can() != (false, false) {
                self.said = Some(HISTORY_CLEARED.to_owned());
            }
        }
    }
}

thread_local! {
    static EDIT: RefCell<Edit> = RefCell::new(Edit::default());
}

/// Runs `f` on the editor's state.
pub fn with<R>(f: impl FnOnce(&mut Edit) -> R) -> R {
    EDIT.with(|e| f(&mut e.borrow_mut()))
}

/// Looks along the open track at `pitch` degrees.
pub fn look(pitch: f32) {
    with(|e| e.pitch = pitch.clamp(-90.0, 90.0));
}

/// The open track's points with the anchor, when both are there.
pub fn shown() -> Option<(Anchor, Vec<Point>, Option<usize>, f32)> {
    with(|e| {
        e.open.as_ref()?;
        Some((e.anchor?, e.track.points.clone(), e.selected, e.pitch))
    })
}

/// The camera's offset at `pitch` degrees: the points' offsets blended
/// between the two whose pitch brackets it (held at the ends). The engine
/// samples a spline (`0x0023c300`); this is the straight blend between its
/// control points.
pub fn sample(points: &[Point], pitch: f32) -> Option<[f32; 3]> {
    let first = points.first()?;
    let p = pitch.to_radians();
    if p <= first.pitch() {
        return Some(first.position);
    }
    for w in points.windows(2) {
        let (a, b) = (w[0].pitch(), w[1].pitch());
        if p <= b && b > a {
            let t = (p - a) / (b - a);
            return Some(std::array::from_fn(|i| w[0].position[i] + t * (w[1].position[i] - w[0].position[i])));
        }
    }
    points.last().map(|l| l.position)
}

/// Pitch within this of straight up or down, radians, has no room past it.
const END: f32 = 1e-3;

/// A point between `i` and `i + 1`, its offset and pitch halfway; after
/// the last, its offset and the pitch halfway to straight up (`None` when
/// it looks straight up).
pub fn between(points: &[Point], i: usize) -> Option<Point> {
    let a = points.get(i)?;
    match points.get(i + 1) {
        Some(b) => {
            let position = std::array::from_fn(|k| (a.position[k] + b.position[k]) * 0.5);
            Some(Point::at_pitch(position, (a.pitch() + b.pitch()) * 0.5))
        }
        None if a.pitch() < std::f32::consts::FRAC_PI_2 - END => {
            Some(Point::at_pitch(a.position, (a.pitch() + std::f32::consts::FRAC_PI_2) * 0.5))
        }
        None => None,
    }
}

/// A point before the first, its pitch halfway to straight down (`None`
/// when the first looks straight down).
pub fn before_first(points: &[Point]) -> Option<Point> {
    match points.first() {
        None => Some(Point::at_pitch([0.0, 0.0, 1.0], 0.0)),
        Some(f) if f.pitch() > -std::f32::consts::FRAC_PI_2 + END => {
            Some(Point::at_pitch(f.position, (f.pitch() - std::f32::consts::FRAC_PI_2) * 0.5))
        }
        Some(_) => None,
    }
}

/// One edit of a track's points.
#[derive(Clone, Debug, PartialEq)]
pub enum PointEdit {
    /// Every point replaced.
    All(Vec<Point>),
    /// One point's offset and, when given, its pitch (degrees) or orientation.
    One { index: usize, position: Option<[f32; 3]>, pitch: Option<f32>, orientation: Option<[f32; 4]> },
    /// A point added after `after` (before the first for `None`), halfway
    /// to the next: refused at 13 points.
    Insert { after: Option<usize> },
    /// A point removed: refused at 9 points.
    Remove(usize),
    /// Two neighbours' offsets swapped, each keeping its place's pitch, so
    /// the pitch still rises.
    Swap(usize),
    /// Every orientation conjugated (a Halo 1 track turned round).
    Flip,
}

/// Applies `edit` to `points`.
pub fn apply(points: &mut Vec<Point>, edit: &PointEdit) -> Result<(), String> {
    let n = points.len();
    let need = |i: usize| if i < n { Ok(()) } else { Err(format!("point {i}: the track has {n} points")) };
    match edit {
        PointEdit::All(all) => *points = all.clone(),
        PointEdit::One { index, position, pitch, orientation } => {
            need(*index)?;
            let p = &mut points[*index];
            if let Some(v) = position {
                p.position = *v;
            }
            if let Some(q) = orientation {
                p.orientation = *q;
            }
            if let Some(d) = pitch {
                p.orientation = ct::pitch_orientation(d.to_radians());
            }
        }
        PointEdit::Insert { after } => {
            if n >= *ct::RETAIL_POINTS.end() {
                return Err(format!("{n} points: a track keeps to {} or fewer", ct::RETAIL_POINTS.end()));
            }
            let (at, p) = match after {
                Some(i) => {
                    need(*i)?;
                    let p = between(points, *i)
                        .ok_or_else(|| format!("point {i} looks straight up: add the point before it"))?;
                    (*i + 1, p)
                }
                None => (0, before_first(points).ok_or("point 0 looks straight down: add the point after it")?),
            };
            points.insert(at, p);
        }
        PointEdit::Remove(i) => {
            need(*i)?;
            if n <= *ct::RETAIL_POINTS.start() {
                return Err(format!("{n} points: a track keeps to {} or more", ct::RETAIL_POINTS.start()));
            }
            points.remove(*i);
        }
        PointEdit::Swap(i) => {
            need(*i)?;
            need(*i + 1)?;
            let (a, b) = (points[*i].position, points[*i + 1].position);
            points[*i].position = b;
            points[*i + 1].position = a;
        }
        PointEdit::Flip => *points = ct::flip(points),
    }
    Ok(())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The track `name` names: a package item (`item:<package>:<n>`), else a
    /// tag (`trak:<path>` or a path) a turned-on package adds, else the open
    /// map's, else the tag repository's.
    pub fn camera_track_find(&mut self, name: &str) -> Result<Found, CopyRefusal> {
        self.find_track(name, 0)
    }

    fn find_track(&mut self, name: &str, depth: usize) -> Result<Found, CopyRefusal> {
        use CopyRefusal::{Params, Refused};
        if depth > 4 {
            return Err(Refused(format!("{name}: its sources name each other in a ring (like)")));
        }
        if let Some(item) = name.trim().strip_prefix("item:") {
            let named = item.rsplit_once(':').and_then(|(package, n)| Some((package, n.parse().ok()?)));
            let Some((package, index)) = named else {
                return Err(Params(format!("{name:?} is not item:<package>:<n>")));
            };
            return self.package_track(package, index, depth);
        }
        let key = key_of(name).map_err(Params)?;
        let data = self.data_root();
        let set = read_set(&data);
        let in_package = set.on.iter().find_map(|entry| {
            let loaded = &entry.loaded;
            let index = loaded
                .package
                .manifest
                .items
                .iter()
                .position(|item| item.kind == ItemKind::Tag && added_tag(item).as_ref() == Some(&key))?;
            Some((loaded.package.name().to_owned(), index))
        });
        if let Some((package, index)) = in_package {
            return self.package_track(&package, index, depth);
        }
        self.sync_tags();
        let text = format!("trak:{}", key.path);
        if let Some(id) = tag_api::find_tag(&self.tags, &text) {
            let read = tag_api::read_tag(&self.tags, id).map_err(Refused)?;
            let track = from_fields(&read["fields"]).map_err(|e| Refused(format!("{text}: {e}")))?;
            return Ok(Found { key, origin: Origin::Map, track });
        }
        self.repository_track(key, &text)
    }

    /// The tag repository's track at `key`, `text` in words.
    #[cfg(feature = "native")]
    fn repository_track(&self, key: TagKey, text: &str) -> Result<Found, CopyRefusal> {
        use CopyRefusal::{Params, Refused};
        match repo_track(&self.tags_root(), &key) {
            Ok(Some(track)) => Ok(Found { key, origin: Origin::Repository, track }),
            Ok(None) => Err(Params(format!(
                "no camera track {text}: not in a turned-on package, the open map or the tag repository"
            ))),
            Err(e) => Err(Refused(format!("{text}: {e}"))),
        }
    }

    /// The browser has no tag repository.
    #[cfg(not(feature = "native"))]
    fn repository_track(&self, _key: TagKey, text: &str) -> Result<Found, CopyRefusal> {
        Err(CopyRefusal::Params(format!("No package that is on has {text}, and the open level has not")))
    }

    fn package_track(&mut self, package: &str, index: usize, depth: usize) -> Result<Found, CopyRefusal> {
        use CopyRefusal::{Params, Refused};
        let dir = package_dir(&self.data_root(), package)?;
        let loaded = Loaded::from_dir(&dir).map_err(|e| Refused(format!("{package}: {e}")))?;
        let item = loaded
            .package
            .manifest
            .items
            .get(index)
            .ok_or_else(|| Params(format!("package {package} has no item {index}")))?;
        let key = added_tag(item)
            .filter(|k| item.kind == ItemKind::Tag && k.group == TRAK)
            .ok_or_else(|| Params(format!("item:{package}:{index} is not a camera track (a tag item of a .trak.yaml)")))?;
        let source = item.source.clone().unwrap_or_default();
        let bytes = loaded.files.get(&source).ok_or_else(|| Refused(format!("{source}: not in the package")))?;
        let text = std::str::from_utf8(bytes).map_err(|e| Refused(format!("{source}: {e}")))?;
        let parts = parse_source(text).map_err(|e| Refused(format!("{source}: {e}")))?;
        let base = match &parts.like {
            Some(like) => self.find_track(like, depth + 1)?.track,
            None => Track::default(),
        };
        let track = build(&parts, base).map_err(|e| Refused(format!("{source}: {e}")))?;
        Ok(Found { key, origin: Origin::Package { package: package.to_owned(), index, source }, track })
    }

    /// Writes `track` over the package track `found`, refreshing its open
    /// tab and the editor when it shows it.
    pub fn camera_track_write(&mut self, found: &Found, track: &Track) -> Result<(), CopyRefusal> {
        let Origin::Package { package, index, source } = &found.origin else {
            return Err(CopyRefusal::Refused(format!(
                "trak:{} is the {}'s, not a package's: camera_track.new {{from}} makes an editable copy",
                found.key.path,
                if found.origin == Origin::Map { "open map" } else { "tag repository" }
            )));
        };
        let text = source_text(track);
        crate::app::package_doc::put_item_file(&self.data_root(), package, ItemKind::Tag, source, Maps::default(), &text)
            .map_err(|e| CopyRefusal::Refused(e.to_string()))?;
        #[cfg(not(feature = "native"))]
        self.packages_changed();
        let id = format!("item:{package}:{index}");
        if let Some(slot) = self.source_assets.iter().position(|s| s.as_ref().is_some_and(|s| s.id == id)) {
            self.source_assets[slot] = super::source_asset(&self.data_root(), package, *index);
        }
        with(|e| {
            if e.open.as_ref().is_some_and(|(open, _)| *open == id) {
                e.track = track.clone();
                if e.selected.is_some_and(|s| s >= track.points.len()) {
                    e.selected = None;
                }
            }
        });
        Ok(())
    }

    /// Applies `edit` to the package track `name` as one undo step of the
    /// editor (when it is the open one), then, when it is the open one and
    /// live preview is on, previews it on the paired game. An edit of a
    /// track that is not open previews nothing.
    pub fn camera_track_edit(&mut self, name: &str, edit: &PointEdit) -> Result<Found, CopyRefusal> {
        let mut found = self.camera_track_find(name)?;
        let before = found.track.points.clone();
        let mut track = found.track.clone();
        apply(&mut track.points, edit).map_err(CopyRefusal::Params)?;
        self.camera_track_write(&found, &track)?;
        let id = found.origin.asset();
        let open = with(|e| {
            let open = e.open.as_ref().map(|(o, _)| Some(o.clone())) == Some(id.clone());
            if open {
                e.keys.record(before);
            }
            open
        });
        found.track = track;
        if open {
            self.camera_track_follow();
        }
        Ok(found)
    }

    /// Opens a package track in the editor: its points, no selection. A
    /// track other than the open one comes with its own anchor, live
    /// preview and history (none until set for it), so one track's edits
    /// are never written onto the game track another was previewed on; the
    /// open one's are kept for when it opens again ([`Edit::switch`]), and
    /// what it said is dropped.
    pub fn camera_track_open(&mut self, name: &str) -> Result<Found, CopyRefusal> {
        let found = self.camera_track_find(name)?;
        let Some(id) = found.origin.asset() else {
            return Err(CopyRefusal::Refused(format!(
                "trak:{} is not a package's: camera_track.new {{path, from}} makes an editable copy",
                found.key.path
            )));
        };
        with(|e| {
            if e.open.as_ref().map(|(o, _)| o.as_str()) != Some(id.as_str()) {
                e.switch(&id, &found.track.points);
            }
            e.open = Some((id, found.key.clone()));
            e.track = found.track.clone();
        });
        Ok(found)
    }

    /// The open track's asset, when one is open.
    pub fn camera_track_opened(&self) -> Option<String> {
        with(|e| e.open.as_ref().map(|(id, _)| id.clone()))
    }

    /// The anchor the selected placement gives: its position and yaw.
    pub fn camera_track_anchor_from_selection(&self) -> Option<Anchor> {
        let (kind, index) = self.session.selected()?;
        let s = self.session.scenario()?;
        let position = s.get(kind, index, "position").ok()?.as_vec3()?;
        let yaw = s.get(kind, index, "rotation").ok().and_then(|v| v.as_vec3()).map_or(0.0, |r| r[0]);
        Some(Anchor { position, yaw })
    }

    /// A drag of the open track's point `index` to `offset`: the first
    /// step keeps the points before it, for [`Self::camera_track_end_gesture`].
    pub fn camera_track_gesture(&mut self, index: usize, offset: [f32; 3]) {
        with(|e| {
            if index >= e.track.points.len() {
                return;
            }
            e.keys.drag(&e.track.points);
            e.track.points[index].position = offset;
            e.selected = Some(index);
        });
    }

    /// `edit` on the open track while its value is dragged or typed: seen
    /// at once, and one step, written, at [`Self::camera_track_end_gesture`].
    pub fn camera_track_hold(&mut self, edit: &PointEdit) -> Result<(), String> {
        with(|e| {
            let mut points = e.track.points.clone();
            apply(&mut points, edit)?;
            e.keys.drag(&e.track.points);
            e.track.points = points;
            Ok(())
        })
    }

    /// Whether a drag runs.
    pub fn camera_track_in_gesture(&self) -> bool {
        with(|e| e.keys.dragging())
    }

    /// Ends a drag: one undo step, the track written, then followed on the
    /// paired game when live preview is on.
    pub fn camera_track_end_gesture(&mut self) {
        let Some((before, id, track)) = with(|e| {
            let before = e.keys.take_drag()?;
            let (id, _) = e.open.clone()?;
            Some((before, id, e.track.clone()))
        }) else {
            return;
        };
        if before == track.points {
            return;
        }
        let said = match self.camera_track_find(&id).and_then(|found| self.camera_track_write(&found, &track)) {
            Ok(()) => {
                with(|e| e.keys.record(before));
                self.camera_track_follow();
                None
            }
            Err(e) => Some(refusal_text(&e)),
        };
        if let Some(why) = said {
            self.error(format!("Camera track: {why}"));
            with(|e| e.said = Some(why));
        }
    }

    /// Takes back the open track's last edit (`redo`: puts it again). The
    /// step leaves its stack only once its write lands: a refused write
    /// keeps it, to try again.
    pub fn camera_track_undo(&mut self, redo: bool) -> Result<bool, CopyRefusal> {
        let Some(id) = self.camera_track_opened() else {
            return Err(CopyRefusal::Refused("no camera track is open: camera_track.select {track} opens one".into()));
        };
        let found = self.camera_track_find(&id)?;
        let Some(points) = with(|e| e.keys.peek(redo).cloned()) else {
            return Ok(false);
        };
        let track = Track { flags: found.track.flags, points };
        self.camera_track_write(&found, &track)?;
        with(|e| e.keys.stepped(redo, found.track.points.clone()));
        self.camera_track_follow();
        Ok(true)
    }

    /// One step of the open track's history (`undo`, else redo): what the
    /// editor's Undo and Redo buttons run, and the Edit menu's Undo and
    /// Redo while its tab is in front (`App::undo_redo_doc`). A refusal is
    /// said in the log and the editor.
    pub fn camera_track_step(&mut self, undo: bool) {
        if let Err(e) = self.camera_track_undo(!undo) {
            let why = refusal_text(&e);
            self.error(format!("Camera track: {why}"));
            with(|s| s.said = Some(why));
        }
    }

    /// The camera track tab `doc` shows: its package item, when `doc` is a
    /// camera track's source tab.
    pub fn camera_track_tab(&self, doc: crate::app::Doc) -> Option<String> {
        let source = self.source_asset(doc)?;
        source.key.as_ref().is_some_and(|k| k.group == TRAK).then(|| source.id.clone())
    }

    /// Whether the track `asset` can undo, and redo: its history while it
    /// is the open one, else none.
    pub fn camera_track_can(&self, asset: &str) -> (bool, bool) {
        with(|e| match &e.open {
            Some((open, _)) if open == asset => e.keys.can(),
            _ => (false, false),
        })
    }

    /// The browser starts no game that could follow.
    #[cfg(not(feature = "native"))]
    fn camera_track_follow(&mut self) {}

    /// With live preview on, the open track written onto the paired
    /// game's loaded track (`camera_track.preview`); what it said is kept.
    #[cfg(feature = "native")]
    fn camera_track_follow(&mut self) {
        let Some((id, onto)) = with(|e| Some((e.open.as_ref()?.0.clone(), e.live.clone()?))) else {
            return;
        };
        let said = match crate::api::camera_track::preview_track(self, &id, Some(&onto), false) {
            Ok(v) => format!("previewed on {onto}: {} rows refused", v["tune"]["refused"]),
            Err(e) => format!("preview on {onto}: {}", e.message),
        };
        with(|e| e.said = Some(said));
    }

    /// The default unit track (or `from`) as a new track starts: flipped
    /// when its pitch falls, as Halo 2's default (a copy of Halo 1's) does.
    pub fn camera_track_seed(&mut self, from: Option<&str>) -> Result<(Track, Value), CopyRefusal> {
        let name = from.unwrap_or(DEFAULT_TRACK);
        let found = self.camera_track_find(name)?;
        let falls = ct::falls(&found.track.points);
        let points = if falls { ct::flip(&found.track.points) } else { found.track.points.clone() };
        let note = json!({
            "from": format!("trak:{}", found.key.path),
            "origin": found.origin.json(),
            "flipped": falls,
            "points": points.len(),
        });
        Ok((Track { flags: found.track.flags, points }, note))
    }

    /// `camera_track.new`: a package track at `path`, seeded from `from`
    /// (default the default unit track), its tab opened.
    pub fn camera_track_new(&mut self, path: &str, package: Option<&str>, from: Option<&str>) -> Result<Value, CopyRefusal> {
        let (track, seed) = self.camera_track_seed(from)?;
        let mut reply = self.camera_track_create(path, package, &track)?;
        reply["seed"] = seed;
        Ok(reply)
    }

    /// A new package track at `path` holding `track`, its tab opened.
    pub fn camera_track_create(&mut self, path: &str, package: Option<&str>, track: &Track) -> Result<Value, CopyRefusal> {
        let package = self.save_package(package).map_err(CopyRefusal::Failed)?;
        let key = self.new_tag_check(Some(&package), TRAK, path)?;
        let dir = package_dir(&self.data_root(), &package)?;
        let text = source_text(track);
        let mut reply = write_tag_item(&dir, &package, &key, Maps::default(), text.as_bytes(), true)?;
        #[cfg(not(feature = "native"))]
        self.packages_changed();
        self.refresh_package_document();
        let id = format!("item:{package}:{}", reply["item"]);
        self.open_source_asset(&id, true);
        reply["asset"] = json!(id);
        reply["track"] = json!(format!("trak:{}", key.path));
        Ok(reply)
    }

    /// `camera_track.import`: a JMA's camera frames as points, written
    /// over the package track `into`, or as a new track at `path`.
    #[cfg(feature = "native")]
    pub fn camera_track_import(
        &mut self,
        file: &std::path::Path,
        options: &ct::ImportOptions,
        into: Option<&str>,
        path: Option<&str>,
        package: Option<&str>,
    ) -> Result<Value, CopyRefusal> {
        use CopyRefusal::{Failed, Params, Refused};
        let text = std::fs::read_to_string(file).map_err(|e| Failed(format!("{}: {e}", file.display())))?;
        let parsed = jma::parse(&text).map_err(|e| Refused(format!("{}: {e}", file.display())))?;
        let got = ct::import(&parsed, options).map_err(Refused)?;
        let report = json!({
            "file": file.display().to_string(),
            "version": parsed.version,
            "frames": got.frames,
            "node": got.node,
            "marker": got.marker,
            "reversed": got.reversed,
            "conjugated": got.conjugated,
            "dropped": got.dropped.iter().map(|(f, d)| json!({"frame": f, "degrees": d})).collect::<Vec<_>>(),
        });
        let mut reply = match (into, path) {
            (Some(name), None) => {
                let found = self.camera_track_find(name)?;
                let track = Track { flags: found.track.flags, points: got.points };
                self.camera_track_write(&found, &track)?;
                json!({"asset": found.origin.asset(), "track": format!("trak:{}", found.key.path)})
            }
            (None, Some(path)) => self.camera_track_create(path, package, &Track { flags: 0, points: got.points })?,
            _ => return Err(Params("name one of track (a package track to write over) or path (a new one)".into())),
        };
        reply["import"] = report;
        Ok(reply)
    }

    /// `camera_track.assign`: an edit line in `package` (default the edit
    /// target) for `map` that points `unit`'s camera track (`seat`: that
    /// vehicle seat's) at the track. Refused when the track's check finds
    /// an error, or when the open map holds the unit and its block has no
    /// element `slot`.
    #[cfg(feature = "native")]
    pub fn camera_track_assign(
        &mut self,
        track: &str,
        unit: &str,
        seat: Option<usize>,
        slot: usize,
        map: &str,
        package: Option<&str>,
    ) -> Result<Value, CopyRefusal> {
        use CopyRefusal::{Params, Refused};
        let found = self.camera_track_find(track)?;
        let findings = ct::check(&found.track.points);
        if ct::has_error(&findings) {
            let first = findings.iter().find(|f| f.severity == ct::Severity::Error).expect("an error");
            return Err(Refused(format!("trak:{} fails its check: {}", found.key.path, first.why)));
        }
        let unit_key = group_ref(unit.trim_start_matches("tag:"))
            .ok_or_else(|| Params(format!("unit {unit:?}: bipd:<path> or vehi:<path>")))?;
        let field = match (&unit_key.group.0, seat) {
            (b"vehi", Some(s)) => format!("seats[{s}].camera_tracks[{slot}].track"),
            (b"vehi" | b"bipd", None) => format!("unit.camera_tracks[{slot}].track"),
            (b"bipd", Some(_)) => {
                return Err(Params("a biped's seats hold no camera track: leave seat out for the unit's own".into()));
            }
            _ => return Err(Params(format!("unit {unit:?}: a bipd or vehi tag"))),
        };
        let checked = self.camera_track_slots(&unit_key, seat)?;
        if let Some(n) = checked
            && slot >= n
        {
            return Err(Refused(format!(
                "{} holds {n} camera track(s) there: an edit line sets an element the tag has (slot below {n})",
                tag_id(&unit_key)
            )));
        }
        let package = self.save_package(package).map_err(CopyRefusal::Failed)?;
        let value = json!(format!("trak:{}", found.key.path));
        let line = SetLine::from_json(&field, &value).map_err(Params)?;
        let mut reply = crate::app::mods::fork(&self.data_root(), &package, &unit_key, map, Some(vec![line]))
            .map_err(|e| Refused(e.to_string()))?;
        self.refresh_package_document();
        reply["path"] = json!(field);
        reply["value"] = value;
        reply["slots_checked"] = json!(checked.is_some());
        reply["check"] = check_json(&found.track.points);
        Ok(reply)
    }

    /// How many camera tracks the open map's `unit` holds where the line
    /// goes; `None` when the open map does not hold the unit.
    #[cfg(feature = "native")]
    fn camera_track_slots(&mut self, unit: &TagKey, seat: Option<usize>) -> Result<Option<usize>, CopyRefusal> {
        self.sync_tags();
        let name = format!("{}:{}", fourcc_text(unit.group), unit.path);
        let Some(id) = tag_api::find_tag(&self.tags, &name) else {
            return Ok(None);
        };
        let read = tag_api::read_tag(&self.tags, id).map_err(CopyRefusal::Refused)?;
        let f = &read["fields"];
        let tracks = match seat {
            Some(s) => {
                let seats = f["seats"].as_array().map_or(0, Vec::len);
                let Some(row) = f["seats"].get(s) else {
                    return Err(CopyRefusal::Params(format!("{name} has {seats} seats: no seat {s}")));
                };
                &row["camera_tracks"]
            }
            None if f["camera_tracks"].is_array() => &f["camera_tracks"],
            None => &f["unit"]["camera_tracks"],
        };
        Ok(tracks.as_array().map(Vec::len))
    }
}

/// The track at `key` in the tag repository at `root`; `None` when the
/// repository does not hold it (or there is none).
#[cfg(feature = "native")]
fn repo_track(root: &std::path::Path, key: &TagKey) -> Result<Option<Track>, String> {
    let Ok(mut repo) = TagRepo::open(root) else {
        return Ok(None);
    };
    let Some(tag) = repo.read(key).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let def = tags::defs::Defs::builtin().group(TRAK).ok_or("no trak definition")?;
    let record = tags::defs::decode(def, &tag).map_err(|e| e.to_string())?;
    from_record(&record).map(Some)
}

/// A refusal's text.
pub fn refusal_text(e: &CopyRefusal) -> String {
    match e {
        CopyRefusal::Params(m) | CopyRefusal::Refused(m) | CopyRefusal::Failed(m) => m.clone(),
    }
}

/// The text New tag writes for a new camera track: the default unit
/// track's points (flipped), or the empty source with why when there is
/// no default to read.
#[cfg(feature = "native")]
pub(crate) fn new_tag_text(app: &mut App) -> (Vec<u8>, Option<String>) {
    match app.camera_track_seed(None) {
        Ok((track, _)) => (source_text(&track).into_bytes(), None),
        Err(e) => (b"fields: {}\n".to_vec(), Some(refusal_text(&e))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retail_like() -> Track {
        let points = (0..9)
            .map(|i| {
                let pitch = -90.0 + 22.5 * i as f32;
                let r = pitch.to_radians();
                Point::at_pitch([-3.0 * r.cos(), 0.0, 1.0 - 3.0 * r.sin()], r)
            })
            .collect();
        Track { flags: 0, points }
    }

    #[test]
    fn the_source_reads_back_to_the_same_track() {
        let t = retail_like();
        let text = source_text(&t);
        let back = build(&parse_source(&text).unwrap(), Track::default()).unwrap();
        assert_eq!(back, t);
        assert_eq!(source_text(&Track::default()).lines().last(), Some("fields: {}"));
        assert_eq!(build(&parse_source("fields: {}\n").unwrap(), Track::default()).unwrap(), Track::default());
        assert_eq!(num(-0.0), "-0.0");
        assert_eq!(num(2.0), "2.0");
    }

    #[test]
    fn a_source_over_a_like_changes_its_points_by_path() {
        let parts = parse_source(
            "like: 'trak:camera\\base'\nblock:\n- {path: control_points, op: remove, index: 0}\nfields:\n  \"control_points[0].position\": [1.0, 2.0, 3.0]\n",
        )
        .unwrap();
        assert_eq!(parts.like.as_deref(), Some("trak:camera\\base"));
        let t = build(&parts, retail_like()).unwrap();
        assert_eq!(t.points.len(), 8);
        assert_eq!(t.points[0].position, [1.0, 2.0, 3.0]);
        assert!(parse_source("borrow: []\n").unwrap_err().contains("borrow"));
        assert!(parse_source("fields:\n  speed: 1\n").unwrap_err().contains("speed"));
    }

    #[test]
    fn the_anchor_turns_offsets_into_the_units_facing_and_back() {
        let a = Anchor { position: [10.0, 0.0, 1.0], yaw: std::f32::consts::FRAC_PI_2 };
        let w = a.world([-3.0, 0.0, 1.0]);
        // Facing +y, three back is three down y.
        assert!((w[0] - 10.0).abs() < 1e-5 && (w[1] + 3.0).abs() < 1e-5 && (w[2] - 2.0).abs() < 1e-5, "{w:?}");
        let o = a.offset(w);
        assert!((o[0] + 3.0).abs() < 1e-5 && o[1].abs() < 1e-5 && (o[2] - 1.0).abs() < 1e-5, "{o:?}");
    }

    #[test]
    fn edits_keep_the_count_and_the_pitch_order() {
        let mut p = retail_like().points;
        assert!(apply(&mut p, &PointEdit::Remove(0)).unwrap_err().contains("9 or more"));
        apply(&mut p, &PointEdit::Insert { after: Some(3) }).unwrap();
        assert_eq!(p.len(), 10);
        assert!(!ct::has_error(&ct::check(&p)));
        apply(&mut p, &PointEdit::Swap(1)).unwrap();
        assert!(!ct::has_error(&ct::check(&p)));
        // The first looks straight down: nothing goes before it.
        assert!(apply(&mut p, &PointEdit::Insert { after: None }).unwrap_err().contains("straight down"));
        for i in 0..3 {
            apply(&mut p, &PointEdit::Insert { after: Some(i) }).unwrap();
        }
        assert_eq!(p.len(), 13);
        assert!(apply(&mut p, &PointEdit::Insert { after: Some(0) }).unwrap_err().contains("13 or fewer"));
        assert!(!ct::has_error(&ct::check(&p)), "{:?}", ct::check(&p));
        apply(&mut p, &PointEdit::Flip).unwrap();
        assert!(ct::falls(&p));
    }

    /// The editor with track `id` open at `points`.
    fn opened(id: &str, points: Vec<Point>) -> Edit {
        let mut e = Edit::default();
        e.switch(id, &points);
        e.open = Some((id.to_owned(), TagKey::new(TRAK, &format!("camera\\{id}"))));
        e.track = Track { flags: 0, points };
        e
    }

    /// Open `id` at `points` over the track open in `e`, as `camera_track_open` does.
    fn reopen(e: &mut Edit, id: &str, points: Vec<Point>) {
        e.switch(id, &points);
        e.open = Some((id.to_owned(), TagKey::new(TRAK, &format!("camera\\{id}"))));
        e.track = Track { flags: 0, points };
    }

    #[test]
    fn each_track_keeps_its_own_history_across_a_switch() {
        let a0 = retail_like().points;
        let mut a1 = a0.clone();
        apply(&mut a1, &PointEdit::Flip).unwrap();
        let b0 = retail_like().points;
        let mut e = opened("item:p:0", a0.clone());
        e.keys.record(a0.clone());
        e.track.points = a1.clone();
        // B opens: its history is its own (none), A's is kept.
        reopen(&mut e, "item:p:1", b0.clone());
        assert_eq!(e.keys.depth(), (0, 0));
        // A again, its file as A's edit left it: Undo is back.
        reopen(&mut e, "item:p:0", a1.clone());
        assert_eq!(e.keys.peek(false), Some(&a0));
        assert!(e.said.is_none());
        // B again, then A after its file changed elsewhere: the history is
        // dropped, and said.
        reopen(&mut e, "item:p:1", b0);
        reopen(&mut e, "item:p:0", a0);
        assert_eq!(e.keys.depth(), (0, 0));
        assert_eq!(e.said.as_deref(), Some(HISTORY_CLEARED));
    }

    #[test]
    fn a_step_moves_only_once_written_and_the_history_is_bounded() {
        let p = retail_like().points;
        let mut flipped = p.clone();
        apply(&mut flipped, &PointEdit::Flip).unwrap();
        let mut e = opened("item:p:0", flipped.clone());
        e.keys.record(p.clone());
        // A peek takes nothing: a refused write leaves the step to retry.
        assert_eq!(e.keys.peek(false), Some(&p));
        assert_eq!(e.keys.peek(false), Some(&p));
        assert_eq!(e.keys.depth(), (1, 0));
        // The write landed: the step moves to Redo with what it replaced.
        e.keys.stepped(false, flipped.clone());
        assert_eq!((e.keys.depth().0, e.keys.peek(true)), (0, Some(&flipped)));
        // A new edit clears Redo; the stack keeps the newest HISTORY.
        for _ in 0..HISTORY + 5 {
            e.keys.record(p.clone());
        }
        assert_eq!(e.keys.depth(), (HISTORY, 0));
    }

    #[test]
    fn the_sample_blends_between_the_points_bracketing_the_pitch() {
        let p = retail_like().points;
        assert_eq!(sample(&p, -120.0), Some(p[0].position));
        assert_eq!(sample(&p, 120.0), Some(p[8].position));
        let mid = sample(&p, -78.75).unwrap();
        for k in 0..3 {
            assert!((mid[k] - (p[0].position[k] + p[1].position[k]) * 0.5).abs() < 1e-4);
        }
    }
}
