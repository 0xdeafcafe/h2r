//! A recording as keyframed curves (docs/apps/studio/cinematics.md,
//! "Recording curves"): the per-tick control a stream holds, reduced to
//! channels of keys the editor shows, and keys turned back into the
//! samples [`crate::recording_capture::encode`] writes. The stream stays
//! the truth; a curve is a view of it.
//!
//! | Channel | Value | Kind |
//! |---|---|---|
//! | `throttle_x`, `throttle_y` | forward and left, `-1..1` | curve |
//! | `facing_yaw`, `aiming_yaw`, `looking_yaw` | degrees, `-180..180` | curve |
//! | `facing_pitch`, `aiming_pitch`, `looking_pitch` | degrees, `-90..90` | curve |
//! | `flag_0` to `flag_31` | `0` or `1`, one bit of the control flags word | flag |
//! | `weapon`, `second_weapon` | a slot, `-1` for none | step |
//!
//! Angles are held as the handler's accumulator
//! ([`recording_capture::quantize`]) times its unit (0.18 degrees), so a
//! decode then an encode gives the stream's own angles back. A key's
//! interpolation governs the stretch up to the next key. The channel
//! reducer keeps a key where a straight line between the kept keys would
//! miss a tick's value by more than the channel's tolerance
//! ([`tolerance`]).

use serde::{Deserialize, Serialize};

use crate::recording::{self, Field, Game, Typed, Value, initial_fields};
use crate::recording_edit::{Ev, Stream};
use crate::recording_capture::{self, ANGLE_UNIT, PITCH_MAX, Sample, YAW_MAX};

/// Degrees in one accumulator unit.
pub const DEGREES_PER_UNIT: f32 = ANGLE_UNIT * 180.0 / std::f32::consts::PI;

/// How a key's value reaches the next key's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Interp {
    /// Held until the next key.
    Step,
    #[default]
    Linear,
    /// Eased at both ends (smoothstep).
    Smooth,
}

impl Interp {
    pub fn name(self) -> &'static str {
        match self {
            Interp::Step => "step",
            Interp::Linear => "linear",
            Interp::Smooth => "smooth",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "step" => Some(Interp::Step),
            "linear" => Some(Interp::Linear),
            "smooth" => Some(Interp::Smooth),
            _ => None,
        }
    }
}

/// One key: the value at `tick`, and how it reaches the next key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub tick: u32,
    pub value: f32,
    #[serde(default)]
    pub interp: Interp,
}

/// What a channel's value means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Curve,
    Flag,
    Slot,
}

/// A channel's name for a flags-word bit.
pub fn flag_name(bit: u32) -> String {
    format!("flag_{bit}")
}

/// The channel names a recording can hold, in display order.
pub fn channel_names() -> Vec<String> {
    let mut v: Vec<String> = [
        "throttle_x",
        "throttle_y",
        "facing_yaw",
        "facing_pitch",
        "aiming_yaw",
        "aiming_pitch",
        "looking_yaw",
        "looking_pitch",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    v.extend((0..32).map(flag_name));
    v.push("weapon".into());
    v.push("second_weapon".into());
    v
}

/// What the unit control flags bit is known to be (the executable's
/// readers: `unit_update::detach`, `biped::post`, `unit_update::light`);
/// `None` where it is not read in this repository.
pub fn flag_meaning(bit: u32) -> Option<&'static str> {
    match bit {
        1 => Some("jump"),
        2 => Some("flashlight"),
        21 => Some("action"),
        _ => None,
    }
}

/// A channel's name for display: a known flag bit says what it is.
pub fn label(name: &str) -> String {
    match name.strip_prefix("flag_").and_then(|b| b.parse::<u32>().ok()).and_then(flag_meaning) {
        Some(m) => format!("{name} ({m})"),
        None => name.to_owned(),
    }
}

