//! The screen flash a damage effect gives a local user
//! (docs/engine/sim-objects/damage-flash.md).
//!
//! Halo 2's damage feedback `0x00153d10` (`points::DAMAGE_FLASH`) picks one
//! of the damage effect's `player_responses` ([`pick`]) and takes three
//! things from it: that it exists, its duration and maximum intensity as a
//! gate (both above 0.05), and whether its duration is above 0.5. The rest
//! of the flash is its own constants (`0x153e14..0x153ed3`): colour alpha 1,
//! teal (0, 0.6, 0.8) on a shield or red (1, 0, 0) without, lighten at
//! priority medium, and either 0.8 s at 0.6 fading late (the response's
//! duration above 0.5 and the unit's word `+0x1fc` none) or 0.2 s shielded
//! and 0.3 s unshielded at 0.3, linear. It scales the intensity by the very
//! late transition of its scale argument and writes the tint by
//! `0x00154d70` ([`apply`]).
//!
//! A damage effect in another game's format (one that carries an engine
//! extension) shows its response as written instead: the hook around the
//! call (`sim_bridge::sim_objects`) puts the tint back as it was before it
//! ([`Tint::read`], [`Tint::write`]) and writes the picked response through
//! the same rule. The engine names no game: the test is the tag's own
//! extension word.

use guest_layout::memory::{GuestMemory, MemFault};

use crate::tick_phases::screen_shake::{BLOCK, PLAYERS, TIME};

/// The transition tables `0x0017ca10` reads, 1024 bytes a function
/// (linear, late, very late, early, very early, cosine, zero, one): table 1
/// is `x^0.5`, 2 `x^0.25`, 3 `x^2`, 4 `x^4`, 5 the cosine (the bytes the
/// image holds, `h1_sim::functions::map_table` builds the same).
pub const SHAPES: u32 = 0x0046_bd48;
/// The tint mode of each flash type (`i16`, none to tint); 0 draws nothing
/// (`0x00154d99`, `0x0015445b`).
pub const MODES: u32 = 0x0046_8cec;
/// The players' data (`[0x4e8c24] + 0x44`, `0x21c` a player, its unit at
/// `+0x2c`) and the objects' (`[0x4e0300] + 0x44`, 12 bytes a header, the
/// object at `+8`).
const PLAYER_DATA: u32 = guest_layout::global::PLAYERS.base;
const OBJECT_DATA: u32 = guest_layout::global::OBJECTS.base;
/// The unit's shield (`0x00153dac`).
const SHIELD: u32 = 0xf0;
/// The very late transition the scale argument goes through (`0x00153ee6`).
const VERY_LATE: u16 = 2;
const RECORDS: u32 = 0x30;
const RECORD: u32 = 0xa0;
/// The tint's words in a screen record (`0x00154da5`): type and priority,
/// duration in ticks (float), fade, intensity, colour ARGB.
const TINT: u32 = 0x18;
const TINT_TICKS: u32 = 0x7e;
const BITS: u32 = 0x88;

/// One player response's flash: `jpt!` `player_responses` `+0x0..+0x24`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Response {
    /// Shielded 0, unshielded 1, all 2.
    pub response_type: u16,
    /// None, lighten, darken, max, min, invert, tint.
    pub kind: u16,
    /// Low, medium, high.
    pub priority: u16,
    /// Seconds.
    pub duration: f32,
    /// The transition: linear, late, very late, early, very early, cosine,
    /// zero, one.
    pub fade: u16,
    pub intensity: f32,
    /// Float ARGB, alpha first.
    pub colour: [f32; 4],
}

impl Response {
    /// It flashes at all: a duration, an intensity and a type.
    pub fn flashes(&self) -> bool {
        self.duration > 0.0 && self.intensity > 0.0 && self.kind != 0
    }
}

/// The response Halo 2 picks for a hit (`0x00153dc3`): the first that is
/// not the other class's. `None` when there is none.
pub fn pick(responses: &[Response], shielded: bool) -> Option<&Response> {
    pick_index(responses, shielded).map(|i| &responses[i])
}

