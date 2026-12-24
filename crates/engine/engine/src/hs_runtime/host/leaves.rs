//! The guest leaves the generated builtins call (`cargo xtask gen hs-gen`,
//! docs/formats/hs/hs_vm.md, "The generator"). Each `HS leaf` signature
//! gives the retail call target of the `pub fn leaf_<name>` below it.
//! Evaluators calling the same address share one generated host method.
pub(super) use super::super::ai::body as object_body;
use super::super::ai::{self, NONE};
use super::function_variables::Table;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::tag_data_raw;
use sim_core::det::{self, Fp, X87};
use sim_tags::generated::layout::{Hlmt, Obje, Vehi, VehiSeats};

/// The scene block pointer (`[0x004de2f4]`), the degrees-to-radians
/// constant, and the default light falloff real (`[0x0044ae88]`).
const SCENE: u32 = 0x004d_e2f4;
const RADIANS: u32 = 0x0045_dc54;
const LIGHT_FALLOFF: u32 = 0x0044_ae88;
/// The object array pointer (`[0x004e0300]`, its data at `+0x44`, twelve
/// bytes a slot, the body pointer at `+8`), the game time block pointer (`[0x00510c54]`,
/// the tick rate word at `+2` and the tick at `+8`) and one thirtieth.
pub(super) const OBJECTS: u32 = 0x004e_0300;
const GAME_TIME: u32 = 0x0051_0c54;
const THIRTIETH: u32 = 0x0045_dc6c;
/// The controls block pointer (`[0x004e8c20]`), the players array pointer
/// (`[0x004e8c24]`), the profile table, the bink movie block pointer
/// (`[0x004e9194]`) and its two scale reals.
const CONTROLS: u32 = 0x004e_8c20;
pub(super) const PLAYERS: u32 = 0x004e_8c24;
const PROFILES: u32 = 0x0051_ea18;
const BINK: u32 = 0x004e_9194;
const BINK_SCALE: u32 = 0x0045_dc70;
const BINK_UNIT: u32 = 0x0045_dcfc;
/// The MXCSR the guest runs under: every exception masked.
const MXCSR: u32 = 0x1f80;
/// The x87 control word the guest runs under: 53-bit precision, round to
/// nearest, every exception masked.
const CONTROL: u16 = 0x027f;

/// `0 - x` in SSE (`subss`): a NaN answers itself, quieted.
fn negate_from_zero(bits: u32) -> u32 {
    let x = f32::from_bits(bits);
    if x.is_nan() { bits | 0x0040_0000 } else { (0.0f32 - x).to_bits() }
}

/// The light direction of yaw and pitch (degrees) in the order the leaves
/// compute it on the x87 stack: `-(cos a cos b)`, `-(sin b cos a)`,
/// `-(sin a)`, each stored as a single before the negation.
fn direction(m: &dyn GuestMemory, yaw: u32, pitch: u32) -> Result<[u32; 3], MemFault> {
    let x = X87::new(CONTROL);
    let k = x.load32(m.u32(RADIANS)?);
    let a = x.mul(x.load32(yaw), k);
    let b = x.mul(x.load32(pitch), k);
    let (cos_a, cos_b) = (x.cos(a), x.cos(b));
    let first = x.store32(x.mul(cos_b, cos_a));
    let second = x.store32(x.mul(x.sin(b), cos_a));
    let third = x.store32(x.sin(a));
    Ok([first, second, third].map(negate_from_zero))
}

/// HS leaf `0x000bbfc0(yaw, pitch, r, g, b)`: the primary light of the scene block.
/// The direction at `+0x48`, the colour at `+0x3c`, the direction copied to
/// `+0x28`, the falloff at `+0x34` and `+0x38`, and the dirty word `+0x6c`.
pub fn leaf_cinematic_lighting_set_primary_light(m: &mut dyn GuestMemory, yaw: u32, pitch: u32, r: u32, g: u32, b: u32) -> Result<(), MemFault> {
    let scene = m.u32(SCENE)?;
    let at = |offset: u32| scene.wrapping_add(offset);
    let [x, y, z] = direction(m, yaw, pitch)?;
    for (offset, bits) in [(0x48, x), (0x4c, y), (0x50, z), (0x3c, r), (0x40, g), (0x44, b)] {
        m.set_u32(at(offset), bits)?;
    }
    let falloff = m.u32(LIGHT_FALLOFF)?;
    for (offset, bits) in [(0x28, x), (0x2c, y), (0x30, z), (0x34, falloff), (0x38, falloff)] {
        m.set_u32(at(offset), bits)?;
    }
    m.set_u16(at(0x6c), 0xffff)
}

/// HS leaf `0x000bc070(yaw, pitch, r, g, b)`: the secondary light: the direction at
/// `+0x60` and the colour at `+0x54`.
pub fn leaf_cinematic_lighting_set_secondary_light(m: &mut dyn GuestMemory, yaw: u32, pitch: u32, r: u32, g: u32, b: u32) -> Result<(), MemFault> {
    let scene = m.u32(SCENE)?;
    let [x, y, z] = direction(m, yaw, pitch)?;
    for (offset, bits) in [(0x60, x), (0x64, y), (0x68, z), (0x54, r), (0x58, g), (0x5c, b)] {
        m.set_u32(scene.wrapping_add(offset), bits)?;
    }
    Ok(())
}

