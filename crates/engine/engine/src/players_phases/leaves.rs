//! The first-person phase's small guest leaves, as Rust
//! (docs/engine/sim-bridge/sim-rewrite-tick.md, row 26). Each is a function of guest
//! memory (the seats' and the engine's globals it reads) with no guest call
//! left under it; the callers ([`super::finish`], [`super::slot`]) use them in
//! place of the guest call.
//!
//! | Leaf | Guest | Reads | Answer |
//! |---|---|---|---|
//! | [`user_test`] | `0x155760(eax user)` | the user's engine row `[0x4e8c44] + 0x140 * user`: its function `+0xc`, its float `+4` | the word in `eax` |
//! | [`paused`] | `0x13cb40()` | `[0x510c50]`, byte `+5` | `al` |
//! | [`unit_flag`] | `0xc8a10(ecx unit)` | the unit object's bytes `+0xaa`, `+0x348` | `al` |
//! | [`unit_flag_2`] | `0xd03b0(eax unit)`, a tail call into `0xe4050` | the unit object, the game time's `(i16) +2` | `al` |
//! | [`speed`] | `0x187420(eax user)` | the seat inputs `[0x4ed284] + 0x94 * user`, floats `+0x74` and `+0x78` | `xmm0` |
//! | [`held`] | `0x187a40(ecx user)` | the seat inputs' word `+0x42` | `ax` |
//! | [`unit_test`] | `0xcd660(eax unit)` | the unit object's slot bytes `+0x212`, `+0x213` | `al` |
//! | [`length`] | `0x24590(eax vector)` | three floats, x87 | `st(0)` |
//! | [`range`] | `0x259d0(ecx seed; lo, hi)` | the seed word | `st(0)` |
//! | [`seconds_to_ticks`] | `0x1469f0(seconds)` | the game time's `(i16) +2` | `eax` |
//! | [`animation_valid`] | `0xb6780(eax record)` | words `+0`, `+6`, `+0x68` | `al` |
//! | [`smooth`] | `0xbff60(xmm0 input; previous)` | none | `xmm0` |
//! | [`transform`] | `0x1cbdb0` (with `0x1dd4c0`) | the manager's graph tag and the node tables | `al` |
//!
//! SSE arithmetic is binary32 round-to-nearest (MXCSR `0x1f80`), which
//! Rust's `f32` is. x87 arithmetic runs at the tick's control word
//! (`0x27f`: 53-bit precision, round to nearest), which is `f64`'s
//! arithmetic on binary32 operands; the answers narrow to binary32 as the
//! callers' `fstp dword` did. `fistp` is [`fistp`].

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::tag_data_raw;
use sim_tags::generated::layout::{Jmad, Mode, ModeNodes};

use super::object_of;
use crate::animation_manager::Manager;

use crate::camera_mode::{
    BLEND_FIRST_PERSON, CAMERAS, CAMERA_LEN, FLYING_MODE, director_kind,
};
use sim_players::seats::camera_mode::DirectorKind;

/// The record whose byte `+5` is the pause flag.
const PAUSE: u32 = 0x0051_0c50;
/// The game time's pointer: `(i16) +2` is the ticks per second.
const TIME: u32 = 0x0051_0c54;
/// The seat inputs' pointer, `0x94` bytes per user.
const SEAT_INPUTS: u32 = 0x004e_d284;
const SEAT_INPUT_SIZE: u32 = 0x94;
/// `unit_flag_2`'s scale of the ticks per second.
const FLAG_SCALE: u32 = 0x0045_df20;
/// `range`'s scale of the draw (`1 / 65536`).
const DRAW_SCALE: u32 = 0x0045_dc50;
/// The smoothing bounds: the half-turn and the turn.
const HALF_TURN: u32 = 0x0054_7638;
const TURN: u32 = 0x0054_7634;

/// `fistp dword` at the tick's control word: rounded to nearest even, and
/// the integer indefinite (`i32::MIN`) for a NaN or a value out of range.
pub fn fistp(v: f32) -> i32 {
    if v.is_nan() || v >= 2_147_483_648.0 || v < -2_147_483_648.0 {
        i32::MIN
    } else {
        v.round_ties_even() as i32
    }
}

/// `(i16) [[0x510c54] + 2]` as a float, `movsx` and `cvtsi2ss`.
fn ticks_per_second(m: &dyn GuestMemory) -> Result<f32, MemFault> {
    Ok(m.u16(m.u32(TIME)?.wrapping_add(2))? as i16 as f32)
}

