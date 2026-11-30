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
