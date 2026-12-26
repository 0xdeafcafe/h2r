//! The game's curve as keys, and keys as the game's curve.
//!
//! The game keeps a curve as one of a few formulas over an input that runs
//! from 0 to 1 (`tags::effects::function`). Reading turns that into keys.
//! Writing picks the simplest formula that holds the keys, and says how far
//! off it is when none does: the game has room for three slopes or one
//! cubic, no more.

use key_curves::{Beyond, Curve, Ease, Handle, Key, Keyed, Value};
use serde::{Deserialize, Serialize};
use tags::effects::function::{Function, FunctionType, Key as Ramp, Set};

use crate::{Refused, Result, refuse};

/// Samples along a curve when it is compared or reduced.
const STEPS: usize = 256;
/// How long the ramp of a jump is: the game has no jump of its own.
const JUMP: f64 = 1.0 / 16384.0;
/// Two numbers of the game's own precision that mean the same.
const SAME: f64 = 1e-6;
/// How close a sampled curve is kept, of its whole height. The game's own
/// shape tables have 256 levels.
const CLOSE: f64 = 0.004;

/// The game's repeating waves by number. 3, 5 and 7 to 11 are drawn from
/// tables in the game's own program, so nothing here can show their line.
/// Those names are the public ones, not read from the game.
pub const WAVES: [(u8, &str); 11] = [
    (1, "None"),
    (2, "Cosine"),
    (3, "Cosine, changing period"),
    (4, "Triangle"),
    (5, "Triangle, changing period"),
    (6, "Sawtooth"),
    (7, "Sawtooth, changing period"),
    (8, "Noise"),
    (9, "Jitter"),
    (10, "Wander"),
    (11, "Spark"),
];

/// What a curve gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Carries {
    Number,
    Colour,
}

/// A repeating curve: `wave(frequency * input + phase)` between two values.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wave {
    /// One of [`WAVES`].
    pub wave: u8,
    pub frequency: f64,
    pub phase: f64,
    pub low: f64,
    pub high: f64,
}

/// A curve as a person changes it. Time runs from 0 to 1 along the input
/// that drives it. With a `to`, the value lies between the two by a second
/// input ([`crate::Drive::range`]), which is how the game makes each
/// particle different.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Shape {
    Number {
        value: Keyed<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Keyed<f64>>,
    },
    /// Red, green, blue and alpha, each 0 to 1.
    Colour {
        value: Keyed<[f64; 4]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Keyed<[f64; 4]>>,
    },
    Wave {
        value: Wave,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Wave>,
    },
    /// One this view has no keys for. It keeps its bytes.
    Other { kind: String },
}

impl Shape {
    /// The same number all the time.
    pub fn number(v: f64) -> Self {
        Self::Number {
            value: Keyed::Fixed(v),
            to: None,
        }
    }

    /// Any number between two.
    pub fn between(low: f64, high: f64) -> Self {
        Self::Number {
            value: Keyed::Fixed(low),
            to: Some(Keyed::Fixed(high)),
        }
    }

    /// The same colour all the time.
    pub fn colour(rgba: [f64; 4]) -> Self {
        Self::Colour {
            value: Keyed::Fixed(rgba),
            to: None,
        }
    }

    /// Whether the second input matters.
    pub fn is_between(&self) -> bool {
        matches!(
            self,
            Self::Number { to: Some(_), .. }
                | Self::Colour { to: Some(_), .. }
                | Self::Wave { to: Some(_), .. }
        )
    }

    /// Whether the first input matters.
    pub fn is_moving(&self) -> bool {
        match self {
            Self::Number { value, to } => {
                value.is_keyed() || to.as_ref().is_some_and(Keyed::is_keyed)
            }
            Self::Colour { value, to } => {
                value.is_keyed() || to.as_ref().is_some_and(Keyed::is_keyed)
            }
            Self::Wave { .. } | Self::Other { .. } => true,
        }
    }

    /// The most it reaches.
    pub(crate) fn most(&self) -> Option<f64> {
        match self {
            Self::Number { value, to } => {
                let top = |k: &Keyed<f64>| match k {
                    Keyed::Fixed(v) => *v,
                    Keyed::Curve(c) => c.bounds().1,
                };
                Some(to.iter().map(top).fold(top(value), f64::max))
            }
            Self::Wave { value, to } => {
                let top = |w: &Wave| w.low.max(w.high);
                Some(to.iter().map(top).fold(top(value), f64::max))
            }
            Self::Colour { .. } | Self::Other { .. } => None,
        }
    }
}

/// A curve in the game's form.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub function: Function,
    /// The furthest the game's curve gets from the one that was asked for,
    /// in the value's own unit (a colour's in 0 to 1).
    pub off: f64,
}

// ------------------------------------------------------------------ reading