/// `0x155760(user)`: `0` when the user's engine row holds the first kind
/// and its float equals [`BLEND_FIRST_PERSON`]; `1` for the second kind; `2` for the
/// third, and for the fourth while its gate byte is set; otherwise `3`.
pub fn user_test(m: &dyn GuestMemory, user: u32) -> Result<u32, MemFault> {
    camera_mode_with(user, |addr| m.u32(addr), |addr| m.u8(addr), |a, b| {
        Ok(f32::from_bits(a) == f32::from_bits(b))
    })
}

pub(crate) fn camera_mode_with<E>(
    user: u32,
    word: impl Fn(u32) -> Result<u32, E>,
    byte: impl Fn(u32) -> Result<u8, E>,
    equal: impl FnOnce(u32, u32) -> Result<bool, E>,
) -> Result<u32, E> {
    let row = CAMERAS.wrapping_add(user.wrapping_mul(CAMERA_LEN));
    let kind = director_kind(word(row.wrapping_add(0xc))?);
    let blended = kind == DirectorKind::FirstPerson
        && !equal(word(row.wrapping_add(4))?, word(BLEND_FIRST_PERSON)?)?;
    let flying = kind == DirectorKind::Flying && byte(FLYING_MODE)? != 0;
    Ok(kind.mode(blended, flying) as u32)
}

/// `0x13cb40()`: byte `+5` of the pause record, `0` with no record.
pub fn paused(m: &dyn GuestMemory) -> Result<u8, MemFault> {
    let record = m.u32(PAUSE)?;
    if record == 0 { Ok(0) } else { m.u8(record.wrapping_add(5)) }
}

/// `0xc8a10(unit)`: bit 4 of the unit object's byte `+0x348`, `0` when its
/// byte `+0xaa` is set.
pub fn unit_flag(m: &dyn GuestMemory, unit: u32) -> Result<u8, MemFault> {
    let object = object_of(m, unit)?;
    if m.u8(object.wrapping_add(0xaa))? != 0 {
        return Ok(0);
    }
    Ok((m.u8(object.wrapping_add(0x348))? >> 4) & 1)
}

/// `0xd03b0(unit)`, with the tail call `0xe4050`: `0` when the unit
/// object's byte `+0xaa` is set; else `1` when its byte `+0xc1` bit 0 is
/// clear, its byte `+0x348` bit 0 is set, its signed byte `+0x399` is at
/// least the ticks per second scaled by [`FLAG_SCALE`] (rounded as `fistp`),
/// its byte `+0x3dc` is 1 or 3 and its word `+0x14` is `-1`.
pub fn unit_flag_2(m: &dyn GuestMemory, unit: u32) -> Result<u8, MemFault> {
    let object = object_of(m, unit)?;
    if m.u8(object.wrapping_add(0xaa))? != 0 {
        return Ok(0);
    }
    if m.u8(object.wrapping_add(0xc1))? & 1 != 0 || m.u8(object.wrapping_add(0x348))? & 1 == 0 {
        return Ok(0);
    }
    let limit = fistp(ticks_per_second(m)? * m.f32(FLAG_SCALE)?);
    if (m.u8(object.wrapping_add(0x399))? as i8 as i32) < limit {
        return Ok(0);
    }
    let kind = m.u8(object.wrapping_add(0x3dc))?;
    if (kind != 1 && kind != 3) || m.u32(object.wrapping_add(0x14))? != u32::MAX {
        return Ok(0);
    }
    Ok(1)
}

/// `0x187420(user)`: the greater of the seat inputs' floats `+0x74` and
/// `+0x78` (`comiss` then `jbe`: the second when the first is not above it,
/// a NaN included), as `xmm0`'s bits.
pub fn speed(m: &dyn GuestMemory, user: u32) -> Result<u32, MemFault> {
    let at = m.u32(SEAT_INPUTS)?.wrapping_add(user.wrapping_mul(SEAT_INPUT_SIZE));
    let (a, b) = (m.u32(at.wrapping_add(0x74))?, m.u32(at.wrapping_add(0x78))?);
    Ok(if f32::from_bits(a) > f32::from_bits(b) { a } else { b })
}

/// `0x187a40(user)`: the seat inputs' word `+0x42`, `0xffff` for no user
/// (`-1`).
pub fn held(m: &dyn GuestMemory, user: u32) -> Result<u16, MemFault> {
    if user == u32::MAX {
        return Ok(0xffff);
    }
    m.u16(m.u32(SEAT_INPUTS)?.wrapping_add(user.wrapping_mul(SEAT_INPUT_SIZE)).wrapping_add(0x42))
}

