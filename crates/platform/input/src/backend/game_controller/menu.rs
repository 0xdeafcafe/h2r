//! A pad with only Menu still needs Start and Back. Wait for release
//! before emitting Start so holding Back never also pauses the game.
use std::time::Duration;

const HOLD: Duration = Duration::from_millis(500);
const TAP: Duration = Duration::from_millis(90);

#[derive(Default)]
pub(super) enum SingleMenu {
    #[default]
    Up,
    Pressed(Duration),
    HeldBack,
    Pulse {
        back: bool,
        until: Duration,
    },
}

impl SingleMenu {
    /// (Start, Back) on the same monotonic clock as the Siri Remote.
    pub(super) fn update(&mut self, down: bool, now: Duration) -> (bool, bool) {
        use SingleMenu::*;
        match (&*self, down) {
            (Up | Pulse { .. }, true) => *self = Pressed(now),
            (Pressed(since), true) if now.saturating_sub(*since) >= HOLD => *self = HeldBack,
            (Pressed(since), false) => {
                // A slow frame can span the hold threshold and release.
                *self = Pulse {
                    back: now.saturating_sub(*since) >= HOLD,
                    until: now + TAP,
                };
            }
            (HeldBack, false) => *self = Up,
            (Pulse { until, .. }, false) if now >= *until => *self = Up,
            _ => {}
        }
        match self {
            HeldBack | Pulse { back: true, .. } => (false, true),
            Pulse { back: false, .. } => (true, false),
            _ => (false, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_pulses_start_across_multiple_frames() {
        let mut key = SingleMenu::default();
        let ms = Duration::from_millis;
        assert_eq!(key.update(false, ms(0)), (false, false));
        assert_eq!(key.update(true, ms(20)), (false, false));
        assert_eq!(key.update(false, ms(66)), (true, false));
        assert_eq!(key.update(false, ms(130)), (true, false));
        assert_eq!(key.update(false, ms(166)), (false, false));
    }

    #[test]
    fn a_slow_frame_across_the_hold_threshold_still_shows_back() {
        let mut key = SingleMenu::default();
        let ms = Duration::from_millis;
        assert_eq!(key.update(true, ms(0)), (false, false));
        assert_eq!(key.update(true, ms(490)), (false, false));
        assert_eq!(key.update(false, ms(505)), (false, true));
        assert_eq!(key.update(false, ms(600)), (false, false));
    }

    #[test]
    fn holding_menu_reports_back_until_release_without_tapping_start() {
        let mut key = SingleMenu::default();
        let ms = Duration::from_millis;
        assert_eq!(key.update(true, ms(10)), (false, false));
        assert_eq!(key.update(true, ms(509)), (false, false));
        assert_eq!(key.update(true, ms(510)), (false, true));
        assert_eq!(key.update(true, ms(2100)), (false, true));
        assert_eq!(key.update(false, ms(2200)), (false, false));
        assert_eq!(key.update(false, ms(2240)), (false, false));
    }
}