/// The index of the response [`pick`] picks.
pub fn pick_index(responses: &[Response], shielded: bool) -> Option<usize> {
    let other = if shielded { 1 } else { 0 };
    responses.iter().position(|r| r.response_type != other)
}

/// Local user `user`'s screen record.
pub fn screen(m: &dyn GuestMemory, user: u32) -> Result<u32, MemFault> {
    Ok(m.u32(BLOCK)?.wrapping_add(RECORDS + RECORD * user))
}

/// Whether local user `user`'s unit has shield above 0, as `0x00153d53..
/// 0x00153dc1` reads it; `None` with no player or no unit.
pub fn shielded(m: &dyn GuestMemory, user: u32) -> Result<Option<bool>, MemFault> {
    let Some(object) = unit_object(m, user)? else { return Ok(None) };
    Ok(Some(m.f32(object.wrapping_add(SHIELD))? > 0.0))
}

/// The very late transition of the feedback's scale argument, which the
/// peak is times (`0x00153ee6`).
pub fn scale_shape(m: &dyn GuestMemory, scale: f32) -> f32 {
    shape(m, VERY_LATE, scale)
}

/// The game's transition `fade` at `x` (0 to 1) from its table, as
/// `0x0017ca10` reads it, linear between bytes; linear for a function past
/// the eight or a table that does not read.
pub fn shape(m: &dyn GuestMemory, fade: u16, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if fade == 0 || fade > 7 {
        return x;
    }
    let table = SHAPES + (u32::from(fade) << 10);
    let scaled = x * 1023.0;
    let i = (scaled.floor() as u32).min(1023);
    let frac = scaled - i as f32;
    let byte = |k: u32| m.u8(table + k.min(1023)).ok().map(|b| f32::from(b) / 255.0);
    match (byte(i), byte(i + 1)) {
        (Some(a), Some(b)) => (a * (1.0 - frac) + b * frac).clamp(0.0, 1.0),
        _ => x,
    }
}

/// A screen record's tint as it stands: the eight words at `+0x18`, the
/// ticks left at `+0x7e` and bit 0 of `+0x88`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tint {
    pub words: [u32; 8],
    pub ticks: u16,
    pub on: bool,
}

impl Tint {
    pub fn read(m: &dyn GuestMemory, user: u32) -> Result<Tint, MemFault> {
        let at = screen(m, user)?;
        let mut words = [0; 8];
        for (i, w) in words.iter_mut().enumerate() {
            *w = m.u32(at.wrapping_add(TINT + 4 * i as u32))?;
        }
        Ok(Tint { words, ticks: m.u16(at.wrapping_add(TINT_TICKS))?, on: m.u8(at.wrapping_add(BITS))? & 1 != 0 })
    }

    /// Put the tint back; the record's other bits stay as they are (the
    /// camera impulse and shake the same call wrote).
    pub fn write(&self, m: &mut dyn GuestMemory, user: u32) -> Result<(), MemFault> {
        let at = screen(m, user)?;
        for (i, w) in self.words.iter().enumerate() {
            m.set_u32(at.wrapping_add(TINT + 4 * i as u32), *w)?;
        }
        m.set_u16(at.wrapping_add(TINT_TICKS), self.ticks)?;
        let bits = m.u8(at.wrapping_add(BITS))?;
        m.set_u8(at.wrapping_add(BITS), (bits & !1) | u8::from(self.on))
    }
}

