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
//!
//! A write into an existing recording ([`rewrite`]) patches the original
//! stream: only the edited channel's values change, only where the edit
//! differs from what the stream reads as, and every other event, byte of
//! the initial state and trailing byte stays (docs/apps/studio/cinematics.md,
//! "Recording curves"). The curves are Halo 2's and read up to
//! [`MAX_TICKS`].

use serde::{Deserialize, Serialize};

use crate::recording::{self, Field, Game, initial_fields};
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

/// Most ticks a recording may last for its curves to be read or edited:
/// what a recording's tick count holds (`i16::MAX`). A longer stream is
/// refused before any per-tick work, so a few bytes of delay events cannot
/// ask for gigabytes of samples.
pub const MAX_TICKS: u32 = i16::MAX as u32;

/// Event types the curves read (the encoder's, [`recording_capture`]).
const FLAGS: u8 = 4;
const WEAPON: u8 = 5;
const THROTTLE: u8 = 6;
const BYTE_DELTA: u8 = 7;
const SHORT_DELTA: u8 = 15;
const SECOND_WEAPON: u8 = 23;

/// Curves are Halo 2's: Halo 1's control flags are two bytes, not four.
fn halo2_only(game: Game, control_version: u8) -> Result<(), String> {
    if game != Game::Halo2 {
        return Err("recording curves read Halo 2 streams only".into());
    }
    if control_version > 4 {
        return Err(format!("unit control version {control_version}: 0 to 4"));
    }
    Ok(())
}

fn too_long(ticks: u32) -> Result<(), String> {
    if ticks > MAX_TICKS {
        return Err(format!("the recording lasts {ticks} ticks; its curves are read up to {MAX_TICKS}"));
    }
    Ok(())
}

/// Where `want` starts in the initial state.
fn offset_of(game: Game, control_version: u8, want: Field) -> usize {
    let mut at = 0;
    for (field, len) in initial_fields(game, control_version) {
        if field == want {
            return at;
        }
        at += len;
    }
    0
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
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

/// A delta event as its vector mask and `(yaw, pitch)` delta.
fn delta(kind: u8, p: &[u8]) -> Option<(u8, [i16; 2])> {
    match (kind, p.len()) {
        (7..=14, 2) => Some((kind - 7, [i16::from(p[0] as i8), i16::from(p[1] as i8)])),
        (15..=22, 4) => {
            Some((kind - 15, [i16::from_le_bytes([p[0], p[1]]), i16::from_le_bytes([p[2], p[3]])]))
        }
        _ => None,
    }
}

/// The handler's delta: the first masked vector's accumulator plus the
/// delta, wrapped, copied to every masked vector.
fn step(acc: &mut [[i16; 2]; 3], mask: u8, d: [i16; 2]) {
    if let Some(first) = (0..3usize).find(|i| mask & (1 << i) != 0) {
        let new = wrap([acc[first][0].wrapping_add(d[0]), acc[first][1].wrapping_add(d[1])]);
        for (i, a) in acc.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                *a = new;
            }
        }
    }
}

/// The unit control state as the stream holds it, raw: what the events
/// set and the handlers read, before a sample's clamps.
#[derive(Clone, Copy, Debug)]
struct Raw {
    flags: u32,
    weapon: i8,
    second: i8,
    throttle: [f32; 2],
    acc: [[i16; 2]; 3],
}

impl Raw {
    /// The state `prologue` (the initial state and the trailer) starts.
    fn of(game: Game, control_version: u8, prologue: &[u8]) -> Raw {
        let at = |f: Field| offset_of(game, control_version, f);
        let trailer = prologue.len() - recording::TRAILER;
        let pair = |i: usize| {
            let o = trailer + i * 4;
            [i16::from_le_bytes([prologue[o], prologue[o + 1]]), i16::from_le_bytes([prologue[o + 2], prologue[o + 3]])]
        };
        let thr = at(Field::Throttle);
        Raw {
            flags: le32(prologue, at(Field::ControlFlags)),
            weapon: prologue[at(Field::WeaponIndex)] as i8,
            second: prologue[at(Field::SecondWeaponIndex)] as i8,
            throttle: [f32::from_bits(le32(prologue, thr)), f32::from_bits(le32(prologue, thr + 4))],
            acc: [pair(0), pair(1), pair(2)],
        }
    }