/// The game's curve as keys.
pub fn read(f: &Function, carries: Carries) -> Shape {
    let other = || Shape::Other {
        kind: f.kind.word(),
    };
    if !f.kind.is_evaluated() {
        return other();
    }
    match carries {
        Carries::Number => read_number(f),
        Carries::Colour => read_colour(f),
    }
    .unwrap_or_else(other)
}

/// The two values the game stretches the curve's 0 to 1 between.
fn range(f: &Function) -> Option<(f64, f64)> {
    if f.is_raw_output() {
        return Some((0.0, 1.0));
    }
    let [lo, hi] = f.range.map(f64::from);
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

fn read_number(f: &Function) -> Option<Shape> {
    let (lo, hi) = range(f)?;
    let up = |v: f64| lo + (hi - lo) * v;
    if f.kind == FunctionType::Periodic {
        let wave = |i: usize| match f.set_values(i) {
            Some(Set::Periodic {
                frequency,
                phase,
                minimum,
                maximum,
            }) => {
                let w = Wave {
                    wave: f.sub_types[i],
                    frequency: frequency.into(),
                    phase: phase.into(),
                    low: up(minimum.into()),
                    high: up(maximum.into()),
                };
                [w.frequency, w.phase, w.low, w.high]
                    .iter()
                    .all(|v| v.is_finite())
                    .then_some(w)
            }
            _ => None,
        };
        return Some(Shape::Wave {
            value: wave(0)?,
            to: if f.is_ranged() { Some(wave(1)?) } else { None },
        });
    }
    let stretch = |k: &Keyed<f64>| {
        if hi == lo {
            Some(Keyed::Fixed(lo))
        } else {
            mapped(k, up, |v| (hi - lo) * v)
        }
    };
    let (value, to) = sides(f)?;
    Some(Shape::Number {
        value: stretch(&value)?,
        to: match to {
            Some(k) => Some(stretch(&k)?),
            None => None,
        },
    })
}

fn read_colour(f: &Function) -> Option<Shape> {
    let (mode, stops) = f.colour_stops();
    let first = f.range[0].to_bits();
    let still = f.kind == FunctionType::Constant && !f.is_ranged();
    let stops = match mode {
        "grey" if f.kind == FunctionType::Constant => vec![first],
        "grey" => vec![0xff00_0000, 0xffff_ffff],
        "white" => vec![0xffff_ffff],
        _ if still => vec![first],
        _ => stops,
    };
    let stops: Vec<[f64; 4]> = stops.into_iter().map(unpack).collect();
    if let [one] = stops[..] {
        return Some(Shape::colour(one));
    }
    if f.kind == FunctionType::Periodic {
        return None;
    }
    let (value, to) = sides(f)?;
    Some(Shape::Colour {
        value: along(&stops, &value)?,
        to: match to {
            Some(k) => Some(along(&stops, &k)?),
            None => None,
        },
    })
}

/// A packed `0xaarrggbb` as red, green, blue and alpha.
fn unpack(argb: u32) -> [f64; 4] {
    [16, 8, 0, 24].map(|shift| f64::from((argb >> shift) & 255) / 255.0)
}

fn pack(rgba: [f64; 4]) -> u32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    byte(rgba[3]) << 24 | byte(rgba[0]) << 16 | byte(rgba[1]) << 8 | byte(rgba[2])
}

/// The colour at `v` of the way along evenly spaced stops.
fn at_stop(stops: &[[f64; 4]], v: f64) -> [f64; 4] {
    let at = v.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let i = (at as usize).min(stops.len().saturating_sub(2));
    let (a, b) = (stops[i], stops[(i + 1).min(stops.len() - 1)]);
    std::array::from_fn(|p| a[p] + (b[p] - a[p]) * (at - i as f64))
}

/// The colours a curve goes through as it moves along the stops.
fn along(stops: &[[f64; 4]], k: &Keyed<f64>) -> Option<Keyed<[f64; 4]>> {
    let curve = match k {
        Keyed::Fixed(v) => return Some(Keyed::Fixed(at_stop(stops, *v))),
        Keyed::Curve(c) => c,
    };
    if let [a, b] = stops {
        return mapped(
            k,
            |v| at_stop(stops, v),
            |v| std::array::from_fn(|p| (b[p] - a[p]) * v),
        );
    }
    let straight = |k: &Key<f64>| matches!(k.ease, Ease::Linear | Ease::Step);
    if !curve.keys().iter().all(straight) {
        let samples: Vec<_> = curve
            .sample(0.0, 1.0 / STEPS as f64, STEPS + 1)
            .map(|v| at_stop(stops, v))
            .collect();
        return Curve::from_samples(0.0, 1.0 / STEPS as f64, &samples, [CLOSE; 4])
            .ok()
            .map(Keyed::Curve);
    }
    // A straight line past a stop bends there, so the stop gets a key.
    let mut keys = Vec::new();
    for (i, key) in curve.keys().iter().enumerate() {
        keys.push(Key::eased(key.at, at_stop(stops, key.value), key.ease));
        let Some(next) = curve.keys().get(i + 1) else {
            break;
        };
        if key.ease == Ease::Step {
            continue;
        }
        for (s, stop) in stops.iter().enumerate() {
            let v = s as f64 / (stops.len() - 1) as f64;
            let part = (v - key.value) / (next.value - key.value);
            if part > SAME && part < 1.0 - SAME {
                keys.push(Key::new(key.at + (next.at - key.at) * part, *stop));
            }
        }
    }
    Curve::new(keys).ok().map(Keyed::Curve)
}

