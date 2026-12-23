//! The second fog's scrolling layers (`0x00027aa0`, called from
//! `0x00025a10`, which the view setup `0x000132d0` calls at `0x0001344a`;
//! docs/engine/native-render/world/native-water-fog.md, "The fog layers").
//!
//! Each view setup advances four drifting images of the fog patch's
//! bitmap: which image each layer shows, its blend fraction, its colour
//! weights, its amount and the 2x3 matrix that places it on the screen.
//! [`FogLayers`] owns that state, where the guest kept it at
//! `0x004b9a00..0x004b9d9f`; `engine::fog_fans` reads it from here, and the
//! guest words are no longer written.
//!
//! | Guest words | Here |
//! |---|---|
//! | `0x004b9a00` context index | [`FogLayers::index`] |
//! | `0x004b9a04 + 0x88 i`, five slots | `FogLayers::slots` (per context: the camera of the last call, the scroll, the wind, the random offsets) |
//! | `0x004b9cac + 0x38 n`, four layers | [`FogLayers::layers`] ([`Layer`]) |
//! | `0x004b9d90`, `0x004b9d94`, `0x004b9d98`, `0x004b9d9c` | [`FogLayers::target_scale`], `aspect`, `third`, `branch` |
//! | `0x004b9d8c` = `0x13` | `engine::fog_fans::LAYERS_TARGET` |
//!
//! [`update`] is the function's arithmetic in the original's order: single
//! precision where it uses SSE, double precision for what it runs on the
//! x87 (its trigonometry, `pow`, `floor` and the scroll's sums), rounded to
//! single where it stores. The game runs the x87 at 53-bit precision
//! (control word `0x027f`), so those sums and products are the original's;
//! only a sine, cosine, tangent, arc tangent or `pow` can differ from it,
//! in the last bit. The camera basis inverse is
//! `light_frusta::inverse_words`; the product `0x00142a60` is [`compose`].
//!
//! The function draws from the render's random stream: the `+4` word of the
//! seed block `[0x004e7408]`, which `render_rng` swaps for a private stream
//! while a world frame renders, so the simulation's seed is not touched.

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::entry_layout;
use sim_tags::generated::layout::{Bitm, Fpch};
use std::sync::Mutex;

/// The guest words [`update`] reads.
pub mod global {
    /// The fog tag's datum: -1 or 0 and the update does nothing.
    pub const DATUM: u32 = 0x0048_57b8;
    /// The tag table: entry `datum & 0xffff` (16 bytes) holds the data
    /// address at `+8`.
    pub use guest_layout::tags::TAG_ENTRIES_GLOBAL as TAG_TABLE;
    /// The game clock, a double.
    pub const TIME: u32 = 0x0048_58a0;
    /// The view context (`0x00485600`): its `i16` index and, at `+7`, the
    /// byte that selects slot 4.
    pub const CONTEXT: u32 = 0x0048_5600;
    /// The context's copy of the camera (13 words) at `+0x8c`.
    pub const CONTEXT_CAMERA: u32 = 0x0048_568c;
    /// The context's `+0x2c` fraction and `+0x40` horizontal field of view.
    pub const CONTEXT_FRACTION: u32 = 0x0048_562c;
    pub const CONTEXT_FOV: u32 = 0x0048_5640;
    /// The context's window words `+0x48..+0x4e`: top, left, bottom, right.
    pub const CONTEXT_WINDOW: u32 = 0x0048_5648;
    /// The pointer to the camera basis the function reads (13 words).
    pub const CAMERA_POINTER: u32 = 0x0046_87d0;
    /// The fog's near and far depths.
    pub const NEAR: u32 = 0x0048_57dc;
    pub const FAR: u32 = 0x0048_57e0;
    /// The seed block's pointer; the draws step the word at `+4`.
    pub const SEED_POINTER: u32 = 0x004e_7408;
}

const SLOTS: usize = 5;
const EPSILON: f32 = f32::from_bits(0x38d1_b717);
const INV_RANGE: f32 = f32::from_bits(0x3780_0080);
const PI: f32 = f32::from_bits(0x4049_0fdb);
/// The layers' gains (`0x0045e114`, `0x0045e110`, `0x0045e10c` for layers
/// 1..3): the offset of layer `n` in images is `count * GAIN[n]`.
const GAIN: [f32; 4] = [0.0, f32::from_bits(0x3f36_a7f0), f32::from_bits(0x3eaf_34d7), f32::from_bits(0x3f14_6dc6)];

