//! The flare draw pass `0x0002df00`'s walk in Rust (docs/engine/engine/render-loop.md,
//! "Flare draw pass"): the reflections of the visible lenses and then the
//! late glows, made from guest memory with no guest call.
//!
//! | Retail | Here |
//! |---|---|
//! | the late list's reset `0x0002e197` | [`pass`]: the count and flag cleared |
//! | the walker `0x00020bb0(view, 0xf, 0, 0, 0, 0x0002e9e0)`'s draw arm: its gates, then the active entries of the view in classes 0 to 3 | [`walk`], from `scene_extract::flares::walk_frame` and `Entry` |
//! | the callback `0x0002e9e0(entry, payload)` and its set-up `0x0002e3f0`, `0x00020d80`, `0x0002f2d0` | [`callback`] with [`linked_visibility`] and [`spin`] |
//! | its reflection loop, to the billboard call `0x0002f247` | one [`crate::native_billboards::reflection_billboard`] a reflection |
//! | the late list's append `0x0002f260` | [`Walked::late`], written back by [`pass`] |
//! | the late-glow loop `0x0002e1a8` to `0x0002e1d7` | [`pass`]'s last loop, one `native_flare_draw::late_glow` an entry |
//!
//! The pass runs at the end of the view's post (slot 13), so its
//! reflections are the view's late ribbon items and its glows the view's
//! last draws before the overlay. Its arithmetic keeps the guest's order
//! (SSE in `f32`, the x87 parts in `f64`).
//!
//! A reflection whose bitmap cannot be registered (`bitmap_decode`,
//! `bitmap_tag`, `no_host`, `no_view`, ...) is a draw gap: it is skipped,
//! logged once per bitmap with its tag name and datum
//! ([`skip_reflection`]), and the rest of the pass draws. A pass this
//! cannot make at all is a gap too (`one_frame: flare pass: <cause>`,
//! `crate::gap::refusal`): `function` (the tag function evaluator
//! refuses). `unread` (a word of the lens, the entry or the camera does
//! not read) and `unwritable` are guest memory faults and stop.

use engine::light_constants::Fpu;
use engine::screen_effects::{function_at, property_at};
use frame_scene::effect::Billboard;
use guest_layout::memory::GuestMemory;
use scene_extract::GuestRead;
use scene_extract::flares::{self as fl, Entry};
use sim_bridge::sim_sound::lifecycle::crc_update;
use tags::effects::function::{Function, FunctionType};

use crate::native_billboards::{ReflectionFrame, push, reflection_billboard};

type Cause = &'static str;

/// The class mask the draw pass walks (`0x0002e18c`..`0x0002e194`).
const CLASSES: u32 = 0xf;
/// The late list's flag byte (`0x0002e197`), which the callback sets with
/// its blend state; nothing reads it once the callback is Rust.
const LATE_FLAG: u32 = 0x004c_19c0;
/// The byte the callback sets once the late list is full (`0x0002f2b7`).
const LATE_OVERFLOW: u32 = 0x0055_e6c6;
/// The game time record (`[0x00510c54]`): the byte at `+0` enables, `+4`
/// is the seconds a tick, `+8` the tick.
const GAME_TIME: u32 = 0x0051_0c54;
/// The view camera's position; the forward vector is
/// [`fl::CAMERA_FORWARD`] and the basis vectors follow [`BASIS`].
const CAMERA: u32 = 0x004b_9da0;
/// Three vectors of three floats: `q`, `r` and `s`, the camera's axes the
/// reflection's spin is measured on (`0x0002f2d0`).
const BASIS: u32 = 0x004b_9e4c;
/// The scale of a visibility byte.
pub const VISIBILITY_SCALE: u32 = 0x0052_34c8;
/// A pointer to the colour a lens without a tint uses (three floats at
/// `+4`).
const DEFAULT_TINT: u32 = 0x0046_86cc;

/// The `.rdata` constants the callback reads.
mod k {
    pub const INV_255: u32 = 0x0045_dbb4;
    pub const HALF: u32 = 0x0045_dbbc;
    pub const DEGREES: u32 = 0x0045_dc54;
    pub const PI: u32 = 0x0045_dddc;
    pub const INV_256: u32 = 0x0045_dfa0;
    pub const INV_PI: u32 = 0x0045_df80;
}

/// Guest memory, read only.
struct Rd<'a>(&'a dyn GuestMemory);

impl Rd<'_> {
    fn u8(&self, a: u32) -> Result<u8, Cause> {
        self.0.u8(a).map_err(|_| "unread")
    }

    fn u16(&self, a: u32) -> Result<u16, Cause> {
        self.0.u16(a).map_err(|_| "unread")
    }

    fn u32(&self, a: u32) -> Result<u32, Cause> {
        self.0.u32(a).map_err(|_| "unread")
    }

    fn f32(&self, a: u32) -> Result<f32, Cause> {
        self.u32(a).map(f32::from_bits)
    }

    fn three(&self, a: u32) -> Result<[f32; 3], Cause> {
        Ok([self.f32(a)?, self.f32(a.wrapping_add(4))?, self.f32(a.wrapping_add(8))?])
    }
}

