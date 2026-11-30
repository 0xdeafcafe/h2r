//! The guest leaves the generated builtins call (`scripts/hs-gen.py`,
//! docs/engine/hs_vm.md, "The generator"). One `leaf_<address>` per retail
//! function, hand-written once: the generator emits the evaluator, its host
//! method and its cases for every leaf named here, and lists the leaves it
//! finds with no port by callee.
use guest_layout::memory::{GuestMemory, MemFault};
use sim_core::det::{self, Fp, X87};

/// The scene block pointer (`[0x004de2f4]`), the degrees-to-radians
/// constant, and the default light falloff real (`[0x0044ae88]`).
const SCENE: u32 = 0x004d_e2f4;
const RADIANS: u32 = 0x0045_dc54;
const LIGHT_FALLOFF: u32 = 0x0044_ae88;
/// The object array pointer (`[0x004e0300]`, its data at `+0x44`, twelve
/// bytes a slot, the body pointer at `+8`), the function variable table
/// pointer (`[0x005107f4]`), the game time block pointer (`[0x00510c54]`,
/// the tick rate word at `+2` and the tick at `+8`) and one thirtieth.
const OBJECTS: u32 = 0x004e_0300;
const FUNCTION_VARIABLES: u32 = 0x0051_07f4;
const GAME_TIME: u32 = 0x0051_0c54;
const THIRTIETH: u32 = 0x0045_dc6c;
/// The controls block pointer (`[0x004e8c20]`), the players array pointer
/// (`[0x004e8c24]`), the profile table, the bink movie block pointer
/// (`[0x004e9194]`) and its two scale reals.
const CONTROLS: u32 = 0x004e_8c20;
const PLAYERS: u32 = 0x004e_8c24;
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

