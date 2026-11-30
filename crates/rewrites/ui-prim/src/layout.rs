//! The one layout function: a doc and this tick's values to shapes
//! (docs/rewrites/ui-prim/ui-primitives.md, the flowchart's "layout"). Pure: the same
//! shapes feed the overlay ([`crate::lower`]) and the CPU previews.

use serde_yaml_ng::Value;

use crate::doc::{Anchor, Format, Justify, Op, Part, Primitive, QuadShape, TextSource};
use crate::expr::{Expr, Scope, Unbound};

/// What a `point` data point reads this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointRead {
    /// No feature registered the name.
    Unbound,
    /// Registered, and not on the screen (a world point behind the camera).
    Hidden,
    /// A screen position in canvas pixels.
    At([f32; 2]),
}

/// The values a feature registers for this tick (`points::value`, `list`
/// and `point`).
pub trait Values {
    fn number(&self, name: &str) -> Option<f32>;
    fn text(&self, _name: &str) -> Option<String> {
        None
    }
    /// The rows of the `list` point `list`, or `None` when unbound.
    fn rows(&self, _list: &str) -> Option<usize> {
        None
    }
    /// A number field of row `row` of `list`; `focused` is the hosting
    /// list's focus (1 for the focused row, else 0).
    fn item_number(&self, _list: &str, _row: usize, _field: &str) -> Option<f32> {
        None
    }
    fn item_text(&self, _list: &str, _row: usize, _field: &str) -> Option<String> {
        None
    }
    /// A `point` data point.
    fn point(&self, _name: &str) -> PointRead {
        PointRead::Unbound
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

    fn moved(&self, dx: f32, dy: f32) -> Bounds {
        Bounds::new(self.x0 + dx, self.y0 + dy, self.x1 + dx, self.y1 + dy)
    }
}

/// What a part draws this tick.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Fill { id: Option<String>, rect: Bounds, colour: [f32; 4], clip: Bounds },
    /// Four free corners, flat: a `quad` without a bitmap, a `line`.
    /// Corners top left, top right, bottom right, bottom left.
    Quad { id: Option<String>, corners: [[f32; 2]; 4], colour: [f32; 4], clip: Bounds },
    /// Corners top left, top right, bottom right, bottom left, each with
    /// its texture coordinate.
    Bitmap { id: Option<String>, tag: String, image: u16, corners: [[f32; 2]; 4], uv: [[f32; 2]; 4], colour: [f32; 4], wrap: bool, clip: Bounds },
    /// A bitmap in `rect` round `edges` `[l, t, r, b]` in texels; the host
    /// gives the bitmap's size when it is lowered.
    NineSlice { id: Option<String>, tag: String, image: u16, rect: Bounds, edges: [f32; 4], colour: [f32; 4], clip: Bounds },
    Text { id: Option<String>, text: String, font: u16, colour: [f32; 4], justify: Justify, rect: Bounds, clip: Bounds },
    Model { id: Option<String>, view: String, rect: Bounds, clip: Bounds },
    Effect { id: Option<String>, name: String, rect: Bounds, params: Value, clip: Bounds },
}

/// What a layout read that was not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// A `$name` nothing binds.
    Point,
    /// A `repeat over` list nothing binds.
    List,
    /// An `anchor` part no earlier part has the id of.
    Part,
}

/// Why a doc did not lay out: a `$name` in a part's geometry nothing binds.
/// The caller logs it once and draws nothing of the doc (a UI gap).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutError {
    pub path: String,
    pub name: String,
    pub missing: Missing,
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.missing {
            Missing::Point => write!(f, "{}: `${}` is unbound", self.path, self.name),
            Missing::List => write!(f, "{}: the list `{}` is unbound", self.path, self.name),
            Missing::Part => write!(f, "{}: no part `{}` is laid out before this anchor", self.path, self.name),
        }
    }
}

struct Ctx<'a> {
    values: &'a dyn Values,
    /// `index` and `count` of the innermost repeat.
    locals: Vec<(&'static str, f32)>,
    /// The list and row of each enclosing `repeat over`, innermost last.
    items: Vec<(String, usize)>,
    /// The rect of every part with an id laid out so far.
    placed: Vec<(String, Bounds)>,
}

