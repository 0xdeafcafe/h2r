//! An effect started at a point of the world, with no object: the game's own
//! spawn from a descriptor, as a projectile's burst and the melee clang make
//! it (`sim_bridge`'s `WeaponHost::step_effect_at`). `effect.play` makes the
//! call.
use guest_layout::MemFault;
use guest_layout::entry::{Cx, EntryError, GuestCall};

/// Builds the six locations an effect is placed by from a position, a
/// direction and a surface normal.
pub const CHAIN_POINT: u32 = 0x0017_63a0;
/// Starts an effect from its descriptor.
pub const EFFECT_SPAWN: u32 = 0x0017_5fa0;

/// The descriptor, the three vectors and the six `0x1c`-byte locations,
/// below the tick's frame and above every callee's.
const RECORD: u32 = 0x140;
const VECTORS: u32 = 0x60;
const CHAIN: u32 = 0x90;
const NONE: u32 = u32::MAX;

/// Starts the `effe` tag `effect` at `at`, pointing along `forward` (a unit
/// vector). The spawn answers nothing that names what it made.
pub async fn start(
    cx: &Cx,
    effect: u32,
    at: [f32; 3],
    forward: [f32; 3],
) -> Result<(), EntryError> {
    let descriptor = cx.entry().esp.wrapping_sub(RECORD);
    let vectors = descriptor.wrapping_add(VECTORS);
    let chain = descriptor.wrapping_add(CHAIN);
    // Nothing was hit, so the surface faces back along the direction.
    let normal = forward.map(|v| -v);
    cx.write(|m| {
        for (k, v) in [at, forward, normal].as_flattened().iter().enumerate() {
            m.set_f32(vectors.wrapping_add(4 * k as u32), *v)?;
        }
        Ok::<_, MemFault>(())
    })?;
    cx.call(
        GuestCall::new(CHAIN_POINT)
            .eax(chain)
            .ecx(vectors)
            .edx(vectors.wrapping_add(12))
            .args([vectors.wrapping_add(24)])
            .reserve(RECORD),
    )
    .await?;
    // No object, marker or node; six locations; full scales and both
    // colours the game's plain grey.
    let one = 1.0f32.to_bits();
    let mut words = [0u32; 0x18];
    words[1] = effect;
    words[2..5].fill(NONE);
    words[5..7].fill(0xffff);
    words[7] = chain;
    words[8] = 6;
    words[0x10..0x12].fill(one);
    words[0x15..0x17].fill(0xff80_8080);
    cx.write(|m| {
        for (k, v) in words.iter().enumerate() {
            m.set_u32(descriptor.wrapping_add(4 * k as u32), *v)?;
        }
        Ok::<_, MemFault>(())
    })?;
    // The spawn saves ebx (`push ebx` at 0x17600c) and writes it whole right
    // after, so its value is of no matter; the game's callers leave theirs.
    cx.call(
        GuestCall::new(EFFECT_SPAWN)
            .ebx(0)
            .args([descriptor])
            .reserve(RECORD),
    )
    .await?;
    Ok(())
}