/// The same keys carrying something else: `place` turns a value over and
/// `turn` a handle, which is a difference of two values.
fn mapped<A: Value, B: Value>(
    k: &Keyed<A>,
    place: impl Fn(A) -> B,
    turn: impl Fn(A) -> B,
) -> Option<Keyed<B>> {
    let curve = match k {
        Keyed::Fixed(v) => {
            let v = place(*v);
            return v.is_finite().then_some(Keyed::Fixed(v));
        }
        Keyed::Curve(c) => c,
    };
    let handle = |h: Handle<A>| Handle {
        at: h.at,
        value: turn(h.value),
    };
    let keys = curve
        .keys()
        .iter()
        .map(|k| Key {
            at: k.at,
            value: place(k.value),
            ease: k.ease,
            before: k.before.map(handle),
            after: k.after.map(handle),
            split: k.split,
        })
        .collect();
    let mut out = Curve::new(keys).ok()?;
    (out.before, out.after) = (curve.before, curve.after);
    Some(Keyed::Curve(out))
}

/// The curve's 0 to 1 when the second input is 0, and when it is 1 for a
/// curve that reads it.
fn sides(f: &Function) -> Option<(Keyed<f64>, Option<Keyed<f64>>)> {
    match f.kind {
        FunctionType::Constant if f.is_ranged() => {
            Some((Keyed::Fixed(0.0), Some(Keyed::Fixed(1.0))))
        }
        FunctionType::Constant => Some((Keyed::Fixed(0.0), None)),
        // It never reads the second input.
        FunctionType::Identity => Some((side(f, 0)?, None)),
        _ if f.is_ranged() => Some((side(f, 0)?, Some(side(f, 1)?))),
        _ => Some((side(f, 0)?, None)),
    }
}

fn side(f: &Function, i: usize) -> Option<Keyed<f64>> {
    let exact = match f.set_values(i)? {
        Set::Identity => corners(&[], |x| x),
        Set::Linear { slope, intercept } => {
            let (a, b) = (f64::from(slope), f64::from(intercept));
            corners(&[], |x| a * x + b)
        }
        Set::LinearKey { base, keys } => {
            let ramps = keys.map(|k| [k.position, k.inverse_span, k.value].map(f64::from));
            let ends: Vec<f64> = ramps
                .iter()
                .filter(|r| r[1] != 0.0 && r[2] != 0.0)
                .flat_map(|[at, per, _]| [*at, at + 1.0 / per])
                .collect();
            corners(&ends, |x| {
                let ramp = |[at, per, by]: &[f64; 3]| by * ((x - at) * per).clamp(0.0, 1.0);
                f64::from(base) + ramps.iter().map(ramp).sum::<f64>()
            })
        }
        Set::Transition { from, to } => {
            let ease = match f.sub_types[i] {
                0 => Some(Ease::Linear),
                3 => Some(Ease::EaseIn),
                5 => Some(Ease::EaseInOut),
                _ => None,
            };
            let inside = |v: f32| (0.0..=1.0).contains(&v);
            ease.filter(|_| inside(from) && inside(to))
                .map(|e| eased(from.into(), to.into(), e))
        }
        Set::Spline { coefficients, .. } if f.kind == FunctionType::Spline => {
            cubic_keys(coefficients.map(f64::from))
        }
        _ => None,
    };
    exact.or_else(|| sampled(f, i))
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME
}

/// One way from 0 to 1 with an ease, or a fixed value when it goes nowhere.
fn eased(from: f64, to: f64, ease: Ease) -> Keyed<f64> {
    if same(from, to) {
        return Keyed::Fixed(from);
    }
    keyed(vec![Key::eased(0.0, from, ease), Key::new(1.0, to)])
}

/// Keys whose times and values are known to be finite and in order.
fn keyed(keys: Vec<Key<f64>>) -> Keyed<f64> {
    let first = keys.first().map_or(0.0, |k| k.value);
    match Curve::new(keys) {
        Ok(c) => Keyed::Curve(c),
        Err(_) => Keyed::Fixed(first),
    }
}