impl Scope for Ctx<'_> {
    fn number(&self, name: &str) -> Option<f32> {
        if let (Some(field), Some((list, row))) = (name.strip_prefix("item."), self.items.last()) {
            return self.values.item_number(list, *row, field);
        }
        self.locals.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| *v).or_else(|| self.values.number(name))
    }
}

impl Ctx<'_> {
    /// The text a `text` op shows for point `name`.
    fn text(&self, name: &str) -> Option<String> {
        if let (Some(field), Some((list, row))) = (name.strip_prefix("item."), self.items.last()) {
            return self.values.item_text(list, *row, field);
        }
        self.values.text(name)
    }
}

/// Lays `doc` out in `parent` (its own `size` from the parent's top left
/// when it has one), clipped to `parent`.
pub fn layout(doc: &Primitive, parent: Bounds, values: &dyn Values) -> Result<Vec<Shape>, LayoutError> {
    let mut cx = Ctx { values, locals: vec![], items: vec![], placed: vec![] };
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

fn missing(path: &str, name: &str, missing: Missing) -> LayoutError {
    LayoutError { path: path.to_owned(), name: name.to_owned(), missing }
}

fn eval(e: &Expr, extent: f32, cx: &Ctx<'_>, path: &str) -> Result<f32, LayoutError> {
    e.eval(extent, cx).map_err(|Unbound(name)| missing(path, &name, Missing::Point))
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

/// `[x, y]` in `parent`, as a canvas point.
fn point(p: &[Expr; 2], parent: Bounds, cx: &Ctx<'_>, at: &str) -> Result<[f32; 2], LayoutError> {
    Ok([parent.x0 + eval(&p[0], parent.width(), cx, at)?, parent.y0 + eval(&p[1], parent.height(), cx, at)?])
}

fn shown(p: &Part, cx: &Ctx<'_>) -> bool {
    // An unbound `when` hides its part: an optional point left unset.
    p.when.as_ref().is_none_or(|w| w.eval(0.0, cx).is_ok_and(|v| v != 0.0))
}

/// The point at `radius` and `degrees` (clockwise from up) about `centre`.
fn polar(centre: [f32; 2], radius: f32, degrees: f32) -> [f32; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [centre[0] + radius * s, centre[1] - radius * c]
}

fn parts(list: &[Part], parent: Bounds, clip: Bounds, cx: &mut Ctx<'_>, out: &mut Vec<Shape>) -> Result<(), LayoutError> {
    for p in list {
        if !shown(p, cx) {
            continue;
        }
        let id = p.id.clone();
        // What a part with an id leaves for an `anchor: { part }` after it.
        let mut placed = None;
        match &p.op {
            Op::Fill { rect: r, colour, alpha } => {
                let mut colour = *colour;
                if let Some(a) = alpha {
                    colour[3] = eval(a, 255.0, cx, &format!("{}.alpha", p.path))? / 255.0;
                }
                let b = rect(r, parent, cx, &p.path)?;
                placed = Some(b);
                out.push(Shape::Fill { id, rect: b, colour, clip });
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
                placed = Some(b);
                let mut corners = [[b.x0, b.y0], [b.x1, b.y0], [b.x1, b.y1], [b.x0, b.y1]];
                if let Some(t) = turn {
                    let degrees = eval(t, 360.0, cx, &format!("{}.turn", p.path))?;
                    corners = turned(corners, degrees);
                }
                let uv = [[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]];
                out.push(Shape::Bitmap { id, tag: tag.clone(), image: *image, corners, uv, colour: *colour, wrap: *wrap, clip });
            }
            Op::Quad { shape, bitmap, colour, wrap } => {
                let corners = match shape {
                    QuadShape::Corners(c) => {
                        let at = format!("{}.corners", p.path);
                        [point(&c[0], parent, cx, &at)?, point(&c[1], parent, cx, &at)?, point(&c[2], parent, cx, &at)?, point(&c[3], parent, cx, &at)?]
                    }
                    QuadShape::Polar([r0, r1, a0, a1]) => {
                        let at = format!("{}.polar", p.path);
                        let half = parent.width().min(parent.height()) * 0.5;
                        let centre = [(parent.x0 + parent.x1) * 0.5, (parent.y0 + parent.y1) * 0.5];
                        let (r0, r1) = (eval(r0, half, cx, &at)?, eval(r1, half, cx, &at)?);
                        let (a0, a1) = (eval(a0, 360.0, cx, &at)?, eval(a1, 360.0, cx, &at)?);
                        // Outer edge first: top left and right are at `r1`.
                        [polar(centre, r1, a0), polar(centre, r1, a1), polar(centre, r0, a1), polar(centre, r0, a0)]
                    }
                };
                match bitmap {
                    Some((tag, image)) => {
                        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
                        out.push(Shape::Bitmap { id, tag: tag.clone(), image: *image, corners, uv, colour: *colour, wrap: *wrap, clip });
                    }
                    None => out.push(Shape::Quad { id, corners, colour: *colour, clip }),
                }
            }
            Op::NineSlice { tag, image, rect: r, edges, colour } => {
                let b = rect(r, parent, cx, &p.path)?;
                placed = Some(b);
                let at = format!("{}.edges", p.path);
                let edges = [
                    eval(&edges[0], b.width(), cx, &at)?,
                    eval(&edges[1], b.height(), cx, &at)?,
                    eval(&edges[2], b.width(), cx, &at)?,
                    eval(&edges[3], b.height(), cx, &at)?,
                ];
                out.push(Shape::NineSlice { id, tag: tag.clone(), image: *image, rect: b, edges, colour: *colour, clip });
            }
            Op::Line { from, to, width, colour } => {
                let at = format!("{}.from", p.path);
                let a = point(from, parent, cx, &at)?;
                let b = point(to, parent, cx, &format!("{}.to", p.path))?;
                let w = eval(width, parent.width(), cx, &format!("{}.width", p.path))?;
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let len = (dx * dx + dy * dy).sqrt();
                // A segment of no length or width has no pixels.
                if len > 0.0 && w > 0.0 {
                    let (nx, ny) = (-dy / len * w * 0.5, dx / len * w * 0.5);
                    let corners = [[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny], [b[0] - nx, b[1] - ny], [a[0] - nx, a[1] - ny]];
                    out.push(Shape::Quad { id, corners, colour: *colour, clip });
                }
            }
            Op::Text { text, font, colour, justify, format, rect: r } => {
                let text = match text {
                    TextSource::Literal(s) => s.clone(),
                    TextSource::Point(name) => match (cx.text(name), cx.number(name)) {
                        (Some(s), _) => s,
                        (None, Some(n)) => formatted(n, *format),
                        (None, None) => {
                            return Err(missing(&format!("{}.text", p.path), name, Missing::Point));
                        }
                    },
                };
                let b = rect(r, parent, cx, &p.path)?;
                placed = Some(b);
                out.push(Shape::Text { id, text, font: *font, colour: *colour, justify: *justify, rect: b, clip });
            }
            Op::Model { view, rect: r } => {
                let b = rect(r, parent, cx, &p.path)?;
                placed = Some(b);
                out.push(Shape::Model { id, view: view.clone(), rect: b, clip });
            }
            Op::Effect { name, rect: r, params } => {
                let b = rect(r, parent, cx, &p.path)?;
                placed = Some(b);
                out.push(Shape::Effect { id, name: name.clone(), rect: b, params: params.clone(), clip });
            }
            Op::Clip { rect: r, parts: inner } => {
                let b = rect(r, parent, cx, &p.path)?;
                placed = Some(b);
                parts(inner, b, clip.intersect(&b), cx, out)?;
            }
            Op::Anchor { to, size, offset, parts: inner } => {
                let at = format!("{}.size", p.path);
                let (w, h) = match size {
                    None => (parent.width(), parent.height()),
                    Some([w, h]) => (eval(w, parent.width(), cx, &at)?, eval(h, parent.height(), cx, &at)?),
                };
                let at = format!("{}.offset", p.path);
                let (ox, oy) = (eval(&offset[0], parent.width(), cx, &at)?, eval(&offset[1], parent.height(), cx, &at)?);
                let boxed = match to {
                    Anchor::Screen([fx, fy]) => {
                        let (x0, y0) = (parent.x0 + fx * (parent.width() - w) + ox, parent.y0 + fy * (parent.height() - h) + oy);
                        Some(Bounds::new(x0, y0, x0 + w, y0 + h))
                    }
                    Anchor::World(name) => match cx.values.point(name) {
                        PointRead::Unbound => return Err(missing(&format!("{}.world", p.path), name, Missing::Point)),
                        // Behind the camera: hidden, not a gap.
                        PointRead::Hidden => None,
                        PointRead::At([x, y]) => Some(Bounds::new(x + ox, y + oy, x + ox + w, y + oy + h)),
                    },
                    Anchor::Part(target) => {
                        let found = cx.placed.iter().rev().find(|(id, _)| id == target).map(|(_, b)| *b);
                        let b = found.ok_or_else(|| missing(&format!("{}.part", p.path), target, Missing::Part))?;
                        Some(Bounds::new(b.x0 + ox, b.y0 + oy, b.x0 + ox + w, b.y0 + oy + h))
                    }
                };
                if let Some(b) = boxed {
                    placed = Some(b);
                    parts(inner, b, clip, cx, out)?;
                }
            }
            Op::Repeat { count, over, step, around, parts: inner, focused } => {
                let n = match over {
                    Some(list) => cx.values.rows(list).ok_or_else(|| missing(&format!("{}.over", p.path), list, Missing::List))?,
                    None => eval(count, 0.0, cx, &format!("{}.count", p.path))?.max(0.0) as usize,
                };
                for i in 0..n {
                    cx.locals.push(("index", i as f32));
                    cx.locals.push(("count", n as f32));
                    if let Some(list) = over {
                        cx.items.push((list.clone(), i));
                    }
                    let on = over.as_ref().is_some_and(|list| cx.values.item_number(list, i, "focused").is_some_and(|f| f != 0.0));
                    let row: &[Part] = if on && !focused.is_empty() { focused } else { inner };
                    let done = repeat_one(p, i, n, (step, around.as_ref()), parent, clip, cx, out, row);
                    if over.is_some() {
                        cx.items.pop();
                    }
                    cx.locals.truncate(cx.locals.len() - 2);
                    done?;
                }
            }
        }
        if let (Some(id), Some(b)) = (&p.id, placed) {
            cx.placed.push((id.clone(), b));
        }
    }
    Ok(())
}

/// Row `i` of `n` of a repeat: its parts moved by `step`, or set on the
/// circle `around: [radius, from]`.
#[allow(clippy::too_many_arguments)]
fn repeat_one(
    p: &Part,
    i: usize,
    n: usize,
    (step, around): (&[Expr; 2], Option<&[Expr; 2]>),
    parent: Bounds,
    clip: Bounds,
    cx: &mut Ctx<'_>,
    out: &mut Vec<Shape>,
    inner: &[Part],
) -> Result<(), LayoutError> {
    let (dx, dy) = match around {
        None => {
            let at = format!("{}.step", p.path);
            let dx = eval(&step[0], parent.width(), cx, &at)?;
            let dy = eval(&step[1], parent.height(), cx, &at)?;
            (dx * i as f32, dy * i as f32)
        }
        Some([radius, from]) => {
            let at = format!("{}.around", p.path);
            let r = eval(radius, parent.width().min(parent.height()) * 0.5, cx, &at)?;
            let from = eval(from, 360.0, cx, &at)?;
            let [x, y] = polar([0.0, 0.0], r, from + 360.0 * i as f32 / n.max(1) as f32);
            (x, y)
        }
    };
    parts(inner, parent.moved(dx, dy), clip, cx, out)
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