/// Apply an immediate script override to a live object without displacing
/// a different object's animation when the shared variable table is full.
pub fn try_set_object_function(
    m: &mut dyn GuestMemory,
    object: guest_layout::DatumHandle,
    name: u32,
    value: f32,
) -> Result<bool, MemFault> {
    if matches!(name, 0 | u32::MAX) || !value.is_finite()
        || guest_layout::view::objects::get(m, object)?.is_none()
    {
        return Ok(false);
    }
    let table = Table::open(m)?;
    if !table.is_installed() {
        return Ok(false);
    }
    for row in Table::SLOTS {
        let owner = m.u32(table.owner_at(row))?;
        if owner == Table::FREE || (owner == object.raw() && m.u32(table.slot(row).name_at())? == name) {
            leaf_object_scripting_set_function_variable(m, object.raw(), name, value.to_bits(), 0)?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// HS leaf `0x0010ab80(object, name, value, seconds)` (`seconds` in xmm4): start an
/// object function variable easing to `value` over `seconds * 1/30`
/// seconds. The slot (of the table `function_variables` lays out) is the one
/// already easing this object's name (its current value, `0x0010aac0`, becomes the start),
/// else the first free one, else the one with the least start tick (none
/// when every tick is `i32::MAX`: the slot before the table). The object's
/// byte `+0xc1` gains bit 1.
pub fn leaf_object_scripting_set_function_variable(m: &mut dyn GuestMemory, object: u32, name: u32, value: u32, seconds: u32) -> Result<(), MemFault> {
    let mut fp = Fp::guest(MXCSR);
    let seconds = fp.mul(seconds, m.u32(THIRTIETH)?);
    if object == u32::MAX || name == 0 || name == u32::MAX {
        return Ok(());
    }
    let table = Table::open(m)?;
    let clock = m.u32(GAME_TIME)?;
    let now = m.u32(clock.wrapping_add(8))?;
    let mut found = None;
    for i in Table::SLOTS {
        if m.u32(table.owner_at(i))? == object && m.u32(table.slot(i).name_at())? == name {
            found = Some(i);
            break;
        }
    }
    let (current, index) = match found {
        Some(i) => {
            let at = table.slot(i);
            let (start, end) = (m.u32(at.start_at())?, m.u32(at.target_at())?);
            let elapsed = now.wrapping_sub(m.u32(at.tick_at())?) as i32;
            let length = m.u32(at.length_at())? as i32;
            let current = if elapsed >= length || length == 0 {
                end
            } else {
                let fraction = fp.div(det::from_int(elapsed), det::from_int(length));
                let span = fp.sub(end, start);
                let travel = fp.mul(fraction, span);
                fp.add(travel, start)
            };
            (current, i)
        }
        None => {
            let (mut free, mut oldest, mut least) = (None, u32::MAX, i32::MAX);
            for i in Table::SLOTS {
                if m.u32(table.owner_at(i))? == Table::FREE {
                    free = Some(i);
                    break;
                }
                let tick = m.u32(table.slot(i).tick_at())? as i32;
                if tick < least {
                    (least, oldest) = (tick, i);
                }
            }
            (value, free.unwrap_or(oldest))
        }
    };
    let pool = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let body = m.u32(pool.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
    m.set_u32(table.owner_at(index), object)?;
    let at = table.slot(index);
    m.set_u32(at.name_at(), name)?;
    m.set_u32(at.start_at(), current)?;
    m.set_u32(at.target_at(), value)?;
    let clock = m.u32(GAME_TIME)?;
    m.set_u32(at.tick_at(), m.u32(clock.wrapping_add(8))?)?;
    let seconds = if det::comiss(0, seconds) == Some(std::cmp::Ordering::Greater) { 0 } else { seconds };
    let rate = i32::from(m.u16(clock.wrapping_add(2))? as i16);
    let ticks = fp.mul(det::from_int(rate), seconds);
    let x = X87::new(CONTROL);
    m.set_u32(at.length_at(), x.fist32(x.load32(ticks)) as u32)?;
    let flags = m.u8(body.wrapping_add(0xc1))?;
    m.set_u8(body.wrapping_add(0xc1), flags | 2)
}

/// HS leaf `0x00187ec0()`: whether the look invert byte (`+0x1a` of the 28-byte
/// profile record, table `0x0051ea18`) is set for the first controller
/// slot in use: slot `i` of `[0x004e8c20] + 0xc` (four, `-1` free) names a
/// player of the players array (`[0x004e8c24]`, `0x21c` bytes each), whose
/// word `+0x24` indexes the profile table. No slot or no profile answers 0.
pub fn leaf_player0_controller_get_look_invert(m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let controls = m.u32(CONTROLS)?;
    let mut player = None;
    for i in 0..4 {
        let handle = m.u32(controls.wrapping_add(0xc + 4 * i))?;
        if handle != u32::MAX {
            player = Some(handle);
            break;
        }
    }
    let Some(handle) = player else { return Ok(0) };
    let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
    let profile = m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(0x21c)).wrapping_add(0x24))?;
    if profile == u32::MAX {
        return Ok(0);
    }
    Ok(u32::from(m.u8(PROFILES.wrapping_add(profile.wrapping_mul(0x1c)).wrapping_add(0x1a))?))
}

/// HS leaf `0x001564e0()`: the Bink movie's remaining time in HS ticks, `0` with no
/// movie (`[0x004e9194]`). With the block's words `+8` (frames, `n`),
/// `+0xc`, `+0x14` (`d`) and `+0x18` (`k`) the integer part is
/// `((k * n * 1000 / d) * (n - [+0xc])) / max(n, 1)` in 32-bit unsigned
/// arithmetic, then scaled by the two reals at `0x0045dc70` and
/// `0x0045dcfc` and rounded by `fistp`; a result of 0 or less answers 0. A
/// `d` of 0 is the guest's divide fault.
pub fn leaf_bink_playback_time_left_hs_ticks(m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let bink = m.u32(BINK)?;
    if bink == 0 {
        return Ok(0);
    }
    let at = |offset: u32| bink.wrapping_add(offset);
    let frames = m.u32(at(8))?;
    let behind = frames.wrapping_sub(m.u32(at(0xc))?);
    let scaled = m.u32(at(0x18))?.wrapping_mul(frames).wrapping_mul(1000);
    let divisor = m.u32(at(0x14))?;
    assert!(divisor != 0, "the bink time divides by zero (0x00156509): the guest faults");
    let rate = scaled / divisor;
    let time = rate.wrapping_mul(behind) / frames.max(1);
    let mut fp = Fp::guest(MXCSR);
    let first = fp.mul(det::from_int(time as i32), m.u32(BINK_SCALE)?);
    let real = fp.mul(first, m.u32(BINK_UNIT)?);
    let x = X87::new(CONTROL);
    Ok(x.fist32(x.load32(real)).max(0) as u32)
}

/// The director flag byte pointer (`[0x004e8c34]`), the four director
/// records (`0x004e8c44`, `0x140` bytes each: the camera callback at
/// `+0xc`, the state at `+0x10` and `+0x14`, the seat word at `+0x58`, the
/// blend real at `+0x10c`, the flag byte at `+0x108`), the scripted camera
/// callback `0x0016c840`, the first-person callback `0x0023c110`, the real
/// one (`0x0045dbc0`), the scripted camera state pointer (`[0x00510c6c]`:
/// the on byte at `+0`, the changed byte at `+1`, the cutscene point
/// words at `+0x40` and `+0x42`) and the scenario block pointer
/// (`[0x004e0350]`: the cutscene camera point count at `+0x1e8`, their
/// array at `+0x1ec`, `0x40` bytes each).
const DIRECTOR_FLAG: u32 = 0x004e_8c34;
const DIRECTORS: u32 = 0x004e_8c44;
const DIRECTOR_STRIDE: u32 = 0x140;
const SCRIPTED_CALLBACK: u32 = 0x0016_c840;
const FIRST_PERSON_CALLBACK: u32 = 0x0023_c110;
const FOLLOWING_CALLBACK: u32 = 0x0023_cbb0;
const ONE: u32 = 0x0045_dbc0;
const SCRIPTED_CAMERA: u32 = 0x0051_0c6c;
const SCENARIO: u32 = 0x004e_0350;

/// The five seat values `0x000c7070` tests (`0x00467430` to `0x00467444`).
const SEAT_VALUES: u32 = 0x0046_7430;
const SEAT_VALUES_END: u32 = 0x0046_7444;

/// `0x000badc0(handle, mask)`: the body of the object of `handle` when the
/// slot is live (the array's count at `+0x38`, the slot size at `+0x24`, the
/// salt word at `+0` equal to the handle's high word) and its type byte
/// (`+3`) is in `mask`, else 0.
fn typed_body(m: &mut dyn GuestMemory, handle: u32, mask: u32) -> Result<u32, MemFault> {
    if handle == u32::MAX {
        return Ok(0);
    }
    let array = m.u32(OBJECTS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.u32(array.wrapping_add(0x38))? as i32 {
        return Ok(0);
    }
    let slot = m
        .u32(array.wrapping_add(0x24))?
        .wrapping_mul(index)
        .wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let salt = m.u16(slot)? as i16;
    if salt == 0 || i32::from(salt) != (handle as i32 >> 16) {
        return Ok(0);
    }
    let kind = m.u8(slot.wrapping_add(3))?;
    if mask & (1u32 << (kind & 31)) == 0 {
        return Ok(0);
    }
    m.u32(slot.wrapping_add(8))
}

/// The unit's seat block (`body + movsx [body + 0x12a]`).
fn seat_block(m: &mut dyn GuestMemory, unit: u32) -> Result<u32, MemFault> {
    let body = object_body(m, unit)?;
    let offset = m.u16(body.wrapping_add(0x12a))? as i16 as i32 as u32;
    Ok(body.wrapping_add(offset))
}

/// `0x0010f5f0(unit)`: the seat value (`+0x7c` of the seat block), `-1` when
/// the block's `+0x68` or `+0` dword or its `+6` word is `-1`.
fn seat_value(m: &mut dyn GuestMemory, unit: u32) -> Result<u32, MemFault> {
    let block = seat_block(m, unit)?;
    if m.u32(block.wrapping_add(0x68))? == u32::MAX
        || m.u32(block)? == u32::MAX
        || m.u16(block.wrapping_add(6))? == 0xffff
    {
        return Ok(u32::MAX);
    }
    m.u32(block.wrapping_add(0x7c))
}

/// `0x000c7070(unit)`: whether the seat value is one of the five dwords at
/// `0x00467430`.
fn seat_in_table(m: &mut dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let block = seat_block(m, unit)?;
    let value = m.u32(block.wrapping_add(0x7c))?;
    let mut at = SEAT_VALUES;
    while at < SEAT_VALUES_END {
        if m.u32(at)? == value {
            return Ok(true);
        }
        at += 4;
    }
    Ok(false)
}

/// `0x00155810(unit, &out)`: the seat classifier. Returns the answer word
/// (`ax`) and the out word. No unit body (a biped or vehicle: mask 3) or no
/// parent answers 0 and 0. A parent of type biped or vehicle whose tag's seat
/// definition (`[tag data + 0x1cc] + seat * 0xb0`, the seat index a word at
/// `+0x1fc` of the unit body) has flag bit 6 answers 1 and out 1 when
/// `0x000c7070` accepts the unit, 1 and out 3 when the seat value is
/// `0x0400004a`; every other case answers flag bit 4 and out 2.
fn classify_seat(m: &mut dyn GuestMemory, unit: u32) -> Result<(u16, u16), MemFault> {
    let body = typed_body(m, unit, 3)?;
    if body == 0 {
        return Ok((0, 0));
    }
    let parent = m.u32(body.wrapping_add(0x14))?;
    if parent == u32::MAX {
        return Ok((0, 0));
    }
    let parent_body = object_body(m, parent)?;
    let value = seat_value(m, unit)?;
    let kind = m.u8(parent_body.wrapping_add(0xaa))?;
    if (1u32 << (kind & 31)) & 3 == 0 {
        return Ok((0, 2));
    }
    let tag = u32::from(m.u16(parent_body)?);
    let data = tag_data_raw(m, tag)?;
    let seat = m.u16(body.wrapping_add(0x1fc))? as i16 as i32;
    let seats = m.u32(Vehi::SEATS.at(data))?;
    let flags = m.u32(seat_at(seats, seat as u32).addr_of(VehiSeats::FLAGS))?;
    let local = ((flags >> 4) & 1) as u16;
    if (flags >> 6) & 1 == 0 {
        return Ok((local, 2));
    }
    if seat_in_table(m, unit)? {
        return Ok((1, 1));
    }
    if value == 0x0400_004a {
        return Ok((1, 3));
    }
    Ok((local, 2))
}

/// HS leaf `0x00155a30(on)`: `camera_control`. The director flag byte takes `on`.
/// With `on` each of the four directors installs the scripted camera
/// callback (`0x0016c840`, blend 1, flag 0). Without it each installs the
/// callback of the player's unit seat: `0x00155810` (`classify_seat`, over
/// the unit handle at `+0x2c` of the player of local slot `i` of
/// `[0x004e8c20] + 0xc`, `-1` for no player) answers 1 for the following
/// camera (`0x0023cbb0`: the record's bytes `+0x10` to `+0x14` and word
/// `+0x16` zeroed, `+0x18` and `+0x1c` set to -1, `+0x20` and `+0x24`
/// zeroed, `+0x28` one) and any other answer for first person
/// (`0x0023c110`, the dwords `+0x10` and `+0x14` zeroed); the out word lands
/// at `+0x58`. Either way the scripted camera state's on byte takes `on` and
/// its changed byte 1.
pub fn leaf_director_script_camera(m: &mut dyn GuestMemory, on: u8) -> Result<(), MemFault> {
    let flag = m.u32(DIRECTOR_FLAG)?;
    m.set_u8(flag, on)?;
    let one = m.u32(ONE)?;
    let state = m.u32(SCRIPTED_CAMERA)?;
    let controls = m.u32(CONTROLS)?;
    for user in 0..4u32 {
        let record = DIRECTORS + user * DIRECTOR_STRIDE;
        if on != 0 {
            m.set_u32(record + 0xc, SCRIPTED_CALLBACK)?;
            m.set_u32(record + 0x10c, one)?;
            m.set_u8(record + 0x108, 0)?;
        } else {
            let handle = m.u32(controls.wrapping_add(0xc + 4 * user))?;
            let unit = if handle != u32::MAX {
                let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
                m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(0x21c)).wrapping_add(0x2c))?
            } else {
                u32::MAX
            };
            let (answer, out) = classify_seat(m, unit)?;
            let callback = if answer == 1 {
                for at in [0x10, 0x11, 0x12, 0x13, 0x14] {
                    m.set_u8(record + at, 0)?;
                }
                m.set_u16(record + 0x16, 0)?;
                m.set_u32(record + 0x18, u32::MAX)?;
                m.set_u16(record + 0x1c, 0xffff)?;
                m.set_u32(record + 0x20, 0)?;
                m.set_u32(record + 0x24, 0)?;
                m.set_u32(record + 0x28, one)?;
                FOLLOWING_CALLBACK
            } else {
                m.set_u32(record + 0x10, 0)?;
                m.set_u32(record + 0x14, 0)?;
                FIRST_PERSON_CALLBACK
            };
            m.set_u32(record + 0xc, callback)?;
            m.set_u32(record + 0x10c, one)?;
            m.set_u8(record + 0x108, 0)?;
            m.set_u16(record + 0x58, out)?;
        }
        m.set_u8(state, on)?;
        m.set_u8(state.wrapping_add(1), 1)?;
    }
    Ok(())
}

/// HS leaf `0x0016c2f0(ticks, -1)` with the point in `dx` (`ticks` the first stack
/// argument, `-1` the second and constant): `camera_set`. A point word below 0 or at
/// or past the scenario's cutscene camera point count does nothing. Else the
/// scripted camera state (`[0x00510c6c]`) takes the changed word 1 at `+2`
/// and byte 1 at `+1`, the point at `+0x40` and its word `+2` at `+0x42`,
/// its position (`+0x28`, 12 bytes) at `+0x18`, the forward at `+0x24` and
/// up at `+0x30` of the angle basis (`0x0011df60`, over the three reals at
/// `+0x34`: yaw, pitch, roll, as `0x00141ce0`), the length in game ticks
/// `ticks / 30 * tick rate` rounded by `fistp` at `+0x14`, and `-1` at
/// `+0x3c`. The immediate director (`0x001554b0(0)`) and observer
/// (`0x0016f280(1e-4)`) updates are queued (`sim_seats::camera::frame::queue_immediate`):
/// the frame's own director and observer entries run them first.
pub fn leaf_scripted_camera_set(m: &mut dyn GuestMemory, ticks: u16, point: u16) -> Result<(), MemFault> {
    let index = point as i16;
    if index < 0 {
        return Ok(());
    }
    let scenario = m.u32(SCENARIO)?;
    if i32::from(index) >= m.u32(scenario.wrapping_add(0x1e8))? as i32 {
        return Ok(());
    }
    let points = m.u32(scenario.wrapping_add(0x1ec))?;
    let record = points.wrapping_add((index as i32 as u32) << 6);
    let state = m.u32(SCRIPTED_CAMERA)?;
    let at = |offset: u32| state.wrapping_add(offset);
    m.set_u16(at(2), 1)?;
    m.set_u8(at(1), 1)?;
    let ticks = i32::from(ticks as i16);
    let mut fp = Fp::guest(MXCSR);
    let seconds = fp.mul(det::from_int(ticks), m.u32(THIRTIETH)?);
    let sequence = m.u16(record.wrapping_add(2))?;
    m.set_u16(at(0x42), sequence)?;
    m.set_u16(at(0x40), index as u16)?;
    for i in 0..3 {
        let word = m.u32(record.wrapping_add(0x28 + 4 * i))?;
        m.set_u32(at(0x18 + 4 * i), word)?;
    }
    let angle = |i: u32| m.u32(record.wrapping_add(0x34 + 4 * i));
    let (forward, up) = axes(&mut fp, angle(0)?, angle(1)?, angle(2)?);
    for i in 0..3 {
        m.set_u32(at(0x24 + 4 * i as u32), forward[i])?;
        m.set_u32(at(0x30 + 4 * i as u32), up[i])?;
    }
    let clock = m.u32(GAME_TIME)?;
    let rate = i32::from(m.u16(clock.wrapping_add(2))? as i16);
    let length = fp.mul(det::from_int(rate), seconds);
    let x = X87::new(CONTROL);
    m.set_u32(at(0x14), x.fist32(x.load32(length)) as u32)?;
    m.set_u32(at(0x3c), u32::MAX)?;
    #[cfg(feature = "runtime-glue")]
    crate::sim_seats::camera::frame::queue_immediate();
    Ok(())
}

/// `0x0011df60(yaw, pitch, roll)`: the forward and up axes of the angle
/// matrix `0x00141ce0` builds (the guest stores each x87 sine and cosine as a
/// binary32).
fn axes(fp: &mut Fp, yaw: u32, pitch: u32, roll: u32) -> ([u32; 3], [u32; 3]) {
    let x = X87::new(CONTROL);
    let sincos = |angle: u32| {
        let a = x.load32(angle);
        (x.store32(x.sin(a)), x.store32(x.cos(a)))
    };
    let (sr, cr) = sincos(roll);
    let (sp, cp) = sincos(pitch);
    let (sy, cy) = sincos(yaw);
    let sp_sr = fp.mul(sp, sr);
    let sp_cr = fp.mul(sp, cr);
    let skew = fp.mul(sp_sr, cy);
    let fx = fp.mul(cy, cp);
    let sy_cr = fp.mul(sy, cr);
    let fy = fp.sub(sy_cr, skew);
    let a = fp.mul(sp_cr, cy);
    let b = fp.mul(sy, sr);
    let fz = fp.add(a, b);
    let ux = fp.sub(0, sp);
    let cp_sr = fp.mul(cp, sr);
    let uy = fp.sub(0, cp_sr);
    let uz = fp.mul(cp, cr);
    ([fx, fy, fz], [ux, uy, uz])
}

// ------------------------------------------------------------------ AI leaves
//
// The AI builtins' leaves walk the actors, squads and groups an AI reference
// names (`ai::Walk`, `ai::Tree`: iterator setup `0x00272d90`, step
// `0x00272e20`) over the datum arrays in guest memory; `sim-ai`'s store has
// no typed view the host can reach yet.

/// The command script array pointer (`[0x00502408]`,
/// `0xd4` bytes a record), the command script actor and its marker
/// (`[0x0050240c]`, `[0x00502410]`) and the pinned health limit real.
const COMMAND_SCRIPTS: u32 = 0x0050_2408;
const SCRIPT_ACTOR: u32 = 0x0050_240c;
const SCRIPT_ACTIVE: u32 = 0x0050_2410;
const PINNED_LIMIT: u32 = 0x0045_df24;
const COMMAND_SCRIPT: u32 = 0xd4;
/// The scenario's group count (`[0x004e0350] + 0x158`).
const GROUP_COUNT: u32 = 0x158;
/// A unit's running custom animation: the word at `+0x12a` of an object
/// body offsets to a block whose `+0x7c` holds the animation's id.
const CUSTOM_ANIMATION: u32 = 0x0e00_00c2;

/// Resolve the body's live object definition and its optional model.
fn object_model(m: &dyn GuestMemory, body: u32) -> Result<Option<Hlmt>, MemFault> {
    let definition = tag_data_raw(m, m.u32(body)?)?;
    let model = m.u32(Obje::MODEL.at(definition))?;
    if model == NONE {
        return Ok(None);
    }
    Ok(Some(Hlmt::at(tag_data_raw(m, model)?)))
}

/// Whether an object body is pinned (`0x002732e0`'s test): its health is
/// at or under the limit real, and either its flag word's bit 14 is set or
/// the first byte of its model's list at `+0x64` has its sign bit set
/// (`+0x60` of the model's tag counts them).
fn pinned(m: &dyn GuestMemory, body: u32) -> Result<bool, MemFault> {
    let list = if let Some(model) = object_model(m, body)?
        && m.i32(model.addr_of(Hlmt::NEW_DAMAGE_INFO_COUNT))? > 0
    {
        m.u32(model.addr_of(Hlmt::NEW_DAMAGE_INFO))?
    } else {
        0
    };
    let flagged = (m.u16(body.wrapping_add(0x10a))? >> 14) & 1 != 0;
    if !flagged && (list == 0 || (m.u8(list)? as i8) >= 0) {
        return Ok(false);
    }
    // `comiss limit, health; jb`: an unordered compare is not pinned.
    Ok(f32::from_bits(m.u32(PINNED_LIMIT)?) >= f32::from_bits(m.u32(body.wrapping_add(0xec))?))
}

/// HS leaf `0x002732e0(ai)`: whether every actor the reference names is pinned (true
/// with none). An actor with a unit tests the unit's body; one without
/// tests each object of its link's chain, stopping at the first that is not.
pub fn leaf_ai_scripting_vitality_pinned(m: &mut dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    let mut walk = ai::Walk::new(m, ai)?;
    while let Some(actor) = walk.step(m)? {
        let unit = m.u32(actor.wrapping_add(ai::ACTOR_UNIT))?;
        if unit != NONE {
            if !pinned(m, ai::body(m, unit)?)? {
                return Ok(0);
            }
            continue;
        }
        let link = m.u32(actor.wrapping_add(ai::ACTOR_LINK))?;
        if link == NONE {
            continue;
        }
        let mut object = m.u32(ai::row(m, ai::LINKS, link, ai::LINK)?.wrapping_add(ai::LINK_OBJECT))?;
        for _ in 0..ai::LIMIT {
            if object == NONE {
                break;
            }
            let next = ai::chain_next(m, object)?;
            if !pinned(m, ai::body(m, object)?)? {
                return Ok(0);
            }
            object = next;
        }
    }
    Ok(1)
}

/// HS leaf `0x00273f30(ai, 1, 0, 0)` (`ai_swarm_count`): the sum of the squads'
/// totals, as a word. The walk is `ai::counts`'s.
pub fn leaf_ai_scripting_count_internal(m: &mut dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    Ok(u32::from(ai::counts(m, ai, 1)?.sum as u16))
}

/// `0x001e1de0(actor)`: whether the actor is awake (byte `+9`), has more
/// than two in word `+0x328`, a word `+0x306` within twenty game ticks, and
/// no behaviour layer of kind `0x38` (`0x001a6fe0`, [`behaviour_layer`]).
fn actor_ready(m: &dyn GuestMemory, handle: u32) -> Result<bool, MemFault> {
    let actor = ai::row(m, ai::ACTORS, handle, ai::ACTOR)?;
    if m.u8(actor.wrapping_add(9))? == 0 || (m.u16(actor.wrapping_add(0x328))? as i16) <= 2 {
        return Ok(false);
    }
    let rate = i32::from(m.u16(m.u32(GAME_TIME)?.wrapping_add(2))? as i16);
    if i32::from(m.u16(actor.wrapping_add(0x306))? as i16) > rate.wrapping_mul(20) {
        return Ok(false);
    }
    Ok(behaviour_layer(m, handle, 0x38)? == 0xffff)
}

/// HS leaf `0x00274090(ai)` (`ai_fighting_count`): a squad's word at `+0x16` (the
/// index under the scenario's encounter count), a group's word at `+0x2c`
/// (under its group count), or for an actor or member 1 when it is ready.
pub fn leaf_ai_fighting_count(m: &mut dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    let index = ai & 0xffff;
    let encounters = m.u32(ai::ENCOUNTERS)?;
    Ok(match ai >> 30 {
        0 if (index as i32) < m.i32(encounters.wrapping_add(ai::ENCOUNTER_COUNT))? => {
            u32::from(m.u16(ai::row(m, ai::SQUADS, index, ai::SQUAD)?.wrapping_add(0x16))?)
        }
        1 if (index as i32) < m.i32(encounters.wrapping_add(GROUP_COUNT))? => {
            u32::from(m.u16(ai::row(m, ai::GROUPS, index, ai::GROUP)?.wrapping_add(0x2c))?)
        }
        2 | 3 => {
            let actor = ai::actor_handle(m, ai)?;
            u32::from(actor != NONE && actor_ready(m, actor)?)
        }
        _ => 0,
    })
}

/// HS leaf `0x00275d70(ai)` (`ai_spawn_count`): the sum of the squads' words at
/// `+0x24`: one squad, a group's subtree, or none for an actor reference.
pub fn leaf_ai_spawn_count(m: &mut dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    let spawned = |m: &dyn GuestMemory, squad: u32| -> Result<u16, MemFault> {
        m.u16(ai::row(m, ai::SQUADS, squad, ai::SQUAD)?.wrapping_add(0x24))
    };
    let mut sum = 0u16;
    match ai >> 30 {
        0 => sum = spawned(m, ai & 0xffff)?,
        1 => {
            let mut tree = ai::Tree::new(m, ai & 0xffff)?;
            for _ in 0..ai::LIMIT {
                if !tree.step(m)? {
                    break;
                }
                sum = sum.wrapping_add(spawned(m, tree.squad)?);
            }
        }
        _ => {}
    }
    Ok(u32::from(sum))
}

/// The body type mask for bipeds and vehicles.
const UNITS: u32 = 0x3;

/// The script walk advances by the common seat body size for both kinds.
/// The biped tag schema also preserves four trailing bytes on its lone
/// Hunter seat (docs/formats/tags/tag-definitions.md, "Shared layers").
fn seat_at(base: u32, index: u32) -> VehiSeats {
    VehiSeats::at(base.wrapping_add(index.wrapping_mul(VehiSeats::SIZE)))
}

struct Seat {
    object: u32,
    index: u16,
    definition: VehiSeats,
}

impl Seat {
    fn label(&self, m: &dyn GuestMemory) -> Result<u32, MemFault> {
        m.u32(self.definition.addr_of(VehiSeats::LABEL))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SeatQuery {
    Reservation,
    Enter,
    Occupancy,
}

/// `0x000c8a40` lists the object's seats, then those of its attached children.
/// AI calls cap sibling walks and skip a full list before loading the slot.
/// The occupancy leaves read the slot first and follow siblings to the sentinel.
fn collect_seats(m: &dyn GuestMemory, handle: u32, out: &mut Vec<Seat>, query: SeatQuery) -> Result<(), MemFault> {
    let limit = match query {
        SeatQuery::Enter => ENTER_SEATS,
        SeatQuery::Reservation | SeatQuery::Occupancy => 0x40,
    };
    let ai_query = query != SeatQuery::Occupancy;
    if ai_query && out.len() >= limit {
        return Ok(());
    }
    let slot = ai::row(m, OBJECTS, handle, ai::OBJECT)?;
    let body = m.u32(slot.wrapping_add(8))?;
    if out.len() >= limit {
        return Ok(());
    }
    if (1u32 << (m.u8(slot.wrapping_add(3))? & 31)) & UNITS != 0 && m.u8(body.wrapping_add(0x10a))? & 4 == 0 {
        let tag = Vehi::at(tag_data_raw(m, m.u32(body)?)?);
        let mut index = 0u32;
        while (index as i32) < m.i32(tag.addr_of(Vehi::SEATS_COUNT))? {
            if out.len() >= limit {
                return Ok(());
            }
            let definition = seat_at(m.u32(tag.addr_of(Vehi::SEATS))?, index);
            out.push(Seat { object: handle, index: index as u16, definition });
            index += 1;
        }
    }
    if out.len() >= limit {
        return Ok(());
    }
    let mut child = m.u32(body.wrapping_add(0x10))?;
    let mut siblings = 0;
    while child != NONE && (!ai_query || siblings < ai::LIMIT) {
        let at = object_body(m, child)?;
        if (1u32 << (m.u8(at.wrapping_add(0xaa))? & 31)) & UNITS != 0 && m.u32(at.wrapping_add(4))? & (1 << 26) != 0 {
            collect_seats(m, child, out, query)?;
        }
        child = m.u32(at.wrapping_add(0xc))?;
        if ai_query {
            siblings += 1;
        }
    }
    Ok(())
}

/// HS leaf `0x00275eb0(seat, reserve, vehicle)` (`ai_vehicle_reserve_seat`): set
/// (or clear) the reservation bit of the named seat in the word at
/// `+0x3b0` of the unit that owns the first marker of that name: 1 when
/// one was found, else 0.
pub fn leaf_ai_vehicle_reserve_seat(m: &mut dyn GuestMemory, seat: u32, reserve: u8, vehicle: u32) -> Result<u32, MemFault> {
    if vehicle == NONE {
        return Ok(0);
    }
    let mut list = Vec::new();
    collect_seats(m, vehicle, &mut list, SeatQuery::Reservation)?;
    for entry in &list {
        if entry.label(m)? != seat {
            continue;
        }
        let row = ai::row(m, OBJECTS, entry.object, ai::OBJECT)?;
        if m.u8(row.wrapping_add(3))? != 1 {
            continue;
        }
        let at = m.u32(row.wrapping_add(8))?.wrapping_add(0x3b0);
        let bit = 1u32 << (entry.index as u8 & 31);
        let word = m.u32(at)?;
        m.set_u32(at, if reserve != 0 { word | bit } else { word & !bit })?;
        return Ok(1);
    }
    Ok(0)
}

/// HS leaf `0x00275fc0(reserve, vehicle)` (`ai_vehicle_reserve`): set the seat word
/// at `+0x3b0` of every unit on the vehicle's markers to all ones (or none),
/// once per run of the same unit; 1 unless the vehicle is none.
pub fn leaf_ai_vehicle_reserve(m: &mut dyn GuestMemory, reserve: u8, vehicle: u32) -> Result<u32, MemFault> {
    if vehicle == NONE {
        return Ok(0);
    }
    let mut list = Vec::new();
    collect_seats(m, vehicle, &mut list, SeatQuery::Reservation)?;
    let mut last = NONE;
    for entry in &list {
        if entry.object == last {
            continue;
        }
        let row = ai::row(m, OBJECTS, entry.object, ai::OBJECT)?;
        if m.u8(row.wrapping_add(3))? == 1 {
            m.set_u32(m.u32(row.wrapping_add(8))?.wrapping_add(0x3b0), if reserve != 0 { u32::MAX } else { 0 })?;
        }
        last = entry.object;
    }
    Ok(1)
}

/// Reals `0x00274470` scores a seat marker with (`[0x0045dbd4]`,
/// `[0x0045dbf0]`, `[0x0045dc08]`, `[0x0045dbc0]`) and the start of its
/// distance search (`[0x0044aed4]`). `0x000b9dd0` compares a node's scale
/// with `[0x0045dbc0]` too.
const SEAT_SCORE_DRIVER: u32 = 0x0045_dbd4;
const SEAT_SCORE_GUNNER: u32 = 0x0045_dbf0;
const SEAT_SCORE_TAKEN: u32 = 0x0045_dc08;
const SEAT_SCORE_PLAIN: u32 = 0x0045_dbc0;
const FAR_DISTANCE: u32 = 0x0044_aed4;
/// The behaviour layer kind `0x001a80e0` pushes for entering a vehicle.
const ENTER_LAYER: u16 = 0x4c;
/// Seats `0x00274470` lists at most.
const ENTER_SEATS: usize = 0x140;

/// `0x001a6fe0(actor, kind)`: the index of the first behaviour layer of
/// the actor (words `+0x90 + 0x40 * i`, up to the top one at word
/// `+0x190`) whose kind is `kind`, or `0xffff`.
fn behaviour_layer(m: &dyn GuestMemory, actor: u32, kind: u16) -> Result<u16, MemFault> {
    let row = ai::row(m, ai::ACTORS, actor, ai::ACTOR)?;
    let top = m.u16(row.wrapping_add(0x190))? as i16;
    if top < 0 {
        return Ok(0xffff);
    }
    for index in 0..=top {
        if m.u16(row.wrapping_add(0x90).wrapping_add((index as u32) << 6))? == kind {
            return Ok(index as u16);
        }
    }
    Ok(0xffff)
}

/// `0x00274400(vehicle)`: the index of the first seat marker of the
/// vehicle's tag (`0xb0` bytes each at `+0x1cc`, count `+0x1c8`) whose flag
/// word has bit 2 set, as `0xffff0000 | index`; all ones when none.
fn first_driver_seat(m: &dyn GuestMemory, vehicle: u32) -> Result<u32, MemFault> {
    let tag = Vehi::at(tag_data_raw(m, m.u32(ai::body(m, vehicle)?)?)?);
    let count = m.i32(tag.addr_of(Vehi::SEATS_COUNT))?;
    let seats = m.u32(tag.addr_of(Vehi::SEATS))?;
    for index in 0..count {
        if (m.u32(seat_at(seats, index as u32).addr_of(VehiSeats::FLAGS))? >> 2) & 1 != 0 {
            return Ok(0xffff_0000 | u32::from(index as u16));
        }
    }
    Ok(NONE)
}

/// Whether the seat is taken: `0x000c8f60` finds an occupant, or the object
/// is a unit (type byte `+0xaa` of the body is 1) with the seat's bit set in
/// a reservation word (`+0x3b0`, `+0x3b4`).
fn seat_taken(m: &mut dyn GuestMemory, handle: u32, seat: u32) -> Result<bool, MemFault> {
    if object_leaves::seat_occupant(m, handle, seat as u16)? != NONE {
        return Ok(true);
    }
    let body = ai::body(m, handle)?;
    if m.u8(body.wrapping_add(0xaa))? != 1 {
        return Ok(false);
    }
    let bit = 1u32 << (seat as u8 & 31);
    Ok(m.u32(body.wrapping_add(0x3b0))? & bit != 0 || m.u32(body.wrapping_add(0x3b4))? & bit != 0)
}

/// `0x000b9dd0(object)`: the object's position. With no parent the body's
/// `+0x64`; else that point through the parent's node (`0x34` bytes at the
/// index of byte `+0x18`, from the word `+0x116` of the parent's body),
/// scaled by the node's first real unless it equals `[0x0045dbc0]`.
fn object_origin(m: &dyn GuestMemory, fp: &mut Fp, object: u32) -> Result<[u32; 3], MemFault> {
    let body = ai::body(m, object)?;
    let parent = m.u32(body.wrapping_add(0x14))?;
    let mut v = [m.u32(body.wrapping_add(0x64))?, m.u32(body.wrapping_add(0x68))?, m.u32(body.wrapping_add(0x6c))?];
    if parent == NONE {
        return Ok(v);
    }
    let parent_body = ai::body(m, parent)?;
    let index = i32::from(m.u8(body.wrapping_add(0x18))? as i8).wrapping_mul(0x34) as u32;
    let offset = i32::from(m.u16(parent_body.wrapping_add(0x116))? as i16) as u32;
    let node = parent_body.wrapping_add(index).wrapping_add(offset);
    let real = |at: u32| m.u32(node.wrapping_add(at));
    let scale = real(0)?;
    if fp.ucomiss(scale, m.u32(SEAT_SCORE_PLAIN)?) != Some(std::cmp::Ordering::Equal) {
        for value in &mut v {
            *value = fp.mul(scale, *value);
        }
    }
    // Each component sums three products and the translation, in the order
    // the instructions do (the z product first).
    let mut component = |z: u32, y: u32, x: u32, translation: u32| -> Result<u32, MemFault> {
        let a = fp.mul(real(z)?, v[2]);
        let b = fp.mul(real(y)?, v[1]);
        let c = fp.mul(real(x)?, v[0]);
        let sum = fp.add(a, b);
        let sum = fp.add(sum, c);
        Ok(fp.add(sum, real(translation)?))
    };
    Ok([component(0x1c, 0x10, 4, 0x28)?, component(0x20, 0x14, 8, 0x2c)?, component(0x24, 0x18, 0xc, 0x30)?])
}

/// The score `0x00274470` gives a free seat marker by its flag word:
/// bits 2 and 3 score `[0x45dbd4]`; bit 2 alone `[0x45dbf0]` when an actor
/// is free (the count's low word above 0); bit 3 alone `[0x45dc08]` when
/// the vehicle's top unit sits or is reserved; neither, with bit 11 clear,
/// `[0x45dbc0]` under the same condition; else zero.
fn seat_score(m: &dyn GuestMemory, flags: u32, taken: bool, free: i32) -> Result<u32, MemFault> {
    let at = if (flags >> 2) & 1 != 0 {
        if (flags >> 3) & 1 != 0 {
            SEAT_SCORE_DRIVER
        } else if free as i16 > 0 {
            SEAT_SCORE_GUNNER
        } else {
            return Ok(0);
        }
    } else if (flags >> 3) & 1 != 0 {
        if taken { SEAT_SCORE_TAKEN } else { return Ok(0) }
    } else if (flags >> 11) & 1 == 0 && taken {
        SEAT_SCORE_PLAIN
    } else {
        return Ok(0);
    };
    m.u32(at)
}

/// `0x001a80e0(actor, 0x4c, request)`: push the enter-vehicle behaviour
/// (the seat word, the vehicle, two far distances) on the actor. The layer
/// definition's handler (`[0x46eeb8 + 0x4c * 4] + 0x18`) and the layer copy
/// are not ported, so the actor is not given the behaviour.
fn push_enter_vehicle(actor: u32, vehicle: u32, seat: u16) -> bool {
    logging::gap!(
        false,
        "ai_enter_squad_vehicles: pushing the behaviour layer 0x4c with 0x1a80e0 (actor {actor:#x}, vehicle {vehicle:#x}, seat {seat:#x}) is not ported: no lifted fallback; the actor is not sent"
    )
}

/// HS leaf `0x00274470(ai)` (`ai_enter_squad_vehicles`): list the seats of the
/// vehicles of the squad (or the squads of the group's subtree: the chain
/// from the squad's `+0x70` through each body's `+0x3a4`, `0x000c8a40`),
/// at most `0x140`; mark the taken seats; count the actors of the reference
/// with no layer 0x4c. Then, one seat at a time, take the free seat with
/// the highest score (the first of equals), send the nearest actor with no
/// layer 0x4c and no word `+0x26c` to it, and mark the seat whether or not
/// one went. The answer is how many actors were sent, as a word.
pub fn leaf_ai_enter_squad_vehicles(m: &mut dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    let mut seat_list: Vec<Seat> = Vec::new();
    let mut squads = Vec::new();
    match ai >> 30 {
        0 => squads.push(ai & 0xffff),
        1 => {
            let mut tree = ai::Tree::new(m, ai & 0xffff)?;
            while tree.step(m)? {
                squads.push(tree.squad);
                if squads.len() as u32 >= ai::LIMIT {
                    break;
                }
            }
        }
        _ => {}
    }
    'squads: for squad in squads {
        let mut vehicle = m.u32(ai::row(m, ai::SQUADS, squad, ai::SQUAD)?.wrapping_add(0x70))?;
        while vehicle != NONE {
            if seat_list.len() >= ENTER_SEATS {
                break 'squads;
            }
            collect_seats(m, vehicle, &mut seat_list, SeatQuery::Enter)?;
            vehicle = m.u32(ai::body(m, vehicle)?.wrapping_add(0x3a4))?;
        }
        if seat_list.len() >= ENTER_SEATS {
            break;
        }
    }
    let mut used = [0u32; ENTER_SEATS.div_ceil(u32::BITS as usize)];
    for (i, entry) in seat_list.iter().enumerate() {
        if seat_taken(m, entry.object, u32::from(entry.index))? {
            used[i >> 5] |= 1 << (i & 31);
        }
    }
    let mut free = 0i32;
    let mut walk = ai::Walk::new(m, ai)?;
    while walk.step(m)?.is_some() {
        if behaviour_layer(m, walk.handle(), ENTER_LAYER)? == 0xffff {
            free += 1;
        }
    }
    let mut fp = Fp::guest(MXCSR);
    let mut sent = 0u16;
    loop {
        let mut best = None;
        let mut best_score = 0u32;
        let mut previous = NONE;
        let mut taken = false;
        for (i, entry) in seat_list.iter().enumerate() {
            if entry.object != previous {
                previous = entry.object;
                let mut root = entry.object;
                if root != NONE {
                    for _ in 0..ai::LIMIT {
                        let body = ai::body(m, root)?;
                        if (m.u32(body.wrapping_add(4))? >> 26) & 1 == 0 {
                            break;
                        }
                        root = m.u32(body.wrapping_add(0x14))?;
                        if root == NONE {
                            break;
                        }
                    }
                }
                let top = if m.u8(ai::row(m, OBJECTS, root, ai::OBJECT)?.wrapping_add(3))? == 1 { root } else { entry.object };
                let seat = first_driver_seat(m, top)?;
                taken = seat_taken(m, top, seat)?;
            }
            if used[i >> 5] & (1 << (i & 31)) != 0 {
                continue;
            }
            let score = seat_score(m, m.u32(entry.definition.addr_of(VehiSeats::FLAGS))?, taken, free)?;
            if fp.comiss(score, best_score) == Some(std::cmp::Ordering::Greater) {
                best_score = score;
                best = Some(i);
            }
        }
        let Some(pick) = best else { break };
        if fp.ucomiss(best_score, 0) == Some(std::cmp::Ordering::Equal) {
            break;
        }
        let (object, seat) = (seat_list[pick].object, seat_list[pick].index);
        let origin = object_origin(m, &mut fp, object)?;
        let mut nearest = NONE;
        let mut nearest_distance = m.u32(FAR_DISTANCE)?;
        let mut walk = ai::Walk::new(m, ai)?;
        while let Some(actor) = walk.step(m)? {
            let handle = walk.handle();
            if behaviour_layer(m, handle, ENTER_LAYER)? != 0xffff || m.u32(actor.wrapping_add(0x26c))? != NONE {
                continue;
            }
            let dy = fp.sub(origin[1], m.u32(actor.wrapping_add(0x23c))?);
            let dy = fp.mul(dy, dy);
            let dx = fp.sub(origin[0], m.u32(actor.wrapping_add(0x238))?);
            let dz = fp.sub(origin[2], m.u32(actor.wrapping_add(0x240))?);
            let dz = fp.mul(dz, dz);
            let dx = fp.mul(dx, dx);
            let sum = fp.add(dz, dy);
            let distance = fp.add(sum, dx);
            if fp.comiss(nearest_distance, distance) == Some(std::cmp::Ordering::Greater) {
                nearest = handle;
                nearest_distance = distance;
            }
        }
        if nearest != NONE && push_enter_vehicle(nearest, object, seat) {
            sent = sent.wrapping_add(1);
            free = free.wrapping_sub(1);
        }
        used[pick >> 5] |= 1 << (pick & 31);
    }
    Ok(u32::from(sent))
}

/// HS leaf `0x00276050(ai)` (`ai_combat_status`): the greatest of the actors' words
/// at `+0x86`, 0 at least.
pub fn leaf_ai_scripting_combat_status(m: &mut dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    let mut best = 0i16;
    let mut walk = ai::Walk::new(m, ai)?;
    while let Some(actor) = walk.step(m)? {
        best = best.max(m.u16(actor.wrapping_add(0x86))? as i16);
    }
    Ok(u32::from(best as u16))
}

/// HS leaf `0x002766f0(script, ai)` (`cs_command_script_running`): whether an actor
/// of the reference runs the command script (its record's `+0x34`, the
/// actor's handle at `+0x85c`).
pub fn leaf_cs_command_script_running(m: &mut dyn GuestMemory, script: u16, ai: u32) -> Result<u32, MemFault> {
    let script = script as i16 as i32 as u32;
    let mut walk = ai::Walk::new(m, ai)?;
    while let Some(actor) = walk.step(m)? {
        let handle = m.u32(actor.wrapping_add(0x85c))?;
        if handle != NONE && m.u32(ai::row(m, COMMAND_SCRIPTS, handle, COMMAND_SCRIPT)?.wrapping_add(0x34))? == script {
            return Ok(1);
        }
    }
    Ok(0)
}

/// HS leaf `0x00276770(ai, script)` (`cs_command_script_queued`): whether the
/// script is on an actor's queue, a chain from `+0x858` through each
/// record's `+0x3c`.
pub fn leaf_cs_command_script_queued(m: &mut dyn GuestMemory, ai: u32, script: u16) -> Result<u32, MemFault> {
    let script = script as i16 as i32 as u32;
    let mut walk = ai::Walk::new(m, ai)?;
    while let Some(actor) = walk.step(m)? {
        let mut handle = m.u32(actor.wrapping_add(0x858))?;
        for _ in 0..ai::LIMIT {
            if handle == NONE {
                break;
            }
            let record = ai::row(m, COMMAND_SCRIPTS, handle, COMMAND_SCRIPT)?;
            if m.u32(record.wrapping_add(0x34))? == script {
                return Ok(1);
            }
            handle = m.u32(record.wrapping_add(0x3c))?;
        }
    }
    Ok(0)
}

/// `0x0011b930(unit)`: whether the unit plays a custom animation: its body's
/// animation block (`+0x12a`) names an animation, a graph and a state, and
/// its word at `+0x7c` is the custom animation id.
pub(super) fn custom_animation_playing(m: &dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    if unit == NONE {
        return Ok(false);
    }
    let body = ai::body(m, unit)?;
    let block = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x12a))? as i16) as u32);
    if m.u32(block.wrapping_add(0x68))? == NONE || m.u32(block)? == NONE || m.u16(block.wrapping_add(6))? == 0xffff {
        return Ok(false);
    }
    Ok(m.u32(block.wrapping_add(0x7c))? == CUSTOM_ANIMATION)
}