/// Keys at the bends of a line made of straight pieces, which the game cuts
/// off below 0 and above 1.
fn corners(bends: &[f64], line: impl Fn(f64) -> f64) -> Option<Keyed<f64>> {
    let order = |xs: &mut Vec<f64>| {
        xs.sort_by(f64::total_cmp);
        xs.dedup();
    };
    let mut xs: Vec<f64> = bends
        .iter()
        .copied()
        .filter(|x| *x > 0.0 && *x < 1.0)
        .chain([0.0, 1.0])
        .collect();
    order(&mut xs);
    if xs.iter().any(|x| !line(*x).is_finite()) {
        return None;
    }
    let cuts: Vec<f64> = xs
        .windows(2)
        .flat_map(|w| {
            let (a, b) = (line(w[0]), line(w[1]));
            [0.0, 1.0]
                .into_iter()
                .filter(move |edge| (a - edge) * (b - edge) < 0.0)
                .map(move |edge| w[0] + (w[1] - w[0]) * (edge - a) / (b - a))
        })
        .collect();
    xs.extend(cuts);
    order(&mut xs);
    let points: Vec<(f64, f64)> = xs.iter().map(|x| (*x, line(*x).clamp(0.0, 1.0))).collect();
    if points.iter().all(|p| same(p.1, points[0].1)) {
        return Some(Keyed::Fixed(points[0].1));
    }

    let mut keys: Vec<Key<f64>> = Vec::new();
    for (x, y) in points {
        // A flat piece and then a slope too short to see is a jump.
        if let [.., before, corner] = &mut keys[..]
            && x - corner.at <= 2.0 * JUMP
            && before.ease == Ease::Linear
            && same(before.value, corner.value)
            && !same(y, corner.value)
        {
            before.ease = Ease::Step;
            keys.pop();
        }
        keys.push(Key::new(x, y));
    }
    // Keys on a straight line, and flat ends, say nothing.
    let mut i = 1;
    while i + 1 < keys.len() {
        let (a, k, b) = (&keys[i - 1], &keys[i], &keys[i + 1]);
        let part = (k.at - a.at) / (b.at - a.at);
        let straight = a.ease == Ease::Linear && k.ease == Ease::Linear;
        if straight && same(a.value + (b.value - a.value) * part, k.value) {
            keys.remove(i);
        } else {
            i += 1;
        }
    }
    let flat = |a: &Key<f64>, b: &Key<f64>| a.ease == Ease::Linear && same(a.value, b.value);
    if keys.len() > 2 && flat(&keys[0], &keys[1]) {
        keys.remove(0);
    }
    if let [.., a, b] = &keys[..]
        && keys.len() > 2
        && flat(a, b)
    {
        keys.pop();
    }
    Some(keyed(keys))
}

/// A cubic as two keys, unless the game cuts it off.
fn cubic_keys(c: [f64; 4]) -> Option<Keyed<f64>> {
    let [c3, c2, c1, c0] = c;
    let line = |x: f64| ((c3 * x + c2) * x + c1) * x + c0;
    let inside = |x: f64| (-SAME..=1.0 + SAME).contains(&line(x));
    if !(0..=STEPS).all(|k| inside(k as f64 / STEPS as f64)) {
        return None;
    }
    let (from, to) = (c0.clamp(0.0, 1.0), line(1.0).clamp(0.0, 1.0));
    let rise = to - from;
    let is = |a: f64, b: f64, c: f64| same(c3, a) && same(c2, b) && same(c1, c);
    let named = [
        (Ease::Linear, [0.0, 0.0, 1.0]),
        (Ease::EaseIn, [0.0, 1.0, 0.0]),
        (Ease::EaseOut, [0.0, -1.0, 2.0]),
        (Ease::EaseInOut, [-2.0, 3.0, 0.0]),
    ];
    for (ease, [a, b, c]) in named {
        if is(a * rise, b * rise, c * rise) {
            return Some(eased(from, to, ease));
        }
    }
    let handle = |at: f64, value: f64| Some(Handle { at, value });
    let mut start = Key::eased(0.0, from, Ease::Free);
    start.after = handle(1.0 / 3.0, c1 / 3.0);
    let mut end = Key::new(1.0, to);
    end.before = handle(-1.0 / 3.0, -(3.0 * c3 + 2.0 * c2 + c1) / 3.0);
    Some(keyed(vec![start, end]))
}

/// Straight lines through what the game gives, for a formula keys can't hold.
fn sampled(f: &Function, i: usize) -> Option<Keyed<f64>> {
    let samples: Vec<f64> = (0..=STEPS)
        .map(|k| f64::from(f.evaluate(k as f32 / STEPS as f32, i as f32)))
        .collect();
    if samples.iter().any(|v| !v.is_finite()) {
        return None;
    }
    if samples.iter().all(|v| same(*v, samples[0])) {
        return Some(Keyed::Fixed(samples[0]));
    }
    Curve::from_samples(0.0, 1.0 / STEPS as f64, &samples, CLOSE)
        .ok()
        .map(Keyed::Curve)
}

