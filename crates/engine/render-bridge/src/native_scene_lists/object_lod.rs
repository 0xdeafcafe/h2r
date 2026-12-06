//! The projected-size byte carried to material draws, and the pose check
//! the model chooser's hysteresis rides on. The object setup's original
//! pixel radius also schedules lighting samples read by effect updates on
//! the game tick, so only these final consumers apply the view's factor.

use super::*;

const POSE_SECTIONS: u32 = 0xc4;

pub(super) fn pose_independent(m: &dyn GuestMemory, hlmt: u32) -> bool {
    let Some(mask) = hlmt.checked_add(POSE_SECTIONS) else {
        return false;
    };
    let mut sections = [0u8; 32];
    if m.read(mask, &mut sections).is_err() {
        return false;
    }
    sections[31] &= 0x7f;
    sections == [0; 32]
}

/// The writer floors pixels * unit and saturates to a byte. Bound large
/// scaled values before its guest float-to-i32 conversion can overflow.
pub(super) fn record_pixels(pixels: f32, scale: f32, unit: f32) -> f32 {
    if scale == 1.0 || !(scale.is_finite() && scale > 0.0) {
        return pixels;
    }
    bound_for_writer(pixels * scale, unit)
}

fn bound_for_writer(pixels: f32, unit: f32) -> f32 {
    // Within signed i32 range the guest already clamps correctly. Outside
    // it cvttss2si produces INT_MIN, which would turn a huge radius into 0.
    if !(unit > 0.0 && unit.is_finite()) {
        return pixels;
    }
    let quantized = pixels * unit;
    if quantized >= i32::MAX as f32 {
        (256.0 / unit).min(f32::MAX)
    } else if quantized < i32::MIN as f32 {
        0.0
    } else {
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_record_bytes_scale_before_flooring_and_saturate() {
        let byte = |pixels, scale| {
            (record_pixels(pixels, scale, 0.5) * 0.5)
                .floor()
                .clamp(0., 255.) as u8
        };
        assert_eq!(byte(2.9, 1.0), 1);
        assert_eq!(byte(2.9, 4.0), 5);
        assert_eq!(byte(2.9, 4.0 * 1.5), 8);
        assert_eq!(byte(-10.0, 4.0), 0);
        assert_eq!(byte(f32::MAX, 24.0), 255);
        assert_eq!(byte(f32::INFINITY, 4.0), 255);
    }
}