    /// One event's effect.
    fn apply(&mut self, kind: u8, p: &[u8]) {
        match (kind, p.len()) {
            (FLAGS, 4) => self.flags = le32(p, 0),
            (WEAPON, 2) => self.weapon = i16::from_le_bytes([p[0], p[1]]) as i8,
            (SECOND_WEAPON, 2) => self.second = i16::from_le_bytes([p[0], p[1]]) as i8,
            (THROTTLE, 8) => self.throttle = [f32::from_bits(le32(p, 0)), f32::from_bits(le32(p, 4))],
            (7..=22, _) => {
                if let Some((mask, d)) = delta(kind, p) {
                    step(&mut self.acc, mask, d);
                }
            }
            _ => {}
        }
    }

    /// The throttle as a sample holds it.
    fn throttle(&self) -> [f32; 2] {
        let t = |x: f32| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
        [t(self.throttle[0]), t(self.throttle[1])]
    }

    fn sample(&self) -> Sample {
        Sample {
            throttle: self.throttle(),
            flags: self.flags,
            facing: recording_capture::direction(self.acc[0]),
            aiming: recording_capture::direction(self.acc[1]),
            looking: recording_capture::direction(self.acc[2]),
            weapon: self.weapon,
            second_weapon: self.second,
        }
    }
}

/// `stream`'s events with the absolute tick of each.
fn timed(stream: &Stream) -> Vec<(u32, Ev)> {
    let mut t = 0u32;
    stream
        .events
        .iter()
        .map(|e| {
            t = t.saturating_add(u32::from(e.delay));
            (t, e.clone())
        })
        .collect()
}

/// One sample a tick (one for a take of no ticks: the initial state).
fn samples_of(stream: &Stream, items: &[(u32, Ev)], ticks: u32) -> Vec<Sample> {
    let mut raw = Raw::of(stream.game, stream.control_version, &stream.prologue);
    let mut out = Vec::with_capacity(ticks.max(1) as usize);
    let mut next = 0;
    for t in 0..ticks {
        while let Some(it) = items.get(next).filter(|it| it.0 <= t) {
            raw.apply(it.1.kind, &it.1.payload);
            next += 1;
        }
        out.push(raw.sample());
    }
    if out.is_empty() {
        out.push(raw.sample());
    }
    out
}

