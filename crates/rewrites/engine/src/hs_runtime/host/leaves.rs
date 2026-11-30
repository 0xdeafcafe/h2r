//! The guest leaves the generated builtins call (`scripts/hs-gen.py`,
//! docs/engine/hs_vm.md, "The generator"). One `leaf_<address>` per retail
//! function, hand-written once: the generator emits the evaluator, its host
//! method and its cases for every leaf named here, and lists the leaves it
//! finds with no port by callee.
use guest_layout::memory::{GuestMemory, MemFault};
use sim_core::det::X87;

/// The scene block pointer (`[0x004de2f4]`), the degrees-to-radians
/// constant, and the default light falloff real (`[0x0044ae88]`).
const SCENE: u32 = 0x004d_e2f4;
const RADIANS: u32 = 0x0045_dc54;
const LIGHT_FALLOFF: u32 = 0x0044_ae88;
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