pub fn kind(name: &str) -> Option<Kind> {
    match name {
        "weapon" | "second_weapon" => Some(Kind::Slot),
        n if n.starts_with("flag_") => n[5..].parse::<u32>().ok().filter(|b| *b < 32).map(|_| Kind::Flag),
        "throttle_x" | "throttle_y" | "facing_yaw" | "facing_pitch" | "aiming_yaw" | "aiming_pitch"
        | "looking_yaw" | "looking_pitch" => Some(Kind::Curve),
        _ => None,
    }
}

/// The most a reduced curve may be off a tick's value: a hundredth of
/// the throttle range, half a degree for an angle (the encoder's unit is
/// 0.18). Flags and slots are exact.
pub fn tolerance(name: &str) -> f32 {
    match kind(name) {
        Some(Kind::Curve) if name.starts_with("throttle") => 0.01,
        Some(Kind::Curve) => 0.5,
        _ => 0.0,
    }
}

/// One channel and its keys, by tick.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    pub keys: Vec<Key>,
}

impl Channel {
    /// The value at `tick`: the first key's before it, the last's after.
    pub fn value_at(&self, tick: f32) -> f32 {
        let k = &self.keys;
        let Some(first) = k.first() else { return 0.0 };
        if tick <= first.tick as f32 {
            // A flag is off before its first key.
            let off = tick < first.tick as f32 && kind(&self.name) == Some(Kind::Flag);
            return if off { 0.0 } else { first.value };
        }
        let i = k.partition_point(|key| key.tick as f32 <= tick);
        let a = k[i - 1];
        let Some(b) = k.get(i) else { return a.value };
        let t = (tick - a.tick as f32) / (b.tick - a.tick) as f32;
        match a.interp {
            Interp::Step => a.value,
            Interp::Linear => a.value + (b.value - a.value) * t,
            Interp::Smooth => a.value + (b.value - a.value) * t * t * (3.0 - 2.0 * t),
        }
    }

    /// Sort by tick, one key a tick (the later wins), as the editor holds
    /// them.
    pub fn normalize(&mut self) {
        self.keys.sort_by_key(|k| k.tick);
        let mut out: Vec<Key> = Vec::with_capacity(self.keys.len());
        for k in self.keys.drain(..) {
            match out.last_mut() {
                Some(l) if l.tick == k.tick => *l = k,
                _ => out.push(k),
            }
        }
        self.keys = out;
    }
}

/// A recording's channels.
#[derive(Clone, Debug, PartialEq)]
pub struct Curves {
    /// Ticks the recording lasts (its sample count).
    pub ticks: u32,
    pub channels: Vec<Channel>,
}

fn acc_of(trailer: &[u8; 12], i: usize) -> [i16; 2] {
    [
        i16::from_le_bytes([trailer[i * 4], trailer[i * 4 + 1]]),
        i16::from_le_bytes([trailer[i * 4 + 2], trailer[i * 4 + 3]]),
    ]
}

fn field<'a>(fields: &'a [(&'static str, Value)], name: &str) -> Option<&'a Value> {
    fields.iter().find(|f| f.0 == name).map(|f| &f.1)
}

fn int(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Unsigned(u)) => i64::from(*u),
        Some(Value::Signed(s)) => i64::from(*s),
        _ => 0,
    }
}

/// Wrap the yaw as the handler does (`0x29ed0c`: past ±1000, ∓1000).
fn wrap(q: [i16; 2]) -> [i16; 2] {
    let y = if q[0] > YAW_MAX {
        q[0] - YAW_MAX
    } else if q[0] < -YAW_MAX {
        q[0] + YAW_MAX
    } else {
        q[0]
    };
    [y, q[1]]
}