/// HS leaf `0x00277380()` (`cs_stop_custom_animation`): with a command script
/// running, stop the custom animation of its actor's unit (`0x0011b710`,
/// name `0x7000101`). The stop makes guest calls, so it runs between
/// segments ([`super::super::animation`]): the leaf asks for it and stops
/// the body.
pub fn leaf_cs_stop_custom_animation(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    if m.u32(SCRIPT_ACTIVE)? == NONE {
        return Ok(());
    }
    let handle = m.u32(SCRIPT_ACTOR)?;
    let unit = m.u32(ai::row(m, ai::ACTORS, handle, ai::ACTOR)?.wrapping_add(ai::ACTOR_UNIT))?;
    if custom_animation_playing(m, unit)? {
        super::super::animation::request(super::super::animation::Animation::Stop { unit });
        return Err(MemFault { addr: 0, len: 1, write: false });
    }
    Ok(())
}

pub use object_leaves::*;

/// The object, device, vehicle and unit leaves of the generated builtins
/// (`list_count_not_dead` to `device_set_overlay_track`). A submodule of its
/// own. The request dispatch and effect flag its callees in
/// [`super::unit_actions`] share are `pub`. A callee not ported is a
/// `logging::gap!` that names it, with the answer the leaf gives without it.
pub mod object_leaves {
    #[cfg(feature = "runtime-glue")]
    use super::super::eye;
    use super::{
        CONTROL, MXCSR, OBJECTS, SCENARIO, SeatQuery, THIRTIETH, UNITS, collect_seats, object_body, object_model, typed_body,
    };
    use guest_layout::TagEntry;
    use guest_layout::memory::{GuestMemory, MemFault};
    use guest_layout::tags::{TAG_ENTRIES_GLOBAL, tag_data_raw};
    use sim_core::det::{self, Fp, X87};
    use sim_tags::generated::layout::{
        Hlmt, HlmtTargets, JmadAnimations, Mode, ModeMarkerGroups as MarkerGroup, ModeMarkerGroupsMarkers as Marker, Obje,
    };