/// `0x000bbfc0(yaw, pitch, r, g, b)`: the primary light of the scene block.
/// The direction at `+0x48`, the colour at `+0x3c`, the direction copied to
/// `+0x28`, the falloff at `+0x34` and `+0x38`, and the dirty word `+0x6c`.
pub fn leaf_000bbfc0(m: &mut dyn GuestMemory, yaw: u32, pitch: u32, r: u32, g: u32, b: u32) -> Result<(), MemFault> {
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

/// `0x000bc070(yaw, pitch, r, g, b)`: the secondary light: the direction at
/// `+0x60` and the colour at `+0x54`.
pub fn leaf_000bc070(m: &mut dyn GuestMemory, yaw: u32, pitch: u32, r: u32, g: u32, b: u32) -> Result<(), MemFault> {
    let scene = m.u32(SCENE)?;
    let [x, y, z] = direction(m, yaw, pitch)?;
    for (offset, bits) in [(0x60, x), (0x64, y), (0x68, z), (0x54, r), (0x58, g), (0x5c, b)] {
        m.set_u32(scene.wrapping_add(offset), bits)?;
    }
    Ok(())
}

/// `0x0010ab80(object, name, value, seconds)` (`seconds` in xmm4): start an
/// object function variable easing to `value` over `seconds * 1/30`
/// seconds. The table at `[0x005107f4]` holds 32 slots of `0x14` bytes
/// (name, start, target, start tick, length in ticks) and, at `+0x280`, the
/// object handle of each (`-1` free). The slot is the one already easing
/// this object's name (its current value, `0x0010aac0`, becomes the start),
/// else the first free one, else the one with the least start tick (none
/// when every tick is `i32::MAX`: the slot before the table). The object's
/// byte `+0xc1` gains bit 1.
pub fn leaf_0010ab80(m: &mut dyn GuestMemory, object: u32, name: u32, value: u32, seconds: u32) -> Result<(), MemFault> {
    let mut fp = Fp::guest(MXCSR);
    let seconds = fp.mul(seconds, m.u32(THIRTIETH)?);
    if object == u32::MAX || name == 0 || name == u32::MAX {
        return Ok(());
    }
    let table = m.u32(FUNCTION_VARIABLES)?;
    let slot = |i: u32| table.wrapping_add(i.wrapping_mul(0x14));
    let handle_of = |i: u32| table.wrapping_add(0x280).wrapping_add(i.wrapping_mul(4));
    let clock = m.u32(GAME_TIME)?;
    let now = m.u32(clock.wrapping_add(8))?;
    let mut found = None;
    for i in 0..32 {
        if m.u32(handle_of(i))? == object && m.u32(slot(i))? == name {
            found = Some(i);
            break;
        }
    }
    let (current, index) = match found {
        Some(i) => {
            let at = slot(i);
            let (start, end) = (m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?);
            let elapsed = now.wrapping_sub(m.u32(at.wrapping_add(0xc))?) as i32;
            let length = m.u32(at.wrapping_add(0x10))? as i32;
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
            for i in 0..32 {
                if m.u32(handle_of(i))? == u32::MAX {
                    free = Some(i);
                    break;
                }
                let tick = m.u32(slot(i).wrapping_add(0xc))? as i32;
                if tick < least {
                    (least, oldest) = (tick, i);
                }
            }
            (value, free.unwrap_or(oldest))
        }
    };
    let pool = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    let body = m.u32(pool.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
    m.set_u32(handle_of(index), object)?;
    let at = slot(index);
    m.set_u32(at, name)?;
    m.set_u32(at.wrapping_add(4), current)?;
    m.set_u32(at.wrapping_add(8), value)?;
    let clock = m.u32(GAME_TIME)?;
    m.set_u32(at.wrapping_add(0xc), m.u32(clock.wrapping_add(8))?)?;
    let seconds = if det::comiss(0, seconds) == Some(std::cmp::Ordering::Greater) { 0 } else { seconds };
    let rate = i32::from(m.u16(clock.wrapping_add(2))? as i16);
    let ticks = fp.mul(det::from_int(rate), seconds);
    let x = X87::new(CONTROL);
    m.set_u32(at.wrapping_add(0x10), x.fist32(x.load32(ticks)) as u32)?;
    let flags = m.u8(body.wrapping_add(0xc1))?;
    m.set_u8(body.wrapping_add(0xc1), flags | 2)
}

/// `0x00187ec0()`: whether the look invert byte (`+0x1a` of the 28-byte
/// profile record, table `0x0051ea18`) is set for the first controller
/// slot in use: slot `i` of `[0x004e8c20] + 0xc` (four, `-1` free) names a
/// player of the players array (`[0x004e8c24]`, `0x21c` bytes each), whose
/// word `+0x24` indexes the profile table. No slot or no profile answers 0.
pub fn leaf_00187ec0(m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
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

/// `0x001564e0()`: the bink movie's elapsed time in whole units, `0` with no
/// movie (`[0x004e9194]`). With the block's words `+8` (frames, `n`),
/// `+0xc`, `+0x14` (`d`) and `+0x18` (`k`) the integer part is
/// `((k * n * 1000 / d) * (n - [+0xc])) / max(n, 1)` in 32-bit unsigned
/// arithmetic, then scaled by the two reals at `0x0045dc70` and
/// `0x0045dcfc` and rounded by `fistp`; a result of 0 or less answers 0. A
/// `d` of 0 is the guest's divide fault.
pub fn leaf_001564e0(m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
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
const ONE: u32 = 0x0045_dbc0;
const SCRIPTED_CAMERA: u32 = 0x0051_0c6c;
const SCENARIO: u32 = 0x004e_0350;

/// `0x00155a30(on)`: `camera_control`. The director flag byte takes `on`.
/// With `on` each of the four directors installs the scripted camera
/// callback (`0x0016c840`, blend 1, flag 0). Without it each installs the
/// callback of the player's unit seat: `0x00155810` classifies the unit
/// (the player's unit handle at `+0x2c`, the player of local slot `i` of
/// `[0x004e8c20] + 0xc`, `-1` for no player) as seat kind 1 (following,
/// `0x0023cbb0`) or any other (first person, `0x0023c110`, the record's
/// `+0x10` and `+0x14` reals zeroed), and that kind's word lands at `+0x58`.
/// `0x00155810`, with its callees `0x000badc0`, `0x0010f5f0` and
/// `0x000c7070`, has no port: it is a gap and answers kind 0. Either way
/// the scripted camera state's on byte takes `on` and its changed byte 1.
pub fn leaf_00155a30(m: &mut dyn GuestMemory, on: u8) -> Result<(), MemFault> {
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
            if handle != u32::MAX {
                let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
                let _unit = m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(0x21c)).wrapping_add(0x2c))?;
            }
            logging::gap!(
                (),
                "hs camera_control: the seat classifier 0x00155810 (with 0x000badc0, 0x0010f5f0, 0x000c7070) has no port: no lifted fallback; every director goes to first person"
            );
            m.set_u32(record + 0x10, 0)?;
            m.set_u32(record + 0x14, 0)?;
            m.set_u32(record + 0xc, FIRST_PERSON_CALLBACK)?;
            m.set_u32(record + 0x10c, one)?;
            m.set_u8(record + 0x108, 0)?;
            m.set_u16(record + 0x58, 0)?;
        }
        m.set_u8(state, on)?;
        m.set_u8(state.wrapping_add(1), 1)?;
    }
    Ok(())
}

/// `0x0016c2f0(ticks, -1)` with the point in `dx` (`ticks` the first stack
/// argument, `-1` the second and constant): `camera_set`. A point word below 0 or at
/// or past the scenario's cutscene camera point count does nothing. Else the
/// scripted camera state (`[0x00510c6c]`) takes the changed word 1 at `+2`
/// and byte 1 at `+1`, the point at `+0x40` and its word `+2` at `+0x42`,
/// its position (`+0x28`, 12 bytes) at `+0x18`, the forward at `+0x24` and
/// up at `+0x30` of the angle basis (`0x0011df60`, over the three reals at
/// `+0x34`: yaw, pitch, roll, as `0x00141ce0`), the length in game ticks
/// `ticks / 30 * tick rate` rounded by `fistp` at `+0x14`, and `-1` at
/// `+0x3c`. The immediate director (`0x001554b0`) and observer (`0x0016f280`)
/// updates are gaps: the frame loop runs both next frame.
pub fn leaf_0016c2f0(m: &mut dyn GuestMemory, ticks: u16, point: u16) -> Result<(), MemFault> {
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
    logging::gap!(
        (),
        "hs camera_set: the immediate director update 0x001554b0(0) and observer update 0x0016f280(1e-4) are not run from a script leaf; the next frame's run applies the camera"
    );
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