/// One sample a tick, from the first, of `stream`: the unit control the
/// player replays.
pub fn decode_samples(game: Game, control_version: u8, stream: &[u8]) -> Result<Vec<Sample>, String> {
    let d = recording::decode_stream(game, control_version, stream).map_err(|e| e.to_string())?;
    let mut s = Sample {
        throttle: match field(&d.initial.fields, "throttle") {
            Some(Value::Reals(r)) if r.len() >= 2 => {
                let t = |x: f32| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
                [t(r[0]), t(r[1])]
            }
            _ => [0.0, 0.0],
        },
        flags: int(field(&d.initial.fields, "control_flags")) as u32,
        weapon: int(field(&d.initial.fields, "weapon_index")) as i8,
        second_weapon: int(field(&d.initial.fields, "second_weapon_index")) as i8,
        ..Sample::default()
    };
    let mut acc = [acc_of(&d.initial.trailer, 0), acc_of(&d.initial.trailer, 1), acc_of(&d.initial.trailer, 2)];
    let vectors = |s: &mut Sample, acc: &[[i16; 2]; 3]| {
        s.facing = recording_capture::direction(acc[0]);
        s.aiming = recording_capture::direction(acc[1]);
        s.looking = recording_capture::direction(acc[2]);
    };
    vectors(&mut s, &acc);
    let apply = |s: &mut Sample, acc: &mut [[i16; 2]; 3], e: &Typed| {
        match e.kind {
            4 => s.flags = u32::from_le_bytes(e.payload[..4].try_into().unwrap()),
            5 => s.weapon = i16::from_le_bytes([e.payload[0], e.payload[1]]) as i8,
            23 => s.second_weapon = i16::from_le_bytes([e.payload[0], e.payload[1]]) as i8,
            6 => {
                let f = |i: usize| f32::from_le_bytes(e.payload[i..i + 4].try_into().unwrap());
                let t = |x: f32| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
                s.throttle = [t(f(0)), t(f(4))];
            }
            7..=22 => {
                let (mask, d) = if e.kind < 15 {
                    (e.kind - 7, [i16::from(e.payload[0] as i8), i16::from(e.payload[1] as i8)])
                } else {
                    (
                        e.kind - 15,
                        [
                            i16::from_le_bytes([e.payload[0], e.payload[1]]),
                            i16::from_le_bytes([e.payload[2], e.payload[3]]),
                        ],
                    )
                };
                if let Some(first) = (0..3usize).find(|i| mask & (1 << i) != 0) {
                    let new = wrap([acc[first][0].wrapping_add(d[0]), acc[first][1].wrapping_add(d[1])]);
                    for (i, a) in acc.iter_mut().enumerate() {
                        if mask & (1 << i) != 0 {
                            *a = new;
                        }
                    }
                }
                vectors(s, acc);
            }
            _ => {}
        }
    };
    let mut out = Vec::with_capacity(d.ticks as usize);
    let mut next = 0;
    for t in 0..d.ticks {
        while let Some(e) = d.events.get(next).filter(|e| e.tick <= t) {
            apply(&mut s, &mut acc, e);
            next += 1;
        }
        out.push(s);
    }
    if out.is_empty() {
        out.push(s);
    }
    Ok(out)
}

/// An accumulator pair as degrees.
fn degrees(q: [i16; 2]) -> [f32; 2] {
    [f32::from(q[0]) * DEGREES_PER_UNIT, f32::from(q[1]) * DEGREES_PER_UNIT]
}

fn to_accumulator(yaw: f32, pitch: f32) -> [i16; 2] {
    let y = (yaw / DEGREES_PER_UNIT).round().clamp(-f32::from(YAW_MAX), f32::from(YAW_MAX));
    let p = (pitch / DEGREES_PER_UNIT).round().clamp(-f32::from(PITCH_MAX), f32::from(PITCH_MAX));
    [y as i16, p as i16]
}