/// Write response `r` as local user `user`'s flash at `scale` (the
/// feedback's scale argument), by `0x00154d70`'s rule: a flash of higher
/// priority keeps the screen while it has longer left than `r` lasts; a
/// type whose mode is 0 writes nothing. The duration becomes ticks, the
/// intensity is times the very late transition of `scale`. Answers whether
/// it wrote.
pub fn apply(m: &mut dyn GuestMemory, user: u32, r: &Response, scale: f32) -> Result<bool, MemFault> {
    if !r.flashes() || r.kind > 6 {
        return Ok(false);
    }
    let at = screen(m, user)?;
    let clock = m.u32(TIME)?;
    let rate = f32::from(m.u16(clock.wrapping_add(2))? as i16);
    let tick = m.f32(clock.wrapping_add(4))?;
    let priority = m.u16(at.wrapping_add(TINT + 2))? as i16;
    if priority > r.priority as i16 {
        let left = f32::from(m.u16(at.wrapping_add(TINT_TICKS))? as i16) * tick;
        if left > r.duration {
            return Ok(false);
        }
    }
    if m.u16(MODES + 2 * u32::from(r.kind))? == 0 {
        return Ok(false);
    }
    let ticks = rate * r.duration;
    let intensity = r.intensity * scale_shape(m, scale);
    let words = [
        u32::from(r.kind) | u32::from(r.priority) << 16,
        ticks.to_bits(),
        u32::from(r.fade),
        intensity.to_bits(),
        r.colour[0].to_bits(),
        r.colour[1].to_bits(),
        r.colour[2].to_bits(),
        r.colour[3].to_bits(),
    ];
    Tint { words, ticks: ticks as i16 as u16, on: true }.write(m, user)?;
    Ok(true)
}

/// A local user's flash as the frame reads it (`0x00154430`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Showing {
    pub kind: u16,
    pub priority: u16,
    pub fade: u16,
    /// The intensity written (the response's, times the scale's transition).
    pub peak: f32,
    /// Float ARGB.
    pub colour: [f32; 4],
    pub ticks_left: i16,
    pub duration_ticks: f32,
    pub seconds_left: f32,
    /// What this frame draws: `peak` times the fade's transition of the
    /// ticks left over the duration, within 0 and 1.
    pub intensity: f32,
}

/// Local user `user`'s flash now, or `None` when the record shows none
/// (no ticks left and bit 0 clear, as `0x0015443f` tests).
pub fn showing(m: &dyn GuestMemory, user: u32) -> Result<Option<Showing>, MemFault> {
    let t = Tint::read(m, user)?;
    let left = t.ticks as i16;
    if left <= 0 && !t.on {
        return Ok(None);
    }
    let f = |i: usize| f32::from_bits(t.words[i]);
    let (kind, priority, fade) = (t.words[0] as u16, (t.words[0] >> 16) as u16, t.words[2] as u16);
    let (duration_ticks, peak) = (f(1), f(3));
    let raw = if duration_ticks > 0.0 { shape(m, fade, f32::from(left) / duration_ticks) * peak } else { peak };
    let tick = m.f32(m.u32(TIME)?.wrapping_add(4))?;
    Ok(Some(Showing {
        kind,
        priority,
        fade,
        peak,
        colour: [f(4), f(5), f(6), f(7)],
        ticks_left: left,
        duration_ticks,
        seconds_left: f32::from(left.max(0)) * tick,
        intensity: if raw > 0.0 { raw.min(1.0) } else { 0.0 },
    }))
}


/// The unit's seat word (`0x00153e7d`, `guest_layout::unit` `SEAT`): none
/// (`0xffff`) on foot.
const SEAT: u32 = 0x1fc;
/// The view context's fade words (`0x00485600 + 0x270`): mode, fraction,
/// colour ARGB, as the frame's fade `0x00040890` reads them.
pub const FADE_DRAWN: u32 = 0x0048_5870;

/// Local user `user`'s unit object, as `0x00153d53..0x00153da8` reads it;
/// `None` with no player or no unit.
fn unit_object(m: &dyn GuestMemory, user: u32) -> Result<Option<u32>, MemFault> {
    let player = m.u32(m.u32(PLAYERS)?.wrapping_add(0xc + 4 * user))?;
    if player == u32::MAX {
        return Ok(None);
    }
    let players = m.u32(m.u32(PLAYER_DATA)?.wrapping_add(0x44))?;
    let unit = m.u32(players.wrapping_add((player & 0xffff) * 0x21c + 0x2c))?;
    if unit == u32::MAX {
        return Ok(None);
    }
    let objects = m.u32(m.u32(OBJECT_DATA)?.wrapping_add(0x44))?;
    Ok(Some(m.u32(objects.wrapping_add((unit & 0xffff) * 12 + 8))?))
}

