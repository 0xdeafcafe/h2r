//! Plan the screen tint and flash produced during the death fade.

use sim_core::fpu::fistp_f32;

pub struct Existing {
    pub tint_priority: i16,
    pub tint_ticks: i16,
    pub flash_ticks: i16,
    pub flash_strength: f32,
}

pub struct Tint {
    pub ticks: i16,
    pub duration: f32,
    pub opacity: f32,
}

pub struct Flash {
    pub ticks: i16,
    pub strength: f32,
    pub scaled_strength: f32,
}

impl Existing {
    pub fn tint(&self, enabled: bool, rate: i16, dt: f32, duration: f32, amount: f32) -> Option<Tint> {
        if !enabled || (self.tint_priority > 2 && f32::from(self.tint_ticks) * dt > duration) {
            return None;
        }
        let duration = f32::from(rate) * duration;
        let ticks = if (-2147483648.0..2147483648.0).contains(&duration) {
            duration as i32
        } else {
            i32::MIN
        };
        Some(Tint { ticks: ticks as i16, duration, opacity: amount * amount })
    }

    pub fn flash(&self, rate: i16, dt: f32, duration: f32, amount: f32, scale: f64) -> Option<Flash> {
        (duration > dt * f32::from(self.flash_ticks) || amount > self.flash_strength).then(|| Flash {
            ticks: fistp_f32(f32::from(rate) * duration) as i16,
            strength: amount,
            scaled_strength: (f64::from(amount) * scale) as f32,
        })
    }
}