/// Keep the first and last values and each where a straight line between
/// the kept neighbours misses a value by more than `tol` (Douglas-Peucker).
fn reduce_line(v: &[f32], tol: f32, interp: Interp) -> Vec<Key> {
    let mk = |i: usize| Key { tick: i as u32, value: v[i], interp };
    if v.is_empty() {
        return Vec::new();
    }
    if v.len() == 1 {
        return vec![mk(0)];
    }
    let mut keep = vec![false; v.len()];
    keep[0] = true;
    keep[v.len() - 1] = true;
    let mut stack = vec![(0usize, v.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let mut worst = (0.0f32, a);
        for i in a + 1..b {
            let t = (i - a) as f32 / (b - a) as f32;
            let err = (v[a] + (v[b] - v[a]) * t - v[i]).abs();
            if err > worst.0 {
                worst = (err, i);
            }
        }
        if worst.0 > tol {
            keep[worst.1] = true;
            stack.push((a, worst.1));
            stack.push((worst.1, b));
        }
    }
    (0..v.len()).filter(|&i| keep[i]).map(mk).collect()
}

/// A key at the first value and at each change (held between).
fn reduce_steps(v: &[f32]) -> Vec<Key> {
    let mut out: Vec<Key> = Vec::new();
    for (i, &x) in v.iter().enumerate() {
        if out.last().is_none_or(|k| k.value != x) {
            out.push(Key { tick: i as u32, value: x, interp: Interp::Step });
        }
    }
    out
}

/// The channels of `samples`: curves reduced within [`tolerance`], flags
/// that are ever set, and the weapon slots.
pub fn curves_of(samples: &[Sample]) -> Curves {
    let col = |f: &dyn Fn(&Sample) -> f32| -> Vec<f32> { samples.iter().map(f).collect() };
    let ang = |pick: fn(&Sample) -> [f32; 3]| -> [Vec<f32>; 2] {
        let q: Vec<[f32; 2]> = samples.iter().map(|s| degrees(recording_capture::quantize(pick(s)))).collect();
        [q.iter().map(|a| a[0]).collect(), q.iter().map(|a| a[1]).collect()]
    };
    let mut channels = Vec::new();
    let mut curve = |name: &str, v: Vec<f32>| {
        channels.push(Channel { name: name.to_owned(), keys: reduce_line(&v, tolerance(name), Interp::Linear) });
    };
    curve("throttle_x", col(&|s| s.throttle[0]));
    curve("throttle_y", col(&|s| s.throttle[1]));
    for (name, pick) in [
        ("facing", (|s: &Sample| s.facing) as fn(&Sample) -> [f32; 3]),
        ("aiming", |s| s.aiming),
        ("looking", |s| s.looking),
    ] {
        let [yaw, pitch] = ang(pick);
        curve(&format!("{name}_yaw"), yaw);
        curve(&format!("{name}_pitch"), pitch);
    }
    let used = samples.iter().fold(0u32, |a, s| a | s.flags);
    for bit in (0..32u32).filter(|b| used & (1 << b) != 0) {
        let v = col(&|s| f32::from(u8::from(s.flags & (1 << bit) != 0)));
        channels.push(Channel { name: flag_name(bit), keys: reduce_steps(&v) });
    }
    channels.push(Channel { name: "weapon".into(), keys: reduce_steps(&col(&|s| f32::from(s.weapon))) });
    channels.push(Channel {
        name: "second_weapon".into(),
        keys: reduce_steps(&col(&|s| f32::from(s.second_weapon))),
    });
    Curves { ticks: samples.len() as u32, channels }
}

impl Curves {
    /// Decode a stream into channels.
    pub fn decode(game: Game, control_version: u8, stream: &[u8]) -> Result<Self, String> {
        Ok(curves_of(&decode_samples(game, control_version, stream)?))
    }

    pub fn channel(&self, name: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.name == name)
    }

    /// Replace channel `name`'s keys (or add the channel, in display
    /// order). An empty list removes a flag channel and refuses for the
    /// others. Keys are sorted, one a tick, and must lie within the
    /// recording's ticks.
    pub fn set_keys(&mut self, name: &str, keys: Vec<Key>) -> Result<(), String> {
        let Some(k) = kind(name) else {
            return Err(format!("{name:?} is not a recording channel"));
        };
        if keys.iter().any(|k| !k.value.is_finite()) {
            return Err("a key's value must be a number".into());
        }
        if let Some(k) = keys.iter().find(|k| k.tick >= self.ticks.max(1)) {
            return Err(format!("a key at tick {} is past the recording's {} ticks", k.tick, self.ticks));
        }
        let mut c = Channel { name: name.to_owned(), keys };
        c.normalize();
        if c.keys.is_empty() && k != Kind::Flag {
            return Err(format!("{name} needs at least one key"));
        }
        if k != Kind::Curve {
            for key in &mut c.keys {
                key.interp = Interp::Step;
            }
        }
        let order = channel_names();
        let rank = |n: &str| order.iter().position(|o| o == n).unwrap_or(usize::MAX);
        self.channels.retain(|x| x.name != name);
        if !c.keys.is_empty() {
            let at = self.channels.partition_point(|x| rank(&x.name) < rank(name));
            self.channels.insert(at, c);
        }
        Ok(())
    }

    /// The per-tick samples the channels give.
    pub fn samples(&self) -> Vec<Sample> {
        let value = |name: &str, t: u32, default: f32| self.channel(name).map_or(default, |c| c.value_at(t as f32));
        (0..self.ticks.max(1))
            .map(|t| {
                let angles = |p: &str| {
                    let a = to_accumulator(value(&format!("{p}_yaw"), t, 0.0), value(&format!("{p}_pitch"), t, 0.0));
                    recording_capture::direction(a)
                };
                let mut flags = 0u32;
                for c in self.channels.iter().filter(|c| kind(&c.name) == Some(Kind::Flag)) {
                    if c.value_at(t as f32) >= 0.5 {
                        flags |= 1 << c.name[5..].parse::<u32>().unwrap_or(0);
                    }
                }
                Sample {
                    throttle: [
                        value("throttle_x", t, 0.0).clamp(-1.0, 1.0),
                        value("throttle_y", t, 0.0).clamp(-1.0, 1.0),
                    ],
                    flags,
                    facing: angles("facing"),
                    aiming: angles("aiming"),
                    looking: angles("looking"),
                    weapon: value("weapon", t, 0.0).round().clamp(-1.0, 127.0) as i8,
                    second_weapon: value("second_weapon", t, -1.0).round().clamp(-1.0, 127.0) as i8,
                }
            })
            .collect()
    }

    /// The stream and its ticks for unit control version `control_version`.
    pub fn encode(&self, control_version: u8) -> Result<(Vec<u8>, u32), String> {
        recording_capture::encode(&self.samples(), control_version)
    }
}

