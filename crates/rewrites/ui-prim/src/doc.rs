//! A primitive as its package YAML says it (docs/game/ui-primitives.md,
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

/// What a data point carries (docs/game/ui-primitives.md, "Data points").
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
    /// Its parts `count` times, each moved by `step`; `$index` and
    /// `$count` in scope.
    Repeat { count: Expr, step: [Expr; 2], parts: Vec<Part> },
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
}

/// A sample value for `ui.render`'s states.
#[derive(Clone, Debug, PartialEq)]
pub enum SampleValue {
    Number(f32),
    Text(String),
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
}

impl Primitive {
    /// The doc in `src`, or the first finding that refuses it.
    pub fn parse(src: &str) -> Result<Primitive, Finding> {
        let root: Value = serde_yaml_ng::from_str(src).map_err(|e| finding("", format!("not YAML: {e}")))?;
        let map = root.as_mapping().ok_or_else(|| finding("", "a primitive is a mapping"))?;
        known(map, "", &["primitive", "retail-screen", "size", "points", "parts", "samples"])?;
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
        let parts = match map.get("parts") {
            None => vec![],
            Some(v) => parts(v, "parts")?,
        };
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
                        let value = if let Some(n) = v.as_f64() {
                            SampleValue::Number(n as f32)
                        } else if let Some(s) = v.as_str() {
                            SampleValue::Text(s.to_owned())
                        } else {
                            return Err(finding(&format!("{path}.{name}"), "a number or a string"));
                        };
                        out.insert(name.to_owned(), value);
                    }
                } else if !values.is_null() {
                    return Err(finding(&path, "a mapping of point values"));
                }
                samples.insert(state.to_owned(), out);
            }
        }
        Ok(Primitive { id, retail_screen, size, points, parts, samples })
    }

    /// The doc checks past parsing: every `$name` a part reads is a declared
    /// point, or `index` and `count` inside a `repeat`
    /// (`ui.primitive.unbound` names the binding side).
    pub fn check(&self) -> Vec<Finding> {
        let mut out = vec![];
        check_parts(&self.parts, &self.points, false, &mut out);
        out
    }

    /// Every part, depth first, with its parents' first.
    pub fn walk(&self) -> Vec<&Part> {
        fn go<'a>(parts: &'a [Part], out: &mut Vec<&'a Part>) {
            for p in parts {
                out.push(p);
                match &p.op {
                    Op::Clip { parts, .. } | Op::Repeat { parts, .. } => go(parts, out),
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
            | Op::Effect { rect, .. } => Some(rect),
            Op::Repeat { .. } => None,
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
            Op::Repeat { count, step, parts } => {
                reads("count", count, &mut names);
                for s in step {
                    reads("step", s, &mut names);
                }
                check_parts(parts, points, true, out);
            }
        }
        for (field, name) in names {
            let root = name.split('.').next().unwrap_or(&name);
            let local = in_repeat && matches!(root, "index" | "count");
            if !local && !points.contains_key(root) {
                out.push(finding(&format!("{}.{field}", p.path), format!("`${name}` is not a declared point")));
            }
        }
    }
}

const OPS: [&str; 7] = ["fill", "bitmap", "text", "model", "clip", "repeat", "effect"];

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

fn part(op: &str, m: &Mapping, path: &str) -> Result<Part, Finding> {
    let fields: &[&str] = match op {
        "fill" => &["id", "when", "rect", "colour", "alpha"],
        "bitmap" => &["id", "when", "bitmap", "rect", "crop", "turn", "colour", "wrap"],
        "text" => &["id", "when", "text", "font", "colour", "justify", "format", "rect"],
        "model" => &["id", "when", "view", "rect"],
        "clip" => &["id", "when", "rect", "parts"],
        "repeat" => &["id", "when", "count", "step", "parts"],
        "effect" => &["id", "when", "name", "rect", "params"],
        _ => return Err(finding(path, format!("`{op}` is not a base op ({})", OPS.join(", ")))),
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
    let op = match op {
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
        "repeat" => Op::Repeat {
            count: expr(m.get("count").ok_or_else(|| finding(&format!("{path}.count"), "missing"))?, &format!("{path}.count"))?,
            step: match m.get("step") {
                None => [Expr::Num(0.0), Expr::Num(0.0)],
                Some(v) => pair(v, &format!("{path}.step"))?,
            },
            parts: parts(m.get("parts").ok_or_else(|| finding(&format!("{path}.parts"), "missing"))?, &format!("{path}.parts"))?,
        },
        "effect" => Op::Effect {
            name: string(m, path, "name")?.ok_or_else(|| finding(&format!("{path}.name"), "missing"))?,
            rect: rect(m)?,
            params: m.get("params").cloned().unwrap_or(Value::Null),
        },
        _ => unreachable!("refused above"),
    };
    Ok(Part { id, when, op, path: path.to_owned() })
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