/// The game tick (`[0x00510c54] + 8`).
pub fn now(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    m.u32(m.u32(TIME)?.wrapping_add(8))
}

/// Whether local user `user`'s unit sits in no seat (`+0x1fc` none).
pub fn on_foot(m: &dyn GuestMemory, user: u32) -> Result<Option<bool>, MemFault> {
    let Some(object) = unit_object(m, user)? else { return Ok(None) };
    Ok(Some(m.u16(object.wrapping_add(SEAT))? == 0xffff))
}

/// Which flash Halo 2's feedback writes for a picked response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// No response is the hit's class: no flash, no rumble.
    NoResponse,
    /// The response's duration or intensity is at most 0.05: no flash.
    Gated,
    /// The response lasts over 0.5 s and the unit is on foot: 0.8 s at 0.6,
    /// fade 1 (`0x00153e87`).
    Long,
    /// Otherwise: 0.2 s shielded, 0.3 s unshielded, at 0.3, linear
    /// (`0x00153e9f`).
    Short,
    /// A converted effect's response as its tag writes it (the hook).
    Own,
}

impl Path {
    pub fn name(self) -> &'static str {
        match self {
            Path::NoResponse => "no response",
            Path::Gated => "gated",
            Path::Long => "long",
            Path::Short => "short",
            Path::Own => "own",
        }
    }
}

/// The gate both the duration and the intensity must pass (`0x0045dc1c`).
const GATE: f32 = 0.05;
/// Over this duration the long flash is taken (`0x0045dbbc`).
const LONG_OVER: f32 = 0.5;

/// Halo 2's own flash for response `r` (`0x00153df0..0x00153ed3`), before
/// the scale: the path and the flash it writes, `None` past the gate.
pub fn preset(r: &Response, shielded: bool, on_foot: bool) -> (Path, Option<Response>) {
    if !(r.duration > GATE && r.intensity > GATE) {
        return (Path::Gated, None);
    }
    // Colour alpha 1 (`0x0045dbc0`); teal (0, 0.6, 0.8) or red (1, 0, 0).
    let colour = if shielded { [1.0, 0.0, 0.6, 0.8] } else { [1.0, 1.0, 0.0, 0.0] };
    let base = Response { response_type: r.response_type, kind: 1, priority: 1, colour, ..*r };
    if r.duration > LONG_OVER && on_foot {
        return (Path::Long, Some(Response { duration: 0.8, intensity: 0.6, fade: 1, ..base }));
    }
    let duration = if shielded { 0.2 } else { 0.3 };
    (Path::Short, Some(Response { duration, intensity: 0.3, fade: 0, ..base }))
}

/// One call of the feedback as the hook saw it, for the agent's read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feedback {
    /// The game tick it ran on.
    pub tick: u32,
    /// The `jpt!` datum.
    pub effect: u32,
    /// The scale argument, and its very late transition the peak is times.
    pub scale: f32,
    pub scale_shape: f32,
    pub shielded: bool,
    pub on_foot: bool,
    /// The index of the picked response, and its own duration.
    pub response: Option<usize>,
    pub response_duration: f32,
    pub path: Path,
    /// The flash the path writes, before the scale; `None` for none.
    pub flash: Option<Response>,
    /// Whether the tint took it (`0x00154d70`'s priority rule).
    pub written: bool,
}

static LAST: std::sync::Mutex<[Option<Feedback>; 4]> = std::sync::Mutex::new([None; 4]);

/// Keep `f` as local user `user`'s last feedback.
pub fn remember(user: u32, f: Feedback) {
    if let Some(slot) = LAST.lock().unwrap_or_else(|e| e.into_inner()).get_mut(user as usize) {
        *slot = Some(f);
    }
}