// ------------------------------------------------------------------ writing

/// The keys as the game's curve, and how far off it is. `was` is the curve
/// they came from, and one that is still the same goes back byte for byte.
/// A curve editor asks this as a key moves, to draw the game's own line and
/// say when it can't follow.
pub fn write(shape: &Shape, was: &Function, carries: Carries) -> Result<Written> {
    if alike(shape, &read(was, carries)) {
        return Ok(Written {
            function: was.clone(),
            off: distance(shape, was),
        });
    }
    let function = match (shape, carries) {
        (Shape::Number { value, to }, Carries::Number) => write_number(value, to.as_ref(), was)?,
        (Shape::Wave { value, to }, Carries::Number) => write_wave(value, to.as_ref(), was)?,
        (Shape::Colour { value, to }, Carries::Colour) => write_colour(value, to.as_ref(), was)?,
        (Shape::Other { kind }, _) => {
            return refuse(format!(
                "a `{kind}` curve has no keys here: set its bytes, or give it another shape"
            ));
        }
        (_, Carries::Colour) => return refuse("this is a colour, so it takes colours"),
        (_, Carries::Number) => return refuse("this is a number, so it takes numbers"),
    };
    let off = distance(shape, &function);
    Ok(Written { function, off })
}

fn flags(was: &Function, stops: u8, ranged: bool) -> u8 {
    (was.flags & 0x0e) | stops << 4 | u8::from(ranged)
}

/// `was` as another formula, with its unread header words kept.
fn as_kind(was: &Function, kind: FunctionType) -> Result<Function> {
    was.with_kind(kind).map_err(sentence)
}

fn sentence(e: tags::Error) -> Refused {
    Refused(format!("the game's curve does not take this: {e}"))
}

/// Refuses what no curve of the game holds.
fn check<V: Value>(k: &Keyed<V>) -> Result<()> {
    let fits = |v: &V| (0..V::PARTS).all(|p| (v.part(p) as f32).is_finite());
    let good = match k {
        Keyed::Fixed(v) => fits(v),
        Keyed::Curve(c) => {
            let (first, last) = c.span();
            if first < 0.0 || last > 1.0 {
                return refuse("the curve's input runs from 0 to 1, and a key is outside it");
            }
            c.keys().iter().all(|k| fits(&k.value))
        }
    };
    if good {
        Ok(())
    } else {
        refuse("the curve has a value that is not a number the game can hold")
    }
}

fn samples(k: &Keyed<f64>) -> Vec<f64> {
    (0..=STEPS).map(|i| k.at(i as f64 / STEPS as f64)).collect()
}

fn write_number(value: &Keyed<f64>, to: Option<&Keyed<f64>>, was: &Function) -> Result<Function> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for k in [Some(value), to].into_iter().flatten() {
        check(k)?;
        let ends = k.curve().map_or([k.at(0.0); 2], |c| c.bounds().into());
        for v in samples(k).into_iter().chain(ends) {
            (lo, hi) = (lo.min(v), hi.max(v));
        }
    }
    if let (Keyed::Fixed(a), None | Some(Keyed::Fixed(_))) = (value, to) {
        let mut f = as_kind(was, FunctionType::Constant)?;
        f.flags = flags(was, 0, to.is_some());
        f.range = [*a, to.map_or(*a, |b| b.at(0.0))].map(|v| v as f32);
        return Ok(f);
    }
    let height = hi - lo;
    if height <= f64::from(f32::MIN_POSITIVE) {
        let mut f = as_kind(was, FunctionType::Constant)?;
        f.flags = flags(was, 0, false);
        f.range = [lo as f32; 2];
        return Ok(f);
    }
    let level = |k: &Keyed<f64>| {
        mapped(k, |v| (v - lo) / height, |v| v / height)
            .ok_or_else(|| Refused("the curve is too tall for the game to hold".into()))
    };
    let to = to.map(level).transpose()?;
    let mut f = fit(&level(value)?, to.as_ref(), was)?;
    f.flags = flags(was, 0, to.is_some());
    f.range = [lo as f32, hi as f32];
    Ok(f)
}

fn write_wave(value: &Wave, to: Option<&Wave>, was: &Function) -> Result<Function> {
    let both = [Some(value), to];
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for w in both.into_iter().flatten() {
        let numbers = [w.frequency, w.phase, w.low, w.high];
        if !numbers.iter().all(|v| (*v as f32).is_finite()) {
            return refuse("the wave has a value that is not a number the game can hold");
        }
        if !WAVES.iter().any(|(n, _)| *n == w.wave) {
            return refuse(format!("the game has no wave {}", w.wave));
        }
        lo = lo.min(w.low).min(w.high);
        hi = hi.max(w.low).max(w.high);
    }
    let level = |v: f64| {
        if hi > lo {
            ((v - lo) / (hi - lo)) as f32
        } else {
            0.0
        }
    };
    let mut f = as_kind(was, FunctionType::Periodic)?;
    f.flags = flags(was, 0, to.is_some());
    f.range = [lo as f32, hi as f32];
    for (i, w) in [value, to.unwrap_or(value)].into_iter().enumerate() {
        f.sub_types[i] = w.wave;
        f.write_set(
            i,
            &Set::Periodic {
                frequency: w.frequency as f32,
                phase: w.phase as f32,
                minimum: level(w.low),
                maximum: level(w.high),
            },
        )
        .map_err(sentence)?;
    }
    Ok(f)
}

