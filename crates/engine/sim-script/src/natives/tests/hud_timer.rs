use super::{Mock, call};
use crate::natives::{
    HostResult,
    hud_timer::{Clock, HudTimerHost},
};

impl HudTimerHost for Mock {
    fn hud_clock(&mut self) -> HostResult<Clock> {
        Ok(self.hud_clock)
    }
    fn start_hud_timer(&mut self, started: i32, duration: i16, corner: i16) -> HostResult<()> {
        self.hud_clock = Clock {
            started,
            duration,
            corner,
            paused: 0,
            shown: 1,
        };
        Ok(())
    }
    fn set_hud_timer_warning(&mut self, ticks: i16) -> HostResult<()> {
        self.hud_warning = ticks;
        Ok(())
    }
    fn set_hud_timer_position(&mut self, x: i16, y: i16, corner: i16) -> HostResult<()> {
        self.hud_offsets = (x, y);
        self.hud_clock.corner = corner;
        Ok(())
    }
    fn show_hud_timer(&mut self, shown: u8) -> HostResult<()> {
        self.hud_clock.shown = shown;
        Ok(())
    }
    fn pause_hud_timer(&mut self, paused: u8, duration: Option<i16>) -> HostResult<()> {
        self.hud_clock.paused = paused;
        if let Some(duration) = duration {
            self.hud_clock.duration = duration;
        }
        Ok(())
    }
}

fn clock(rate: i16) -> Mock {
    Mock {
        time: 65_530,
        rate,
        tick_seconds: 1.0 / f32::from(rate),
        ..Mock::default()
    }
}

fn ticks(m: &mut Mock) -> i16 {
    call(m, 0x002a_b0a0, &[]) as i16
}

#[test]
fn escape_countdown_reports_positive_time_until_expiry_at_each_rate() {
    for rate in [30, 60] {
        let mut m = clock(rate);
        call(&mut m, 0x002a_af90, &[0, 0, 3]);
        call(&mut m, 0x002a_aee0, &[6, 0]);
        call(&mut m, 0x002a_af30, &[1, 0]);
        call(&mut m, 0x002a_b010, &[1]);
        assert_eq!(m.hud_clock.corner, 3);
        assert_eq!(m.hud_warning, rate * 60);
        assert_eq!(ticks(&mut m), 6 * 60 * 30);
        m.time += i32::from(rate) * 359;
        assert_eq!(ticks(&mut m), 30);
        m.time += i32::from(rate);
        assert_eq!(ticks(&mut m), 0);
        m.time += i32::from(rate);
        assert_eq!(ticks(&mut m), -30);
    }
}

#[test]
fn pause_freezes_the_remaining_time_and_hide_only_masks_the_answer() {
    let mut m = clock(30);
    call(&mut m, 0x002a_aee0, &[0, 10]);
    m.time += 100;
    call(&mut m, 0x002a_b060, &[1]);
    m.time += 500;
    assert_eq!(ticks(&mut m), 200);
    call(&mut m, 0x002a_b060, &[0]);
    assert_eq!(ticks(&mut m), 200);
    call(&mut m, 0x002a_b010, &[0x100]);
    assert_eq!(ticks(&mut m), 0);
    m.time += 10;
    call(&mut m, 0x002a_b010, &[0x101]);
    assert_eq!(ticks(&mut m), 190);
}

#[test]
fn words_wrap_corners_clamp_and_start_resets_pause_without_moving_the_timer() {
    let mut m = clock(30);
    call(&mut m, 0x002a_af90, &[0xfff8, 5, 0xffff]);
    assert_eq!(m.hud_clock.corner, 0);
    call(&mut m, 0x002a_af90, &[0xfff8, 5, 12]);
    assert_eq!(m.hud_clock.corner, 4);
    m.hud_clock.corner = -9;
    call(&mut m, 0x002a_b060, &[1]);
    call(&mut m, 0x002a_aee0, &[0x1_ffff, 61]);
    assert_eq!(m.hud_clock.corner, 0);
    assert_eq!(m.hud_offsets, (-8, 5));
    assert_eq!((m.hud_clock.paused, m.hud_clock.shown), (0, 1));
    assert_eq!(ticks(&mut m), 30);
}

#[test]
fn the_negative_one_sentinel_survives_scaling_and_other_values_round_to_even() {
    let mut m = clock(60);
    call(&mut m, 0x002a_aee0, &[0, 1]);
    m.time += 57;
    assert_eq!(ticks(&mut m), 2);
    m.time += 2;
    assert_eq!(ticks(&mut m), 0);
    m.time += 2;
    assert_eq!(ticks(&mut m), -1);
    m.hud_clock.duration = -1;
    m.time += 100;
    call(&mut m, 0x002a_b060, &[1]);
    assert_eq!(call(&mut m, 0x002a_b0a0, &[]), 0xffff);
}
