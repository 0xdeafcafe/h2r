//! The one layout function: a doc and this tick's values to shapes
//! (docs/game/ui-primitives.md, the flowchart's "layout"). Pure: the same
//! shapes feed the overlay ([`crate::lower`]) and the CPU previews.

use serde_yaml_ng::Value;

use crate::doc::{Format, Justify, Op, Part, Primitive, TextSource};
use crate::expr::{Expr, Scope, Unbound};

/// The values a feature registers for this tick (`points::value`).
pub trait Values {
    fn number(&self, name: &str) -> Option<f32>;
    fn text(&self, _name: &str) -> Option<String> {
        None
    }
}

/// No values: a doc that reads none, or its blank canvas.
pub struct NoValues;

impl Values for NoValues {
    fn number(&self, _: &str) -> Option<f32> {
        None
    }
}

/// A rectangle by its edges, in canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Bounds {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Bounds {
        Bounds { x0, y0, x1, y1 }
    }

    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    /// The part of `self` inside `other`; zero-sized when they do not meet.
    pub fn intersect(&self, other: &Bounds) -> Bounds {
        let x0 = self.x0.max(other.x0);
        let y0 = self.y0.max(other.y0);
        Bounds { x0, y0, x1: self.x1.min(other.x1).max(x0), y1: self.y1.min(other.y1).max(y0) }
    }
}

/// What a part draws this tick.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Fill { id: Option<String>, rect: Bounds, colour: [f32; 4], clip: Bounds },
    /// Corners top left, top right, bottom right, bottom left, each with
    /// its texture coordinate.
    Bitmap { id: Option<String>, tag: String, image: u16, corners: [[f32; 2]; 4], uv: [[f32; 2]; 4], colour: [f32; 4], wrap: bool, clip: Bounds },
    Text { id: Option<String>, text: String, font: u16, colour: [f32; 4], justify: Justify, rect: Bounds, clip: Bounds },
    Model { id: Option<String>, view: String, rect: Bounds, clip: Bounds },
    Effect { id: Option<String>, name: String, rect: Bounds, params: Value, clip: Bounds },
}

/// Why a doc did not lay out: a `$name` in a part's geometry nothing binds.
/// The caller logs it once and draws nothing of the doc (a UI gap).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutError {
    pub path: String,
    pub name: String,
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: `${}` is unbound", self.path, self.name)
    }
}

struct Ctx<'a> {
    values: &'a dyn Values,
    /// `index` and `count` of the innermost repeat.
    locals: Vec<(&'static str, f32)>,
}

impl Scope for Ctx<'_> {
    fn number(&self, name: &str) -> Option<f32> {
        self.locals.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| *v).or_else(|| self.values.number(name))
    }
}

/// Lays `doc` out in `parent` (its own `size` from the parent's top left
/// when it has one), clipped to `parent`.
pub fn layout(doc: &Primitive, parent: Bounds, values: &dyn Values) -> Result<Vec<Shape>, LayoutError> {
    let mut cx = Ctx { values, locals: vec![] };
    let root = match &doc.size {
        None => parent,
        Some([w, h]) => {
            let w = eval(w, parent.width(), &cx, "size")?;
            let h = eval(h, parent.height(), &cx, "size")?;
            Bounds::new(parent.x0, parent.y0, parent.x0 + w, parent.y0 + h)
        }
    };
    let mut out = vec![];
    parts(&doc.parts, root, parent, &mut cx, &mut out)?;
    Ok(out)
}

fn eval(e: &Expr, extent: f32, cx: &Ctx<'_>, path: &str) -> Result<f32, LayoutError> {
    e.eval(extent, cx).map_err(|Unbound(name)| LayoutError { path: path.to_owned(), name })
}

fn rect(r: &[Expr; 4], parent: Bounds, cx: &Ctx<'_>, path: &str) -> Result<Bounds, LayoutError> {
    let at = format!("{path}.rect");
    let x = eval(&r[0], parent.width(), cx, &at)?;
    let y = eval(&r[1], parent.height(), cx, &at)?;
    let w = eval(&r[2], parent.width(), cx, &at)?;
    let h = eval(&r[3], parent.height(), cx, &at)?;
    let (x0, y0) = (parent.x0 + x, parent.y0 + y);
    Ok(Bounds::new(x0, y0, x0 + w, y0 + h))
}

fn shown(p: &Part, cx: &Ctx<'_>) -> bool {
    // An unbound `when` hides its part: an optional point left unset.
    p.when.as_ref().is_none_or(|w| w.eval(0.0, cx).is_ok_and(|v| v != 0.0))
}

