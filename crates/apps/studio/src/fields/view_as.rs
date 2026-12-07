//! **View as** and the math tool for a run of 2 to 6 floats
//! (docs/apps/studio/tag-editing.md, "View as and the math popover"): the
//! run read as a vector, bounds, a rect, a colour, an angle or a
//! quaternion; its derived numbers; the operations of the popover; the
//! expression language of its per-component field; and the unit switch.
//!
//! Everything here is plain numbers and text. [`super::view_as_ui`]
//! draws it and writes the result through the field panel's own edit.
//!
//! Values are held in *display units*: world units or metres for a
//! length, degrees for [`ViewAs::Degrees`] and [`ViewAs::Euler`], else as
//! stored. [`display`] and [`store`] convert.

/// One world unit in metres (ten feet).
pub const WORLD_UNIT_METRES: f32 = 3.048;

/// The fewest and the most floats a run has for a view.
pub const RUN: std::ops::RangeInclusive<usize> = 2..=6;

/// Whether a run of `count` floats takes a view.
pub fn eligible(count: usize) -> bool {
    RUN.contains(&count)
}

/// How a run of floats is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewAs {
    Vector2,
    Vector3,
    Vector4,
    /// Min and max per axis, interleaved (`x0 x1 y0 y1 z0 z1`).
    Bounds,
    /// `x y width height`.
    Rect,
    Rgb,
    Rgba,
    /// Stored in radians, shown in degrees.
    Degrees,
    /// Stored in radians, shown in radians (degrees derived).
    Radians,
    /// `x y z w`.
    Quaternion,
    /// Three angles, stored in radians, shown in degrees.
    Euler,
}

impl ViewAs {
    pub const ALL: [Self; 11] = [
        Self::Vector2,
        Self::Vector3,
        Self::Vector4,
        Self::Bounds,
        Self::Rect,
        Self::Rgb,
        Self::Rgba,
        Self::Degrees,
        Self::Radians,
        Self::Quaternion,
        Self::Euler,
    ];

    /// The id kept in the Studio pref file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Vector2 => "vector2",
            Self::Vector3 => "vector3",
            Self::Vector4 => "vector4",
            Self::Bounds => "bounds",
            Self::Rect => "rect",
            Self::Rgb => "rgb",
            Self::Rgba => "rgba",
            Self::Degrees => "degrees",
            Self::Radians => "radians",
            Self::Quaternion => "quaternion",
            Self::Euler => "euler",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }

    /// The menu's words.
    pub fn words(self) -> &'static str {
        match self {
            Self::Vector2 => "Vector 2",
            Self::Vector3 => "Vector 3",
            Self::Vector4 => "Vector 4",
            Self::Bounds => "Bounds",
            Self::Rect => "Rect",
            Self::Rgb => "Colour RGB",
            Self::Rgba => "Colour RGBA",
            Self::Degrees => "Angle (degrees)",
            Self::Radians => "Angle (radians)",
            Self::Quaternion => "Quaternion",
            Self::Euler => "Euler angles",
        }
    }

    /// Whether a run of `count` floats can be read this way.
    pub fn fits(self, count: usize) -> bool {
        if !eligible(count) {
            return false;
        }
        match self {
            Self::Vector2 => count == 2,
            Self::Vector3 | Self::Rgb | Self::Euler => count == 3,
            Self::Vector4 | Self::Rect | Self::Rgba | Self::Quaternion => count == 4,
            Self::Bounds => count % 2 == 0,
            Self::Degrees | Self::Radians => true,
        }
    }

    /// The views a run of `count` floats offers, in menu order.
    pub fn options(count: usize) -> Vec<Self> {
        Self::ALL.into_iter().filter(|v| v.fits(count)).collect()
    }

    /// Whether the numbers are lengths (they take the metres switch).
    pub fn is_length(self) -> bool {
        matches!(self, Self::Vector2 | Self::Vector3 | Self::Vector4 | Self::Bounds | Self::Rect)
    }

    /// Whether the values are angles stored in radians and shown in degrees.
    fn shown_in_degrees(self) -> bool {
        matches!(self, Self::Degrees | Self::Euler)
    }
}

const AXES: [&str; 3] = ["x", "y", "z"];
const SPARE: [&str; 6] = ["x", "y", "z", "w", "v", "u"];