/// `0xcd660(unit)`: whether both of the unit object's slot bytes (`+0x212`
/// and `+0x213`) hold a weapon (neither is `0xff`).
pub fn unit_test(m: &dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let object = object_of(m, unit)?;
    Ok(m.u8(object.wrapping_add(0x212))? != 0xff && m.u8(object.wrapping_add(0x213))? != 0xff)
}

/// `0x24590(vector)`: the length of the three-float vector, as binary32.
/// The x87 sums the squares at 53-bit precision in the order `x`, `y`, `z`
/// and takes the square root there.
pub fn length(m: &dyn GuestMemory, vector: u32) -> Result<u32, MemFault> {
    let c = |o: u32| -> Result<f64, MemFault> { Ok(f64::from(m.f32(vector.wrapping_add(o))?)) };
    let (x, y, z) = (c(0)?, c(4)?, c(8)?);
    Ok(f32::to_bits((((x * x) + (y * y)) + (z * z)).sqrt() as f32))
}

/// `0x259d0(seed; lo, hi)`: steps the seed word the shared generator's way
/// (`seed * 0x19660d + 0x3c6ef35f`) and answers `lo + (hi - lo) * (draw / 65536)`
/// for the draw `seed >> 16`, as binary32. `seed` is the word's address.
pub fn range(m: &mut dyn GuestMemory, seed: u32, lo: u32, hi: u32) -> Result<u32, MemFault> {
    let next = m.u32(seed)?.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    m.set_u32(seed, next)?;
    let draw = f64::from(next >> 16) * f64::from(m.f32(DRAW_SCALE)?);
    let (lo, hi) = (f64::from(f32::from_bits(lo)), f64::from(f32::from_bits(hi)));
    Ok(f32::to_bits((((hi - lo) * draw) + lo) as f32))
}

/// `0x1469f0(seconds)`: the ticks, `fistp` of the ticks per second times the
/// seconds (binary32).
pub fn seconds_to_ticks(m: &dyn GuestMemory, seconds: u32) -> Result<u32, MemFault> {
    Ok(fistp(ticks_per_second(m)? * f32::from_bits(seconds)) as u32)
}

/// `0xb6780(record)`: a channel record names something (its word `+0x68`,
/// word `+0` and word `+6` are not `-1`).
pub fn animation_valid(m: &dyn GuestMemory, record: u32) -> Result<bool, MemFault> {
    Ok(m.u32(record.wrapping_add(0x68))? != u32::MAX
        && m.u32(record)? != u32::MAX
        && m.u16(record.wrapping_add(6))? != 0xffff)
}

/// Both the transform map and the pose overlay reload the node table for
/// every entry, including ones whose palette slots will be skipped.
pub(super) fn model_node(m: &dyn GuestMemory, model: Mode, index: u32) -> Result<ModeNodes, MemFault> {
    let table = m.u32(model.addr_of(Mode::NODES))?;
    Ok(ModeNodes::at(table.wrapping_add(index.wrapping_mul(ModeNodes::SIZE))))
}

/// `0x1cbdb0(eax manager; transform, count, out)`, which calls `0x1dd4c0`:
/// writes the count of the transform tag's entries (word `+0x48`) to
/// `count`, and for each entry (`0x60` bytes at the pointer `+0x4c`, the name
/// first) the index of the node of the manager's graph with that name
/// ([`Manager::node_index`], `0x1cbde0`) to `out[i]`. `al` is whether every
/// name was found.
pub fn transform(m: &mut dyn GuestMemory, manager: u32, transform: u32, count: u32, out: u32) -> Result<bool, MemFault> {
    let manager = Manager(manager);
    let graph = manager.graph(|addr| m.u32(addr))?.graph;
    let model = Mode::at(tag_data_raw(m, transform)?);
    m.set_u32(count, m.u32(model.addr_of(Mode::NODES_COUNT))?)?;
    let mut found = true;
    let mut i = 0u32;
    while (i as i32) < m.u32(model.addr_of(Mode::NODES_COUNT))? as i32 {
        let entry = model_node(m, model, i)?;
        let nodes = m.i32(Jmad::NODES_COUNT.at(graph))?;
        // The name is read only when the graph has nodes, as the guest does.
        let node = if nodes > 0 { manager.node_index(m, m.u32(entry.addr_of(ModeNodes::NAME))?)? } else { None };
        let node = node.unwrap_or(u32::MAX);
        m.set_u32(out.wrapping_add(i.wrapping_mul(4)), node)?;
        found &= node != u32::MAX;
        i += 1;
    }
    Ok(found)
}