/// One sample a tick, from the first, of `stream`: the unit control the
/// player replays. Halo 2 streams of up to [`MAX_TICKS`] ticks; anything
/// else is an error, read before any per-tick allocation.
pub fn decode_samples(game: Game, control_version: u8, stream: &[u8]) -> Result<Vec<Sample>, String> {
    halo2_only(game, control_version)?;
    let s = Stream::parse(game, control_version, stream).map_err(|e| e.to_string())?;
    let ticks = s.ticks();
    too_long(ticks)?;
    Ok(samples_of(&s, &timed(&s), ticks))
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

/// A channel the stream holds as an absolute value: each of its events
/// sets the whole value, so an edit patches that event (or adds one).
#[derive(Clone, Copy, Debug)]
enum Abs {
    Flag(u32),
    Weapon,
    Second,
    Throttle(usize),
}

impl Abs {
    fn of(channel: &str) -> Option<Abs> {
        match channel {
            "weapon" => Some(Abs::Weapon),
            "second_weapon" => Some(Abs::Second),
            "throttle_x" => Some(Abs::Throttle(0)),
            "throttle_y" => Some(Abs::Throttle(1)),
            c if kind(c) == Some(Kind::Flag) => c[5..].parse().ok().map(Abs::Flag),
            _ => None,
        }
    }

    /// The event type that sets it.
    fn event(self) -> u8 {
        match self {
            Abs::Flag(_) => FLAGS,
            Abs::Weapon => WEAPON,
            Abs::Second => SECOND_WEAPON,
            Abs::Throttle(_) => THROTTLE,
        }
    }

    /// Its value in `r`, as a sample holds it.
    fn read(self, r: &Raw) -> f32 {
        match self {
            Abs::Flag(b) => f32::from(u8::from(r.flags & (1 << b) != 0)),
            Abs::Weapon => f32::from(r.weapon),
            Abs::Second => f32::from(r.second),
            Abs::Throttle(i) => r.throttle()[i],
        }
    }

    fn of_sample(self, s: &Sample) -> f32 {
        match self {
            Abs::Flag(b) => f32::from(u8::from(s.flags & (1 << b) != 0)),
            Abs::Weapon => f32::from(s.weapon),
            Abs::Second => f32::from(s.second_weapon),
            Abs::Throttle(i) => s.throttle[i],
        }
    }

    /// A key's value as the field holds it.
    fn key_value(self, v: f32) -> f32 {
        match self {
            Abs::Flag(_) => f32::from(u8::from(v >= 0.5)),
            Abs::Weapon | Abs::Second => v.round().clamp(-1.0, 127.0),
            Abs::Throttle(_) => v.clamp(-1.0, 1.0),
        }
    }

    /// Put `want` in `r`, leaving every other field of it.
    fn set(self, r: &mut Raw, want: f32) {
        match self {
            Abs::Flag(b) => r.flags = (r.flags & !(1 << b)) | (u32::from(want >= 0.5) << b),
            Abs::Weapon => r.weapon = want as i8,
            Abs::Second => r.second = want as i8,
            Abs::Throttle(i) => r.throttle[i] = want,
        }
    }

    /// The payload of its event with `r`'s values: the other component of
    /// a throttle and the other bits of the flags are `r`'s, raw.
    fn payload(self, r: &Raw) -> Vec<u8> {
        match self {
            Abs::Flag(_) => r.flags.to_le_bytes().to_vec(),
            Abs::Weapon => i16::from(r.weapon).to_le_bytes().to_vec(),
            Abs::Second => i16::from(r.second).to_le_bytes().to_vec(),
            Abs::Throttle(_) => {
                let mut p = r.throttle[0].to_le_bytes().to_vec();
                p.extend_from_slice(&r.throttle[1].to_le_bytes());
                p
            }
        }
    }

    /// Write its field of the initial state from `r`.
    fn put(self, game: Game, control_version: u8, prologue: &mut [u8], r: &Raw) {
        let at = |f: Field| offset_of(game, control_version, f);
        match self {
            Abs::Flag(_) => {
                let o = at(Field::ControlFlags);
                prologue[o..o + 4].copy_from_slice(&r.flags.to_le_bytes());
            }
            Abs::Weapon => prologue[at(Field::WeaponIndex)] = r.weapon as u8,
            Abs::Second => prologue[at(Field::SecondWeaponIndex)] = r.second as u8,
            Abs::Throttle(i) => {
                let o = at(Field::Throttle) + 4 * i;
                prologue[o..o + 4].copy_from_slice(&r.throttle[i].to_le_bytes());
            }
        }
    }
}

/// An angle channel as its vector (facing, aiming, looking) and component
/// (yaw, pitch).
fn angle_of(channel: &str) -> Option<(usize, usize)> {
    let (v, c) = channel.rsplit_once('_')?;
    let vector = match v {
        "facing" => 0,
        "aiming" => 1,
        "looking" => 2,
        _ => return None,
    };
    let comp = match c {
        "yaw" => 0,
        "pitch" => 1,
        _ => return None,
    };
    Some((vector, comp))
}

/// A key's degrees as one component of an accumulator.
fn accumulator(comp: usize, degrees: f32) -> i16 {
    let max = if comp == 0 { f32::from(YAW_MAX) } else { f32::from(PITCH_MAX) };
    (degrees / DEGREES_PER_UNIT).round().clamp(-max, max) as i16
}

/// The delta that takes `from` to `want` through the handler's yaw wrap,
/// or why none does.
fn delta_to(from: [i16; 2], want: [i16; 2]) -> Result<[i16; 2], String> {
    let pitch = want[1].wrapping_sub(from[1]);
    let w = i32::from(want[0]);
    for sum in [w, w + i32::from(YAW_MAX), w - i32::from(YAW_MAX)] {
        let yaw = sum.wrapping_sub(i32::from(from[0])) as i16;
        if wrap([from[0].wrapping_add(yaw), from[1].wrapping_add(pitch)]) == want {
            return Ok([yaw, pitch]);
        }
    }
    Err(format!("the angle {want:?} cannot be reached from {from:?} by a delta event"))
}

/// Delta events (type and payload) that take the accumulators `p` to
/// `want`, each vector once: vectors with the same target share an event,
/// as the handler copies the first masked vector's value to the rest.
fn corrections(p: &mut [[i16; 2]; 3], want: &[[i16; 2]; 3]) -> Result<Vec<(u8, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut done = [false; 3];
    for i in 0..3 {
        if done[i] || p[i] == want[i] {
            continue;
        }
        let mut mask = 1u8 << i;
        for j in i + 1..3 {
            if !done[j] && want[j] == want[i] {
                mask |= 1 << j;
                done[j] = true;
            }
        }
        let d = delta_to(p[i], want[i])?;
        for (j, a) in p.iter_mut().enumerate() {
            if mask & (1 << j) != 0 {
                *a = want[i];
            }
        }
        out.push(match (i8::try_from(d[0]), i8::try_from(d[1])) {
            (Ok(a), Ok(b)) => (BYTE_DELTA + mask, vec![a as u8, b as u8]),
            _ => {
                let mut v = d[0].to_le_bytes().to_vec();
                v.extend_from_slice(&d[1].to_le_bytes());
                (SHORT_DELTA + mask, v)
            }
        });
    }
    Ok(out)
}

fn added(kind: u8, payload: Vec<u8>) -> Ev {
    Ev { kind, delay: 0, head_len: 1, payload }
}

/// `items` with the absolute channel `abs` made to hold, at each tick, the
/// value the key edit wants (`dirty`) or the sample the stream already
/// has. The event that last set it in a tick is patched; a tick without
/// one gets an event after the tick's others (or, at tick 0, the initial
/// state is patched). Nothing else changes.
fn patch_absolute(
    stream: &Stream,
    abs: Abs,
    items: Vec<(u32, Ev)>,
    old: &[Sample],
    dirty: &[Option<f32>],
    ticks: u32,
) -> (Vec<u8>, Vec<(u32, Ev)>) {
    let (game, cv) = (stream.game, stream.control_version);
    let mut prologue = stream.prologue.clone();
    let mut raw = Raw::of(game, cv, &prologue);
    if ticks == 0 {
        // The one sample is the initial state.
        if let Some(v) = dirty[0] {
            let want = abs.key_value(v);
            if abs.read(&raw) != want {
                abs.set(&mut raw, want);
                abs.put(game, cv, &mut prologue, &raw);
            }
        }
        return (prologue, items);
    }
    let mut out: Vec<(u32, Ev)> = Vec::with_capacity(items.len() + 8);
    let mut i = 0;
    for t in 0..ticks {
        let mut last: Option<usize> = None;
        while let Some(it) = items.get(i).filter(|it| it.0 <= t) {
            raw.apply(it.1.kind, &it.1.payload);
            if it.1.kind == abs.event() {
                last = Some(out.len());
            }
            out.push(it.clone());
            i += 1;
        }
        let want = match dirty[t as usize] {
            Some(v) => abs.key_value(v),
            None => abs.of_sample(&old[t as usize]),
        };
        if abs.read(&raw) == want {
            continue;
        }
        abs.set(&mut raw, want);
        match last {
            Some(k) => out[k].1.payload = abs.payload(&raw),
            None if t == 0 => abs.put(game, cv, &mut prologue, &raw),
            None => out.push((t, added(abs.event(), abs.payload(&raw)))),
        }
    }
    out.extend(items[i..].iter().cloned());
    (prologue, out)
}

/// `items` with the angle channel (`vector`, `comp`) made to hold the
/// edit's value where it is `dirty` and the stream's own everywhere else.
/// Every original event stays; deltas are relative, so where the
/// accumulators the events reach differ from what the samples want, delta
/// events at the end of the tick take them there, one a vector (vectors
/// with the same target share one).
fn patch_angle(
    stream: &Stream,
    (vector, comp): (usize, usize),
    items: Vec<(u32, Ev)>,
    dirty: &[Option<f32>],
    ticks: u32,
) -> Result<Vec<(u32, Ev)>, String> {
    if ticks == 0 {
        return Err("an angle of a take with no ticks cannot be edited without rewriting its initial state".into());
    }
    let mut o = Raw::of(stream.game, stream.control_version, &stream.prologue).acc;
    let mut p = o;
    let mut out: Vec<(u32, Ev)> = Vec::with_capacity(items.len() + 8);
    let mut i = 0;
    for t in 0..ticks {
        while let Some(it) = items.get(i).filter(|it| it.0 <= t) {
            if let Some((mask, d)) = delta(it.1.kind, &it.1.payload) {
                step(&mut o, mask, d);
                step(&mut p, mask, d);
            }
            out.push(it.clone());
            i += 1;
        }
        let mut want = o;
        if let Some(v) = dirty[t as usize] {
            want[vector][comp] = accumulator(comp, v);
        }
        for (kind, payload) in corrections(&mut p, &want)? {
            out.push((t, added(kind, payload)));
        }
    }
    out.extend(items[i..].iter().cloned());
    Ok(out)
}

/// The stream of `prologue` and `items` (events with absolute ticks, in
/// order): delays are the gaps, each event keeps the delay form it had
/// where its delay is unchanged, and the bytes after the end are
/// `stream`'s.
fn assemble(stream: &Stream, prologue: Vec<u8>, items: Vec<(u32, Ev)>) -> Result<Vec<u8>, String> {
    let mut last = 0u32;
    let mut events = Vec::with_capacity(items.len());
    for (at, mut e) in items {
        let gap = at.checked_sub(last).ok_or("events out of order")?;
        e.delay = u16::try_from(gap).map_err(|_| "an event is more than 65535 ticks after the one before it")?;
        last = at;
        events.push(e);
    }
    let out = Stream {
        game: stream.game,
        control_version: stream.control_version,
        prologue,
        events,
        trailing: stream.trailing.clone(),
    };
    Ok(out.encode())
}

/// `original` with `channel`'s keys replaced, as a stream and its ticks.
///
/// Only the edited channel's values change, and only where the new keys
/// differ from the keys the stream reads as: a tick the edit leaves alone
/// keeps its exact value, not the channel's reduced line. The original's
/// events stay in their order at their absolute ticks (ties included),
/// with their delay forms, payloads, the end event and the bytes after it;
/// the initial state and the trailer are copied raw, bar the edited
/// channel's own field. A throttle, flags or slot edit patches the event
/// that set it in a tick (the other component and bits as the stream has
/// them), or adds one where the tick has none; an angle edit adds delta
/// events (see [`patch_angle`]). An edit that cannot be written this way
/// (an angle of a take of no ticks, a stream of another game or past
/// [`MAX_TICKS`], a gap the delays cannot hold) is refused. Keys that
/// leave every tick as it was give `original` back, byte for byte.
pub fn rewrite(
    game: Game,
    control_version: u8,
    original: &[u8],
    channel: &str,
    keys: Vec<Key>,
) -> Result<(Vec<u8>, u32), String> {
    halo2_only(game, control_version)?;
    if kind(channel).is_none() {
        return Err(format!("{channel:?} is not a recording channel"));
    }
    let stream = Stream::parse(game, control_version, original).map_err(|e| e.to_string())?;
    let ticks = stream.ticks();
    too_long(ticks)?;
    let items = timed(&stream);
    let old = samples_of(&stream, &items, ticks);
    let before = curves_of(&old);
    let mut after = before.clone();
    after.set_keys(channel, keys)?;
    let none = Channel { name: channel.to_owned(), keys: Vec::new() };
    let (a, b) = (before.channel(channel).unwrap_or(&none), after.channel(channel).unwrap_or(&none));
    let dirty: Vec<Option<f32>> = (0..old.len() as u32)
        .map(|t| {
            let (x, y) = (a.value_at(t as f32), b.value_at(t as f32));
            (x.to_bits() != y.to_bits()).then_some(y)
        })
        .collect();
    if dirty.iter().all(|d| d.is_none()) {
        return Ok((original.to_vec(), ticks));
    }
    let (prologue, items) = match (Abs::of(channel), angle_of(channel)) {
        (Some(abs), _) => patch_absolute(&stream, abs, items, &old, &dirty, ticks),
        (None, Some(angle)) => (stream.prologue.clone(), patch_angle(&stream, angle, items, &dirty, ticks)?),
        (None, None) => return Err(format!("{channel:?} is not a recording channel")),
    };
    Ok((assemble(&stream, prologue, items)?, ticks))
}

#[cfg(test)]
#[path = "recording_curves_tests.rs"]
mod tests;