/// The names of a run's components, in order: the labels over its boxes
/// and the variables of an expression.
pub fn component_names(kind: ViewAs, count: usize) -> Vec<String> {
    match kind {
        ViewAs::Bounds => (0..count)
            .map(|i| format!("{}{}", AXES.get(i / 2).copied().unwrap_or("a"), i % 2))
            .collect(),
        ViewAs::Rect => ["x", "y", "w", "h"].iter().take(count).map(|s| (*s).to_owned()).collect(),
        ViewAs::Rgb | ViewAs::Rgba => ["r", "g", "b", "a"].iter().take(count).map(|s| (*s).to_owned()).collect(),
        _ => SPARE.iter().take(count).map(|s| (*s).to_owned()).collect(),
    }
}

/// A number with `dp` decimals and a true minus sign; no negative zero.
pub fn num(v: f32, dp: usize) -> String {
    let s = format!("{v:.dp$}");
    let s = if s.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') {
        s.trim_start_matches('-').to_owned()
    } else {
        s
    };
    s.replace('-', "\u{2212}")
}

/// The stored values as the view shows them: degrees for an angle view,
/// metres when `metres` and the view is a length.
pub fn display(kind: ViewAs, vals: &[f32], metres: bool) -> Vec<f32> {
    vals.iter()
        .map(|&v| {
            if kind.shown_in_degrees() {
                v.to_degrees()
            } else if metres && kind.is_length() {
                v * WORLD_UNIT_METRES
            } else {
                v
            }
        })
        .collect()
}

/// The inverse of [`display`].
pub fn store(kind: ViewAs, shown: &[f32], metres: bool) -> Vec<f32> {
    shown
        .iter()
        .map(|&v| {
            if kind.shown_in_degrees() {
                v.to_radians()
            } else if metres && kind.is_length() {
                v / WORLD_UNIT_METRES
            } else {
                v
            }
        })
        .collect()
}