    /// The object lists pool pointer (`[0x004f55d8]`, 12-byte lists whose
    /// first node handle is at `+8`), the list nodes pool pointer
    /// (`[0x004f55d4]`: value at `+4`, next node at `+8`) and the device
    /// group array pointer (`[0x004e0328]`, 12 bytes a group: flag word at
    /// `+2`, current position real at `+4`).
    const LISTS: u32 = 0x004f_55d8;
    const NODES: u32 = 0x004f_55d4;
    const GROUPS: u32 = 0x004e_0328;
    /// The scale `scenery_get_animation_time` multiplies by (`[0x0045dcfc]`).
    const ANIMATION_SCALE: u32 = 0x0045_dcfc;
    /// The device object types: the mask `0x380`.
    const DEVICES: u32 = 0x380;

    /// The live slot of an object handle (the array's count at `+0x38`, the
    /// stride at `+0x24`, the salt word at `+0` equal to the handle's high
    /// word), 0 for none.
    fn live_slot(m: &mut dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
        if handle == u32::MAX {
            return Ok(0);
        }
        let array = m.u32(OBJECTS)?;
        let index = handle & 0xffff;
        if index as i32 >= m.u32(array.wrapping_add(0x38))? as i32 {
            return Ok(0);
        }
        let slot = m.u32(array.wrapping_add(0x24))?.wrapping_mul(index).wrapping_add(m.u32(array.wrapping_add(0x44))?);
        let salt = m.u16(slot)? as i16;
        if salt == 0 || i32::from(salt) != (handle as i32 >> 16) {
            return Ok(0);
        }
        Ok(slot)
    }

    /// `0x001dee80`: the value of the node `cursor` names, the cursor
    /// advanced to the node's next; `-1` once the cursor is `-1`.
    fn next_node(m: &mut dyn GuestMemory, cursor: &mut u32) -> Result<u32, MemFault> {
        if *cursor == u32::MAX {
            return Ok(u32::MAX);
        }
        let pool = m.u32(NODES)?;
        let stride = m.u32(pool.wrapping_add(0x24))?;
        let node = m.u32(pool.wrapping_add(0x44))?.wrapping_add((*cursor & 0xffff).wrapping_mul(stride));
        let next = m.u32(node.wrapping_add(8))?;
        let value = m.u32(node.wrapping_add(4))?;
        *cursor = next;
        Ok(value)
    }