/// The event types the encoder writes from a [`Sample`]: control flags,
/// weapon, throttle, the angle deltas and the second weapon.
fn written(kind: u8) -> bool {
    matches!(kind, 4..=23)
}

/// Put `new`'s value of `channel` into `s`, leaving the rest of `s`.
fn take_channel(s: &mut Sample, new: &Sample, channel: &str) {
    let angle = |from: [f32; 3], to: [f32; 3], yaw: bool| {
        let (a, b) = (recording_capture::quantize(from), recording_capture::quantize(to));
        recording_capture::direction(if yaw { [b[0], a[1]] } else { [a[0], b[1]] })
    };
    let (vec, yaw) = match channel.rsplit_once('_') {
        Some((v, "yaw")) => (v, true),
        Some((v, "pitch")) => (v, false),
        _ => ("", false),
    };
    match (channel, vec) {
        ("throttle_x", _) => s.throttle[0] = new.throttle[0],
        ("throttle_y", _) => s.throttle[1] = new.throttle[1],
        ("weapon", _) => s.weapon = new.weapon,
        ("second_weapon", _) => s.second_weapon = new.second_weapon,
        (c, _) if kind(c) == Some(Kind::Flag) => {
            let bit = 1u32 << c[5..].parse::<u32>().unwrap_or(0);
            s.flags = (s.flags & !bit) | (new.flags & bit);
        }
        (_, "facing") => s.facing = angle(s.facing, new.facing, yaw),
        (_, "aiming") => s.aiming = angle(s.aiming, new.aiming, yaw),
        (_, "looking") => s.looking = angle(s.looking, new.looking, yaw),
        _ => {}
    }
}