fn length(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The `#rrggbb` (or `#rrggbbaa`) of colour components.
pub fn hex(v: &[f32]) -> String {
    let mut out = String::from("#");
    for c in v.iter().take(4) {
        out.push_str(&format!("{:02x}", byte(*c)));
    }
    out
}

/// Euler angles in degrees (x roll, y pitch, z yaw) of the quaternion
/// `x y z w`.
pub fn quaternion_euler(q: &[f32]) -> [f32; 3] {
    let [x, y, z, w] = [q[0], q[1], q[2], q[3]];
    let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    let pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    [roll.to_degrees(), pitch.to_degrees(), yaw.to_degrees()]
}

fn join(v: &[f32], dp: usize, by: &str) -> String {
    v.iter().map(|x| num(*x, dp)).collect::<Vec<_>>().join(by)
}

/// The row's one line for a run shown as `kind` (`vals` in display units):
/// bounds read `x −151.4…151.3 · y −3.0…4.2 · size 302.7×7.2`.
pub fn summary(kind: ViewAs, vals: &[f32]) -> String {
    match kind {
        ViewAs::Vector2 | ViewAs::Vector3 | ViewAs::Vector4 => {
            format!("({}) \u{b7} length {}", join(vals, 2, ", "), num(length(vals), 2))
        }
        ViewAs::Bounds => {
            let axes = vals.len() / 2;
            let mut parts: Vec<String> = Vec::new();
            for a in 0..axes {
                let (lo, hi) = (vals[2 * a], vals[2 * a + 1]);
                parts.push(format!("{} {}\u{2026}{}", AXES.get(a).copied().unwrap_or("a"), num(lo, 1), num(hi, 1)));
            }
            let size: Vec<String> = (0..axes).map(|a| num(vals[2 * a + 1] - vals[2 * a], 1)).collect();
            parts.push(format!("size {}", size.join("\u{d7}")));
            parts.join(" \u{b7} ")
        }
        ViewAs::Rect => format!(
            "at {}, {} \u{b7} {}\u{d7}{}",
            num(vals[0], 1),
            num(vals[1], 1),
            num(vals[2], 1),
            num(vals[3], 1)
        ),
        ViewAs::Rgb | ViewAs::Rgba => hex(vals),
        ViewAs::Degrees | ViewAs::Euler => {
            vals.iter().map(|v| format!("{}\u{b0}", num(*v, 1))).collect::<Vec<_>>().join(" ")
        }
        ViewAs::Radians => {
            vals.iter().map(|v| format!("{} rad", num(*v, 3))).collect::<Vec<_>>().join(" ")
        }
        ViewAs::Quaternion => {
            let [r, p, y] = quaternion_euler(vals);
            format!("({}) \u{b7} roll {} pitch {} yaw {}", join(vals, 3, " "), num(r, 1), num(p, 1), num(y, 1))
        }
    }
}

/// The numbers derived from the run, as (label, value) pairs.
pub fn derived(kind: ViewAs, vals: &[f32]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |label: &str, value: String| out.push((label.to_owned(), value));
    match kind {
        ViewAs::Vector2 | ViewAs::Vector3 | ViewAs::Vector4 => {
            let len = length(vals);
            add("Length", num(len, 4));
            if len > 0.0 {
                let unit: Vec<f32> = vals.iter().map(|v| v / len).collect();
                add("Normalised", format!("({})", join(&unit, 4, ", ")));
            } else {
                add("Normalised", "zero vector".to_owned());
            }
        }
        ViewAs::Bounds => {
            let axes = vals.len() / 2;
            let centre: Vec<f32> = (0..axes).map(|a| (vals[2 * a] + vals[2 * a + 1]) * 0.5).collect();
            let size: Vec<f32> = (0..axes).map(|a| vals[2 * a + 1] - vals[2 * a]).collect();
            add("Centre", format!("({})", join(&centre, 3, ", ")));
            add("Size", join(&size, 3, "\u{d7}"));
            match axes {
                2 => add("Area", num(size[0] * size[1], 3)),
                3 => add("Volume", num(size[0] * size[1] * size[2], 3)),
                _ => {}
            }
            if (0..axes).any(|a| vals[2 * a] > vals[2 * a + 1]) {
                add("Note", "a min is above its max".to_owned());
            }
        }
        ViewAs::Rect => {
            add("Right, bottom", format!("{}, {}", num(vals[0] + vals[2], 3), num(vals[1] + vals[3], 3)));
            add("Centre", format!("{}, {}", num(vals[0] + vals[2] * 0.5, 3), num(vals[1] + vals[3] * 0.5, 3)));
            add("Area", num(vals[2] * vals[3], 3));
        }
        ViewAs::Rgb | ViewAs::Rgba => {
            add("Hex", hex(vals));
            let bytes: Vec<String> = vals.iter().take(4).map(|v| byte(*v).to_string()).collect();
            add("Bytes", bytes.join(", "));
            add("Luminance", num(0.2126 * vals[0] + 0.7152 * vals[1] + 0.0722 * vals[2], 3));
        }
        ViewAs::Degrees | ViewAs::Euler => {
            let rad: Vec<f32> = vals.iter().map(|v| v.to_radians()).collect();
            add("Radians", join(&rad, 4, ", "));
        }
        ViewAs::Radians => {
            let deg: Vec<f32> = vals.iter().map(|v| v.to_degrees()).collect();
            add("Degrees", join(&deg, 2, ", "));
        }
        ViewAs::Quaternion => {
            add("Length", num(length(vals), 4));
            let [r, p, y] = quaternion_euler(vals);
            add("Euler (deg)", format!("roll {}, pitch {}, yaw {}", num(r, 2), num(p, 2), num(y, 2)));
        }
    }
    out
}

/// What the popover does to the numbers.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Multiply: bounds and a rect about their centre, else from zero.
    Scale(f32),
    /// Add: both ends of bounds, a rect's corner, the colour channels.
    Offset(f32),
    /// A vector or quaternion to length 1, a colour into 0 to 1, an angle
    /// into -180 to 180 degrees.
    Normalise,
    /// Put each min under its max (bounds), a negative size positive (rect).
    SwapMinMax,
    /// One expression per component (empty keeps it), each over the old values.
    Expr(Vec<String>),
}