    /// `0x001dee50`: the first value of a list (`-1` for no list or an
    /// empty one) and the cursor past it.
    fn first_node(m: &mut dyn GuestMemory, list: u32) -> Result<(u32, u32), MemFault> {
        if list == u32::MAX {
            return Ok((u32::MAX, u32::MAX));
        }
        let lists = m.u32(LISTS)?;
        let data = m.u32(lists.wrapping_add(0x44))?;
        let mut cursor = m.u32(data.wrapping_add((list & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
        let value = next_node(m, &mut cursor)?;
        Ok((value, cursor))
    }

    /// Whether a list holds a handle.
    fn list_contains(m: &mut dyn GuestMemory, list: u32, handle: u32) -> Result<bool, MemFault> {
        let (mut value, mut cursor) = first_node(m, list)?;
        while value != u32::MAX {
            if value == handle {
                return Ok(true);
            }
            value = next_node(m, &mut cursor)?;
        }
        Ok(false)
    }

    /// `0x000baeb0(cursor)`: the next object of the type mask whose slot flag
    /// byte (`+2`) holds `flags`, from slot `index` (the cursor's word `+6`).
    /// Answers its handle and body and leaves the index one past it, or
    /// `None` with the index at the count.
    fn next_object(m: &mut dyn GuestMemory, mask: u32, flags: u8, index: &mut u16) -> Result<Option<(u32, u32)>, MemFault> {
        let array = m.u32(OBJECTS)?;
        let count = m.u32(array.wrapping_add(0x38))? as i32;
        let data = m.u32(array.wrapping_add(0x44))?;
        let mut i = i32::from(*index as i16);
        while i < count {
            let slot = data.wrapping_add((i as u32).wrapping_mul(12));
            let salt = m.u16(slot)?;
            *index = (i + 1) as u16;
            if salt != 0
                && m.u8(slot.wrapping_add(2))? & flags == flags
                && mask & (1u32 << (m.u8(slot.wrapping_add(3))? & 31)) != 0
            {
                let handle = ((i32::from(salt as i16) << 16) as u32) | i as u32;
                return Ok(Some((handle, m.u32(slot.wrapping_add(8))?)));
            }
            i += 1;
        }
        Ok(None)
    }

    /// `0x000b7360(handle)`: set bit 1 of the slot flag byte (`+2`) of the
    /// object and each parent (body `+0x14`), unless the object has it.
    pub(crate) fn mark_chain(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
        if handle == u32::MAX {
            return Ok(());
        }
        let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
        let flags = data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(2);
        if m.u8(flags)? & 2 != 0 {
            return Ok(());
        }
        let mut handle = handle;
        loop {
            let at = data.wrapping_add((handle & 0xffff).wrapping_mul(12));
            m.set_u8(at.wrapping_add(2), m.u8(at.wrapping_add(2))? | 2)?;
            handle = m.u32(m.u32(at.wrapping_add(8))?.wrapping_add(0x14))?;
            if handle == u32::MAX {
                return Ok(());
            }
        }
    }

    /// HS leaf `0x001defb0(list)` (`list_count_not_dead`): how many objects of the
    /// list lack bit 2 of the body byte `+0x10a`, as a short. A node's value
    /// is its object handle, read without a salt check; `-1` ends the walk.
    pub fn leaf_object_list_count_not_dead(m: &mut dyn GuestMemory, list: u32) -> Result<u32, MemFault> {
        let mut count = 0u16;
        let (mut value, mut cursor) = first_node(m, list)?;
        while value != u32::MAX {
            let body = object_body(m, value)?;
            if (m.u8(body.wrapping_add(0x10a))? >> 2) & 1 == 0 {
                count = count.wrapping_add(1);
            }
            value = next_node(m, &mut cursor)?;
        }
        Ok(u32::from(count))
    }

    /// HS leaf `0x0011a960(unit)` (`unit_is_emitting`): bit 18 of the dword at `+8` of
    /// the unit's block (body `+ movsx [body + 0x346]`), 0 for no unit or a
    /// body with bit 2 of `+0x10a` set.
    pub fn leaf_unit_scripting_is_emitting(m: &mut dyn GuestMemory, unit: u32) -> Result<u32, MemFault> {
        if unit == u32::MAX {
            return Ok(0);
        }
        let body = object_body(m, unit)?;
        if (m.u8(body.wrapping_add(0x10a))? >> 2) & 1 != 0 {
            return Ok(0);
        }
        let offset = m.u16(body.wrapping_add(0x346))? as i16 as i32 as u32;
        Ok((m.u32(body.wrapping_add(offset).wrapping_add(8))? >> 18) & 1)
    }

    /// `0x001daea0(definition, key)`: the animation element a key names (the
    /// high word the clip index, the low word the parent graph's index), 0
    /// for no clip. The resource preload it makes of a found element
    /// (`0x001dd9d0`) is not ported: a streaming request only.
    fn graph_element(m: &mut dyn GuestMemory, definition: u32, key: u32) -> Result<u32, MemFault> {
        let element = crate::graph_clips::element_of(m, definition, key)?;
        if element != 0 {
            logging::gap!((), "animation graph {definition:#x}: the resource preload 0x1dd9d0 of key {key:#x} is not ported: no lifted fallback; the clip is not requested");
        }
        Ok(element)
    }

    /// HS leaf `0x0010a460(scenery)` (`scenery_get_animation_time`): the scenery's
    /// animation time in ticks, as a short. A handle of -1, an object that is
    /// not a scenery (type byte 6), a body without an animation block (word
    /// `+0x12a`, -1) or a block with a `-1` at `+0x68` or `+0`, or `-1` word at
    /// `+6`, answers 0. Else the clip element (`0x001c6440`: the graph of the
    /// block's tag `+0` and the key at `+4`) gives the frame count (word
    /// `+0x14`); the answer is
    /// `round((frames / 30 - block[+0x1c] / 30) * [0x0045dcfc]) - 2`, 0 at or
    /// below zero.
    pub fn leaf_scenery_animation_get_ticks_remaining_for_scripting(m: &mut dyn GuestMemory, scenery: u32) -> Result<u32, MemFault> {
        if scenery == u32::MAX {
            return Ok(0);
        }
        let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
        let slot = data.wrapping_add((scenery & 0xffff).wrapping_mul(12));
        if m.u8(slot.wrapping_add(3))? != 6 {
            return Ok(0);
        }
        let body = m.u32(slot.wrapping_add(8))?;
        if m.u16(body.wrapping_add(0x12a))? == 0xffff {
            return Ok(0);
        }
        let block = body.wrapping_add(m.u16(body.wrapping_add(0x12a))? as i16 as i32 as u32);
        if m.u32(block.wrapping_add(0x68))? == u32::MAX || m.u32(block)? == u32::MAX || m.u16(block.wrapping_add(6))? == 0xffff {
            return Ok(0);
        }
        let tag = m.u32(block)?;
        let definition = tag_data_raw(m, tag)?;
        let key = m.u32(block.wrapping_add(4))?;
        let element = graph_element(m, definition, key)?;
        let mut fp = Fp::guest(MXCSR);
        let thirtieth = m.u32(THIRTIETH)?;
        let start = fp.mul(m.u32(block.wrapping_add(0x1c))?, thirtieth);
        let frames = i32::from(m.u16(JmadAnimations::FRAME_COUNT.at(element))? as i16);
        let end = fp.mul(det::from_int(frames), thirtieth);
        let span = fp.sub(end, start);
        let scaled = fp.mul(span, m.u32(ANIMATION_SCALE)?);
        let x = X87::new(CONTROL);
        let ticks = i32::from(x.fist32(x.load32(scaled)) as u16 as i16) - 2;
        Ok(if ticks <= 0 { 0 } else { ticks as u32 })
    }

    /// `0x0010cf50(object)`: body `+0x12c` bit 0 set and bit 1 clear.
    fn attached_flag(m: &mut dyn GuestMemory, object: u32) -> Result<bool, MemFault> {
        let body = object_body(m, object)?;
        let flags = m.u8(body.wrapping_add(0x12c))?;
        Ok(flags & 1 != 0 && (flags >> 1) & 1 == 0)
    }

    /// `0x000b8ca0(object)`: the object a marker lookup works on. It walks
    /// up through the parents while the object's definition (`+2` bit 4)
    /// says it is attached to its parent (body `+0x14`); a body with bit 0
    /// of `+4` set, a state (`+0xaa`) of 2 to 4 and the flag `0x10cf50`
    /// answers the object at `+0x154`; otherwise the object itself.
    fn marker_object(m: &mut dyn GuestMemory, mut object: u32) -> Result<u32, MemFault> {
        loop {
            let body = object_body(m, object)?;
            let parent = m.u32(body.wrapping_add(0x14))?;
            if parent != u32::MAX {
                let tag = m.u32(body)?;
                let definition = tag_data_raw(m, tag)?;
                if m.u8(Obje::FLAGS.at(definition))? & 0x10 != 0 {
                    object = parent;
                    continue;
                }
            }
            if m.u8(body.wrapping_add(4))? & 1 != 0
                && (1u32.wrapping_shl(u32::from(m.u8(body.wrapping_add(0xaa))?)) & 0x1c) != 0
                && attached_flag(m, object)?
            {
                return m.u32(body.wrapping_add(0x154));
            }
            return Ok(object);
        }
    }

    /// `0x000b8d30(ebx: block, cl 0; object, marker, 1)`'s answer: whether
    /// it finds the marker on the object (its `ax` is not 0). The object
    /// resolves through `0x000b8ca0`; its model's render tag (the model
    /// data's `+4`) names the marker groups (`0x1d8f00`: records of 12
    /// bytes at `+0x5c`, count at `+0x58`, the name in the first word; no
    /// name or group finds none), and the first marker of the group (36
    /// bytes each, its region byte and permutation byte filtered against
    /// the body's table at `+0x11a`, `0x1d8f50` with a limit of 1) is the
    /// match. A marker name of 0 is the object's own origin and is always
    /// found. The block it fills (the marker's frame) is not read here.
    fn marker_found(m: &mut dyn GuestMemory, object: u32, marker: u32) -> Result<bool, MemFault> {
        let target = marker_object(m, object)?;
        if target == u32::MAX {
            return Ok(marker == 0);
        }
        let body = object_body(m, target)?;
        let Some(model) = object_model(m, body)? else {
            return Ok(marker == 0);
        };
        let render = m.u32(model.addr_of(Hlmt::RENDER_MODEL))?;
        if render == u32::MAX || marker == 0 {
            return Ok(marker == 0);
        }

        let mode = Mode::at(tag_data_raw(m, render)?);
        let count = m.i32(mode.addr_of(Mode::MARKER_GROUPS_COUNT))?;
        let records = m.u32(mode.addr_of(Mode::MARKER_GROUPS))?;
        for i in 0..count.max(0) as u32 {
            let group = MarkerGroup::at(records.wrapping_add(i.wrapping_mul(MarkerGroup::SIZE)));
            if m.u32(group.addr_of(MarkerGroup::NAME))? != marker {
                continue;
            }
            let markers = m.i32(group.addr_of(MarkerGroup::MARKERS_COUNT))?;
            let array = m.u32(group.addr_of(MarkerGroup::MARKERS))?;
            let table = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x11a))? as i16) as u32);
            for j in 0..markers.max(0) as u32 {
                let at = Marker::at(array.wrapping_add(j.wrapping_mul(Marker::SIZE)));
                let region = m.u8(at.addr_of(Marker::REGION))? as i8;
                if region == -1 || m.u8(table.wrapping_add(region as u32))? == m.u8(at.addr_of(Marker::PERMUTATION))? {
                    return Ok(true);
                }
            }
            // Only the first group with this name participates.
            break;
        }
        Ok(false)
    }

    /// HS leaf `0x000d88f0(object, name)` (`object_model_targets_destroyed`): how
    /// many of the model targets named `name` (the model's marker group
    /// records, `0x1c` bytes from the model data's `+0x6c`, count at `+0x68`)
    /// are gone, over the object and its first child's siblings, as a short.
    /// The object always counts; a child only when bit 26 of its body dword
    /// `+4` is set. A target counts when the marker lookup finds none
    /// ([`marker_found`]).
    pub fn leaf_object_model_targets_destroyed(m: &mut dyn GuestMemory, object: u32, name: u32) -> Result<u32, MemFault> {
        let mut count = 0u16;
        if object == u32::MAX {
            return Ok(0);
        }
        let mut at = object;
        loop {
            let slot = live_slot(m, at)?;
            let mut body = 0;
            if slot != 0 {
                body = m.u32(slot.wrapping_add(8))?;
                if body != 0
                    && (at == object || (m.u32(body.wrapping_add(4))? >> 26) & 1 != 0)
                    && let Some(model) = object_model(m, body)?
                {
                    let targets = m.i32(model.addr_of(Hlmt::TARGETS_COUNT))?;
                    for i in 0..targets.max(0) as u32 {
                        let base = m.u32(model.addr_of(Hlmt::TARGETS))?;
                        let target = base.wrapping_add(i.wrapping_mul(HlmtTargets::SIZE));
                        if m.u32(HlmtTargets::MARKER.at(target))? == name && !marker_found(m, at, name)? {
                            count = count.wrapping_add(1);
                        }
                    }
                }
            }
            at = m.u32(body.wrapping_add(if at == object { 0x10 } else { 0xc }))?;
            if at == u32::MAX {
                break;
            }
        }
        Ok(u32::from(count))
    }

    /// `0x0029f7a0(what: eax, observer, angle)`: whether the eye of
    /// `observer` sees `what` within `angle` degrees (`eye.rs`, the test
    /// `0x000cc2b0`). The point is the world position of `what`'s marker
    /// `0x04000095` for a biped or vehicle (`0x000b8d30`), else the
    /// position at body `+0x30`; the angle goes in as radians.
    #[cfg(feature = "runtime-glue")]
    pub fn eye_sees(m: &mut dyn GuestMemory, observer: u32, what: u32, angle: u32) -> Result<bool, MemFault> {
        if what == u32::MAX {
            return Ok(false);
        }
        let point = if typed_body(m, what, UNITS)? != 0 {
            eye::marker_position(m, what, 0x0400_0095)?
        } else {
            let body = object_body(m, what)?;
            [m.u32(body.wrapping_add(0x30))?, m.u32(body.wrapping_add(0x34))?, m.u32(body.wrapping_add(0x38))?]
        };
        let angle = eye::radians(m, angle)?;
        eye::sees(m, observer, point, angle)
    }

    /// The same for the point of a cutscene flag (`0x0029f970`: the flag's
    /// `+0x24`, inside the `0x38` bytes the scenario's array at `+0x1e4`
    /// holds for it).
    #[cfg(feature = "runtime-glue")]
    pub fn eye_sees_flag(m: &mut dyn GuestMemory, observer: u32, flag: u16, angle: u32) -> Result<bool, MemFault> {
        let scenario = m.u32(SCENARIO)?;
        let at = m.u32(scenario.wrapping_add(0x1e4))?.wrapping_add(u32::from(flag).wrapping_mul(0x38)).wrapping_add(0x24);
        let point = [m.u32(at)?, m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?];
        let angle = eye::radians(m, angle)?;
        eye::sees(m, observer, point, angle)
    }

    /// Without the runtime there is no marker lookup: nothing is seen.
    #[cfg(not(feature = "runtime-glue"))]
    fn eye_sees(_: &mut dyn GuestMemory, observer: u32, what: u32, angle: u32) -> Result<bool, MemFault> {
        Ok(logging::gap!(false, "objects_can_see: the eye marker lookup 0xb8d30 (observer {observer:#x}, target {what:#x}, angle {angle:#x}) needs the runtime-glue feature; nothing is seen"))
    }

    #[cfg(not(feature = "runtime-glue"))]
    fn eye_sees_flag(_: &mut dyn GuestMemory, observer: u32, flag: u16, angle: u32) -> Result<bool, MemFault> {
        Ok(logging::gap!(false, "objects_can_see: the eye marker lookup 0xb8d30 (observer {observer:#x}, flag {flag:#x}, angle {angle:#x}) needs the runtime-glue feature; nothing is seen"))
    }

    /// HS leaf `0x0029f850(object, angle, list)` (`objects_can_see_object`): whether
    /// any unit of the list (a biped or vehicle with a body) sees the object
    /// within `angle` degrees ([`eye_sees`]).
    pub fn leaf_hs_objects_can_see_object(m: &mut dyn GuestMemory, object: u32, angle: u32, list: u32) -> Result<u32, MemFault> {
        let (mut value, mut cursor) = first_node(m, list)?;
        while value != u32::MAX {
            if typed_body(m, value, UNITS)? != 0 && object != u32::MAX && eye_sees(m, value, object, angle)? {
                return Ok(1);
            }
            value = next_node(m, &mut cursor)?;
        }
        Ok(0)
    }

    /// HS leaf `0x0029f970(flag, angle, list)` (`objects_can_see_flag`): the same for
    /// a cutscene flag (a word, a point of the scenario's array at `+0x1e4`,
    /// `0x38` bytes each, its count at `+0x1e0`; a negative or out-of-range
    /// flag is never seen).
    pub fn leaf_hs_objects_can_see_flag(m: &mut dyn GuestMemory, flag: u16, angle: u32, list: u32) -> Result<u32, MemFault> {
        let (mut value, mut cursor) = first_node(m, list)?;
        while value != u32::MAX {
            if typed_body(m, value, UNITS)? != 0 && (flag as i16) >= 0 {
                let scenario = m.u32(SCENARIO)?;
                if i32::from(flag as i16) < m.u32(scenario.wrapping_add(0x1e0))? as i32 && eye_sees_flag(m, value, flag, angle)? {
                    return Ok(1);
                }
            }
            value = next_node(m, &mut cursor)?;
        }
        Ok(0)
    }

    /// HS leaf `0x0011ac30(name, list, vehicle)` (`vehicle_test_seat_list`): whether
    /// any seat of the vehicle (named `name` at its definition's `+4`, or any
    /// for `-1`) is occupied by a unit of the list. A unit sits in a seat when
    /// its body's parent (`+0x14`) is the seat's object and its seat word
    /// (`+0x1fc`) the seat index.
    pub fn leaf_unit_scripting_vehicle_test_seat_list(m: &mut dyn GuestMemory, name: u32, list: u32, vehicle: u32) -> Result<u32, MemFault> {
        if vehicle == u32::MAX {
            return Ok(0);
        }
        let mut seats = Vec::new();
        collect_seats(m, vehicle, &mut seats, SeatQuery::Occupancy)?;
        let mut seated = false;
        for seat in seats {
            if name != u32::MAX && name != seat.label(m)? {
                continue;
            }
            let mut cursor = 0u16;
            while let Some((unit, body)) = next_object(m, UNITS, 0, &mut cursor)? {
                if m.u32(body.wrapping_add(0x14))? == seat.object && m.u16(body.wrapping_add(0x1fc))? == seat.index {
                    if list_contains(m, list, unit)? {
                        seated = true;
                    }
                    break;
                }
            }
        }
        Ok(u32::from(seated))
    }

    /// HS leaf `0x0011ab60(unit: eax, vehicle: ecx, name: stack)` (`vehicle_test_seat`):
    /// whether the unit sits in a seat of the vehicle (named `name` at its
    /// definition's `+4`, or any for `-1`): its body's parent (`+0x14`) is the
    /// seat's object and its seat word (`+0x1fc`) the seat index. Either
    /// handle none answers 0; the unit's body is read with no check (as the
    /// leaf does) before the vehicle's is checked against the unit mask `0x3`
    /// (`0x000badc0`), and a vehicle that fails answers 0.
    pub fn leaf_unit_scripting_vehicle_test_seat(m: &mut dyn GuestMemory, name: u32, unit: u32, vehicle: u32) -> Result<u32, MemFault> {
        if vehicle == u32::MAX || unit == u32::MAX {
            return Ok(0);
        }
        let body = object_body(m, unit)?;
        if typed_body(m, vehicle, UNITS)? == 0 {
            return Ok(0);
        }
        let mut seats = Vec::new();
        collect_seats(m, vehicle, &mut seats, SeatQuery::Occupancy)?;
        for seat in seats {
            if name != u32::MAX && name != seat.label(m)? {
                continue;
            }
            if m.u32(body.wrapping_add(0x14))? == seat.object && m.u16(body.wrapping_add(0x1fc))? == seat.index {
                return Ok(1);
            }
        }
        Ok(0)
    }

    /// `0x000c8f60(handle, seat)`: the unit that sits in the seat of the
    /// object: the first of its children (body `+0x10`, then each one's `+0xc`)
    /// that is a unit or vehicle (type mask 3) with the seat word (`+0x1fc`)
    /// `seat`; `-1` when none (or no child).
    pub(crate) fn seat_occupant(m: &mut dyn GuestMemory, handle: u32, seat: u16) -> Result<u32, MemFault> {
        let first = object_body(m, handle)?.wrapping_add(0x10);
        let mut child = m.u32(first)?;
        while child != u32::MAX {
            let body = object_body(m, child)?;
            if (1u32 << (m.u8(body.wrapping_add(0xaa))? & 31)) & UNITS != 0 && m.u16(body.wrapping_add(0x1fc))? == seat {
                return Ok(child);
            }
            child = m.u32(body.wrapping_add(0xc))?;
        }
        Ok(u32::MAX)
    }

    /// HS leaf `0x0011b520(name, boolean, -1, loop, unit, graph)`: start a custom
    /// animation on a unit. No unit or graph answers 0. The start
    /// (`0x001101e0` and the writes after it) makes guest calls, so it runs
    /// between segments ([`super::super::super::animation`]): the leaf asks
    /// for it and stops the body, and the driver resumes the pass with the
    /// start's answer. `custom_animation` and `custom_animation_loop` share
    /// it and differ in the constant `looped`.
    pub fn leaf_unit_start_user_animation_private(_m: &mut dyn GuestMemory, name: u32, boolean: u8, all: u32, looped: u32, unit: u32, graph: u32) -> Result<u32, MemFault> {
        if unit == u32::MAX || graph == u32::MAX {
            return Ok(0);
        }
        super::super::super::animation::request(super::super::super::animation::Animation::Start { graph, unit, name, boolean, all, looped });
        Err(MemFault { addr: 0, len: 1, write: false })
    }

    /// `0x000b58c0(effect, flags)`: with the engine type (`[[0x004cf77c]+8]`)
    /// 4, and the effect's slot (`& 0x3ff`; the table at the block's `+0x20a4`,
    /// 8 bytes a slot, flag 4 at `+0x44`) in use, `flags` is or-ed into the
    /// effect's dword at `+0x20` of its 32-byte record (from block `+0x2098`).
    pub fn effect_flag(m: &mut dyn GuestMemory, effect: u32, flags: u32) -> Result<(), MemFault> {
        let globals = m.u32(EFFECT_GLOBALS)?;
        if m.u32(globals.wrapping_add(8))? != 4 {
            return Ok(());
        }
        let block = m.u32(globals.wrapping_add(4))?;
        let slot = effect & 0x3ff;
        let table = m.u32(block.wrapping_add(0x20a4))?;
        if m.u8(table.wrapping_add(slot.wrapping_mul(8)).wrapping_add(0x44))? & 4 == 0 {
            return Ok(());
        }
        let at = block.wrapping_add(0x2098).wrapping_add(slot << 5).wrapping_add(0x20);
        let old = m.u32(at)?;
        m.set_u32(at, old | flags)
    }

    /// The engine globals pointer (`[0x004cf77c]`).
    const EFFECT_GLOBALS: u32 = 0x004c_f77c;

    /// One step of a device group walk, in retail's order ([`group_set_steps`]):
    /// the group walks interleave guest calls (the triggers `0x00107980` start
    /// an effect or a sound) with writes the next step reads, so a walk is a
    /// list the leaf runs as far as it can and the driver
    /// ([`super::super::super::device_steps`]) finishes.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DeviceStep {
        /// `0x00107980(eax = field, edx = device)`: the effect or sound the
        /// tag `field` names starts on the device; any other tag, or none,
        /// does nothing.
        Trigger { device: u32, field: u32 },
        /// The device's attached effect (`+0xd4` of its object body), when it
        /// has one, takes flag `0x800` (`0x000b58c0`, [`effect_flag`]).
        EffectFlag { device: u32 },
        /// `0x000b7360(device)`: the device and its parents are marked.
        Mark(u32),
    }

    /// The device group array's entry of `group` (`[0x004e0328]`'s data at
    /// `+0x44`, 12 bytes a group).
    fn group_entry(m: &mut dyn GuestMemory, group: u32) -> Result<u32, MemFault> {
        Ok(m.u32(m.u32(GROUPS)?.wrapping_add(0x44))?.wrapping_add((group & 0xffff).wrapping_mul(12)))
    }

    /// What `0x00107980` does with the tag `field`: `None` for no tag, else
    /// the group of the tag decides ([`sim_objects::device::trigger_kind`]).
    pub fn device_trigger_kind(m: &dyn GuestMemory, field: u32) -> Result<Option<sim_objects::device::TriggerKind>, MemFault> {
        if field == u32::MAX {
            return Ok(None);
        }
        let entries = m.u32(TAG_ENTRIES_GLOBAL)?;
        // This call sign-extends the slot before indexing, unlike tag_data_raw.
        let offset = (field as i16 as u32).wrapping_mul(TagEntry::SIZE);
        let group = m.u32(TagEntry::GROUP.at(entries.wrapping_add(offset)))?;
        Ok(Some(sim_objects::device::trigger_kind(group)))
    }

    /// Whether the step starts an effect or a sound: guest calls, which the
    /// driver makes between segments.
    fn needs_guest(m: &mut dyn GuestMemory, step: DeviceStep) -> Result<bool, MemFault> {
        let DeviceStep::Trigger { field, .. } = step else { return Ok(false) };
        Ok(!matches!(device_trigger_kind(&*m, field)?, None | Some(sim_objects::device::TriggerKind::Nothing)))
    }

    /// A step that makes no guest call (a trigger of a tag that is neither an
    /// effect nor a sound is one that does nothing).
    pub fn apply_device_step(m: &mut dyn GuestMemory, step: DeviceStep) -> Result<(), MemFault> {
        match step {
            DeviceStep::Trigger { .. } => Ok(()),
            DeviceStep::EffectFlag { device } => {
                let object = object_body(m, device)?;
                let effect = m.u32(object.wrapping_add(0xd4))?;
                if effect != u32::MAX {
                    effect_flag(m, effect, 0x800)?;
                }
                Ok(())
            }
            DeviceStep::Mark(device) => mark_chain(m, device),
        }
    }

    /// Run `steps` up to the first that needs a guest call. When there is one,
    /// the rest go to the driver with the builtin's `answer` and the body
    /// stops (the memory fault the body answers is the stop, as the custom
    /// animation's); else the answer is the leaf's.
    fn run_device_steps(m: &mut dyn GuestMemory, steps: Vec<DeviceStep>, answer: u32) -> Result<u32, MemFault> {
        for (i, step) in steps.iter().enumerate() {
            if needs_guest(m, *step)? {
                super::super::super::device_steps::request(super::super::super::device_steps::Pending {
                    steps: steps[i..].to_vec(),
                    answer,
                });
                return Err(MemFault { addr: 0, len: 1, write: false });
            }
            apply_device_step(m, *step)?;
        }
        Ok(answer)
    }

    /// `0x001071e0(group, value)` (`device_group_set`) up to its guest calls:
    /// move a device group to `value` (clamped to 0..1, a NaN unchanged). A
    /// group already at the value, or one flagged both 1 (animating) and 2
    /// (set), answers 0 with no steps; else the group takes flag 2 and the
    /// value, and each device (mask `0x380`) whose body `+0x130` is the group
    /// triggers its definition's increasing (`+0x108`, value above 0) or
    /// decreasing (`+0x100`) tag and is marked, and each whose `+0x13c` is the
    /// group has its effect flagged (`+0xd4`) and is marked. Answers 1 and the
    /// steps in retail's order.
    fn group_set_steps(m: &mut dyn GuestMemory, group: u32, value: u32) -> Result<(u32, Vec<DeviceStep>), MemFault> {
        let mut value = f32::from_bits(value);
        if 0.0 > value {
            value = 0.0;
        } else if value > 1.0 {
            value = 1.0;
        }
        if group == u32::MAX {
            return Ok((0, Vec::new()));
        }
        let entry = group_entry(m, group)?;
        if f32::from_bits(m.u32(entry.wrapping_add(4))?) == value {
            return Ok((0, Vec::new()));
        }
        let flags = m.u16(entry.wrapping_add(2))?;
        if flags & 1 != 0 && flags & 2 != 0 {
            return Ok((0, Vec::new()));
        }
        m.set_u16(entry.wrapping_add(2), flags | 2)?;
        m.set_u32(entry.wrapping_add(4), value.to_bits())?;
        let mut steps = Vec::new();
        let mut cursor = 0u16;
        while let Some((device, body)) = next_object(m, DEVICES, 0, &mut cursor)? {
            let tag = m.u32(body)?;
            let definition = tag_data_raw(m, tag)?;
            if m.u32(body.wrapping_add(0x130))? == group {
                let field = m.u32(sim_objects::device_use::power_trigger_field(definition, value))?;
                steps.push(DeviceStep::Trigger { device, field });
                steps.push(DeviceStep::Mark(device));
            }
            if m.u32(body.wrapping_add(0x13c))? == group {
                steps.push(DeviceStep::EffectFlag { device });
                steps.push(DeviceStep::Mark(device));
            }
        }
        Ok((1, steps))
    }

    /// HS leaf `0x001071e0(group, value)` (`device_group_set`): [`group_set_steps`]
    /// and its steps. Answers its answer.
    pub fn leaf_device_group_set_desired_value(m: &mut dyn GuestMemory, group: u32, value: u32) -> Result<u32, MemFault> {
        let (answer, steps) = group_set_steps(m, group, value)?;
        run_device_steps(m, steps, answer)
    }

    /// HS leaf `0x00107140(value, device)` (`device_set_position`): `device_group_set`
    /// over the device's position group (body `+0x13c`, `-1` none), then the
    /// device is marked (`0x000b7360`). Answers the group set's answer.
    pub fn leaf_device_set_desired_position(m: &mut dyn GuestMemory, value: u32, device: u32) -> Result<u32, MemFault> {
        if device == u32::MAX {
            return Ok(0);
        }
        let body = object_body(m, device)?;
        let group = m.u32(body.wrapping_add(0x13c))?;
        let (answer, mut steps) = if group != u32::MAX { group_set_steps(m, group, value)? } else { (0, Vec::new()) };
        steps.push(DeviceStep::Mark(device));
        run_device_steps(m, steps, answer & 0xff)
    }

    /// `0x00107520(object)`: the device and every device among its children
    /// are told their state changed. A device (mask `0x380`) takes flag 4
    /// (`+0x12c`) and is marked; the walk follows the first child (`+0x10`)
    /// and each next sibling (`+0xc`).
    fn notify(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
        let body = object_body(m, handle)?;
        if (1u32 << (m.u8(body.wrapping_add(0xaa))? & 31)) & DEVICES != 0 {
            m.set_u32(body.wrapping_add(0x12c), m.u32(body.wrapping_add(0x12c))? | 4)?;
            mark_chain(m, handle)?;
        }
        let mut child = m.u32(body.wrapping_add(0x10))?;
        while child != u32::MAX {
            notify(m, child)?;
            let next = object_body(m, child)?.wrapping_add(0xc);
            child = m.u32(next)?;
        }
        Ok(())
    }

    /// HS leaf `0x00107190(value, device)` (`device_set_power`): the device is told
    /// (`0x00107520`), takes `value` at `+0x134`, is marked, and its group
    /// (`+0x130`) is set to `value` (`0x001071e0`, its answer unused). No
    /// device does nothing.
    pub fn leaf_device_set_power(m: &mut dyn GuestMemory, value: u32, device: u32) -> Result<(), MemFault> {
        if device == u32::MAX {
            return Ok(());
        }
        let body = object_body(m, device)?;
        notify(m, device)?;
        m.set_u32(body.wrapping_add(0x134), value)?;
        mark_chain(m, device)?;
        let group = m.u32(body.wrapping_add(0x130))?;
        let (answer, steps) = group_set_steps(m, group, value)?;
        run_device_steps(m, steps, answer).map(|_| ())
    }

    /// HS leaf `0x00107430(group, value)` (`device_group_set_immediate`): the group
    /// takes `value` clamped to 0..1 (a NaN unchanged) at once, and each
    /// device (mask `0x380`) of the group is told (`0x00107520`), takes the
    /// value at once (`+0x134` for the group at `+0x130`, `+0x140` for the one
    /// at `+0x13c`, the word after each zeroed: no rate) and is marked. No
    /// group does nothing.
    pub fn leaf_device_group_set_actual_value(m: &mut dyn GuestMemory, group: u32, value: u32) -> Result<(), MemFault> {
        if group == u32::MAX {
            return Ok(());
        }
        let mut value = f32::from_bits(value);
        if 0.0 > value {
            value = 0.0;
        } else if value > 1.0 {
            value = 1.0;
        }
        let entry = group_entry(m, group)?;
        m.set_u32(entry.wrapping_add(4), value.to_bits())?;
        let mut cursor = 0u16;
        while let Some((device, body)) = next_object(m, DEVICES, 0, &mut cursor)? {
            for (group_at, value_at) in [(0x130u32, 0x134u32), (0x13c, 0x140)] {
                if m.u32(body.wrapping_add(group_at))? == group {
                    notify(m, device)?;
                    m.set_u32(body.wrapping_add(value_at), value.to_bits())?;
                    m.set_u32(body.wrapping_add(value_at + 4), 0)?;
                    mark_chain(m, device)?;
                }
            }
        }
        Ok(())
    }

    /// HS leaf `0x00107370(device, value)` (`device_set_position_immediate`): the
    /// device's position group (`+0x13c`) takes `value` at once
    /// ([`leaf_device_group_set_actual_value`]; none does nothing), the device takes flag `0x80`
    /// (`+0x12c`) and is marked. No device does nothing.
    pub fn leaf_device_set_actual_position(m: &mut dyn GuestMemory, device: u32, value: u32) -> Result<(), MemFault> {
        if device == u32::MAX {
            return Ok(());
        }
        let body = object_body(m, device)?;
        let group = m.u32(body.wrapping_add(0x13c))?;
        if group != u32::MAX {
            leaf_device_group_set_actual_value(m, group, value)?;
        }
        m.set_u32(body.wrapping_add(0x12c), m.u32(body.wrapping_add(0x12c))? | 0x80)?;
        mark_chain(m, device)
    }

    /// A bit of a machine body's word `+0x1cc` set (`on`) or cleared, and the
    /// machine marked: bit 0 set stops it operating by itself, bit 1 set stops
    /// it closing by itself. Any other object, or none, does nothing.
    fn machine_word_bit(m: &mut dyn GuestMemory, device: u32, bit: u32, on: bool) -> Result<(), MemFault> {
        let body = typed_body(m, device, 0x80)?;
        if body == 0 {
            return Ok(());
        }
        let word = m.u32(body.wrapping_add(0x1cc))?;
        m.set_u32(body.wrapping_add(0x1cc), if on { word | bit } else { word & !bit })?;
        mark_chain(m, device)
    }

    /// HS leaf `0x00107590(flag, device)` (`device_operates_automatically_set`): a
    /// machine (mask `0x80`) has bit 0 of its word `+0x1cc` cleared for a true
    /// flag and set for a false one, and is marked.
    pub fn leaf_device_operates_automatically_set(m: &mut dyn GuestMemory, flag: u8, device: u32) -> Result<(), MemFault> {
        machine_word_bit(m, device, 1, flag == 0)
    }

    /// HS leaf `0x001075e0(flag, device)` (`device_closes_automatically_set`): as
    /// [`leaf_device_operates_automatically_set`] over bit 1.
    pub fn leaf_device_closes_automatically_set(m: &mut dyn GuestMemory, flag: u8, device: u32) -> Result<(), MemFault> {
        machine_word_bit(m, device, 2, flag == 0)
    }

    /// HS leaf `0x00107630(flag, group)` (`device_group_change_only_once_more_set`):
    /// the group's flag byte (`+2`) takes bit 0 by `flag` and loses bit 1;
    /// each device (mask `0x380`) of the group, by either of its group words,
    /// is marked. No group does nothing.
    pub fn leaf_device_group_change_only_once_more_set(m: &mut dyn GuestMemory, flag: u8, group: u32) -> Result<(), MemFault> {
        if group == u32::MAX {
            return Ok(());
        }
        let at = group_entry(m, group)?.wrapping_add(2);
        let byte = m.u8(at)?;
        m.set_u8(at, if flag != 0 { byte | 1 } else { byte & 0xfe })?;
        m.set_u8(at, m.u8(at)? & 0xfd)?;
        let mut cursor = 0u16;
        while let Some((device, body)) = next_object(m, DEVICES, 0, &mut cursor)? {
            if m.u32(body.wrapping_add(0x130))? == group {
                mark_chain(m, device)?;
            }
            if m.u32(body.wrapping_add(0x13c))? == group {
                mark_chain(m, device)?;
            }
        }
        Ok(())
    }

    /// The reals `0x00107ab0` reads: one half, two, and the thresholds under
    /// which the time and the distance count as none.
    const HALF: f32 = 0.5;
    const TWO: f32 = 2.0;
    // Bit-exact with the retail f32 constants, written as their f64 expansions.
    #[allow(clippy::excessive_precision)]
    const NO_TIME: f32 = 9.999_999_747_378_752e-5;
    #[allow(clippy::excessive_precision)]
    const NO_DISTANCE: f32 = 9.999_999_974_752_427e-7;

    /// `0x00107ab0(ecx = block; position, seconds, ease in, ease out, final
    /// rate; xmm6 = rate now)`: set up the block of a device's position (or
    /// overlay) move to `position` over `seconds`, easing in and out for the
    /// given times (each cut to what fits). The block's words:
    ///
    /// | Word | Holds |
    /// |---|---|
    /// | `+0x00`, `+0x08` | the value now, clamped to 0..1 |
    /// | `+0x04` | `rate_now` |
    /// | `+0x0c` | the target position, clamped to 0..1 |
    /// | `+0x10`, `+0x14` | the two derived words (the ease-in's and the ease-out's); 0 for no move |
    /// | `+0x18` | the cruise rate |
    /// | `+0x1c` | `seconds`, 0 or more |
    ///
    /// No move (`seconds` under [`NO_TIME`], or the distance under
    /// [`NO_DISTANCE`]) leaves the zeros. Single-precision SSE in retail's
    /// order, with the two threshold tests on the x87 (exact for singles).
    fn animate_block(
        m: &mut dyn GuestMemory,
        block: u32,
        position: f32,
        seconds: f32,
        ease_in: f32,
        ease_out: f32,
        final_rate: f32,
        rate_now: f32,
    ) -> Result<(), MemFault> {
        let at = |i: u32| block.wrapping_add(i);
        let seconds = if seconds > 0.0 { seconds } else { 0.0 };
        let mut ease_in = if ease_in > 0.0 { ease_in } else { 0.0 };
        let mut ease_out = if ease_out > 0.0 { ease_out } else { 0.0 };
        // An ease-in longer than the move is cut to it, and the ease-out to
        // what is left.
        if ease_in > seconds {
            ease_in = seconds;
        }
        let left = seconds - ease_in;
        if !(left > ease_out) {
            ease_out = left;
        }
        let now = f32::from_bits(m.u32(block)?);
        let now = if 0.0 > now {
            0.0
        } else if now > 1.0 {
            1.0
        } else {
            now
        };
        let target = if 0.0 > position {
            0.0
        } else if position > 1.0 {
            1.0
        } else {
            position
        };
        let delta = target - now;
        m.set_u32(block, target.to_bits())?;
        m.set_u32(at(8), target.to_bits())?;
        m.set_u32(at(0xc), target.to_bits())?;
        m.set_u32(at(0x10), 0)?;
        m.set_u32(at(0x14), 0)?;
        m.set_u32(at(4), 0)?;
        m.set_u32(at(0x18), 0)?;
        m.set_u32(at(0x1c), seconds.to_bits())?;
        if NO_TIME > seconds.abs() {
            return Ok(());
        }
        let distance = delta.abs();
        if NO_DISTANCE > distance {
            return Ok(());
        }
        let mut sum = left - ease_out;
        m.set_u32(block, now.to_bits())?;
        m.set_u32(at(8), now.to_bits())?;
        sum += ease_out * HALF;
        sum += ease_in * HALF;
        m.set_u32(at(0x10), 0)?;
        m.set_u32(at(0x14), distance.to_bits())?;
        m.set_u32(at(4), rate_now.to_bits())?;
        m.set_u32(at(0x18), 0)?;
        let rate = if sum == 0.0 {
            delta / seconds
        } else {
            let mut rate = delta;
            rate -= (ease_in * HALF) * rate_now;
            rate -= (ease_out * HALF) * final_rate;
            rate / sum
        };
        m.set_u32(at(0x18), rate.to_bits())?;
        if ease_in > 0.0 {
            let k = (rate - rate_now) / ease_in;
            if k != 0.0 {
                m.set_u32(at(0x10), (((rate * rate) - (rate_now * rate_now)) / (k * TWO)).to_bits())?;
            }
        }
        if ease_out > 0.0 {
            let k = (final_rate - rate) / ease_out;
            if k != 0.0 {
                m.set_u32(at(0x14), (distance - (((final_rate * final_rate) - (rate * rate)) / (k * TWO))).to_bits())?;
            }
        }
        Ok(())
    }

    /// HS leaf `0x00108600(position, seconds, ease in, ease out, from_rate, device)`
    /// (`device_animate_position`): a device (mask `0x380`) whose flag bit 3
    /// (`+0x12c`) is set has bit 5 cleared and its position block (`+0x14c`)
    /// set up ([`animate_block`], final rate 0; the rate now is the block's
    /// own `+0x150` when `from_rate`, else 0), and is marked. Any other
    /// object, or none, does nothing.
    pub fn leaf_device_animate_position(
        m: &mut dyn GuestMemory,
        position: u32,
        seconds: u32,
        ease_in: u32,
        ease_out: u32,
        from_rate: u8,
        device: u32,
    ) -> Result<(), MemFault> {
        if device == u32::MAX {
            return Ok(());
        }
        let body = typed_body(m, device, DEVICES)?;
        if body == 0 {
            return Ok(());
        }
        let flags = m.u32(body.wrapping_add(0x12c))?;
        if flags & 8 == 0 {
            return Ok(());
        }
        m.set_u32(body.wrapping_add(0x12c), flags & !0x20)?;
        let rate_now = if from_rate != 0 { f32::from_bits(m.u32(body.wrapping_add(0x150))?) } else { 0.0 };
        animate_block(
            m,
            body.wrapping_add(0x14c),
            f32::from_bits(position),
            f32::from_bits(seconds),
            f32::from_bits(ease_in),
            f32::from_bits(ease_out),
            0.0,
            rate_now,
        )?;
        mark_chain(m, device)
    }

    /// HS leaf `0x00108670(position, seconds, ease in, ease out, device)`
    /// (`device_animate_overlay`): as [`leaf_device_animate_position`] over flag bit 4,
    /// clearing bit 6, the block at `+0x16c` and a rate now of 0.
    pub fn leaf_device_animate_overlay(
        m: &mut dyn GuestMemory,
        position: u32,
        seconds: u32,
        ease_in: u32,
        ease_out: u32,
        device: u32,
    ) -> Result<(), MemFault> {
        if device == u32::MAX {
            return Ok(());
        }
        let body = typed_body(m, device, DEVICES)?;
        if body == 0 {
            return Ok(());
        }
        let flags = m.u32(body.wrapping_add(0x12c))?;
        if flags & 0x10 == 0 {
            return Ok(());
        }
        m.set_u32(body.wrapping_add(0x12c), flags & !0x40)?;
        animate_block(
            m,
            body.wrapping_add(0x16c),
            f32::from_bits(position),
            f32::from_bits(seconds),
            f32::from_bits(ease_in),
            f32::from_bits(ease_out),
            0.0,
            0.0,
        )?;
        mark_chain(m, device)
    }

    /// HS leaf `0x00107ed0(device, name, value)` (`device_set_position_track`): play
    /// the named track of the device's animation graph at a position. No
    /// device, a body that is not a device (mask `0x380`), a definition
    /// without a model and animation graph or a body without an animation
    /// block (`0x000bf5a0`) answers 0. The pose and animation steps
    /// (`0x001420f0`, `0x001cbf50`, `0x001cbde0`, `0x000b8bd0`, `0x00142a60`
    /// and the writes after them) are not ported, so the track is not set.
    pub fn leaf_device_set_position_track(m: &mut dyn GuestMemory, device: u32, name: u32, value: u32) -> Result<u32, MemFault> {
        if device == u32::MAX {
            return Ok(0);
        }
        let body = typed_body(m, device, DEVICES)?;
        if body == 0 {
            return Ok(0);
        }
        let Some(model) = object_model(m, body)? else {
            return Ok(0);
        };
        if m.u32(model.addr_of(Hlmt::RENDER_MODEL))? == u32::MAX || m.u16(body.wrapping_add(0x12a))? == 0xffff {
            return Ok(0);
        }
        logging::gap!(Ok(0), "device_set_position_track: the pose and animation steps 0x1420f0/0x1cbf50/0x1cbde0 (device {device:#x}, track {name:#x}, value {value:#x}) are not ported: no lifted fallback; the track is not set")
    }

    /// `0x001087c0(name, device)`: select an overlay animation by name. Not
    /// ported: selects none.
    fn overlay_select(name: u32, device: u32) -> bool {
        logging::gap!(false, "device_set_overlay_track: the overlay selection 0x1087c0 (device {device:#x}, name {name:#x}) is not ported: no lifted fallback; no overlay is set")
    }

    /// HS leaf `0x00108530(name, device)` (`device_set_overlay_track`): a device (mask
    /// `0x380`) with an animation block (word `+0x12a` not -1) has its seven
    /// animation reals (`+0x16c`..`+0x184`) zeroed and the named overlay
    /// selected, else the default (`0x05000081`); the device is marked and
    /// bit 4 of its dword `+0x12c` follows the answer.
    pub fn leaf_device_set_overlay_track(m: &mut dyn GuestMemory, name: u32, device: u32) -> Result<u32, MemFault> {
        if device == u32::MAX {
            return Ok(0);
        }
        let body = typed_body(m, device, DEVICES)?;
        if body == 0 || m.u16(body.wrapping_add(0x12a))? == 0xffff {
            return Ok(0);
        }
        for offset in [0x16c, 0x170, 0x174, 0x178, 0x184, 0x17c, 0x180] {
            m.set_u32(body.wrapping_add(offset), 0)?;
        }
        let set = overlay_select(name, device);
        if !set {
            overlay_select(0x0500_0081, device);
        }
        mark_chain(m, device)?;
        let flags = m.u32(body.wrapping_add(0x12c))?;
        m.set_u32(body.wrapping_add(0x12c), if set { flags | 0x10 } else { flags & !0x10 })?;
        Ok(u32::from(set))
    }
}