fn write_colour(
    value: &Keyed<[f64; 4]>,
    to: Option<&Keyed<[f64; 4]>>,
    was: &Function,
) -> Result<Function> {
    check(value)?;
    let still = |k: &Keyed<[f64; 4]>| match k {
        Keyed::Fixed(v) => Some(*v),
        Keyed::Curve(c) if c.keys().len() == 1 => Some(c.keys()[0].value),
        Keyed::Curve(_) => None,
    };
    if let Some(to) = to {
        check(to)?;
        let (Some(a), Some(b)) = (still(value), still(to)) else {
            return refuse(
                "the game's colours either change along the curve or lie between two, not both",
            );
        };
        let f = as_kind(was, FunctionType::Constant)?;
        return coloured(f, was, &[a, b], true);
    }
    let curve = match (still(value), value) {
        (Some(v), _) => {
            let f = as_kind(was, FunctionType::Constant)?;
            return coloured(f, was, &[v], false);
        }
        (None, Keyed::Curve(c)) => c,
        (None, Keyed::Fixed(_)) => return refuse("this colour has no keys"),
    };
    let fewer;
    let curve = if curve.keys().len() <= 4 {
        curve
    } else {
        let line: Vec<_> = curve.sample(0.0, 1.0 / STEPS as f64, STEPS + 1).collect();
        fewer = reduce(&line, |t| [t; 4])?;
        &fewer
    };
    // The colours are evenly spaced stops, and the curve is how far along
    // them it is.
    let last = (curve.keys().len() - 1) as f64;
    let progress = curve
        .keys()
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let ease = if k.ease == Ease::Free {
                Ease::Smooth
            } else {
                k.ease
            };
            Key::eased(k.at, i as f64 / last, ease)
        })
        .collect();
    let f = fit(&keyed(progress), None, was)?;
    let stops: Vec<_> = curve.keys().iter().map(|k| k.value).collect();
    coloured(f, was, &stops, false)
}

/// Gives a curve its one to four colours.
fn coloured(mut f: Function, was: &Function, stops: &[[f64; 4]], ranged: bool) -> Result<Function> {
    f.flags = flags(was, stops.len() as u8, ranged);
    for (i, stop) in stops.iter().enumerate() {
        f.set_colour_stop(i, pack(*stop)).map_err(sentence)?;
    }
    Ok(f)
}

/// As few keys as the game's four.
fn reduce<V: Value>(line: &[V], tolerance: impl Fn(f64) -> V) -> Result<Curve<V>> {
    let mut off = CLOSE / 2.0;
    loop {
        let c = Curve::from_samples(0.0, 1.0 / STEPS as f64, line, tolerance(off))
            .map_err(|e| Refused(e.to_string()))?;
        // A tolerance past any difference leaves the two ends.
        if c.keys().len() <= 4 {
            return Ok(c);
        }
        off *= 1.25;
    }
}

/// A slope: where it starts and ends, and how much it adds.
type Slope = [f64; 3];

/// The start value and the slopes of a curve made of straight lines.
fn slopes(k: &Keyed<f64>) -> Option<(f64, Vec<Slope>)> {
    let c = match k {
        Keyed::Fixed(v) => return Some((*v, Vec::new())),
        Keyed::Curve(c) => c,
    };
    let (first, last) = c.span();
    let held =
        (c.before == Beyond::Hold || first <= 0.0) && (c.after == Beyond::Hold || last >= 1.0);
    let mut out = Vec::new();
    for pair in c.keys().windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let from = match a.ease {
            Ease::Linear => a.at,
            Ease::Step => (b.at - JUMP).max(a.at),
            _ => return None,
        };
        if a.value != b.value {
            out.push([from, b.at, b.value - a.value]);
        }
    }
    held.then_some((c.keys()[0].value, out))
}

