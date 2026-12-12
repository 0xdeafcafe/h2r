//! Place a stored sky at a scale appropriate to the receiving level.

/// The model scale (`sky +0x14`) that keeps every surface of a sky whose
/// nearest one is `nearest` from its origin at least
/// `reach` from the camera: never below 1.
///
/// Halo 1 draws its sky first and the level over it, so a sky surface
/// nearer the eye than the level (a30's distant ground, 113 units below
/// the camera) still sits behind it. Halo 2 draws the sky after the opaque
/// level, depth-tested (the scene loop's sky step, E `0x0002c0bc` calling
/// `0x0003ede0` after layers 1 to 6), centred on the camera when the
/// camera translation scale is 1 (E `0x0003ebd0`: the translation is that
/// scale times the camera position). Scaling the model about the camera
/// leaves its picture unchanged and only moves it back in depth, so a
/// level no wider than `reach` is always drawn in front of it.
pub fn model_scale(nearest: Option<f32>, reach: f32) -> f32 {
    match nearest {
        Some(d) if d > 0.0 && reach > d => reach / d,
        _ => 1.0,
    }
}

/// The payload of a stored sky: `H1SK`, a version `u32`, the nearest
/// surface of the model as an `f32` (infinity: none).
pub fn nearest_payload(nearest: Option<f32>) -> Vec<u8> {
    let mut out = b"H1SK".to_vec();
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&nearest.unwrap_or(f32::INFINITY).to_le_bytes());
    out
}

/// The nearest surface of a [`nearest_payload`], `None` if it names none or
/// is not one.
pub fn nearest_of(payload: &[u8]) -> Option<f32> {
    if payload.len() != 12 || &payload[..4] != b"H1SK" {
        return None;
    }
    let v = f32::from_le_bytes(payload[8..12].try_into().ok()?);
    v.is_finite().then_some(v)
}

/// The model scale a stored sky takes in a level `reach` wide
/// ([`model_scale`] of the payload's nearest surface),
/// written into `sky`, the built `sky ` block of the stored tag
/// (`model_scale` at `+0x14`).
/// Returns the scale.
pub fn place(payload: &[u8], reach: f32, sky: &mut map::build::Block) -> Option<f32> {
    const MODEL_SCALE: usize = 0x14;
    let scale = model_scale(nearest_of(payload), reach);
    sky.bytes
        .get_mut(MODEL_SCALE..MODEL_SCALE + 4)?
        .copy_from_slice(&scale.to_le_bytes());
    Some(scale)
}