#[cfg(test)]
mod cinematic_light_tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const BLOCK: u32 = 0x0060_0000;
    /// The degrees-to-radians real the leaves read (`[0x0045dc54]`).
    const TO_RADIANS: f32 = std::f32::consts::PI / 180.0;
    const FALLOFF: f32 = 0.75;

    fn world() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(SCENE, 4)
            .map(RADIANS, 4)
            .map(LIGHT_FALLOFF, 4)
            .map(BLOCK, 0x100)
            .put_u32(SCENE, BLOCK)
            .put_f32(RADIANS, TO_RADIANS)
            .put_f32(LIGHT_FALLOFF, FALLOFF);
        m
    }

    fn real(m: &FakeGuest, at: u32) -> f32 {
        f32::from_bits(m.u32(BLOCK + at).unwrap())
    }

    fn vector(m: &FakeGuest, at: u32) -> [f32; 3] {
        [real(m, at), real(m, at + 4), real(m, at + 8)]
    }

    fn near(got: [f32; 3], want: [f32; 3]) {
        for (g, w) in got.into_iter().zip(want) {
            assert!((g - w).abs() < 1e-6, "{got:?} vs {want:?}");
        }
    }

    /// `0x000bbfc0`: the first real `a` and the second `b` (degrees), the
    /// direction `-(cos b cos a, sin b cos a, sin a)`; the colour as given.
    #[test]
    fn the_primary_light_is_the_negated_direction_of_its_two_angles_and_the_colour() {
        let mut m = world();
        let bits = |x: f32| x.to_bits();
        leaf_cinematic_lighting_set_primary_light(&mut m, bits(30.0), bits(60.0), bits(0.25), bits(0.5), bits(1.5)).unwrap();
        let (c60, s60, c30, s30) = ((60f32).to_radians().cos(), (60f32).to_radians().sin(), (30f32).to_radians().cos(), 0.5f32);
        let want = [-(c60 * c30), -(s60 * c30), -s30];
        near(vector(&m, 0x48), want);
        near(vector(&m, 0x28), want);
        assert_eq!(vector(&m, 0x3c), [0.25, 0.5, 1.5], "the colour is not scaled");
        assert_eq!([real(&m, 0x34), real(&m, 0x38)], [FALLOFF; 2], "falloff");
        assert_eq!(m.u16(BLOCK + 0x6c).unwrap(), 0xffff, "dirty");
        assert_eq!(vector(&m, 0x54), [0.0; 3], "the secondary and ambient are not touched");
        assert_eq!(vector(&m, 0x1c), [0.0; 3]);
    }

    /// `0x000bc070`: the same direction at `+0x60` and the colour at `+0x54`;
    /// no copy, no falloff, no dirty word.
    #[test]
    fn the_secondary_light_stores_its_direction_and_colour_alone() {
        let mut m = world();
        let bits = |x: f32| x.to_bits();
        leaf_cinematic_lighting_set_secondary_light(&mut m, bits(0.0), bits(0.0), bits(2.0), bits(3.0), bits(4.0)).unwrap();
        near(vector(&m, 0x60), [-1.0, -0.0, -0.0]);
        assert_eq!(vector(&m, 0x54), [2.0, 3.0, 4.0]);
        assert_eq!(vector(&m, 0x48), [0.0; 3]);
        assert_eq!(vector(&m, 0x28), [0.0; 3]);
        assert_eq!(m.u16(BLOCK + 0x6c).unwrap(), 0);
    }
}