/// The cubic through four even points, and the furthest it is from the curve.
fn cubic_through(k: &Keyed<f64>, line: &[f64]) -> ([f64; 4], [[f32; 2]; 4], f64) {
    let at = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
    let [a, b, c, d] = at.map(|t| k.at(t));
    let c3 = (-9.0 * a + 27.0 * b - 27.0 * c + 9.0 * d) / 2.0;
    let c2 = (18.0 * a - 45.0 * b + 36.0 * c - 9.0 * d) / 2.0;
    let c1 = (-11.0 * a + 18.0 * b - 9.0 * c + 2.0 * d) / 2.0;
    let off = line.iter().enumerate().fold(0.0_f64, |off, (i, y)| {
        let x = i as f64 / STEPS as f64;
        off.max((((c3 * x + c2) * x + c1) * x + a - y).abs())
    });
    let points = [[0.0, a], [at[1], b], [at[2], c], [1.0, d]];
    ([c3, c2, c1, a], points.map(|p| p.map(|v| v as f32)), off)
}

/// The simplest of the game's formulas for one or two curves of 0 to 1.
/// Both sides are the same formula, since the game keeps one type a curve.
fn fit(value: &Keyed<f64>, to: Option<&Keyed<f64>>, was: &Function) -> Result<Function> {
    let sides: Vec<&Keyed<f64>> = std::iter::once(value).chain(to).collect();
    let straight: Option<Vec<_>> = sides.iter().map(|k| slopes(k)).collect();
    if let Some(sides) = &straight {
        let whole = |s: &(f64, Vec<Slope>)| match s.1[..] {
            [] => Some((0.0, s.0)),
            [[from, to, by]] if from <= 0.0 && to >= 1.0 => Some((by, s.0)),
            _ => None,
        };
        if let Some(lines) = sides.iter().map(whole).collect::<Option<Vec<_>>>() {
            if let [(slope, base)] = lines[..]
                && same(slope, 1.0)
                && same(base, 0.0)
            {
                return as_kind(was, FunctionType::Identity);
            }
            return sets(
                was,
                FunctionType::Linear,
                lines.iter().map(|(slope, base)| Set::Linear {
                    slope: *slope as f32,
                    intercept: *base as f32,
                }),
            );
        }
        if sides.iter().all(|s| s.1.len() <= 3) {
            return sets(was, FunctionType::LinearKey, sides.iter().map(ramps));
        }
    }
    let lines: Vec<Vec<f64>> = sides.iter().map(|k| samples(k)).collect();
    let cubics: Vec<_> = sides
        .iter()
        .zip(&lines)
        .map(|(k, line)| cubic_through(k, line))
        .collect();
    let bent = cubics.iter().fold(0.0_f64, |off, c| off.max(c.2));
    if bent > SAME * 100.0 {
        let few = lines
            .iter()
            .map(|line| reduce(line, |t| t).map(Keyed::Curve))
            .collect::<Result<Vec<_>>>()?;
        let off = few
            .iter()
            .zip(&lines)
            .flat_map(|(k, line)| samples(k).into_iter().zip(line.clone()))
            .fold(0.0_f64, |off, (a, b)| off.max((a - b).abs()));
        let few: Option<Vec<_>> = few.iter().map(slopes).collect();
        if let Some(few) = few
            && off <= bent
        {
            return sets(was, FunctionType::LinearKey, few.iter().map(ramps));
        }
    }
    sets(
        was,
        FunctionType::Spline,
        cubics.iter().map(|(c, points, _)| Set::Spline {
            points: *points,
            coefficients: c.map(|v| v as f32),
        }),
    )
}

fn ramps((base, slopes): &(f64, Vec<Slope>)) -> Set {
    Set::LinearKey {
        base: *base as f32,
        keys: std::array::from_fn(|i| {
            // The game adds up all three, so a spare one adds nothing.
            slopes.get(i).map_or(
                Ramp {
                    value: 0.0,
                    position: 1.0,
                    inverse_span: 1.0,
                },
                |[from, to, by]| Ramp {
                    value: *by as f32,
                    position: *from as f32,
                    inverse_span: (1.0 / (to - from)) as f32,
                },
            )
        }),
    }
}

/// Fills both of a formula's sets. One that has only one side has it twice,
/// as the game's own tools leave it.
fn sets(was: &Function, kind: FunctionType, sides: impl Iterator<Item = Set>) -> Result<Function> {
    let mut f = as_kind(was, kind)?;
    let sides: Vec<Set> = sides.collect();
    for i in 0..2 {
        if let Some(set) = sides.get(i).or(sides.last()) {
            f.write_set(i, set).map_err(sentence)?;
        }
    }
    Ok(f)
}

// ---------------------------------------------------------------- comparing

fn near(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs()))
}

fn near_value<V: Value>(a: &V, b: &V) -> bool {
    (0..V::PARTS).all(|p| near(a.part(p), b.part(p)))
}

fn near_keyed<V: Value>(a: &Keyed<V>, b: &Keyed<V>) -> bool {
    let handle = |a: &Option<Handle<V>>, b: &Option<Handle<V>>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => near(a.at, b.at) && near_value(&a.value, &b.value),
        _ => false,
    };
    match (a, b) {
        (Keyed::Fixed(a), Keyed::Fixed(b)) => near_value(a, b),
        (Keyed::Curve(a), Keyed::Curve(b)) => {
            a.before == b.before
                && a.after == b.after
                && a.keys().len() == b.keys().len()
                && a.keys().iter().zip(b.keys()).all(|(a, b)| {
                    near(a.at, b.at)
                        && near_value(&a.value, &b.value)
                        && a.ease == b.ease
                        && handle(&a.before, &b.before)
                        && handle(&a.after, &b.after)
                })
        }
        _ => false,
    }
}