/// One layer: what the fans read (`0x004b9cac + 0x38 n`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layer {
    /// The bitmap image it shows (`+0`), wrapped to the image count.
    pub image: i32,
    /// How far it has scrolled into the next image (`+4`).
    pub fraction: f32,
    /// The three colour weights (`+8..+0x10`).
    pub colour: [f32; 3],
    /// Its amount (`+0x14`).
    pub amount: f32,
    /// The screen matrix: words `+0x18`, `+0x1c`, `+0x20`, `+0x24`, `+0x28`,
    /// `+0x2c`, `+0x30`, `+0x34`.
    pub matrix: [f32; 8],
}

impl Layer {
    /// The matrix word at layer offset `off` (`0x18..=0x34`), as bits.
    pub fn matrix_word(&self, off: u32) -> u32 {
        self.matrix[((off - 0x18) / 4) as usize].to_bits()
    }
}

/// One context's slot (`0x88` bytes at `0x004b9a04 + 0x88 i`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slot {
    made: bool,
    /// The context camera at the last call.
    camera: [u32; 13],
    /// Which layer the scroll has reached (0..4).
    shift: i32,
    angle: f32,
    phase: f32,
    time: f32,
    /// The images' random offsets: two per layer.
    offsets: [[f32; 2]; 4],
    /// The wind's heading, the heading it eases to, its strength and the
    /// strength it eases to, when it last changed and how long it holds.
    heading: [f32; 2],
    target: [f32; 2],
    strength: f32,
    goal: f32,
    rolled: f32,
    hold: f32,
}

/// The fog layers' state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FogLayers {
    pub layers: [Layer; 4],
    /// The composite's stage-3 scale (`0x004b9d90`), 0.5 once updated.
    pub target_scale: f32,
    /// The coordinates' aspect (`0x004b9d94`) and the layers' third factor
    /// (`0x004b9d98`).
    pub aspect: f32,
    pub third: f32,
    /// The tag's low flag bit (`0x004b9d9c`): set, the full combiner; clear,
    /// the weather plate first.
    pub branch: bool,
    /// The context index the last call chose (`0x004b9a00`).
    index: u32,
    slots: [Slot; SLOTS],
}

static STATE: Mutex<Option<FogLayers>> = Mutex::new(None);

