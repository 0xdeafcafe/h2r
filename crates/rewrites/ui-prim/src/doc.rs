//! A primitive as its package YAML says it (docs/rewrites/ui-prim/ui-primitives.md,
//! "Base ops", "Data points"). Parsing checks every field by its YAML path
//! (`parts.0.fill.rect`): an unknown op or field is refused, never skipped.

use std::collections::BTreeMap;

use serde_yaml_ng::{Mapping, Value};

use crate::expr::Expr;

/// One finding of the doc checks, at its YAML path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

fn finding(path: &str, message: impl Into<String>) -> Finding {
    Finding { path: path.to_owned(), message: message.into() }
}

/// What a data point carries (docs/rewrites/ui-prim/ui-primitives.md, "Data points").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointKind {
    Value,
    List,
    Point,
    Focus,
    Setter,
    Action,
}

/// A rectangle: left, top, width, height, about the parent's top left.
pub type Rect = [Expr; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Justify {
    #[default]
    Left,
    Centre,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Plain,
    Int,
    Percent,
    MinSec,
}

/// What a `text` op shows.
#[derive(Clone, Debug, PartialEq)]
pub enum TextSource {
    Literal(String),
    /// A bound value point (`$time`).
    Point(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A flat rect: `rect`, `colour` (RGB or RGBA, 0 to 255), `alpha`.
    Fill { rect: Rect, colour: [f32; 4], alpha: Option<Expr> },
    /// A bitmap tag's image in a rect: `bitmap: {tag, image}`, `rect`,
    /// `crop: [x0, x1]` (fractions), `turn` (degrees about its centre),
    /// `colour` (the vertex colour, white by default), `wrap`.
    Bitmap { tag: String, image: u16, rect: Rect, crop: Option<[Expr; 2]>, turn: Option<Expr>, colour: [f32; 4], wrap: bool },
    /// One line in an engine font: `text`, `font`, `colour`, `justify`,
    /// `format`, `rect`.
    Text { text: TextSource, font: u16, colour: [f32; 4], justify: Justify, format: Format, rect: Rect },
    /// A model view placed in a rect: `view` names the point a feature
    /// registers for its objects and camera.
    Model { view: String, rect: Rect },
    /// Its parts inside `rect` only.
    Clip { rect: Rect, parts: Vec<Part> },
    /// Its parts `count` times (or once per row of the list point `over`),
    /// each moved by `step` or set round a circle by `around: [radius,
    /// from]`; `$index` and `$count` in scope, and `$item.<field>` over a
    /// list. `focused` holds the parts of a focused row, the doc's
    /// `item.focus` state applied; empty when the doc has none, and a
    /// focused row then draws `parts` like the others.
    Repeat { count: Expr, over: Option<String>, step: [Expr; 2], around: Option<[Expr; 2]>, parts: Vec<Part>, focused: Vec<Part> },
    /// Four free corners, flat or textured: a rotated rect, a ring segment.
    Quad { shape: QuadShape, bitmap: Option<(String, u16)>, colour: [f32; 4], wrap: bool },
    /// A bitmap stretched round fixed corners; `edges: [l, t, r, b]` in
    /// texels, drawn at one canvas pixel to a texel.
    NineSlice { tag: String, image: u16, rect: Rect, edges: [Expr; 4], colour: [f32; 4] },
    /// A segment `width` wide, flat.
    Line { from: [Expr; 2], to: [Expr; 2], width: Expr, colour: [f32; 4] },
    /// Its parts in a box placed at an anchor: `size` (the parent's by
    /// default), moved by `offset`.
    Anchor { to: Anchor, size: Option<[Expr; 2]>, offset: [Expr; 2], parts: Vec<Part> },
    /// An engine effect drawn through render targets, placed and ordered by
    /// the package (Decisions on the base set, row 5): `name`, `rect`, and
    /// the `params` the engine reads, retail values in the package.
    Effect { name: String, rect: Rect, params: Value },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: Option<String>,
    /// Hidden while this is 0 or names an unbound point.
    pub when: Option<Expr>,
    pub op: Op,
    /// The part's YAML path, for findings and gaps.
    pub path: String,
    /// The op's name and fields as written, for a state's overrides.
    pub source: (String, Mapping),
}

/// A sample value for `ui.render`'s states: a scalar, or the rows of a
/// `list` point. A nested mapping (`range: { in: 0.3 }`) is flattened to
/// dotted names (`range.in`); a true or false is 1 or 0.
#[derive(Clone, Debug, PartialEq)]
pub enum SampleValue {
    Number(f32),
    Text(String),
    /// Rows of scalars, by field name.
    Rows(Vec<BTreeMap<String, SampleValue>>),
}

/// Where an `anchor` part's box sits.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// A screen anchor as fractions of the parent's width and height:
    /// `top-left` is `[0, 0]`, `centre` `[0.5, 0.5]`, `bottom-right` `[1, 1]`.
    Screen([f32; 2]),
    /// A `point` data point's screen position (a world point the feature
    /// projects); hidden while the point is behind the camera.
    World(String),
    /// The rect of an earlier part with this id.
    Part(String),
}

/// The nine screen anchors by name.
pub fn screen_anchor(name: &str) -> Option<[f32; 2]> {
    Some(match name {
        "top-left" => [0.0, 0.0],
        "top" => [0.5, 0.0],
        "top-right" => [1.0, 0.0],
        "left" => [0.0, 0.5],
        "centre" => [0.5, 0.5],
        "right" => [1.0, 0.5],
        "bottom-left" => [0.0, 1.0],
        "bottom" => [0.5, 1.0],
        "bottom-right" => [1.0, 1.0],
        _ => return None,
    })
}

/// A `quad` op's four corners.
#[derive(Clone, Debug, PartialEq)]
pub enum QuadShape {
    /// Top left, top right, bottom right, bottom left, each `[x, y]` in
    /// the parent.
    Corners([[Expr; 2]; 4]),
    /// A ring segment about the parent's centre: `[r0, r1, a0, a1]`, the
    /// radii in percent of half the parent's shorter side, the angles in
    /// degrees clockwise from up.
    Polar([Expr; 4]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub id: String,
    /// The retail screen id this primitive stands in for, when it is a
    /// whole screen (`retail-screen: 209`, the loading screen).
    pub retail_screen: Option<u32>,
    /// Its own size, `[width, height]`; the parent's when absent.
    pub size: Option<[Expr; 2]>,
    pub points: BTreeMap<String, PointKind>,
    pub parts: Vec<Part>,
    pub samples: BTreeMap<String, BTreeMap<String, SampleValue>>,
    /// Field overrides by part id, per state (`rest`, `focus`, `disabled`,
    /// `item.rest`, `item.focus`).
    pub states: BTreeMap<String, BTreeMap<String, Mapping>>,
}

/// The states a primitive has (docs/rewrites/ui-prim/ui-primitives.md, "States").
pub const STATES: [&str; 5] = ["rest", "focus", "disabled", "item.rest", "item.focus"];

impl Primitive {
    /// The doc in `src`, or the first finding that refuses it.
    pub fn parse(src: &str) -> Result<Primitive, Finding> {
        let root: Value = serde_yaml_ng::from_str(src).map_err(|e| finding("", format!("not YAML: {e}")))?;
        let map = root.as_mapping().ok_or_else(|| finding("", "a primitive is a mapping"))?;
        known(map, "", &["primitive", "retail-screen", "size", "points", "parts", "samples", "states"])?;
        let id = string(map, "", "primitive")?.ok_or_else(|| finding("primitive", "missing"))?;
        let retail_screen = match map.get("retail-screen") {
            None => None,
            Some(v) => Some(v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| finding("retail-screen", "a screen id"))?),
        };
        let size = match map.get("size") {
            None => None,
            Some(v) => Some(pair(v, "size")?),
        };
        let mut points = BTreeMap::new();
        if let Some(v) = map.get("points") {
            let m = v.as_mapping().ok_or_else(|| finding("points", "a mapping of names"))?;
            for (k, v) in m {
                let name = k.as_str().ok_or_else(|| finding("points", "a name"))?;
                let path = format!("points.{name}");
                let decl = v.as_mapping().ok_or_else(|| finding(&path, "`{ kind: ... }`"))?;
                known(decl, &path, &["kind", "fields", "optional"])?;
                let kind = match string(decl, &path, "kind")?.as_deref() {
                    Some("value") => PointKind::Value,
                    Some("list") => PointKind::List,
                    Some("point") => PointKind::Point,
                    Some("focus") => PointKind::Focus,
                    Some("setter") => PointKind::Setter,
                    Some("action") => PointKind::Action,
                    other => return Err(finding(&format!("{path}.kind"), format!("{other:?} is not a point kind"))),
                };
                points.insert(name.to_owned(), kind);
            }
        }
        let mut parts = match map.get("parts") {
            None => vec![],
            Some(v) => parts(v, "parts")?,
        };
        let states = states(map.get("states"))?;
        let mut samples = BTreeMap::new();
        if let Some(v) = map.get("samples") {
            let m = v.as_mapping().ok_or_else(|| finding("samples", "a mapping of states"))?;
            for (state, values) in m {
                let state = state.as_str().ok_or_else(|| finding("samples", "a state name"))?;
                let path = format!("samples.{state}");
                let mut out = BTreeMap::new();
                if let Some(values) = values.as_mapping() {
                    for (k, v) in values {
                        let name = k.as_str().ok_or_else(|| finding(&path, "a point name"))?;
                        sample(name, v, &format!("{path}.{name}"), &mut out)?;
                    }
                } else if !values.is_null() {
                    return Err(finding(&path, "a mapping of point values"));
                }
                samples.insert(state.to_owned(), out);
            }
        }
        // A state's fields are checked now, by YAML path: each state is
        // applied to the parts once, and a row's `item.*` states are baked
        // into the repeats' `focused` and `parts`.
        for (state, over) in &states {
            if !state.starts_with("item.") {
                restate(&parts, over, &format!("states.{state}"))?;
            }
        }
        item_states(&mut parts, &states)?;
        Ok(Primitive { id, retail_screen, size, points, parts, samples, states })
    }

    /// The doc with `state`'s overrides applied (`rest` is the doc as it
    /// is). The `item.*` states belong to the rows and are already in the
    /// repeats.
    pub fn in_state(&self, state: &str) -> Result<Primitive, Finding> {
        let mut out = self.clone();
        if let Some(over) = self.states.get(state).filter(|_| !state.starts_with("item.")) {
            out.parts = restate(&self.parts, over, &format!("states.{state}"))?;
            item_states(&mut out.parts, &self.states)?;
        }
        Ok(out)
    }

    /// The doc checks past parsing: every `$name` a part reads is a declared
    /// point, or `index` and `count` inside a `repeat`
    /// (`ui.primitive.unbound` names the binding side).
    pub fn check(&self) -> Vec<Finding> {
        let mut out = vec![];
        check_parts(&self.parts, &self.points, false, &mut out);
        for (state, by_part) in &self.states {
            for id in by_part.keys() {
                if self.part(id).is_none() {
                    out.push(finding(&format!("states.{state}.{id}"), "no part has this id"));
                }
            }
        }
        out
    }

    /// Every part, depth first, with its parents' first.
    pub fn walk(&self) -> Vec<&Part> {
        fn go<'a>(parts: &'a [Part], out: &mut Vec<&'a Part>) {
            for p in parts {
                out.push(p);
                match &p.op {
                    Op::Clip { parts, .. } | Op::Repeat { parts, .. } | Op::Anchor { parts, .. } => go(parts, out),
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        go(&self.parts, &mut out);
        out
    }

    /// The part with `id`, at any depth.
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.walk().into_iter().find(|p| p.id.as_deref() == Some(id))
    }
}

fn reads(field: &'static str, e: &Expr, out: &mut Vec<(&'static str, String)>) {
    let mut v = vec![];
    e.points(&mut v);
    out.extend(v.into_iter().map(|n| (field, n.to_owned())));
}

fn check_parts(parts: &[Part], points: &BTreeMap<String, PointKind>, in_repeat: bool, out: &mut Vec<Finding>) {
    for p in parts {
        let mut names: Vec<(&'static str, String)> = vec![];
        if let Some(w) = &p.when {
            reads("when", w, &mut names);
        }
        let rect = match &p.op {
            Op::Fill { rect, .. }
            | Op::Bitmap { rect, .. }
            | Op::Text { rect, .. }
            | Op::Model { rect, .. }
            | Op::Clip { rect, .. }
            | Op::NineSlice { rect, .. }
            | Op::Effect { rect, .. } => Some(rect),
            Op::Repeat { .. } | Op::Quad { .. } | Op::Line { .. } | Op::Anchor { .. } => None,
        };
        for e in rect.into_iter().flatten() {
            reads("rect", e, &mut names);
        }
        match &p.op {
            Op::Fill { alpha, .. } => {
                if let Some(a) = alpha {
                    reads("alpha", a, &mut names);
                }
            }
            Op::Bitmap { crop, turn, .. } => {
                for c in crop.iter().flatten() {
                    reads("crop", c, &mut names);
                }
                if let Some(t) = turn {
                    reads("turn", t, &mut names);
                }
            }
            Op::Text { text: TextSource::Point(name), .. } => names.push(("text", name.clone())),
            Op::Text { .. } | Op::Effect { .. } => {}
            Op::Model { view, .. } => names.push(("view", view.clone())),
            Op::Clip { parts, .. } => check_parts(parts, points, in_repeat, out),
            Op::Quad { shape, .. } => match shape {
                QuadShape::Corners(c) => c.iter().flatten().for_each(|e| reads("corners", e, &mut names)),
                QuadShape::Polar(p) => p.iter().for_each(|e| reads("polar", e, &mut names)),
            },
            Op::NineSlice { edges, .. } => edges.iter().for_each(|e| reads("edges", e, &mut names)),
            Op::Line { from, to, width, .. } => {
                from.iter().for_each(|e| reads("from", e, &mut names));
                to.iter().for_each(|e| reads("to", e, &mut names));
                reads("width", width, &mut names);
            }
            Op::Anchor { to, size, offset, parts } => {
                // A `part:` anchor names an earlier part by id; whether it
                // exists is known when the doc is laid out.
                if let Anchor::World(name) = to {
                    if !matches!(points.get(name.as_str()), Some(PointKind::Point)) {
                        out.push(finding(&format!("{}.world", p.path), format!("`{name}` is not a declared `point`")));
                    }
                }
                size.iter().flatten().for_each(|e| reads("size", e, &mut names));
                offset.iter().for_each(|e| reads("offset", e, &mut names));
                check_parts(parts, points, in_repeat, out);
            }
            Op::Repeat { count, over, step, around, parts, focused } => {
                if let Some(list) = over {
                    if !matches!(points.get(list.as_str()), Some(PointKind::List)) {
                        out.push(finding(&format!("{}.over", p.path), format!("`{list}` is not a declared `list` point")));
                    }
                }
                reads("count", count, &mut names);
                for s in step {
                    reads("step", s, &mut names);
                }
                for a in around.iter().flatten() {
                    reads("around", a, &mut names);
                }
                check_parts(parts, points, true, out);
                check_parts(focused, points, true, out);
            }
        }
        for (field, name) in names {
            let root = name.split('.').next().unwrap_or(&name);
            let local = in_repeat && matches!(root, "index" | "count" | "item");
            if !local && !points.contains_key(root) {
                out.push(finding(&format!("{}.{field}", p.path), format!("`${name}` is not a declared point")));
            }
        }
    }
}

const OPS: [&str; 11] = ["fill", "quad", "bitmap", "nine-slice", "text", "line", "model", "clip", "repeat", "anchor", "effect"];

/// `states:` as written: state, then part id, then the fields to set.
fn states(v: Option<&Value>) -> Result<BTreeMap<String, BTreeMap<String, Mapping>>, Finding> {
    let mut out = BTreeMap::new();
    let Some(v) = v else {
        return Ok(out);
    };
    let m = v.as_mapping().ok_or_else(|| finding("states", "a mapping of states"))?;
    for (k, v) in m {
        let state = k.as_str().ok_or_else(|| finding("states", "a state name"))?;
        let path = format!("states.{state}");
        if !STATES.contains(&state) {
            return Err(finding(&path, format!("not a state ({})", STATES.join(", "))));
        }
        let by_part = v.as_mapping().ok_or_else(|| finding(&path, "a mapping of part ids to fields"))?;
        let mut parts = BTreeMap::new();
        for (id, fields) in by_part {
            let id = id.as_str().ok_or_else(|| finding(&path, "a part id"))?;
            let fields = fields.as_mapping().ok_or_else(|| finding(&format!("{path}.{id}"), "the fields to set"))?;
            parts.insert(id.to_owned(), fields.clone());
        }
        out.insert(state.to_owned(), parts);
    }
    Ok(out)
}

/// `parts` with `over`'s fields set on the parts of those ids, at any
/// depth: each is parsed again with its fields replaced, so an override is
/// checked as a field is. An id no part has is a finding.
fn restate(list: &[Part], over: &BTreeMap<String, Mapping>, path: &str) -> Result<Vec<Part>, Finding> {
    let mut out = Vec::with_capacity(list.len());
    for p in list {
        let mut p = match p.id.as_ref().and_then(|id| over.get(id).map(|fields| (id, fields))) {
            None => p.clone(),
            Some((id, fields)) => {
                let (op, mut m) = p.source.clone();
                for (k, v) in fields {
                    if k.as_str().is_some_and(|k| matches!(k, "id" | "parts")) {
                        return Err(finding(&format!("{path}.{id}"), "`id` and `parts` are not set by a state"));
                    }
                    m.insert(k.clone(), v.clone());
                }
                let mut again = part(&op, &m, &p.path).map_err(|f| finding(&format!("{path}.{id}.{}", f.path), f.message))?;
                // The children are the old ones, restated below.
                match (&mut again.op, &p.op) {
                    (Op::Clip { parts, .. }, Op::Clip { parts: old, .. }) | (Op::Anchor { parts, .. }, Op::Anchor { parts: old, .. }) => {
                        *parts = old.clone();
                    }
                    (Op::Repeat { parts, focused, .. }, Op::Repeat { parts: old, focused: old_focused, .. }) => {
                        *parts = old.clone();
                        *focused = old_focused.clone();
                    }
                    _ => {}
                }
                again
            }
        };
        match &mut p.op {
            Op::Clip { parts, .. } | Op::Anchor { parts, .. } => *parts = restate(parts, over, path)?,
            Op::Repeat { parts, focused, .. } => {
                *parts = restate(parts, over, path)?;
                *focused = restate(focused, over, path)?;
            }
            _ => {}
        }
        out.push(p);
    }
    Ok(out)
}

/// Bakes the `item.rest` and `item.focus` states into every repeat: the
/// rest fields into its `parts`, the focus fields on top of them into its
/// `focused` (empty when the doc has no `item.focus`).
fn item_states(list: &mut [Part], states: &BTreeMap<String, BTreeMap<String, Mapping>>) -> Result<(), Finding> {
    for p in list {
        match &mut p.op {
            Op::Clip { parts, .. } | Op::Anchor { parts, .. } => item_states(parts, states)?,
            Op::Repeat { parts, focused, over, .. } => {
                item_states(parts, states)?;
                if over.is_some() {
                    if let Some(rest) = states.get("item.rest") {
                        *parts = restate(parts, rest, "states.item.rest")?;
                    }
                    *focused = match states.get("item.focus") {
                        Some(focus) => restate(parts, focus, "states.item.focus")?,
                        None => vec![],
                    };
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A sample point `name`: a scalar goes in as it is, a mapping as dotted
/// names, a list as rows.
fn sample(name: &str, v: &Value, path: &str, out: &mut BTreeMap<String, SampleValue>) -> Result<(), Finding> {
    if let Some(n) = v.as_f64() {
        out.insert(name.to_owned(), SampleValue::Number(n as f32));
    } else if let Some(b) = v.as_bool() {
        out.insert(name.to_owned(), SampleValue::Number(if b { 1.0 } else { 0.0 }));
    } else if let Some(s) = v.as_str() {
        out.insert(name.to_owned(), SampleValue::Text(s.to_owned()));
    } else if let Some(m) = v.as_mapping() {
        for (k, v) in m {
            let k = k.as_str().ok_or_else(|| finding(path, "a field name"))?;
            sample(&format!("{name}.{k}"), v, &format!("{path}.{k}"), out)?;
        }
    } else if let Some(rows) = v.as_sequence() {
        let mut list = Vec::with_capacity(rows.len());
        for (n, row) in rows.iter().enumerate() {
            let at = format!("{path}.{n}");
            let row = row.as_mapping().ok_or_else(|| finding(&at, "a row of named fields"))?;
            let mut fields = BTreeMap::new();
            for (k, v) in row {
                let k = k.as_str().ok_or_else(|| finding(&at, "a field name"))?;
                sample(k, v, &format!("{at}.{k}"), &mut fields)?;
            }
            list.push(fields);
        }
        out.insert(name.to_owned(), SampleValue::Rows(list));
    } else {
        return Err(finding(path, "a number, a string, a mapping or a list of rows"));
    }
    Ok(())
}

fn parts(v: &Value, path: &str) -> Result<Vec<Part>, Finding> {
    let seq = v.as_sequence().ok_or_else(|| finding(path, "a list of parts"))?;
    let mut out = Vec::with_capacity(seq.len());
    for (n, v) in seq.iter().enumerate() {
        let at = format!("{path}.{n}");
        let m = v.as_mapping().filter(|m| m.len() == 1).ok_or_else(|| finding(&at, format!("one op of {}", OPS.join(", "))))?;
        let (k, body) = m.iter().next().ok_or_else(|| finding(&at, "empty"))?;
        let op = k.as_str().unwrap_or("");
        let at = format!("{at}.{op}");
        let body = body.as_mapping().ok_or_else(|| finding(&at, "the op's fields"))?;
        out.push(part(op, body, &at)?);
    }
    Ok(out)
}

fn part(op_name: &str, m: &Mapping, path: &str) -> Result<Part, Finding> {
    let fields: &[&str] = match op_name {
        "fill" => &["id", "when", "rect", "colour", "alpha"],
        "bitmap" => &["id", "when", "bitmap", "rect", "crop", "turn", "colour", "wrap"],
        "text" => &["id", "when", "text", "font", "colour", "justify", "format", "rect"],
        "model" => &["id", "when", "view", "rect"],
        "clip" => &["id", "when", "rect", "parts"],
        "repeat" => &["id", "when", "count", "over", "step", "around", "parts"],
        "quad" => &["id", "when", "corners", "polar", "bitmap", "colour", "wrap"],
        "nine-slice" => &["id", "when", "bitmap", "rect", "edges", "colour"],
        "line" => &["id", "when", "from", "to", "width", "colour"],
        "anchor" => &["id", "when", "to", "world", "part", "size", "offset", "parts"],
        "effect" => &["id", "when", "name", "rect", "params"],
        _ => return Err(finding(path, format!("`{op_name}` is not a base op ({})", OPS.join(", ")))),
    };
    known(m, path, fields)?;
    let id = string(m, path, "id")?;
    let when = m.get("when").map(|v| expr(v, &format!("{path}.when"))).transpose()?;
    let rect = |m: &Mapping| -> Result<Rect, Finding> {
        let at = format!("{path}.rect");
        match m.get("rect") {
            None => Ok([Expr::Num(0.0), Expr::Num(0.0), Expr::Percent(1.0), Expr::Percent(1.0)]),
            Some(v) => {
                let s = v.as_sequence().filter(|s| s.len() == 4).ok_or_else(|| finding(&at, "[left, top, width, height]"))?;
                Ok([expr(&s[0], &at)?, expr(&s[1], &at)?, expr(&s[2], &at)?, expr(&s[3], &at)?])
            }
        }
    };
    let colour = |m: &Mapping| -> Result<[f32; 4], Finding> {
        let at = format!("{path}.colour");
        match m.get("colour") {
            None => Ok([1.0; 4]),
            Some(v) => {
                let s = v
                    .as_sequence()
                    .filter(|s| s.len() == 3 || s.len() == 4)
                    .ok_or_else(|| finding(&at, "[r, g, b] or [r, g, b, a], 0 to 255 (named colours are not resolved here)"))?;
                let mut c = [1.0; 4];
                for (n, v) in s.iter().enumerate() {
                    let x = v.as_f64().filter(|x| (0.0..=255.0).contains(x)).ok_or_else(|| finding(&at, "0 to 255"))?;
                    c[n] = (x / 255.0) as f32;
                }
                Ok(c)
            }
        }
    };
    let op = match op_name {
        "fill" => Op::Fill {
            rect: rect(m)?,
            colour: colour(m)?,
            alpha: m.get("alpha").map(|v| expr(v, &format!("{path}.alpha"))).transpose()?,
        },
        "bitmap" => {
            let at = format!("{path}.bitmap");
            let b = m.get("bitmap").and_then(Value::as_mapping).ok_or_else(|| finding(&at, "{ tag, image }"))?;
            known(b, &at, &["tag", "image"])?;
            let tag = string(b, &at, "tag")?.ok_or_else(|| finding(&format!("{at}.tag"), "missing"))?;
            let image = match b.get("image") {
                None => 0,
                Some(v) => v.as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| finding(&format!("{at}.image"), "an image index"))?,
            };
            let crop = match m.get("crop") {
                None => None,
                Some(v) => Some(pair(v, &format!("{path}.crop"))?),
            };
            Op::Bitmap {
                tag,
                image,
                rect: rect(m)?,
                crop,
                turn: m.get("turn").map(|v| expr(v, &format!("{path}.turn"))).transpose()?,
                colour: colour(m)?,
                wrap: m.get("wrap").map(|v| v.as_bool().ok_or_else(|| finding(&format!("{path}.wrap"), "true or false"))).transpose()?.unwrap_or(false),
            }
        }
        "text" => {
            let text = string(m, path, "text")?.ok_or_else(|| finding(&format!("{path}.text"), "missing"))?;
            let text = match text.strip_prefix('$') {
                Some(name) => TextSource::Point(name.to_owned()),
                None => TextSource::Literal(text),
            };
            let font = match m.get("font") {
                None => 0,
                Some(v) => v.as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| finding(&format!("{path}.font"), "an engine font index"))?,
            };
            let justify = match string(m, path, "justify")?.as_deref() {
                None | Some("left") => Justify::Left,
                Some("centre") => Justify::Centre,
                Some("right") => Justify::Right,
                Some(other) => return Err(finding(&format!("{path}.justify"), format!("`{other}` is not left, centre or right"))),
            };
            let format = match string(m, path, "format")?.as_deref() {
                None => Format::Plain,
                Some("int") => Format::Int,
                Some("percent") => Format::Percent,
                Some("mm:ss") => Format::MinSec,
                Some(other) => return Err(finding(&format!("{path}.format"), format!("`{other}` is not int, percent or mm:ss"))),
            };
            Op::Text { text, font, colour: colour(m)?, justify, format, rect: rect(m)? }
        }
        "model" => Op::Model {
            view: string(m, path, "view")?.ok_or_else(|| finding(&format!("{path}.view"), "missing"))?,
            rect: rect(m)?,
        },
        "clip" => Op::Clip {
            rect: rect(m)?,
            parts: parts(m.get("parts").ok_or_else(|| finding(&format!("{path}.parts"), "missing"))?, &format!("{path}.parts"))?,
        },
        "repeat" => {
            let over = string(m, path, "over")?;
            if over.is_some() && m.contains_key("count") {
                return Err(finding(&format!("{path}.count"), "a repeat takes `count` or `over`, not both"));
            }
            let count = match (&over, m.get("count")) {
                (Some(_), _) => Expr::Num(0.0),
                (None, Some(v)) => expr(v, &format!("{path}.count"))?,
                (None, None) => return Err(finding(&format!("{path}.count"), "missing (or `over`)")),
            };
            if m.contains_key("step") && m.contains_key("around") {
                return Err(finding(&format!("{path}.around"), "a repeat takes `step` or `around`, not both"));
            }
            Op::Repeat {
                count,
                over,
                step: match m.get("step") {
                    None => [Expr::Num(0.0), Expr::Num(0.0)],
                    Some(v) => pair(v, &format!("{path}.step"))?,
                },
                around: match m.get("around") {
                    None => None,
                    Some(v) => {
                        let at = format!("{path}.around");
                        let a = v.as_mapping().ok_or_else(|| finding(&at, "{ radius, from }"))?;
                        known(a, &at, &["radius", "from"])?;
                        let radius = expr(a.get("radius").ok_or_else(|| finding(&format!("{at}.radius"), "missing"))?, &format!("{at}.radius"))?;
                        let from = match a.get("from") {
                            None => Expr::Num(0.0),
                            Some(v) => expr(v, &format!("{at}.from"))?,
                        };
                        Some([radius, from])
                    }
                },
                parts: parts(m.get("parts").ok_or_else(|| finding(&format!("{path}.parts"), "missing"))?, &format!("{path}.parts"))?,
                focused: vec![],
            }
        }
        "quad" => {
            let shape = match (m.get("corners"), m.get("polar")) {
                (Some(_), Some(_)) => return Err(finding(&format!("{path}.polar"), "a quad takes `corners` or `polar`, not both")),
                (Some(v), None) => {
                    let at = format!("{path}.corners");
                    let s = v.as_sequence().filter(|s| s.len() == 4).ok_or_else(|| finding(&at, "four [x, y] corners"))?;
                    let mut c: [[Expr; 2]; 4] = std::array::from_fn(|_| [Expr::Num(0.0), Expr::Num(0.0)]);
                    for (n, v) in s.iter().enumerate() {
                        c[n] = pair(v, &format!("{at}.{n}"))?;
                    }
                    QuadShape::Corners(c)
                }
                (None, Some(v)) => {
                    let at = format!("{path}.polar");
                    let s = v.as_sequence().filter(|s| s.len() == 4).ok_or_else(|| finding(&at, "[r0, r1, a0, a1]"))?;
                    QuadShape::Polar([expr(&s[0], &at)?, expr(&s[1], &at)?, expr(&s[2], &at)?, expr(&s[3], &at)?])
                }
                (None, None) => return Err(finding(&format!("{path}.corners"), "missing (or `polar`)")),
            };
            let bitmap = match m.get("bitmap") {
                None => None,
                Some(v) => Some(bitmap_ref(v, &format!("{path}.bitmap"))?),
            };
            Op::Quad {
                shape,
                bitmap,
                colour: colour(m)?,
                wrap: m.get("wrap").map(|v| v.as_bool().ok_or_else(|| finding(&format!("{path}.wrap"), "true or false"))).transpose()?.unwrap_or(false),
            }
        }
        "nine-slice" => {
            let (tag, image) = bitmap_ref(m.get("bitmap").ok_or_else(|| finding(&format!("{path}.bitmap"), "missing"))?, &format!("{path}.bitmap"))?;
            let at = format!("{path}.edges");
            let s = m.get("edges").and_then(Value::as_sequence).filter(|s| s.len() == 4).ok_or_else(|| finding(&at, "[left, top, right, bottom] in texels"))?;
            Op::NineSlice {
                tag,
                image,
                rect: rect(m)?,
                edges: [expr(&s[0], &at)?, expr(&s[1], &at)?, expr(&s[2], &at)?, expr(&s[3], &at)?],
                colour: colour(m)?,
            }
        }
        "line" => Op::Line {
            from: pair(m.get("from").ok_or_else(|| finding(&format!("{path}.from"), "missing"))?, &format!("{path}.from"))?,
            to: pair(m.get("to").ok_or_else(|| finding(&format!("{path}.to"), "missing"))?, &format!("{path}.to"))?,
            width: expr(m.get("width").ok_or_else(|| finding(&format!("{path}.width"), "missing"))?, &format!("{path}.width"))?,
            colour: colour(m)?,
        },
        "anchor" => {
            let named = [("to", string(m, path, "to")?), ("world", string(m, path, "world")?), ("part", string(m, path, "part")?)];
            let mut named = named.into_iter().filter_map(|(k, v)| v.map(|v| (k, v)));
            let to = match (named.next(), named.next()) {
                (Some(("to", name)), None) => Anchor::Screen(screen_anchor(&name).ok_or_else(|| {
                    finding(&format!("{path}.to"), format!("`{name}` is not an anchor (top-left, top, top-right, left, centre, right, bottom-left, bottom, bottom-right)"))
                })?),
                (Some(("world", name)), None) => Anchor::World(name),
                (Some(("part", id)), None) => Anchor::Part(id),
                _ => return Err(finding(path, "an anchor takes exactly one of `to`, `world` or `part`")),
            };
            Op::Anchor {
                to,
                size: match m.get("size") {
                    None => None,
                    Some(v) => Some(pair(v, &format!("{path}.size"))?),
                },
                offset: match m.get("offset") {
                    None => [Expr::Num(0.0), Expr::Num(0.0)],
                    Some(v) => pair(v, &format!("{path}.offset"))?,
                },
                parts: parts(m.get("parts").ok_or_else(|| finding(&format!("{path}.parts"), "missing"))?, &format!("{path}.parts"))?,
            }
        }
        "effect" => Op::Effect {
            name: string(m, path, "name")?.ok_or_else(|| finding(&format!("{path}.name"), "missing"))?,
            rect: rect(m)?,
            params: m.get("params").cloned().unwrap_or(Value::Null),
        },
        _ => unreachable!("refused above"),
    };
    Ok(Part { id, when, op, path: path.to_owned(), source: (op_name.to_owned(), m.clone()) })
}

/// `{ tag, image }`, as a `bitmap` field takes it.
fn bitmap_ref(v: &Value, at: &str) -> Result<(String, u16), Finding> {
    let b = v.as_mapping().ok_or_else(|| finding(at, "{ tag, image }"))?;
    known(b, at, &["tag", "image"])?;
    let tag = string(b, at, "tag")?.ok_or_else(|| finding(&format!("{at}.tag"), "missing"))?;
    let image = match b.get("image") {
        None => 0,
        Some(v) => v.as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| finding(&format!("{at}.image"), "an image index"))?,
    };
    Ok((tag, image))
}

fn known(m: &Mapping, path: &str, fields: &[&str]) -> Result<(), Finding> {
    for k in m.keys() {
        let name = k.as_str().unwrap_or("");
        if !fields.contains(&name) {
            let at = if path.is_empty() { name.to_owned() } else { format!("{path}.{name}") };
            return Err(finding(&at, format!("not a field here ({})", fields.join(", "))));
        }
    }
    Ok(())
}

fn string(m: &Mapping, path: &str, key: &str) -> Result<Option<String>, Finding> {
    match m.get(key) {
        None => Ok(None),
        Some(v) => {
            let at = if path.is_empty() { key.to_owned() } else { format!("{path}.{key}") };
            v.as_str().map(|s| Some(s.to_owned())).ok_or_else(|| finding(&at, "a string"))
        }
    }
}

fn expr(v: &Value, path: &str) -> Result<Expr, Finding> {
    if let Some(n) = v.as_f64() {
        return Ok(Expr::Num(n as f32));
    }
    let s = v.as_str().ok_or_else(|| finding(path, "a number or an expression"))?;
    Expr::parse(s).map_err(|e| finding(path, e))
}

fn pair(v: &Value, path: &str) -> Result<[Expr; 2], Finding> {
    let s = v.as_sequence().filter(|s| s.len() == 2).ok_or_else(|| finding(path, "two values"))?;
    Ok([expr(&s[0], path)?, expr(&s[1], path)?])
}