impl GuestRead for Rd<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// What the callbacks read besides the lens and the entry.
struct Env {
    one: f32,
    two: f32,
    half: f32,
    inv_255: f32,
    direction: f32,
    degrees: f32,
    pi: f32,
    inv_256: f32,
    inv_pi: f32,
    visibility: f32,
    camera: [f32; 3],
    forward: [f32; 3],
    q: [f32; 3],
    r: [f32; 3],
    s: [f32; 3],
    /// The seconds the flares' functions run on (`0x0002e9fe`).
    time: f32,
    fp: Fpu,
}

impl Env {
    fn read(m: &Rd, fp: Fpu) -> Result<Self, Cause> {
        let clock = m.u32(GAME_TIME)?;
        let time = if clock != 0 && m.u8(clock)? != 0 {
            m.u32(clock.wrapping_add(8))? as i32 as f32 * m.f32(clock.wrapping_add(4))?
        } else {
            0.0
        };
        Ok(Self {
            one: m.f32(fl::k::ONE)?,
            two: m.f32(fl::k::TWO)?,
            half: m.f32(k::HALF)?,
            inv_255: m.f32(k::INV_255)?,
            direction: m.f32(fl::k::DIRECTION)?,
            degrees: m.f32(k::DEGREES)?,
            pi: m.f32(k::PI)?,
            inv_256: m.f32(k::INV_256)?,
            inv_pi: m.f32(k::INV_PI)?,
            visibility: m.f32(VISIBILITY_SCALE)?,
            camera: m.three(CAMERA)?,
            forward: m.three(fl::CAMERA_FORWARD)?,
            q: m.three(BASIS)?,
            r: m.three(BASIS + 12)?,
            s: m.three(BASIS + 24)?,
            time,
            fp,
        })
    }
}

/// What a walk made: the reflections in draw order and the late list's
/// entries (a lens datum and a position).
#[derive(Debug, Default)]
pub struct Walked {
    pub reflections: Vec<Billboard>,
    pub late: Vec<(u32, [f32; 3])>,
    /// A lens wanted a fifth late entry.
    pub overflow: bool,
    /// The view's active entries the callback was given.
    pub lenses: u32,
    /// What the callback made of each entry, in walk order (`render.flares`).
    pub entries: Vec<EntryWalk>,
}

/// One reflection the callback made: its index in the lens's list and what
/// it drew with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReflectionMade {
    pub index: u32,
    pub brightness: f32,
    pub radius: f32,
    pub colour: [f32; 3],
}

/// What the callback made of one entry (`render.flares`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntryWalk {
    pub index: u32,
    pub datum: u32,
    pub point: [f32; 3],
    /// Where the callback returned with nothing drawn: `no_lens` (no
    /// datum), `no_reflections` (the lens lists none), `hidden` (its
    /// visibility, with its linked entry's, is 0). `None`: it reached the
    /// reflections.
    pub stopped: Option<&'static str>,
    /// `0x00020d80`'s visibility, its linked entry's folded in (1 for a
    /// lens flagged `2` or an untracked entry).
    pub visibility: f32,
    /// The entry's own visibility.
    pub own: f32,
    /// The brightness the reflections scale: the payload's alpha, the
    /// angle and distance fades, the visibility and the lens's function.
    pub brightness: f32,
    pub reflections: Vec<ReflectionMade>,
    /// Reflections the loop passed over (no brightness or no size).
    pub skipped: u32,
    /// The entry went on the late list (a glowing lens).
    pub late: bool,
}

/// The last pass of a view: its frame and what each entry made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LastWalk {
    pub view: u32,
    pub frame: u32,
    pub entries: Vec<EntryWalk>,
}

static LAST: std::sync::Mutex<[Option<LastWalk>; 4]> = std::sync::Mutex::new([None, None, None, None]);

/// The last pass that walked `view` (`render.flares`).
pub fn last_walk(view: u32) -> Option<LastWalk> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).get(view as usize).cloned().flatten()
}

/// The passes' counts since the start, for `render.stats`'
/// `effects.flares`: passes walked, the active entries of their views
/// (`lenses`) and the reflections made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassStats {
    pub passes: u64,
    pub lenses: u64,
    pub reflections: u64,
}

static STATS: std::sync::Mutex<PassStats> = std::sync::Mutex::new(PassStats { passes: 0, lenses: 0, reflections: 0 });

/// The passes' counts since the start (`render.stats`).
pub fn stats() -> PassStats {
    *STATS.lock().unwrap_or_else(|e| e.into_inner())
}