fn parts(list: &[Part], parent: Bounds, clip: Bounds, cx: &mut Ctx<'_>, out: &mut Vec<Shape>) -> Result<(), LayoutError> {
    for p in list {
        if !shown(p, cx) {
            continue;
        }
        let id = p.id.clone();
        match &p.op {
            Op::Fill { rect: r, colour, alpha } => {
                let mut colour = *colour;
                if let Some(a) = alpha {
                    colour[3] = eval(a, 255.0, cx, &format!("{}.alpha", p.path))? / 255.0;
                }
                out.push(Shape::Fill { id, rect: rect(r, parent, cx, &p.path)?, colour, clip });
            }
            Op::Bitmap { tag, image, rect: r, crop, turn, colour, wrap } => {
                let mut b = rect(r, parent, cx, &p.path)?;
                let (mut u0, mut u1) = (0.0, 1.0);
                if let Some([c0, c1]) = crop {
                    let at = format!("{}.crop", p.path);
                    let (c0, c1) = (eval(c0, 1.0, cx, &at)?, eval(c1, 1.0, cx, &at)?);
                    let w = b.width();
                    b = Bounds::new(b.x0 + c0 * w, b.y0, b.x0 + c1 * w, b.y1);
                    (u0, u1) = (c0, c1);
                }
                let mut corners = [[b.x0, b.y0], [b.x1, b.y0], [b.x1, b.y1], [b.x0, b.y1]];
                if let Some(t) = turn {
                    let degrees = eval(t, 360.0, cx, &format!("{}.turn", p.path))?;
                    corners = turned(corners, degrees);
                }
                let uv = [[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]];
                out.push(Shape::Bitmap { id, tag: tag.clone(), image: *image, corners, uv, colour: *colour, wrap: *wrap, clip });
            }
            Op::Text { text, font, colour, justify, format, rect: r } => {
                let text = match text {
                    TextSource::Literal(s) => s.clone(),
                    TextSource::Point(name) => match (cx.values.text(name), cx.number(name)) {
                        (Some(s), _) => s,
                        (None, Some(n)) => formatted(n, *format),
                        (None, None) => {
                            return Err(LayoutError { path: format!("{}.text", p.path), name: name.clone() });
                        }
                    },
                };
                out.push(Shape::Text { id, text, font: *font, colour: *colour, justify: *justify, rect: rect(r, parent, cx, &p.path)?, clip });
            }
            Op::Model { view, rect: r } => {
                out.push(Shape::Model { id, view: view.clone(), rect: rect(r, parent, cx, &p.path)?, clip });
            }
            Op::Effect { name, rect: r, params } => {
                out.push(Shape::Effect { id, name: name.clone(), rect: rect(r, parent, cx, &p.path)?, params: params.clone(), clip });
            }
            Op::Clip { rect: r, parts: inner } => {
                let b = rect(r, parent, cx, &p.path)?;
                parts(inner, b, clip.intersect(&b), cx, out)?;
            }
            Op::Repeat { count, step, parts: inner } => {
                let n = eval(count, 0.0, cx, &format!("{}.count", p.path))?.max(0.0) as u32;
                for i in 0..n {
                    cx.locals.push(("index", i as f32));
                    cx.locals.push(("count", n as f32));
                    let at = format!("{}.step", p.path);
                    let dx = eval(&step[0], parent.width(), cx, &at);
                    let dy = eval(&step[1], parent.height(), cx, &at);
                    let done = match (dx, dy) {
                        (Ok(dx), Ok(dy)) => {
                            let (dx, dy) = (dx * i as f32, dy * i as f32);
                            let moved = Bounds::new(parent.x0 + dx, parent.y0 + dy, parent.x1 + dx, parent.y1 + dy);
                            parts(inner, moved, clip, cx, out)
                        }
                        (Err(e), _) | (_, Err(e)) => Err(e),
                    };
                    cx.locals.truncate(cx.locals.len() - 2);
                    done?;
                }
            }
        }
    }
    Ok(())
}

/// `corners` turned `degrees` clockwise on the screen about their centre.
fn turned(corners: [[f32; 2]; 4], degrees: f32) -> [[f32; 2]; 4] {
    let cx = (corners[0][0] + corners[2][0]) * 0.5;
    let cy = (corners[0][1] + corners[2][1]) * 0.5;
    let (s, c) = degrees.to_radians().sin_cos();
    corners.map(|[x, y]| {
        let (dx, dy) = (x - cx, y - cy);
        [cx + dx * c - dy * s, cy + dx * s + dy * c]
    })
}

fn formatted(n: f32, format: Format) -> String {
    match format {
        Format::Plain => format!("{n}"),
        Format::Int => format!("{}", n.round() as i64),
        Format::Percent => format!("{}%", (n * 100.0).round() as i64),
        Format::MinSec => {
            let s = n.max(0.0) as u64;
            format!("{}:{:02}", s / 60, s % 60)
        }
    }
}