/// The game's own values along a curve, for drawing it: the line itself, or
/// a strip of its colours.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Line {
    /// At even steps of the first input, from 0 to 1.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<f64>,
    /// The same with the second input at 1, when the curve lies between two.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<f64>,
    /// A curve of colours as red, green, blue and alpha, each 0 to 1.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colours: Vec<[f64; 4]>,
    /// The other end's colours, when it lies between two.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to_colours: Vec<[f64; 4]>,
}

/// What the game makes of a curve at `count` places.
pub fn line(f: &Function, carries: Carries, count: usize) -> Line {
    let count = count.clamp(2, 1024);
    let between = read(f, carries).is_between();
    let along = |r: f32| -> Vec<f32> {
        (0..count)
            .map(|i| f.evaluate(i as f32 / (count - 1) as f32, r))
            .collect()
    };
    let ends = [Some(along(0.0)), between.then(|| along(1.0))];
    match carries {
        Carries::Colour => {
            let [colours, to_colours] = ends.map(|e| {
                let e = e.unwrap_or_default();
                e.into_iter().map(|v| unpack(f.output_colour(v))).collect()
            });
            Line {
                colours,
                to_colours,
                ..Line::default()
            }
        }
        Carries::Number => {
            let (lo, hi) = range(f).unwrap_or((0.0, 1.0));
            let [values, to] = ends.map(|e| {
                let e = e.unwrap_or_default();
                e.into_iter()
                    .map(|v| lo + (hi - lo) * f64::from(v))
                    .collect()
            });
            Line {
                values,
                to,
                ..Line::default()
            }
        }
    }
}

/// Whether two shapes are the same but for the last digit a file or a
/// socket lost.
pub fn alike(a: &Shape, b: &Shape) -> bool {
    fn both<T>(a: &Option<T>, b: &Option<T>, same: impl Fn(&T, &T) -> bool) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => same(a, b),
            _ => false,
        }
    }
    let waves = |a: &Wave, b: &Wave| {
        a.wave == b.wave
            && near(a.frequency, b.frequency)
            && near(a.phase, b.phase)
            && near(a.low, b.low)
            && near(a.high, b.high)
    };
    match (a, b) {
        (Shape::Number { value: a, to: c }, Shape::Number { value: b, to: d }) => {
            near_keyed(a, b) && both(c, d, near_keyed)
        }
        (Shape::Colour { value: a, to: c }, Shape::Colour { value: b, to: d }) => {
            near_keyed(a, b) && both(c, d, near_keyed)
        }
        (Shape::Wave { value: a, to: c }, Shape::Wave { value: b, to: d }) => {
            waves(a, b) && both(c, d, waves)
        }
        (Shape::Other { kind: a }, Shape::Other { kind: b }) => a == b,
        _ => false,
    }
}

/// The furthest a shape is from what the game makes of a function, over the
/// whole input with the second input at both ends. A wave is the game's own
/// numbers, so it is never off.
pub fn distance(shape: &Shape, f: &Function) -> f64 {
    let game = |x: f64, r: f64| f.evaluate(x as f32, r as f32);
    match shape {
        Shape::Number { value, to } => {
            let Some((lo, hi)) = range(f) else {
                return f64::INFINITY;
            };
            furthest(value, to.as_ref(), |x, r| {
                lo + (hi - lo) * f64::from(game(x, r))
            })
        }
        Shape::Colour { value, to } => furthest(value, to.as_ref(), |x, r| {
            unpack(f.output_colour(game(x, r)))
        }),
        Shape::Wave { .. } | Shape::Other { .. } => 0.0,
    }
}

fn furthest<V: Value>(
    value: &Keyed<V>,
    to: Option<&Keyed<V>>,
    game: impl Fn(f64, f64) -> V,
) -> f64 {
    let mut off = 0.0_f64;
    for (r, k) in [(0.0, Some(value)), (1.0, to)] {
        let Some(k) = k else { continue };
        let keys = k.curve().map_or(&[][..], |c| c.keys());
        for i in 0..=STEPS {
            let x = i as f64 / STEPS as f64;
            // A jump is a very short slope in the game.
            if keys.iter().any(|k| k.at > x && k.at - x <= 2.0 * JUMP) {
                continue;
            }
            let (want, has) = (k.at(x), game(x, r));
            for p in 0..V::PARTS {
                off = off.max((want.part(p) - has.part(p)).abs());
            }
        }
    }
    off
}