/// `original` with `channel`'s keys replaced, as a stream and its ticks.
///
/// Every other channel keeps the per-tick values the original holds (not
/// its reduced keys), so an untouched channel writes the events it had; the
/// events the encoder never writes (the animation state, aiming speed, any
/// other type) stay at their absolute ticks, and so do the initial
/// state's fields it does not set (animation state, weapon set, grenade,
/// zoom, trigger).
pub fn rewrite(
    game: Game,
    control_version: u8,
    original: &[u8],
    channel: &str,
    keys: Vec<Key>,
) -> Result<(Vec<u8>, u32), String> {
    let old = decode_samples(game, control_version, original)?;
    let mut curves = curves_of(&old);
    curves.set_keys(channel, keys)?;
    let edited = curves.samples();
    let mut samples = old;
    for (s, n) in samples.iter_mut().zip(&edited) {
        take_channel(s, n, channel);
    }
    let (bytes, ticks) = recording_capture::encode(&samples, control_version)?;

    let orig = Stream::parse(game, control_version, original).map_err(|e| e.to_string())?;
    let mut new = Stream::parse(game, control_version, &bytes).map_err(|e| e.to_string())?;
    // The initial state's fields the encoder leaves as zeros or defaults.
    let mut at = 0;
    for (field, len) in initial_fields(game, control_version) {
        let set = matches!(
            field,
            Field::ControlFlags
                | Field::WeaponIndex
                | Field::SecondWeaponIndex
                | Field::Throttle
                | Field::Facing
                | Field::Aiming
                | Field::Looking
        );
        if !set {
            new.prologue[at..at + len].copy_from_slice(&orig.prologue[at..at + len]);
        }
        at += len;
    }
    // Absolute ticks of the new events, and the original's foreign ones.
    let abs = |s: &Stream| {
        let mut t = 0u32;
        s.events
            .iter()
            .map(|e| {
                t += u32::from(e.delay);
                t
            })
            .collect::<Vec<_>>()
    };
    let new_abs = abs(&new);
    let orig_abs = abs(&orig);
    let end = new.events.len() - 1;
    let mut foreign = orig
        .events
        .iter()
        .zip(&orig_abs)
        .filter(|(e, _)| e.kind != recording::END && e.kind != recording::DELAY && !written(e.kind))
        .map(|(e, t)| ((*t).min(ticks), e.clone()))
        .peekable();
    let mut merged: Vec<(u32, Ev)> = Vec::new();
    for (i, e) in new.events.iter().enumerate() {
        // Foreign events before this tick go first; the end comes after
        // every one that is left.
        while let Some(f) = foreign.next_if(|(t, _)| *t < new_abs[i] || (i == end && *t <= new_abs[i])) {
            merged.push(f);
        }
        merged.push((new_abs[i], e.clone()));
    }
    // Rebuild delays; a gap past 65535 is delay-only events.
    let mut events = Vec::with_capacity(merged.len());
    let mut last = 0u32;
    for (t, mut e) in merged {
        let mut gap = t - last;
        while gap > u32::from(u16::MAX) {
            events.push(Ev { kind: recording::DELAY, delay: u16::MAX, head_len: 3, payload: Vec::new() });
            gap -= u32::from(u16::MAX);
        }
        e.delay = gap as u16;
        e.head_len = 1;
        events.push(e);
        last = t;
    }
    new.events = events;
    new.trailing.clear();
    Ok((new.encode(), ticks))
}

#[cfg(test)]
#[path = "recording_curves_tests.rs"]
mod tests;