fn clamp01(v: f32) -> f32 {
    if 0.0 > v {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// `0x00131bb0`: a packed colour's red, green and blue over 255.
fn unpack(colour: u32, inv_255: f32) -> [f32; 3] {
    [(colour >> 16) & 0xff, (colour >> 8) & 0xff, colour & 0xff].map(|c| c as f32 * inv_255)
}

/// `0x00020d80(entry, 0)`: the entry's visibility, times its linked
/// entry's (the one `flags >> 7 & 0x1ff` names) when that is an active
/// entry of the same view. 1 for an entry that is not tracked.
fn linked_visibility(m: &Rd, env: &Env, entry: &Entry) -> Result<f32, Cause> {
    if entry.flags & 3 != 3 {
        return Ok(env.one);
    }
    let v = clamp01(f32::from(entry.byte()) * env.visibility);
    let index = (entry.flags >> 7) & 0x1ff;
    if index == 0x1ff || index > m.u32(fl::COUNT)?.wrapping_sub(1) {
        return Ok(v);
    }
    let linked = Entry::read(m, index).ok_or("unread")?;
    if linked.flags & 0xff80 != 0xff80
        || (linked.head ^ entry.head) & 6 != 0
        || linked.flags & 3 != 3
    {
        return Ok(v);
    }
    Ok(clamp01(f32::from(linked.byte()) * env.visibility) * v)
}

/// `0x0002f2d0(&direction, &point, mode, scale)`: the angle a lens turns
/// by, from the camera's axes. Mode 0 and the modes above 4 give 0.
fn spin(env: &Env, mode: i32, v: [f32; 3], p: [f32; 3], scale: f32) -> f32 {
    let (q, s, f) = (env.q, env.s, env.forward);
    // The cross product chain of modes 1 and 3: c = v x q, d = c x v.
    let chain = || {
        let c0 = v[1] * q[2] - v[2] * q[1];
        let c1 = v[2] * q[0] - v[0] * q[2];
        let c2 = v[0] * q[1] - v[1] * q[0];
        let d2 = v[1] * c0 - v[0] * c1;
        let d1 = v[0] * c2 - v[2] * c0;
        let d0 = v[2] * c1 - v[1] * c2;
        [d0, d1, d2]
    };
    let to_point = [p[0] - env.camera[0], p[1] - env.camera[1], p[2] - env.camera[2]];
    // `(x, y)` of the final arc tangent: `atan2(x, y)`.
    let (x, y) = match mode {
        1 | 3 => {
            let [d0, d1, d2] = chain();
            let w = if mode == 1 { f } else { to_point };
            let x = w[1] * d1 + w[2] * d2 + d0 * w[0];
            let y = v[2] * w[2] + v[1] * w[1] + v[0] * w[0];
            (x, 0.0 - y)
        }
        2 | 4 => {
            let a = if mode == 2 { [0.0 - v[0], 0.0 - v[1], 0.0 - v[2]] } else { to_point };
            let x = q[2] * a[2] + q[1] * a[1] + q[0] * a[0];
            let y = s[2] * a[2] + s[1] * a[1] + s[0] * a[0];
            (x, 0.0 - y)
        }
        _ => return 0.0,
    };
    if x == 0.0 {
        return 0.0;
    }
    // `fpatan`, then `fmul scale`, `fmul 1/pi`, one rounding to `f32`.
    ((f64::from(x).atan2(f64::from(y)) * f64::from(scale)) * f64::from(env.inv_pi)) as f32
}

/// `0x0013be80`: the colour of the function behind `reference` at `t`, as
/// three floats; the default tint for an empty reference.
fn tint_function(m: &Rd, env: &Env, reference: u32, t: f32) -> Result<[f32; 3], Cause> {
    let value = function_at(m.0, env.fp.mxcsr, env.fp.x87_control, reference, t).map_err(|_| "function")?;
    let data = m.u32(reference.wrapping_add(4))?;
    if data == 0 || m.u32(reference)? as i32 <= 0 {
        return m.three(m.u32(DEFAULT_TINT)?.wrapping_add(4));
    }
    let mut unknown_0c = [0u8; 8];
    for (i, b) in unknown_0c.iter_mut().enumerate() {
        *b = m.u8(data.wrapping_add(0xc + i as u32))?;
    }
    let function = Function {
        kind: FunctionType::from_byte(m.u8(data)?),
        flags: m.u8(data.wrapping_add(1))?,
        sub_types: [m.u8(data.wrapping_add(2))?, m.u8(data.wrapping_add(3))?],
        range: [m.f32(data.wrapping_add(4))?, m.f32(data.wrapping_add(8))?],
        unknown_0c,
        payload: Vec::new(),
    };
    Ok(unpack(function.output_colour(value) & 0x00ff_ffff, env.inv_255))
}

/// `0x0002e9e0(entry, payload)`: the entry's reflections and late glow.
/// `Ok` with nothing added where the callback returns without drawing.
fn callback(m: &Rd, env: &Env, entry: &Entry, out: &mut Walked) -> Result<(), Cause> {
    let mut made = EntryWalk { index: entry.index, ..EntryWalk::default() };
    let r = made_by(m, env, entry, &mut made, out);
    out.entries.push(made);
    r
}

fn made_by(m: &Rd, env: &Env, entry: &Entry, made: &mut EntryWalk, out: &mut Walked) -> Result<(), Cause> {
    let payload = entry.payload();
    // `0x0002e3f0`: the datum, the point, the direction and the colours.
    let datum = m.u32(payload)?;
    made.datum = datum;
    if datum == u32::MAX {
        made.stopped = Some("no_lens");
        return Ok(());
    }
    let tag = m.u32(m.u32(fl::TAGS)?.wrapping_add((datum & 0xffff) * 16).wrapping_add(8))?;
    let point = m.three(payload.wrapping_add(4))?;
    made.point = point;
    let mut direction = [0.0; 3];
    for (i, d) in direction.iter_mut().enumerate() {
        *d = f32::from(m.u8(payload.wrapping_add(0x10 + i as u32))?) * env.direction - env.one;
    }
    let byte = |o: u32| -> Result<f32, Cause> { Ok(f32::from(m.u8(payload.wrapping_add(o))?) * env.inv_255) };
    let tag_flags = m.u8(tag.wrapping_add(0x28))?;
    // A lens flagged `0x40` takes the default tint and the payload's float
    // as its size scale; the others the payload's colour.
    let (base, alpha, scale, size_scale) = if tag_flags & 0x40 != 0 {
        (
            m.three(m.u32(DEFAULT_TINT)?.wrapping_add(4))?,
            byte(0x13)?,
            env.one,
            m.f32(payload.wrapping_add(0x14))?,
        )
    } else {
        (
            unpack(m.u32(payload.wrapping_add(0x14))? & 0x00ff_ffff, env.inv_255),
            byte(0x17)?,
            byte(0x13)?,
            env.one,
        )
    };

    let count = m.u32(tag.wrapping_add(0x40))? as i32;
    let mut own = env.one;
    if entry.flags & 3 == 3 {
        own = clamp01(f32::from(entry.byte()) * env.visibility);
    }
    made.own = own;
    if count <= 0 {
        made.stopped = Some("no_reflections");
        return Ok(());
    }
    let mut visibility = env.one;
    if tag_flags & 2 == 0 {
        visibility = linked_visibility(m, env, entry)?;
        made.visibility = visibility;
        if !(visibility > 0.0) {
            made.stopped = Some("hidden");
            return Ok(());
        }
    }
    made.visibility = visibility;

    // The flare against the camera.
    let d = [point[0] - env.camera[0], point[1] - env.camera[1], point[2] - env.camera[2]];
    let f = env.forward;
    let dot = f[1] * d[1] + d[0] * f[0] + d[2] * f[2];
    let axis = [
        (f[0] * dot - d[0]) * env.two,
        (f[1] * dot - d[1]) * env.two,
        (f[2] * dot - d[2]) * env.two,
    ];
    let mut along_view = env.one;
    let (near, far) = (m.f32(tag.wrapping_add(0x18))?, m.f32(tag.wrapping_add(0x1c))?);
    if near != far {
        along_view = clamp01((dot - far) / (near - far));
    }
    let mut fade = along_view;
    let (wide, narrow) = (m.f32(tag.wrapping_add(8))?, m.f32(tag.wrapping_add(0xc))?);
    if wide != narrow {
        let inverse = env.one / (wide - narrow);
        let toward = direction[1] * d[1] + direction[0] * d[0] + direction[2] * d[2];
        let w = (0.0 - narrow * inverse) - toward * inverse;
        fade = clamp01(w) * along_view;
    }
    let seen = clamp01(alpha) * fade;
    let own_bright = own * seen;
    let mut bright = seen * visibility;

    // The phase: a lens that is not locked to the clock starts at its own
    // offset (a CRC of its entry's address).
    let mut t = env.time;
    if m.u8(tag.wrapping_add(0x48))? & 1 == 0 {
        let crc = crc_update(u32::MAX, &(fl::entry_addr(entry.index) >> 5).to_le_bytes());
        let b0 = f64::from(crc & 0xff);
        let b1 = f64::from((crc >> 8) & 0xff);
        t = ((b0 * f64::from(env.inv_256) + f64::from(t)) + b1) as f32;
    }
    if m.u32(tag.wrapping_add(0x4c))? as i32 > 0 {
        let r = m.u32(tag.wrapping_add(0x50))?;
        let v = property_at(m.0, env.fp.mxcsr, env.fp.x87_control, r, t).map_err(|_| "function")?;
        bright *= v;
    }
    made.brightness = bright;

    if bright > 0.0 {
        let mode = i32::from(m.u16(tag.wrapping_add(0x2c))? as i16);
        let mut spin_angle = spin(env, mode, direction, point, m.f32(tag.wrapping_add(0x30))?);
        // The angle of the flare on the camera's right and up.
        let (q, r) = (env.q, env.r);
        let u = f64::from(q[1] * d[1]) + f64::from(d[0] * q[0]) + f64::from(d[2] * q[2]);
        let v = f64::from(r[1] * d[1]) + f64::from(d[0] * r[0]) + f64::from(d[2] * r[2]);
        let turn = u.atan2(v) as f32;
        let mut tint = [env.one; 3];
        if m.u32(tag.wrapping_add(0x54))? as i32 > 0 {
            tint = tint_function(m, env, m.u32(tag.wrapping_add(0x58))?, t)?;
        }
        if m.u32(tag.wrapping_add(0x5c))? as i32 > 0 {
            let r = m.u32(tag.wrapping_add(0x60))?;
            let v = property_at(m.0, env.fp.mxcsr, env.fp.x87_control, r, t).map_err(|_| "function")?;
            spin_angle += v * env.pi;
        }

        let list = m.u32(tag.wrapping_add(0x44))?;
        for i in 0..count as u32 {
            // `flare.skip`: a reflection left out to isolate it live.
            if native_render::flare_debug::skips(i) {
                continue;
            }
            let at = list.wrapping_add(48 * i);
            let g = |o: u32| m.f32(at.wrapping_add(o));
            let shade = clamp01((g(0x1c)? - g(0x18)?) * scale + g(0x18)?);
            let size = ((g(0x14)? - g(0x10)?) * scale + g(0x10)?) * size_scale;
            let flags = m.u16(at)?;
            let brightness = shade * if flags & 0x20 == 0 { bright } else { own_bright };
            if !(brightness > 0.0) || !(size > 0.0) {
                made.skipped += 1;
                continue;
            }
            let mut angle = g(0xc)? * env.degrees;
            let mut scales = [env.one, env.one];
            if i == 0 {
                scales = [m.f32(tag.wrapping_add(0x34))?, m.f32(tag.wrapping_add(0x38))?];
                angle += spin_angle;
            }
            let mut colour = [g(0x24)? * tint[0], g(0x28)? * tint[1], g(0x2c)? * tint[2]];
            if flags & 0x10 == 0 {
                colour = [base[0] * colour[0], base[1] * colour[1], base[2] * colour[2]];
            }
            if flags & 1 != 0 {
                angle += turn;
            }
            let mut radius = size;
            if flags & 4 != 0 {
                radius *= clamp01((visibility + env.one) * env.half);
            }
            if flags & 2 != 0 {
                radius *= dot;
            }
            let frame = ReflectionFrame { angle, radius, tint: colour, scales, brightness, axis, point };
            out.reflections.push(reflection_billboard(m.0, &frame, tag, at)?);
            made.reflections.push(ReflectionMade { index: i, brightness, radius, colour });
        }
    }

    // `0x0002f260`: a lens that glows.
    if tag_flags & 1 != 0 {
        if out.late.len() < fl::LATE_MAX as usize {
            out.late.push((datum, point));
            made.late = true;
        } else {
            out.overflow = true;
        }
    }
    Ok(())
}

/// The walker's draw arm for `view`: every active entry of the view in
/// classes 0 to 3, through [`callback`]. `None` where the walker's gates
/// stop it (the array off, not built this frame, not current for `view`).
pub fn walk(mem: &dyn GuestMemory, view: u32, fp: Fpu) -> Result<Option<Walked>, Cause> {
    let m = Rd(mem);
    if fl::walk_frame(&m, view).is_none() {
        return Ok(None);
    }
    let count = fl::count(&m).ok_or("unread")?;
    let env = Env::read(&m, fp)?;
    let mut walked = Walked::default();
    for index in 0..count {
        let entry = Entry::read(&m, index).ok_or("unread")?;
        if !entry.active() || entry.view() != view || CLASSES & (1 << entry.class()) == 0 {
            continue;
        }
        walked.lenses += 1;
        callback(&m, &env, &entry, &mut walked)?;
    }
    Ok(Some(walked))
}

/// A reflection whose bitmap `image` of tag `bitmap` was refused with
/// `cause`: a draw gap, logged once per bitmap and cause with the tag's
/// name, and the pass carries on. A guest memory fault (`unread`) is
/// returned and stops.
fn skip_reflection(bitmap: u32, image: i16, cause: Cause) -> Result<(), Cause> {
    if cause == "unread" || cause == "unwritable" {
        return Err(cause);
    }
    let name = crate::native_particles::HOST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .and_then(|host| host.bitmap_name(bitmap));
    crate::gap::once(format_args!(
        "flare reflection bitmap {} ({bitmap:#010x} image {image}): {cause}",
        name.as_deref().unwrap_or("<unnamed>"),
    ));
    Ok(())
}

/// The pass: the late list reset, the walk, each reflection through
/// `reflect`, then each late-list entry's glow through `glow(mem, datum,
/// &position)`, the order of `0x0002df00`.
pub fn pass(
    mem: &mut dyn GuestMemory,
    view: u32,
    fp: Fpu,
    reflect: &mut dyn FnMut(&dyn GuestMemory, Billboard) -> Result<(), Cause>,
    glow: &mut dyn FnMut(&mut dyn GuestMemory, u32, u32),
) -> Result<(), Cause> {
    let unwritable = |_| "unwritable";
    mem.set_u8(LATE_FLAG, 0).map_err(unwritable)?;
    mem.set_u32(fl::LATE_COUNT, 0).map_err(unwritable)?;
    let Some(mut walked) = walk(&*mem, view, fp)? else { return Ok(()) };
    {
        let mut s = STATS.lock().unwrap_or_else(|e| e.into_inner());
        s.passes += 1;
        s.lenses += u64::from(walked.lenses);
        s.reflections += walked.reflections.len() as u64;
    }
    let frame = mem.u32(fl::FRAME).map_err(|_| "unread")?;
    if let Some(last) = LAST.lock().unwrap_or_else(|e| e.into_inner()).get_mut(view as usize) {
        *last = Some(LastWalk { view, frame, entries: std::mem::take(&mut walked.entries) });
    }
    for (i, (datum, at)) in walked.late.iter().enumerate() {
        let slot = fl::LATE + 16 * i as u32;
        mem.set_u32(slot, *datum).map_err(unwritable)?;
        for (j, v) in at.iter().enumerate() {
            mem.set_f32(slot + 4 + 4 * j as u32, *v).map_err(unwritable)?;
        }
    }
    mem.set_u32(fl::LATE_COUNT, walked.late.len() as u32).map_err(unwritable)?;
    if walked.overflow && mem.u8(LATE_OVERFLOW).map_err(|_| "unread")? == 0 {
        mem.set_u8(LATE_OVERFLOW, 1).map_err(unwritable)?;
    }
    for billboard in walked.reflections {
        let (bitmap, image) = (billboard.material.bitmap, billboard.material.image);
        if let Err(cause) = reflect(&*mem, billboard) {
            skip_reflection(bitmap, image, cause)?;
        }
    }
    for i in 0..walked.late.len() as u32 {
        let slot = fl::LATE + 16 * i;
        let datum = mem.u32(slot).map_err(|_| "unread")?;
        glow(mem, datum, slot + 4);
    }
    Ok(())
}

/// The pass on the open view: reflections pushed to its effects, glows
/// drawn by `native_flare_draw`.
pub fn draw(mem: &mut dyn GuestMemory, view: u32, fp: Fpu) -> Result<(), Cause> {
    pass(
        mem,
        view,
        fp,
        &mut |m, billboard| push(m, vec![billboard]),
        &mut |m, datum, at| crate::native_flare_draw::late_glow(m, datum, at),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::effect::{BillboardPass, EffectItem};
    use frame_scene::{RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
    use guest_layout::memory::FlatMemory;
    use std::cell::RefCell;

    const TAGS_TABLE: u32 = 0x0060_0000;
    const TAG: u32 = 0x0060_1000;
    const LIST: u32 = 0x0060_2000;
    const FP: Fpu = Fpu { mxcsr: 0x1f80, x87_control: 0x37f };

    fn set(m: &mut FlatMemory, a: u32, v: f32) {
        m.set_f32(a, v).unwrap();
    }

    /// A frame with the array current for view 0, a camera at the origin
    /// looking down +z, and one lens (datum 7, glowing, one reflection
    /// of half its distance along the flare's axis) on a flare ten units
    /// ahead.
    fn mem() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        for (a, v) in [
            (fl::k::ONE, 1.0),
            (fl::k::TWO, 2.0),
            (fl::k::DIRECTION, 2.0 / 255.0),
            (k::HALF, 0.5),
            (k::INV_255, 1.0 / 255.0),
            (k::DEGREES, std::f32::consts::PI / 180.0),
            (k::PI, std::f32::consts::PI),
            (k::INV_256, 1.0 / 256.0),
            (k::INV_PI, 1.0 / std::f32::consts::PI),
            (VISIBILITY_SCALE, 1.0 / 255.0),
            (fl::CAMERA_FORWARD + 8, 1.0),
        ] {
            set(&mut m, a, v);
        }
        m.set_u8(fl::ON, 1).unwrap();
        m.set_u32(fl::FRAME, 5).unwrap();
        m.set_u32(fl::ARRAY_FRAME, 5).unwrap();
        m.set_u32(fl::CURRENT_VIEW, 0).unwrap();
        m.set_u32(fl::TAGS, TAGS_TABLE).unwrap();
        m.set_u32(TAGS_TABLE + 16 * 7 + 8, TAG).unwrap();
        // The lens: bitmap, glows, one reflection, a fixed phase.
        m.set_u32(TAG + 0x24, 0xe001_0002).unwrap();
        m.set_u8(TAG + 0x28, 1).unwrap();
        m.set_u32(TAG + 0x40, 1).unwrap();
        m.set_u32(TAG + 0x44, LIST).unwrap();
        m.set_u8(TAG + 0x48, 1).unwrap();
        // The reflection: depth tested, no base tint, half way along.
        m.set_u16(LIST, 0x18).unwrap();
        m.set_u32(LIST + 4, 2).unwrap();
        set(&mut m, LIST + 8, 0.5);
        for (o, v) in [(0x10, 1.0), (0x14, 1.0), (0x18, 1.0), (0x1c, 1.0), (0x20, 0.25), (0x24, 1.0), (0x28, 1.0), (0x2c, 1.0)] {
            set(&mut m, LIST + o, v);
        }
        m
    }

    /// Entry `index` of `view` and `class`, seen fully, on a flare at
    /// `point`.
    fn entry(m: &mut FlatMemory, index: u32, view: u32, class: u32, point: [f32; 3]) {
        let at = fl::entry_addr(index);
        m.set_u32(at, 0xff00_0000 | class << 3 | view << 1).unwrap();
        m.set_u32(at + 4, 0xff80 | 3).unwrap();
        m.set_u32(at + 8, 7).unwrap();
        for (i, v) in point.into_iter().enumerate() {
            set(m, at + 0xc + 4 * i as u32, v);
        }
        m.set_u8(at + 8 + 0x13, 255).unwrap();
        // The tint's dword at `+0x14` carries the alpha byte (`+0x17`) as
        // its top byte; the callback masks it off for the colour.
        m.set_u32(at + 8 + 0x14, 0xffff_ffff).unwrap();
        m.set_u32(fl::COUNT, index + 1).unwrap();
    }

    #[test]
    fn a_visible_lens_makes_its_reflection_and_its_late_glow() {
        let mut m = mem();
        entry(&mut m, 0, 0, 0, [0.0, 0.0, 10.0]);
        let walked = walk(&m, 0, FP).unwrap().expect("the walker's gates hold");
        assert_eq!(walked.reflections.len(), 1);
        let b = &walked.reflections[0];
        assert_eq!(b.position, [0.0, 0.0, 10.0], "along the axis of a flare dead ahead");
        assert!(b.depth_tested);
        assert_eq!(b.pass, BillboardPass::Reflection { secondary: 0.75 });
        assert_eq!((b.material.bitmap, b.material.image), (0xe001_0002, 2));
        assert_eq!(b.colour >> 24, 0xff, "seen fully");
        assert_eq!(walked.late, vec![(7, [0.0, 0.0, 10.0])]);
    }

    /// `render.flares`' record: each entry's visibility, brightness and
    /// reflections, or where the callback stopped; the pass keeps the
    /// view's last.
    #[test]
    fn the_walk_records_what_each_entry_made() {
        let mut m = mem();
        entry(&mut m, 0, 0, 0, [0.0, 0.0, 10.0]);
        entry(&mut m, 1, 0, 0, [0.0, 0.0, 20.0]);
        m.set_u32(fl::entry_addr(1), 0).unwrap();
        let walked = walk(&m, 0, FP).unwrap().unwrap();
        let [seen, hidden] = &walked.entries[..] else { panic!("{:?}", walked.entries) };
        assert_eq!((seen.index, seen.datum, seen.stopped, seen.late), (0, 7, None, true));
        assert_eq!((seen.visibility, seen.own, seen.brightness), (1.0, 1.0, 1.0));
        assert_eq!(seen.reflections, [ReflectionMade { index: 0, brightness: 1.0, radius: 1.0, colour: [1.0; 3] }]);
        assert_eq!((hidden.index, hidden.stopped, hidden.visibility, hidden.late), (1, Some("hidden"), 0.0, false));
        assert!(hidden.reflections.is_empty());
        pass(&mut m, 0, FP, &mut |_, _| Ok(()), &mut |_, _, _| {}).unwrap();
        let last = last_walk(0).expect("the pass keeps its walk");
        assert_eq!((last.view, last.frame, last.entries.len()), (0, 5, 2));
    }

    /// A reflection the host refuses (a bitmap that does not decode) is
    /// skipped and logged once; the next reflection and the glows still
    /// draw. A memory fault still stops.
    #[test]
    fn a_reflection_whose_bitmap_fails_is_skipped_and_the_pass_carries_on() {
        let mut m = mem();
        entry(&mut m, 0, 0, 0, [0.0, 0.0, 10.0]);
        entry(&mut m, 1, 0, 0, [0.0, 0.0, 20.0]);
        let (mut asked, mut glows) = (0, 0);
        pass(
            &mut m,
            0,
            FP,
            &mut |_, _| {
                asked += 1;
                Err("bitmap_decode")
            },
            &mut |_, _, _| glows += 1,
        )
        .expect("a refused bitmap is a gap, not a stop");
        assert_eq!((asked, glows), (2, 2), "every reflection tried, every glow drawn");
        assert_eq!(pass(&mut m, 0, FP, &mut |_, _| Err("unread"), &mut |_, _, _| {}), Err("unread"));
    }

    #[test]
    fn another_view_another_class_or_a_closed_gate_walks_nothing() {
        let mut m = mem();
        entry(&mut m, 0, 1, 0, [0.0, 0.0, 10.0]);
        assert!(walk(&m, 0, FP).unwrap().unwrap().reflections.is_empty(), "another view");
        entry(&mut m, 0, 0, 4, [0.0, 0.0, 10.0]);
        assert!(walk(&m, 0, FP).unwrap().unwrap().reflections.is_empty(), "class 4 is the query's");
        entry(&mut m, 0, 0, 0, [0.0, 0.0, 10.0]);
        m.set_u32(fl::ARRAY_FRAME, 4).unwrap();
        assert!(walk(&m, 0, FP).unwrap().is_none(), "built for another frame");
    }

    #[test]
    fn a_lens_fully_hidden_draws_nothing_and_leaves_the_late_list() {
        let mut m = mem();
        entry(&mut m, 0, 0, 0, [0.0, 0.0, 10.0]);
        m.set_u32(fl::entry_addr(0), 0).unwrap();
        let walked = walk(&m, 0, FP).unwrap().unwrap();
        assert!(walked.reflections.is_empty());
        assert!(walked.late.is_empty(), "the callback returns before the late list");
    }

    /// The pass's reflections reach the view's sealed frame, and its glows
    /// are asked for in late-list order after them.
    #[test]
    fn the_passs_reflections_and_glows_reach_the_frame() {
        let mut m = mem();
        entry(&mut m, 0, 0, 0, [0.0, 0.0, 10.0]);
        entry(&mut m, 1, 0, 1, [0.0, 0.0, 20.0]);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [0.0, 0.0, 1.0],
            up: [0.0, 1.0, 0.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        };
        let mut scene = SceneBuilder::default();
        scene.begin(SceneId::default());
        scene.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        // A stale late list from the last view.
        m.set_u32(fl::LATE_COUNT, 3).unwrap();
        let order = RefCell::new(Vec::new());
        pass(
            &mut m,
            0,
            FP,
            &mut |_, b| {
                order.borrow_mut().push("reflection".to_owned());
                scene.push_effect(EffectItem::Billboard(b)).map_err(|_| "no_view")
            },
            &mut |mem, datum, at| {
                order.borrow_mut().push(format!("glow {datum} {}", mem.f32(at + 8).unwrap()));
            },
        )
        .unwrap();
        assert_eq!(
            *order.borrow(),
            ["reflection", "reflection", "glow 7 10", "glow 7 20"],
            "reflections, then the late loop in list order"
        );
        let sealed = scene.seal(Stamp::default()).unwrap();
        let items = sealed.views[0].effects.items();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| matches!(i, EffectItem::Billboard(b) if matches!(b.pass, BillboardPass::Reflection { .. }))));
        assert_eq!(m.u32(fl::LATE_COUNT).unwrap(), 2, "the list is the pass's own");
        assert_eq!(m.u32(fl::LATE).unwrap(), 7);
        assert_eq!(m.f32(fl::LATE + 16 + 4 + 8).unwrap(), 20.0);
    }

    #[test]
    fn the_late_list_holds_four_and_flags_the_fifth() {
        let mut m = mem();
        for i in 0..5 {
            entry(&mut m, i, 0, 0, [0.0, 0.0, 10.0 + i as f32]);
        }
        let walked = walk(&m, 0, FP).unwrap().unwrap();
        assert_eq!(walked.late.len(), 4);
        assert!(walked.overflow);
        pass(&mut m, 0, FP, &mut |_, _| Ok(()), &mut |_, _, _| {}).unwrap();
        assert_eq!(m.u8(LATE_OVERFLOW).unwrap(), 1);
    }

    #[test]
    fn a_spin_mode_of_none_turns_nothing() {
        let env = Env::read(&Rd(&mem()), FP).unwrap();
        assert_eq!(spin(&env, 0, [1.0; 3], [0.0; 3], 1.0), 0.0);
        assert_eq!(spin(&env, 9, [1.0; 3], [0.0; 3], 1.0), 0.0);
        assert_eq!(spin(&env, -1, [1.0; 3], [0.0; 3], 1.0), 0.0);
    }
}