/// The run after `op`, in display units.
pub fn apply(kind: ViewAs, vals: &[f32], op: &Op) -> Result<Vec<f32>, String> {
    let mut v = vals.to_vec();
    match op {
        Op::Scale(k) => match kind {
            ViewAs::Bounds => {
                for a in 0..v.len() / 2 {
                    let (lo, hi) = (vals[2 * a], vals[2 * a + 1]);
                    let (c, half) = ((lo + hi) * 0.5, (hi - lo) * 0.5 * k);
                    v[2 * a] = c - half;
                    v[2 * a + 1] = c + half;
                }
            }
            ViewAs::Rect => {
                let (cx, cy) = (vals[0] + vals[2] * 0.5, vals[1] + vals[3] * 0.5);
                v[2] = vals[2] * k;
                v[3] = vals[3] * k;
                v[0] = cx - v[2] * 0.5;
                v[1] = cy - v[3] * 0.5;
            }
            _ => v.iter_mut().for_each(|x| *x *= k),
        },
        Op::Offset(d) => match kind {
            ViewAs::Rect => {
                v[0] += d;
                v[1] += d;
            }
            ViewAs::Rgba => v.iter_mut().take(3).for_each(|x| *x += d),
            _ => v.iter_mut().for_each(|x| *x += d),
        },
        Op::Normalise => match kind {
            ViewAs::Vector2 | ViewAs::Vector3 | ViewAs::Vector4 | ViewAs::Quaternion => {
                let len = length(vals);
                if len == 0.0 {
                    return Err("A zero vector has no direction to normalise".to_owned());
                }
                v.iter_mut().for_each(|x| *x /= len);
            }
            ViewAs::Rgb | ViewAs::Rgba => v.iter_mut().for_each(|x| *x = x.clamp(0.0, 1.0)),
            ViewAs::Degrees | ViewAs::Euler => v.iter_mut().for_each(|x| *x = wrap(*x, 180.0)),
            ViewAs::Radians => v.iter_mut().for_each(|x| *x = wrap(*x, std::f32::consts::PI)),
            ViewAs::Bounds | ViewAs::Rect => {
                return Err("Normalise applies to vectors, colours, angles and quaternions".to_owned());
            }
        },
        Op::SwapMinMax => match kind {
            ViewAs::Bounds => {
                for a in 0..v.len() / 2 {
                    if v[2 * a] > v[2 * a + 1] {
                        v.swap(2 * a, 2 * a + 1);
                    }
                }
            }
            ViewAs::Rect => {
                for (at, size) in [(0, 2), (1, 3)] {
                    if v[size] < 0.0 {
                        v[at] += v[size];
                        v[size] = -v[size];
                    }
                }
            }
            _ => return Err("Swap min and max applies to bounds and rects".to_owned()),
        },
        Op::Expr(texts) => {
            if texts.len() != vals.len() {
                return Err("One expression per component".to_owned());
            }
            let names = component_names(kind, vals.len());
            let mut vars: Vec<(String, f32)> = Vec::new();
            for (i, x) in vals.iter().enumerate() {
                vars.push((names[i].clone(), *x));
                vars.push((format!("c{i}"), *x));
            }
            for (i, text) in texts.iter().enumerate() {
                if text.trim().is_empty() {
                    continue;
                }
                v[i] = eval(text, &vars).map_err(|why| format!("{}: {why}", names[i]))?;
            }
        }
    }
    if v.iter().any(|x| !x.is_finite()) {
        return Err("The result is not a finite number".to_owned());
    }
    Ok(v)
}

/// `x` wrapped into `-half..=half`.
fn wrap(x: f32, half: f32) -> f32 {
    let full = 2.0 * half;
    let r = (x + half).rem_euclid(full) - half;
    if r == -half && x > 0.0 { half } else { r }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f32),
    Id(String),
    Op(char),
    Open,
    Close,
    Comma,
}

fn tokens(src: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            c if c.is_whitespace() => i += 1,
            '0'..='9' | '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                let n = text.parse::<f32>().map_err(|_| format!("`{text}` is not a number"))?;
                out.push(Tok::Num(n));
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                out.push(Tok::Id(chars[start..i].iter().collect()));
            }
            '+' | '*' | '/' | '^' => {
                out.push(Tok::Op(c));
                i += 1;
            }
            '-' | '\u{2212}' => {
                out.push(Tok::Op('-'));
                i += 1;
            }
            '(' => {
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                out.push(Tok::Close);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            other => return Err(format!("`{other}` is not understood")),
        }
    }
    Ok(out)
}