#[cfg(test)]
mod variable_tests {
    use super::super::function_variables::FUNCTION_VARIABLES;
    use super::*;
    use guest_layout::{DatumHandle, testing::FakeGuest, view::{fake, objects}};

    #[test]
    fn object_function_requires_a_live_handle_and_never_evicts_another_variable() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, 0x1_0000, 1);
        m.put_u32(OBJECTS, pool.array.addr);
        let (id, header) = fake::push(&mut m, &pool);
        let body = 0x2_0000;
        header.set_body(&mut m, body).unwrap();
        let table = 0x3_0000;
        m.map(body, 0x200).map(table, 0x300);
        m.put_u32(FUNCTION_VARIABLES, table)
            .put_u32(GAME_TIME, 0x4_0000)
            .put_u16(0x4_0002, 30)
            .put_u32(0x4_0008, 200)
            .put_f32(THIRTIETH, 1. / 30.);
        // All rows owned except the first one.
        m.put_u32(table + 0x280, u32::MAX);
        let stale = DatumHandle(id.raw() ^ 0x10000);
        assert!(!try_set_object_function(&mut m, stale, 77, 1.).unwrap());
        assert!(try_set_object_function(&mut m, id, 77, 1.).unwrap());
        assert_eq!(m.u32(table + 0x280).unwrap(), id.raw());
        assert_eq!(m.u32(table).unwrap(), 77);
        assert_eq!(m.u8(body + 0xc1).unwrap() & 2, 2);
        assert!(!try_set_object_function(&mut m, id, 78, 0.).unwrap());
        assert_eq!(m.u32(table + 8).unwrap(), 1f32.to_bits());
        assert!(try_set_object_function(&mut m, id, 77, 0.25).unwrap());
        assert_eq!(m.u32(table + 8).unwrap(), 0.25f32.to_bits());
        assert_eq!(m.u32(table + 0x10).unwrap(), 0);
    }
}