/// Local user `user`'s last feedback, if any.
pub fn last(user: u32) -> Option<Feedback> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).get(user as usize).copied().flatten()
}

/// What a lighten flash puts on screen at `intensity`, as the fade
/// `0x00040890` draws mode 1: the colour times the intensity is the
/// constant (`0x00131e50`), blended source one, dest one less source alpha
/// (`0x000409b2`). So `cover` (colour alpha times intensity) is how much of
/// the scene is covered and `added` (each colour channel times intensity) is
/// what is added over it: pixel = `added + scene * (1 - cover)`.
pub fn lighten(colour: [f32; 4], intensity: f32) -> (f32, [f32; 3]) {
    (colour[0] * intensity, [colour[1] * intensity, colour[2] * intensity, colour[3] * intensity])
}

/// The fade words the last view's frame drew from (`0x00485870`): mode,
/// fraction and colour; `None` for mode 0.
pub fn fade_drawn(m: &dyn GuestMemory) -> Result<Option<(u32, f32, [f32; 4])>, MemFault> {
    let mode = m.u32(FADE_DRAWN)?;
    if mode == 0 {
        return Ok(None);
    }
    let f = |k: u32| m.f32(FADE_DRAWN + 4 * k);
    Ok(Some((mode, f(1)?, [f(2)?, f(3)?, f(4)?, f(5)?])))
}
#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn response(response_type: u16) -> Response {
        Response { response_type, kind: 1, priority: 1, duration: 0.4, fade: 3, intensity: 0.8, colour: [0.0, 1.0, 1.0, 1.0] }
    }

    #[test]
    fn a_hit_takes_the_first_response_that_is_not_the_other_class() {
        let (s, u, a) = (response(0), response(1), response(2));
        assert_eq!(pick(&[u, s], true), Some(&s));
        assert_eq!(pick(&[u, s], false), Some(&u));
        assert_eq!(pick(&[a, s], false), Some(&a), "all serves both");
        assert_eq!(pick(&[u], true), None);
    }

    const SCREENS: u32 = 0x0100_0000;
    const CLOCK: u32 = 0x0200_0000;

    fn guest() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put(BLOCK, &SCREENS.to_le_bytes());
        m.put(TIME, &CLOCK.to_le_bytes());
        m.put(CLOCK + 2, &30u16.to_le_bytes());
        m.put(CLOCK + 4, &(1.0f32 / 30.0).to_le_bytes());
        m.put(SCREENS, &[0; 0x30 + 0xa0]);
        // Lighten's mode; the very late table at 1 for the top byte.
        m.put(MODES, &[0, 0, 1, 0]);
        m.put(SHAPES + (2 << 10) + 1023, &[255]);
        m
    }

    #[test]
    fn a_response_is_written_in_ticks_and_a_stronger_flash_with_longer_left_keeps_the_screen() {
        let mut m = guest();
        let r = response(0);
        assert!(apply(&mut m, 0, &r, 1.0).unwrap());
        let t = Tint::read(&m, 0).unwrap();
        assert_eq!(t.ticks, 12);
        assert!(t.on);
        assert_eq!(f32::from_bits(t.words[1]), 12.0);
        assert_eq!(f32::from_bits(t.words[3]), 0.8);
        assert_eq!(t.words[4..], [0.0f32, 1.0, 1.0, 1.0].map(f32::to_bits));
        let s = showing(&m, 0).unwrap().unwrap();
        assert!((s.seconds_left - 0.4).abs() < 1e-6);
        // A high-priority flash with 1 s left stays.
        let high = Tint { words: [1 | 2 << 16, 30f32.to_bits(), 0, 0.5f32.to_bits(), 0, 0, 0, 0], ticks: 30, on: true };
        high.write(&mut m, 0).unwrap();
        assert!(!apply(&mut m, 0, &r, 1.0).unwrap());
        assert_eq!(Tint::read(&m, 0).unwrap(), high);
        // No intensity: nothing.
        assert!(!apply(&mut m, 0, &Response { intensity: 0.0, ..r }, 1.0).unwrap());
    }

    /// Table `k` of `0x0046bd48` as the image holds it: `x^p` in bytes.
    fn table(m: &mut FakeGuest, k: u32, p: f64) {
        let bytes: Vec<u8> = (0..1024).map(|i| ((i as f64 / 1023.0).powf(p) * 255.0) as u8).collect();
        m.put(SHAPES + (k << 10), &bytes);
    }

    /// Halo 2's battle rifle bullet on an unshielded Spartan on foot: the
    /// unshielded response lasts 0.75 s (over 0.5), so the long flash, 0.8 s
    /// at 0.6 with fade 1 (`x^0.5` of the ticks left), alpha 1 red. A
    /// bullet's scale is 1 (the packet's `+0x54` and `+0x5c`, 1.0 from
    /// `0x000d6660`), whose very late transition is 1. Drawn by lighten, the
    /// cover is the intensity: 60% of the scene at the hit.
    #[test]
    fn a_battle_rifle_hit_without_shields_covers_60_percent_of_the_screen_in_red() {
        let unshielded = Response { response_type: 1, kind: 1, priority: 2, duration: 0.75, fade: 0, intensity: 0.5, colour: [0.25, 0.25, 0.0, 0.0] };
        let shielded = Response { response_type: 0, duration: 0.5, priority: 1, colour: [0.25, 0.0, 0.5, 0.75], ..unshielded };
        let (path, flash) = preset(&unshielded, false, true);
        assert_eq!(path, Path::Long);
        let flash = flash.unwrap();
        assert_eq!((flash.duration, flash.intensity, flash.fade, flash.colour), (0.8, 0.6, 1, [1.0, 1.0, 0.0, 0.0]));
        assert_eq!(preset(&unshielded, false, false).0, Path::Short, "seated: the short flash");
        let (path, teal) = preset(&shielded, true, true);
        assert_eq!(path, Path::Short, "0.5 s is not over 0.5");
        let teal = teal.unwrap();
        assert_eq!((teal.duration, teal.intensity, teal.fade, teal.colour), (0.2, 0.3, 0, [1.0, 0.0, 0.6, 0.8]));
        assert_eq!(preset(&Response { intensity: 0.05, ..shielded }, true, true), (Path::Gated, None));

        let mut m = guest();
        table(&mut m, 1, 0.5);
        table(&mut m, 2, 0.25);
        assert!((scale_shape(&m, 1.0) - 1.0).abs() < 1e-6);
        assert!(apply(&mut m, 0, &flash, 1.0).unwrap());
        let at = screen(&m, 0).unwrap();
        let cover = |m: &mut FakeGuest, left: u16| {
            m.put(at + TINT_TICKS, &left.to_le_bytes());
            let s = showing(&*m, 0).unwrap().unwrap();
            assert_eq!(s.duration_ticks, 24.0);
            let (cover, added) = lighten(s.colour, s.intensity);
            assert_eq!(added, [cover, 0.0, 0.0]);
            cover
        };
        for (left, want) in [(24, 0.6), (18, 0.518), (12, 0.424), (6, 0.299), (1, 0.12)] {
            let c = cover(&mut m, left);
            assert!((c - want).abs() < 0.005, "{left} ticks left: {c}, not {want}");
        }
    }
    #[test]
    fn putting_the_tint_back_keeps_the_records_other_bits() {
        let mut m = guest();
        let at = screen(&m, 0).unwrap();
        m.put(at + BITS, &[0b110]);
        let before = Tint::read(&m, 0).unwrap();
        apply(&mut m, 0, &response(0), 1.0).unwrap();
        before.write(&mut m, 0).unwrap();
        assert_eq!(m.u8(at + BITS).unwrap(), 0b110);
        assert_eq!(Tint::read(&m, 0).unwrap(), before);
        assert!(showing(&m, 0).unwrap().is_none());
    }
}