/// `0xbff60(input; previous)`: the difference `input - previous` wrapped
/// into `[-half, half]` by one turn (`comiss` then `jb`: a NaN is not
/// wrapped), as `xmm0`'s bits.
pub fn smooth(m: &dyn GuestMemory, input: u32, previous: u32) -> Result<u32, MemFault> {
    let half = m.f32(HALF_TURN)?;
    let turn = m.f32(TURN)?;
    let mut d = f32::from_bits(input) - f32::from_bits(previous);
    // `comiss d, half; jb`: skipped when below or unordered.
    if d >= half {
        d -= turn;
    }
    // `comiss -half, d; jb`: skipped when -half is below d or unordered.
    let low = 0.0f32 - half;
    if !(low < d) && !(low.is_nan() || d.is_nan()) {
        d += turn;
    }
    Ok(d.to_bits())
}

/// `0x11eed0` (`edi` position, `esi` velocity, the speed bound in `xmm5`,
/// `dl` 0; the target, the tick, the acceleration bound, `lo` and `hi` on the
/// stack): one axis a tick, as `sim_anim::filter::step` computes it on the
/// tick's control words (MXCSR `0x1f80`, x87 `0x27f`, an empty x87 stack).
/// The position and the velocity are written back; the answer is `al`, whether
/// the axis snapped to its target.
pub fn filter(
    m: &mut dyn GuestMemory,
    position: u32,
    velocity: u32,
    speed: u32,
    args: [u32; 5],
) -> Result<bool, MemFault> {
    use crate::filter_step::{In, step};
    let mut window = [0u32; 9];
    window[4..].copy_from_slice(&args);
    let mut xmm = [0u128; 8];
    xmm[5] = u128::from(speed);
    let input = In {
        velocity: m.u32(velocity)?,
        position: m.u32(position)?,
        window,
        xmm,
        mxcsr: 0x1f80,
        fpu: crate::light_constants::X87::new(0x027f).0,
        wrap: false,
        half: m.u32(0x0045_dbbc)?,
        two: m.u32(0x0045_dc0c)?,
    };
    let out = step(&input).unwrap_or_else(|d| panic!("first-person filter 11eed0: {d}"));
    m.set_u32(velocity, out.velocity)?;
    m.set_u32(position, out.position)?;
    Ok(out.snapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use crate::animation_manager::tick_timer;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0, 0x1000).map(0x0045_0000, 0x1_0000).map(0x004e_0000, 0x1_0000).map(0x0051_0000, 0x1000);
        g.map(0x0054_7000, 0x1000).map(0x0060_0000, 0x1000).map(0x0051_e000, 0x1000);
        g
    }

    #[test]
    fn an_empty_graph_never_dereferences_the_model_node_name() {
        let mut m = guest();
        let (manager, tags, graph, model, count, out) = (0x100, 0x200, 0x300, 0x400, 0x500, 0x504);
        m.put_u32(guest_layout::tags::TAG_ENTRIES_GLOBAL, tags);
        m.put_u32(manager + 0x68, 0xe000_0000).put_u32(tags + 8, graph);
        m.put_u32(tags + 0x18, model).put_u32(model + 0x48, 1).put_u32(model + 0x4c, 0x80000);
        assert_eq!(transform(&mut m, manager, 0xe001_0001, count, out), Ok(false));
        assert_eq!((m.u32(count), m.u32(out)), (Ok(1), Ok(u32::MAX)));
        m.put_u32(graph + 0xc, 1);
        assert_eq!(transform(&mut m, manager, 0xe001_0001, count, out).unwrap_err().addr, 0x80000);
    }

    /// `fistp` rounds to nearest even and gives the integer indefinite out of range.
    #[test]
    fn fistp_rounds_to_even_and_flags_overflow() {
        let r = [0.5f32, 1.5, 2.5, -0.5, -1.5, 2147483648.0, f32::NAN].map(fistp);
        assert_eq!(r, [0, 2, 2, 0, -2, i32::MIN, i32::MIN]);
    }

    /// A timer counts up to its limit and stops with bit 1; counting down it stops at 0.
    #[test]
    fn a_timer_counts_and_runs_out() {
        let mut g = guest();
        let t = 0x0060_0000;
        g.put_u8(t + 1, 2).put_u8(t + 3, 1);
        assert_eq!(tick_timer(&mut g, t), Ok(true));
        assert_eq!((g.u8(t), g.u8(t + 3)), (Ok(1), Ok(1)));
        assert_eq!(tick_timer(&mut g, t), Ok(true));
        assert_eq!((g.u8(t), g.u8(t + 3)), (Ok(2), Ok(3)));
        assert_eq!(tick_timer(&mut g, t), Ok(false));
        g.put_u8(t, 1).put_u8(t + 3, 0);
        assert_eq!(tick_timer(&mut g, t), Ok(true));
        assert_eq!((g.u8(t), g.u8(t + 3)), (Ok(0), Ok(2)));
        g.put_u8(t + 1, 0);
        assert_eq!(tick_timer(&mut g, t), Ok(false));
    }

    /// The user test's four kinds and the float's equality.
    #[test]
    fn the_user_test_tells_the_kinds_apart() {
        let mut g = guest();
        let row = CAMERAS + CAMERA_LEN;
        g.put_u32(BLEND_FIRST_PERSON, 1.0f32.to_bits());
        g.put_u32(row + 0xc, 0x0023_c110).put_u32(row + 4, 1.0f32.to_bits());
        assert_eq!(user_test(&g, 1), Ok(0));
        g.put_u32(row + 4, f32::NAN.to_bits());
        assert_eq!(user_test(&g, 1), Ok(3));
        g.put_u32(row + 0xc, 0x0023_cbb0);
        assert_eq!(user_test(&g, 1), Ok(1));
        g.put_u32(row + 0xc, 0x0016_c840);
        assert_eq!(user_test(&g, 1), Ok(2));
        g.put_u32(row + 0xc, 0x0023_d090).put_u8(FLYING_MODE, 0);
        assert_eq!(user_test(&g, 1), Ok(3));
        g.put_u8(FLYING_MODE, 1);
        assert_eq!(user_test(&g, 1), Ok(2));
    }

    /// The seat inputs: the greater speed, and no held word for no user.
    #[test]
    fn the_seat_inputs_answer_speed_and_held() {
        let mut g = guest();
        g.put_u32(SEAT_INPUTS, 0x0060_0000);
        let at = 0x0060_0000 + SEAT_INPUT_SIZE;
        g.put_u32(at + 0x74, 2.0f32.to_bits()).put_u32(at + 0x78, 1.0f32.to_bits()).put_u16(at + 0x42, 7);
        assert_eq!(speed(&g, 1), Ok(2.0f32.to_bits()));
        g.put_u32(at + 0x74, 0.5f32.to_bits());
        assert_eq!(speed(&g, 1), Ok(1.0f32.to_bits()));
        assert_eq!((held(&g, 1), held(&g, u32::MAX)), (Ok(7), Ok(0xffff)));
    }

    /// The smoothing wraps a difference past half a turn back by a turn.
    #[test]
    fn smooth_wraps_the_difference() {
        let mut g = guest();
        g.put_u32(HALF_TURN, 0.5f32.to_bits()).put_u32(TURN, 1.0f32.to_bits());
        let s = |a: f32, b: f32| f32::from_bits(smooth(&g, a.to_bits(), b.to_bits()).unwrap());
        assert_eq!((s(0.25, 0.0), s(0.75, 0.0), s(0.0, 0.75), s(0.5, 0.0)), (0.25, -0.25, 0.25, 0.5));
    }

    /// The vector length, and the range's step of the seed word.
    #[test]
    fn length_and_range() {
        let mut g = guest();
        for (k, v) in [3.0f32, 4.0, 12.0].into_iter().enumerate() {
            g.put_u32(0x0060_0000 + 4 * k as u32, v.to_bits());
        }
        assert_eq!(length(&g, 0x0060_0000), Ok(13.0f32.to_bits()));
        g.put_u32(DRAW_SCALE, (1.0f32 / 65536.0).to_bits()).put_u32(0x0060_0100, 0);
        let v = f32::from_bits(range(&mut g, 0x0060_0100, 2.0f32.to_bits(), 6.0f32.to_bits()).unwrap());
        assert_eq!(g.u32(0x0060_0100), Ok(0x3c6e_f35f));
        assert_eq!(v, 2.0 + 4.0 * ((0x3c6e_f35fu32 >> 16) as f32 / 65536.0));
    }
}