struct Parser<'a> {
    toks: Vec<Tok>,
    at: usize,
    vars: &'a [(String, f32)],
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.peek() == Some(tok) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<f32, String> {
        let mut v = self.term()?;
        loop {
            if self.eat(&Tok::Op('+')) {
                v += self.term()?;
            } else if self.eat(&Tok::Op('-')) {
                v -= self.term()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn term(&mut self) -> Result<f32, String> {
        let mut v = self.unary()?;
        loop {
            if self.eat(&Tok::Op('*')) {
                v *= self.unary()?;
            } else if self.eat(&Tok::Op('/')) {
                v /= self.unary()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<f32, String> {
        if self.eat(&Tok::Op('-')) {
            return Ok(-self.unary()?);
        }
        if self.eat(&Tok::Op('+')) {
            return self.unary();
        }
        let base = self.atom()?;
        if self.eat(&Tok::Op('^')) {
            let exp = self.unary()?;
            return Ok(base.powf(exp));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<f32, String> {
        let Some(tok) = self.peek().cloned() else {
            return Err("the expression ends too soon".to_owned());
        };
        self.at += 1;
        match tok {
            Tok::Num(n) => Ok(n),
            Tok::Open => {
                let v = self.expr()?;
                if self.eat(&Tok::Close) { Ok(v) } else { Err("a `)` is missing".to_owned()) }
            }
            Tok::Id(name) => {
                if self.eat(&Tok::Open) {
                    let mut args = Vec::new();
                    if !self.eat(&Tok::Close) {
                        loop {
                            args.push(self.expr()?);
                            if self.eat(&Tok::Close) {
                                break;
                            }
                            if !self.eat(&Tok::Comma) {
                                return Err("a `)` is missing".to_owned());
                            }
                        }
                    }
                    return call(&name, &args);
                }
                if name == "pi" {
                    return Ok(std::f32::consts::PI);
                }
                self.vars
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| *v)
                    .ok_or_else(|| format!("`{name}` is not a component or a function"))
            }
            Tok::Op(c) => Err(format!("`{c}` is not expected here")),
            Tok::Close => Err("a `)` is not expected here".to_owned()),
            Tok::Comma => Err("a `,` is not expected here".to_owned()),
        }
    }
}

fn call(name: &str, args: &[f32]) -> Result<f32, String> {
    let one = |f: fn(f32) -> f32| match args {
        [a] => Ok(f(*a)),
        _ => Err(format!("`{name}` takes one number")),
    };
    let two = |f: fn(f32, f32) -> f32| match args {
        [a, b] => Ok(f(*a, *b)),
        _ => Err(format!("`{name}` takes two numbers")),
    };
    match name {
        "abs" => one(f32::abs),
        "sqrt" => one(f32::sqrt),
        "sin" => one(f32::sin),
        "cos" => one(f32::cos),
        "tan" => one(f32::tan),
        "floor" => one(f32::floor),
        "round" => one(f32::round),
        "rad" => one(f32::to_radians),
        "deg" => one(f32::to_degrees),
        "min" => two(f32::min),
        "max" => two(f32::max),
        "pow" => two(f32::powf),
        _ => Err(format!("`{name}` is not a function")),
    }
}

/// The value of an expression over `vars`: numbers, the variables, `+ - * / ^`,
/// brackets, `pi`, and `abs sqrt sin cos tan floor round rad deg min max pow`.
pub fn eval(src: &str, vars: &[(String, f32)]) -> Result<f32, String> {
    let toks = tokens(src)?;
    let mut parser = Parser { toks, at: 0, vars };
    let v = parser.expr()?;
    if let Some(extra) = parser.peek() {
        return Err(format!("`{extra:?}` is left over"));
    }
    if v.is_finite() { Ok(v) } else { Err("not a finite number".to_owned()) }
}

/// The popover's working copy of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub kind: ViewAs,
    /// The run as stored, which the edit starts from.
    pub original: Vec<f32>,
    /// The run now, as stored.
    pub vals: Vec<f32>,
    /// Lengths in metres rather than world units.
    pub metres: bool,
    pub scale: f32,
    pub offset: f32,
    /// One expression per component.
    pub exprs: Vec<String>,
    /// Why the last operation did nothing.
    pub message: Option<String>,
}

impl Draft {
    pub fn new(kind: ViewAs, vals: Vec<f32>) -> Self {
        Self {
            kind,
            exprs: vec![String::new(); vals.len()],
            original: vals.clone(),
            vals,
            metres: false,
            scale: 2.0,
            offset: 1.0,
            message: None,
        }
    }

    /// The run in the units on show.
    pub fn shown(&self) -> Vec<f32> {
        display(self.kind, &self.vals, self.metres)
    }

    /// Take numbers typed in the units on show.
    pub fn set_shown(&mut self, shown: &[f32]) {
        self.vals = store(self.kind, shown, self.metres);
        self.message = None;
    }

    /// Do `op` to the run; a refusal is kept as the message.
    pub fn run(&mut self, op: &Op) {
        match apply(self.kind, &self.shown(), op) {
            Ok(shown) => self.set_shown(&shown),
            Err(why) => self.message = Some(why),
        }
    }

    pub fn reset(&mut self) {
        self.vals = self.original.clone();
        self.message = None;
    }

    /// Whether the run differs from the field's.
    pub fn changed(&self) -> bool {
        self.vals.iter().zip(&self.original).any(|(a, b)| a.to_bits() != b.to_bits())
    }

    /// The field's bytes for the run.
    pub fn bytes(&self) -> Vec<u8> {
        self.vals.iter().flat_map(|x| x.to_le_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn vars() -> Vec<(String, f32)> {
        vec![("x".into(), 3.0), ("y".into(), -4.0)]
    }

    #[test]
    fn expressions_follow_the_usual_precedence() {
        assert!(close(eval("1 + 2 * 3", &[]).unwrap(), 7.0));
        assert!(close(eval("(1 + 2) * 3", &[]).unwrap(), 9.0));
        assert!(close(eval("2 ^ 3 ^ 2", &[]).unwrap(), 512.0));
        assert!(close(eval("-x * 2", &vars()).unwrap(), -6.0));
        assert!(close(eval("x*2", &vars()).unwrap(), 6.0));
        assert!(close(eval("x+0.5", &vars()).unwrap(), 3.5));
        assert!(close(eval("\u{2212}y", &vars()).unwrap(), 4.0));
        assert!(close(eval("sqrt(x*x + y*y)", &vars()).unwrap(), 5.0));
        assert!(close(eval("max(x, y) - min(x, y)", &vars()).unwrap(), 7.0));
        assert!(close(eval("deg(pi)", &[]).unwrap(), 180.0));
        assert!(close(eval("abs(y)", &vars()).unwrap(), 4.0));
    }

    #[test]
    fn expressions_say_what_is_wrong() {
        assert!(eval("z", &vars()).unwrap_err().contains("`z`"));
        assert!(eval("1 +", &[]).is_err());
        assert!(eval("(1", &[]).unwrap_err().contains(')'));
        assert!(eval("1 2", &[]).is_err());
        assert!(eval("1 / 0", &[]).is_err());
        assert!(eval("foo(1)", &[]).unwrap_err().contains("foo"));
        assert!(eval("min(1)", &[]).is_err());
        assert!(eval("3 $ 4", &[]).is_err());
    }

    #[test]
    fn views_fit_runs_of_two_to_six() {
        assert!(!eligible(1));
        assert!(!eligible(7));
        assert_eq!(ViewAs::options(2), vec![ViewAs::Vector2, ViewAs::Bounds, ViewAs::Degrees, ViewAs::Radians]);
        assert!(ViewAs::options(4).contains(&ViewAs::Rect));
        assert!(ViewAs::options(4).contains(&ViewAs::Quaternion));
        assert!(ViewAs::options(6).contains(&ViewAs::Bounds));
        assert!(!ViewAs::options(5).contains(&ViewAs::Bounds));
        assert!(ViewAs::options(1).is_empty());
        for kind in ViewAs::ALL {
            assert_eq!(ViewAs::from_id(kind.id()), Some(kind));
        }
        assert_eq!(ViewAs::from_id("nothing"), None);
    }

    #[test]
    fn bounds_read_as_a_row_line() {
        let v = [-151.4, 151.3, -3.0, 4.2, 0.0, 10.0];
        let line = summary(ViewAs::Bounds, &v);
        assert!(line.starts_with("x \u{2212}151.4\u{2026}151.3 \u{b7} y \u{2212}3.0\u{2026}4.2"), "{line}");
        assert!(line.ends_with("size 302.7\u{d7}7.2\u{d7}10.0"), "{line}");
        assert_eq!(summary(ViewAs::Bounds, &[0.0, 2.0]), "x 0.0\u{2026}2.0 \u{b7} size 2.0");
    }

    #[test]
    fn derived_numbers_follow_the_view() {
        let d = derived(ViewAs::Vector3, &[3.0, 0.0, 4.0]);
        assert_eq!(d[0], ("Length".to_owned(), "5.0000".to_owned()));
        assert_eq!(d[1].1, "(0.6000, 0.0000, 0.8000)");
        assert_eq!(derived(ViewAs::Vector2, &[0.0, 0.0])[1].1, "zero vector");

        let b = derived(ViewAs::Bounds, &[0.0, 4.0, 0.0, 2.0, 1.0, 3.0]);
        let get = |name: &str| b.iter().find(|(l, _)| l == name).map(|(_, v)| v.clone());
        assert_eq!(get("Centre").as_deref(), Some("(2.000, 1.000, 2.000)"));
        assert_eq!(get("Size").as_deref(), Some("4.000\u{d7}2.000\u{d7}2.000"));
        assert_eq!(get("Volume").as_deref(), Some("16.000"));
        let flat = derived(ViewAs::Bounds, &[0.0, 4.0, 0.0, 2.0]);
        assert!(flat.iter().any(|(l, v)| l == "Area" && v == "8.000"));
        assert!(derived(ViewAs::Bounds, &[2.0, 1.0]).iter().any(|(l, _)| l == "Note"));

        let r = derived(ViewAs::Rect, &[10.0, 20.0, 30.0, 40.0]);
        assert!(r.iter().any(|(l, v)| l == "Right, bottom" && v == "40.000, 60.000"));
        assert!(r.iter().any(|(l, v)| l == "Area" && v == "1200.000"));

        let c = derived(ViewAs::Rgba, &[1.0, 0.5, 0.0, 1.0]);
        assert_eq!(c[0].1, "#ff8000ff");
        let rad = derived(ViewAs::Radians, &[std::f32::consts::PI])[0].1.clone();
        assert_eq!(rad, "180.00");
    }

    #[test]
    fn a_quaternion_reads_as_euler_angles() {
        let half = std::f32::consts::FRAC_PI_4;
        let q = [0.0, 0.0, half.sin(), half.cos()];
        let [roll, pitch, yaw] = quaternion_euler(&q);
        assert!(close(roll, 0.0) && close(pitch, 0.0));
        assert!((yaw - 90.0).abs() < 1e-2, "{yaw}");
        assert!(summary(ViewAs::Quaternion, &q).contains("yaw 90.0"));
    }

    #[test]
    fn operations_do_what_they_name() {
        let b = [0.0, 4.0, 10.0, 12.0];
        // Scale keeps the centre.
        let s = apply(ViewAs::Bounds, &b, &Op::Scale(2.0)).unwrap();
        assert_eq!(s, vec![-2.0, 6.0, 9.0, 13.0]);
        assert_eq!(apply(ViewAs::Vector2, &[1.0, -2.0], &Op::Scale(3.0)).unwrap(), vec![3.0, -6.0]);
        let r = apply(ViewAs::Rect, &[0.0, 0.0, 4.0, 2.0], &Op::Scale(2.0)).unwrap();
        assert_eq!(r, vec![-2.0, -1.0, 8.0, 4.0]);
        // Offset moves both ends; a rect's size stays.
        assert_eq!(apply(ViewAs::Bounds, &b, &Op::Offset(1.0)).unwrap(), vec![1.0, 5.0, 11.0, 13.0]);
        assert_eq!(apply(ViewAs::Rect, &[0.0, 0.0, 4.0, 2.0], &Op::Offset(1.0)).unwrap(), vec![1.0, 1.0, 4.0, 2.0]);
        assert_eq!(apply(ViewAs::Rgba, &[0.1, 0.2, 0.3, 0.5], &Op::Offset(0.1)).unwrap()[3], 0.5);
        // Normalise.
        let n = apply(ViewAs::Vector3, &[0.0, 3.0, 4.0], &Op::Normalise).unwrap();
        assert!(close(n[1], 0.6) && close(n[2], 0.8));
        assert!(apply(ViewAs::Vector2, &[0.0, 0.0], &Op::Normalise).is_err());
        assert_eq!(apply(ViewAs::Rgb, &[2.0, -1.0, 0.5], &Op::Normalise).unwrap(), vec![1.0, 0.0, 0.5]);
        let w = apply(ViewAs::Degrees, &[190.0, -190.0, 360.0], &Op::Normalise).unwrap();
        assert!(close(w[0], -170.0) && close(w[1], 170.0) && close(w[2], 0.0));
        assert!(apply(ViewAs::Bounds, &b, &Op::Normalise).is_err());
        // Swap.
        assert_eq!(apply(ViewAs::Bounds, &[4.0, 0.0, 1.0, 2.0], &Op::SwapMinMax).unwrap(), vec![0.0, 4.0, 1.0, 2.0]);
        assert_eq!(apply(ViewAs::Rect, &[5.0, 5.0, -2.0, 3.0], &Op::SwapMinMax).unwrap(), vec![3.0, 5.0, 2.0, 3.0]);
        assert!(apply(ViewAs::Vector2, &[1.0, 2.0], &Op::SwapMinMax).is_err());
    }

    #[test]
    fn an_expression_per_component_reads_the_old_values() {
        let texts = vec!["y".to_owned(), "x".to_owned(), String::new()];
        // x and y swap: each reads the values before the edit.
        let out = apply(ViewAs::Vector3, &[1.0, 2.0, 3.0], &Op::Expr(texts)).unwrap();
        assert_eq!(out, vec![2.0, 1.0, 3.0]);
        let doubled = vec!["x*2".to_owned(), "y+0.5".to_owned()];
        assert_eq!(apply(ViewAs::Vector2, &[1.0, 1.0], &Op::Expr(doubled)).unwrap(), vec![2.0, 1.5]);
        // Bounds name their components x0 x1 y0 y1.
        let b = vec!["x1".to_owned(), "x0".to_owned(), String::new(), String::new()];
        assert_eq!(apply(ViewAs::Bounds, &[0.0, 4.0, 1.0, 2.0], &Op::Expr(b)).unwrap(), vec![4.0, 0.0, 1.0, 2.0]);
        // Every component is also c0, c1...
        let c = vec!["c1".to_owned(), String::new()];
        assert_eq!(apply(ViewAs::Vector2, &[1.0, 9.0], &Op::Expr(c)).unwrap(), vec![9.0, 9.0]);
        let bad = vec!["q".to_owned(), String::new()];
        assert!(apply(ViewAs::Vector2, &[1.0, 9.0], &Op::Expr(bad)).unwrap_err().starts_with("x:"));
        assert!(apply(ViewAs::Vector2, &[1.0, 9.0], &Op::Expr(vec![String::new()])).is_err());
    }

    #[test]
    fn metres_and_degrees_convert_both_ways() {
        let world = [1.0, 2.0];
        let m = display(ViewAs::Vector2, &world, true);
        assert!(close(m[0], 3.048) && close(m[1], 6.096));
        let back = store(ViewAs::Vector2, &m, true);
        assert!(close(back[0], 1.0) && close(back[1], 2.0));
        // Angles and colours ignore the length switch.
        assert_eq!(display(ViewAs::Rgb, &[0.5, 0.5, 0.5], true), vec![0.5, 0.5, 0.5]);
        let deg = display(ViewAs::Degrees, &[std::f32::consts::PI], true);
        assert!(close(deg[0], 180.0));
        assert!(close(store(ViewAs::Degrees, &deg, false)[0], std::f32::consts::PI));
    }

    #[test]
    fn a_draft_applies_in_the_units_on_show_and_writes_world_units() {
        let mut d = Draft::new(ViewAs::Vector2, vec![1.0, 2.0]);
        assert!(!d.changed());
        d.metres = true;
        d.run(&Op::Offset(3.048));
        assert!(close(d.vals[0], 2.0) && close(d.vals[1], 3.0), "{:?}", d.vals);
        assert!(d.changed());
        let bytes = d.bytes();
        assert_eq!(bytes.len(), 8);
        assert!(close(f32::from_le_bytes(bytes[..4].try_into().unwrap()), 2.0));
        d.run(&Op::SwapMinMax);
        assert!(d.message.is_some());
        d.reset();
        assert!(!d.changed() && d.message.is_none());
    }

    #[test]
    fn numbers_use_a_true_minus_and_never_negative_zero() {
        assert_eq!(num(-1.3, 1), "\u{2212}1.3");
        assert_eq!(num(-0.01, 1), "0.0");
        assert_eq!(num(3.0, 0), "3");
    }
}