/// The process's layers, as the last [`update_frame`] left them.
pub fn current() -> FogLayers {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// [`update`] on the process's layers.
pub fn update_frame(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    update(mem, guard.get_or_insert_with(Default::default))
}

fn words(mem: &dyn GuestMemory, at: u32) -> Result<[u32; 13], MemFault> {
    let mut w = [0; 13];
    for (i, w) in w.iter_mut().enumerate() {
        *w = mem.u32(at.wrapping_add(4 * i as u32))?;
    }
    Ok(w)
}

/// One step of the render stream: the seed word at `+4` of the seed block
/// times `0x0019660d` plus `0x3c6ef35f`; returns the new seed.
fn step(mem: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let block = mem.u32(global::SEED_POINTER)?;
    let seed = mem.u32(block.wrapping_add(4))?.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    mem.set_u32(block.wrapping_add(4), seed)?;
    Ok(seed)
}

/// A step's high sixteen bits.
fn draw(mem: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    Ok(step(mem)? >> 16)
}

/// `draw` over 65535, in single precision.
fn unit(hi: u32) -> f32 {
    hi as f32 * INV_RANGE
}

/// `0x0002b400`: the length of `v`, which it divides by when that is not
/// below the epsilon; below it, 0 and `v` as it was.
fn normalise(v: &mut [f32; 2]) -> f32 {
    let (x, y) = (f64::from(v[0]), f64::from(v[1]));
    let length = (y * y + x * x).sqrt();
    if f64::from(EPSILON) > length.abs() {
        return 0.0;
    }
    let length = length as f32;
    let inverse = 1.0 / length;
    *v = [v[0] * inverse, v[1] * inverse];
    length
}

/// `0x00142a60`: `child` applied after `parent` (13 words: scale, three
/// axes, the point), in single precision in the original's order.
pub fn compose(parent: &[u32; 13], child: &[u32; 13]) -> [u32; 13] {
    let a = |i: usize| f32::from_bits(parent[i]);
    let b = |i: usize| f32::from_bits(child[i]);
    let mut out = [0u32; 13];
    out[0] = (b(0) * a(0)).to_bits();
    for axis in 0..3 {
        for i in 0..3 {
            let v = |k: usize| b(1 + 3 * axis + k);
            out[1 + 3 * axis + i] = (v(0) * a(1 + i) + (v(1) * a(4 + i) + v(2) * a(7 + i))).to_bits();
        }
    }
    for i in 0..3 {
        let p = ((b(10) * a(1 + i) + b(11) * a(4 + i)) + b(12) * a(7 + i)) * a(0) + a(10 + i);
        out[10 + i] = p.to_bits();
    }
    out
}

/// `0x00322b0c`: toward zero; out of range, the integer indefinite.
fn truncate(x: f64) -> i32 {
    if x.is_finite() && x.abs() < 2_147_483_648.0 { x as i32 } else { i32::MIN }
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

/// Bounds are separate reads. The roll time is stored after reading the
/// velocity bounds and before drawing the new goal.
fn wind_bounds(mem: &dyn GuestMemory, base: u32) -> Result<[f64; 2], MemFault> {
    Ok([f64::from(mem.f32(base)?), f64::from(mem.f32(base.wrapping_add(4))?)])
}

fn wind_draw(mem: &mut dyn GuestMemory, [low, high]: [f64; 2]) -> Result<f32, MemFault> {
    Ok(((f64::from(draw(mem)?) * f64::from(INV_RANGE)) * (high - low) + low) as f32)
}

/// The wind (`0x00028580`): advances the slot's heading, eases its
/// strength and, when the hold runs out, rolls a new heading and hold
/// (four draws). Returns the step's offset (z 0).
fn wind(mem: &mut dyn GuestMemory, slot: &mut Slot, patch: Fpch, time: f32) -> Result<[f32; 3], MemFault> {
    let velocity = patch.addr_of(Fpch::WIND_VELOCITY);
    let dt = time - slot.time;
    slot.time = time;
    if mem.f32(velocity.wrapping_add(4))? > 0.0 {
        let ease = patch.wind_acceleration_weight(&*mem)?;
        slot.heading = [slot.heading[0] * (1.0 - ease), slot.heading[1] * (1.0 - ease)];
        slot.heading = [slot.target[0] * ease + slot.heading[0], slot.target[1] * ease + slot.heading[1]];
        if normalise(&mut slot.heading) == 0.0 {
            slot.heading = [1.0, 0.0];
        }
        let waited = time - slot.rolled;
        slot.strength = (1.0 - ease) * slot.strength + ease * slot.goal;
        if waited >= slot.hold {
            let base = f64::from(draw(mem)?) * f64::from(INV_RANGE);
            let power = base.powf(1.0 - f64::from(patch.wind_perpendicular_weight(&*mem)?)) as f32;
            let sign = if step(mem)? & 0x8000_0000 != 0 { -1.0 } else { 1.0 };
            let turn = sign * power;
            let [x, y] = slot.heading;
            slot.target = [x * (1.0 - power) + turn * (0.0 - y), y * (1.0 - power) + x * turn];
            if normalise(&mut slot.target) == 0.0 {
                slot.target = [1.0, 0.0];
            }
            let speed = wind_bounds(mem, velocity)?;
            slot.rolled = time;
            slot.goal = wind_draw(mem, speed)?;
            let period = wind_bounds(mem, patch.addr_of(Fpch::WIND_PERIOD))?;
            slot.hold = wind_draw(mem, period)?;
        }
    }
    Ok([slot.heading[0] * slot.strength * dt, slot.heading[1] * slot.strength * dt, 0.0])
}

/// `0x00027aa0`: advances the layers one view setup. Does nothing while
/// the fog tag is unset.
pub fn update(mem: &mut dyn GuestMemory, st: &mut FogLayers) -> Result<(), MemFault> {
    let datum = mem.u32(global::DATUM)?;
    if datum == u32::MAX || datum == 0 {
        return Ok(());
    }
    let table = mem.u32(global::TAG_TABLE)?;
    let patch = Fpch::at(mem.u32(entry_layout::data_field(table, datum))?);
    let time = {
        let mut b = [0; 8];
        mem.read(global::TIME, &mut b)?;
        f64::from_le_bytes(b) as f32
    };
    // The slot the call works in is the previous call's context, though
    // the wind uses the new one: the original reads `0x004b9a00` first.
    let old = st.index as usize;
    assert!(old < SLOTS, "fog layers: context slot {old}");
    let bitmap = mem.u32(patch.addr_of(Fpch::BITMAP))?;
    let bitmap = Bitm::at(mem.u32(entry_layout::data_field(table, bitmap))?);
    let count = bitmap.images_count(&*mem)?;
    st.index = i32::from(mem.u16(global::CONTEXT)? as i16) as u32;
    if mem.u8(global::CONTEXT + 7)? != 0 {
        st.index = 4;
    }
    assert!((st.index as usize) < SLOTS, "fog layers: context index {}", st.index);

    st.target_scale = 0.5;
    let c = ((f64::from(mem.f32(global::CONTEXT_FRACTION)?) * f64::from(PI)).cos() + 1.0) * 0.5;
    let c = c as f32;
    st.aspect = patch.noise_vertical_scale_up(&*mem)? * (1.0 - c) + patch.noise_vertical_scale_forward(&*mem)? * c;
    st.third = patch.noise_opacity_scale_up(&*mem)? * (1.0 - c) + c;
    st.branch = mem.u8(patch.addr_of(Fpch::FLAGS))? & 1 != 0;

    let pointer = mem.u32(global::CAMERA_POINTER)?;
    let mut current = words(mem, pointer)?;
    let context = words(mem, global::CONTEXT_CAMERA)?;
    if !st.slots[old].made {
        let mut slot = Slot::default();
        for pair in &mut slot.offsets {
            draw(mem)?;
            let r = unit(draw(mem)?);
            *pair = [r, r];
        }
        slot.camera = context;
        slot.made = true;
        st.slots[old] = slot;
    }

    let moved = wind(mem, &mut st.slots[st.index as usize], patch, time)?;
    // The basis' point is the tag's, moved by the wind.
    let constant = patch.addr_of(Fpch::WIND_CONSTANT_VELOCITY);
    for (i, m) in moved.into_iter().enumerate() {
        current[10 + i] = (mem.f32(constant.wrapping_add(4 * i as u32))? + m).to_bits();
    }
    let inverse = crate::light_frusta::inverse_words(&st.slots[old].camera, 1.0);
    let delta = compose(&context, &compose(&current, &inverse));
    st.slots[old].camera = context;

    let (near, far) = (mem.f32(global::NEAR)?, mem.f32(global::FAR)?);
    if !(far > near) {
        return Ok(());
    }
    let quarter = (far - near) * 0.25;
    let span = if EPSILON > far - near { EPSILON } else { far - near };
    let inverse_span = 1.0 / span;
    let window = |i: u32| mem.u16(global::CONTEXT_WINDOW + 2 * i).map(|v| f32::from(v as i16));
    let (top, left, bottom, right) = (window(0)?, window(1)?, window(2)?, window(3)?);
    let ratio = (bottom - top) / (right - left);
    let far_floor = if EPSILON > far { EPSILON } else { far };
    let d = |i: usize| f32::from_bits(delta[i]);
    let k = ((f64::from(patch.noise_map_scale(&*mem)?) * 0.5)
        / ((f64::from(mem.f32(global::CONTEXT_FOV)?) * 0.5).tan() * f64::from(far_floor) * f64::from(ratio))) as f32;
    let heading_x = (f64::from(d(4)) + f64::from(d(7))) * 0.0 + f64::from(d(1));
    let heading_y = (f64::from(d(5)) + f64::from(d(8))) * 0.0 + f64::from(d(2));
    let rotation = f64::from(st.slots[old].angle) + heading_y.atan2(heading_x) * f64::from(patch.rotation_multiplier(&*mem)?);
    let (cos, sin) = (rotation.cos() as f32, rotation.sin() as f32);
    st.slots[old].angle = rotation as f32;
    let q = if EPSILON > quarter { EPSILON } else { quarter };

    // The vertical scroll and which layer it has reached.
    let phase = st.slots[old].phase - patch.zoom_multiplier(&*mem)? / q * d(12);
    let floor = f64::from(phase).floor() as f32;
    st.slots[old].phase = (f64::from(phase) - f64::from(floor)) as f32;
    let slot = &mut st.slots[old];
    slot.shift = slot.shift.wrapping_sub(truncate(f64::from(floor))).rem_euclid(4);
    if 0.0 > floor {
        let at = ((slot.shift + 3) & 3) as usize;
        let r = unit(draw(mem)?);
        slot.offsets[at] = [r, r];
    } else if floor > 0.0 {
        let r = unit(draw(mem)?);
        slot.offsets[slot.shift as usize] = [r, r];
    }
    if 0.0 > slot.phase || slot.phase >= 1.0 {
        return Ok(());
    }

    // Which image each layer shows and how far into it.
    let period = patch.animation_period(&*mem)?;
    assert!(count != 0, "fog layers: the fog patch bitmap has no images");
    for (n, layer) in st.layers.iter_mut().enumerate() {
        if period > 0.0 {
            let x = f64::from(count) * f64::from(GAIN[n]) + f64::from(slot.time) / f64::from(period);
            let cell = truncate(x.floor());
            layer.image = cell.wrapping_rem(count);
            let frac = f64::from(x as f32) - x.floor();
            layer.fraction = if 0.0 > frac {
                0.0
            } else if frac > 1.0 {
                1.0
            } else {
                frac as f32
            };
            if layer.image < 0 {
                layer.image = 0;
            }
        } else {
            layer.image = (n as i32).wrapping_rem(count);
            layer.fraction = 0.0;
        }
    }

    for step_index in 0..4usize {
        let n = ((slot.shift as usize) + step_index) & 3;
        let z = (step_index as f32 + slot.phase) * quarter + near;
        let u = (z - near) * inverse_span;
        let e = u * 2.0 - 1.0;
        let a = if e < 0.0 { 0.0 - e } else { e };
        let cube = f64::from(a).powf(3.0);
        let w = ((1.0 - cube).powf(2.0) * f64::from(st.third)) as f32;
        let h = patch.noise_map_scale(&*mem)? / far_floor * z;
        let d0 = d(0);
        let (x3, x4, x5) = if d0 == 1.0 { (0.0, 0.0, 0.0 - z) } else { (d0 * 0.0, d0 * 0.0, d0 * (0.0 - z)) };
        let p = ((d(7) * x5 + d(4) * x4) + d(1) * x3) + d(10);
        let q2 = ((d(8) * x5 + d(5) * x4) + d(2) * x3) + d(11);
        let [offset_a, offset_b] = slot.offsets[n];
        let scale = patch.strafing_multiplier(&*mem)?;
        let na = offset_a - (((q2 * sin * st.aspect + p * cos) * scale * k) * 0.5);
        let nb = offset_b - (((q2 * cos * st.aspect - p * sin) * scale * k) * 0.5);
        slot.offsets[n] = [na, nb];
        let layer = &mut st.layers[n];
        if period != 0.0 {
            let fr = layer.fraction;
            let t1 = clamp01(fr * fr * w);
            let t2 = clamp01(fr * 2.0 * (1.0 - fr) * w);
            let t3 = clamp01((1.0 - fr) * (1.0 - fr) * w);
            layer.colour = [t3, t2, t1];
            layer.amount = clamp01(u);
        } else {
            layer.colour = [0.0, clamp01(w), 0.0];
            layer.amount = clamp01(u);
        }
        let c0 = h * cos;
        let s0 = h * sin;
        layer.matrix = [c0 * 0.5, s0 * ratio * 0.5, 0.0, na, s0 * -0.5, c0 * ratio * 0.5, 0.0, nb];
    }
    Ok(())
}

#[cfg(test)]
mod tests;