#[cfg(test)]
mod vehicle_tests {
    use super::*;
    use guest_layout::{tags::TAG_ENTRIES_GLOBAL, testing::FakeGuest, view::{fake, objects}};

    const ROOT: u32 = 0x20000;
    const CHILD: u32 = 0x21000;
    const RIDER: u32 = 0x22000;
    const DEFINITION: u32 = 0x30000;
    const NAME: u32 = 0x0400_0095;

    fn world() -> (FakeGuest, [u32; 3]) {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, 0x10000, 3);
        m.put_u32(OBJECTS, pool.array.addr).put_u32(TAG_ENTRIES_GLOBAL, 0x40000);
        let ids = [ROOT, CHILD, RIDER].map(|body| {
            let (id, slot) = fake::push(&mut m, &pool);
            let kind = if body == RIDER { objects::BIPED } else { objects::VEHICLE };
            slot.set_kind(&mut m, kind).unwrap();
            slot.set_body(&mut m, body).unwrap();
            m.put_u8(body + 0xaa, kind).put_u32(body + 0xc, NONE).put_u32(body + 0x10, NONE).put_u32(body + 0x14, NONE);
            id.raw()
        });
        m.put_u32(ROOT, 0xe000_0000).put_u32(0x40008, DEFINITION);
        (m, ids)
    }

    #[test]
    fn reservation_and_occupancy_use_the_childs_local_seat_index() {
        let (mut m, [vehicle, child, rider]) = world();
        m.put_u32(ROOT + 0x10, child).put_u32(CHILD + 4, 1 << 26);
        m.put_u32(CHILD, 0xe001_0001).put_u32(0x40018, 0x31000);
        m.put_u32(0x31000 + 0x1c8, 2).put_u32(0x31000 + 0x1cc, 0x50000).put_u32(0x50000 + 0xb0 + 4, NAME);
        m.put_u32(RIDER + 0x14, child).put_u16(RIDER + 0x1fc, 1);
        m.put_u32(CHILD + 0x3b0, 1);

        // One parent seat makes the child's second seat third in the scan.
        m.map(0x60000, 64 * 0xb0).put_u32(DEFINITION + 0x1c8, 1).put_u32(DEFINITION + 0x1cc, 0x60000);
        assert_eq!(leaf_ai_vehicle_reserve_seat(&mut m, NAME, 1, vehicle), Ok(1));
        assert_eq!(m.u32(CHILD + 0x3b0), Ok(3));
        assert_eq!(m.u32(ROOT + 0x3b0), Ok(0));
        assert_eq!(leaf_unit_scripting_vehicle_test_seat(&mut m, NAME, rider, vehicle), Ok(1));
        assert_eq!(leaf_unit_scripting_vehicle_test_seat(&mut m, NAME, rider, vehicle ^ 0x10000), Ok(0));

        // The second child seat falls just beyond the 64-seat list.
        m.put_u32(DEFINITION + 0x1c8, 63);
        assert_eq!(leaf_ai_vehicle_reserve_seat(&mut m, NAME, 0, vehicle), Ok(0));
        assert_eq!(m.u32(CHILD + 0x3b0), Ok(3));
        assert_eq!(leaf_unit_scripting_vehicle_test_seat(&mut m, NAME, rider, vehicle), Ok(0));
    }

    #[test]
    fn only_ai_skips_the_object_lookup_when_the_seat_list_is_full() {
        let m = FakeGuest::new();
        let mut seats = (0..64).map(|index| Seat { object: 0, index, definition: VehiSeats::at(0) }).collect();
        assert_eq!(collect_seats(&m, 0, &mut seats, SeatQuery::Reservation), Ok(()));
        assert!(collect_seats(&m, 0, &mut seats, SeatQuery::Occupancy).is_err());
    }

    #[test]
    fn destroyed_targets_follow_the_live_marker_permutation() {
        let (mut m, [vehicle, _, _]) = world();
        let (model, render, targets, groups, markers) = (0x31000, 0x32000, 0x33000, 0x34000, 0x35000);
        m.put_u32(DEFINITION + 0x38, 0xe001_0001).put_u32(0x40018, model);
        m.put_u32(model + 4, 0xe002_0002).put_u32(0x40028, render);
        m.put_u32(model + 0x68, 2).put_u32(model + 0x6c, targets).put_u32(targets + 0x1c, NAME);
        m.put_u32(render + 0x58, 2).put_u32(render + 0x5c, groups);
        m.put_u32(groups + 12, NAME).put_u32(groups + 16, 1).put_u32(groups + 20, markers);
        m.put_u8(markers, 2).put_u8(markers + 1, 7).put_u16(ROOT + 0x11a, 0x600);
        assert_eq!(leaf_object_model_targets_destroyed(&mut m, vehicle, NAME), Ok(1));
        m.put_u8(ROOT + 0x602, 7);
        assert_eq!(leaf_object_model_targets_destroyed(&mut m, vehicle, NAME), Ok(0));

        // An empty earlier group shadows the matching permutation.
        m.put_u32(groups, NAME);
        assert_eq!(leaf_object_model_targets_destroyed(&mut m, vehicle, NAME), Ok(1));
    }
}

#[cfg(test)]
mod ai_ready_tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const HEADER: u32 = 0x0060_0000;
    const DATA: u32 = 0x0061_0000;
    const TIME: u32 = 0x0062_0000;

    /// One actor (handle 0) with the fields `0x001e1de0` reads: awake, a
    /// counter of 3, a recent word `+0x306`, thirty ticks a second, and a
    /// behaviour stack whose top index is `top` holding `kinds`.
    fn world(kinds: &[u16]) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(ai::ACTORS, 4).map(HEADER, 0x100).map(DATA, 0x900).map(GAME_TIME, 4).map(TIME, 8);
        m.put_u32(ai::ACTORS, HEADER).put_u32(HEADER + guest_layout::datum::layout::DATA, DATA).put_u32(GAME_TIME, TIME);
        m.put_u16(TIME + 2, 30);
        m.put_u8(DATA + 9, 1).put_u16(DATA + 0x328, 3).put_u16(DATA + 0x306, 0);
        m.put_u16(DATA + 0x190, (kinds.len() as u16).wrapping_sub(1));
        for (i, kind) in kinds.iter().enumerate() {
            m.put_u16(DATA + 0x90 + 0x40 * i as u32, *kind);
        }
        m
    }

    /// `0x001e1de0` ends on `0x001a6fe0(actor, 0x38) == 0xffff`: an actor
    /// running the behaviour `0x38` on any layer is not ready.
    #[test]
    fn an_actor_running_behaviour_0x38_is_not_ready() {
        assert!(actor_ready(&world(&[1, 0x20]), 0).unwrap());
        assert!(!actor_ready(&world(&[1, 0x38]), 0).unwrap());
        assert!(!actor_ready(&world(&[0x38]), 0).unwrap());
        assert!(actor_ready(&world(&[]), 0).unwrap());
    }
}

#[cfg(test)]
mod device_leaf_tests;
