//! Local HUD examples. The playhead belongs to the desk, never a saved
//! widget or the game's clock. All three pictures sample the same instant.
use crate::App;
use crate::ui::kit::{
    bar,
    button::Button,
    timeline::scrub::{Scrub, scrub_bar},
    tips::Bound,
    words,
};
use dear_imgui_rs::Ui;
use hud_edit::HudState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clip {
    Hit,
    Recharge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Playback {
    clip: Option<Clip>,
    pub(crate) at: f32,
    pub(crate) playing: bool,
}

impl Playback {
    pub(crate) fn name(self) -> Option<&'static str> {
        self.clip.map(|c| match c {
            Clip::Hit => "hit",
            Clip::Recharge => "recharge",
        })
    }

    pub(crate) fn duration(self) -> f32 {
        match self.clip {
            Some(Clip::Hit) => 2.0,
            Some(Clip::Recharge) => 1.6,
            None => 0.0,
        }
    }

    /// Validate the complete request before replacing the current playhead.
    pub(crate) fn request(
        mut self,
        action: Option<&str>,
        at: Option<f32>,
    ) -> Result<Self, &'static str> {
        match action {
            Some(name @ ("hit" | "recharge")) => {
                self.clip = Some(if name == "hit" {
                    Clip::Hit
                } else {
                    Clip::Recharge
                });
                self.at = 0.0;
                self.playing = true;
            }
            Some("stop") if at.is_none() => return Ok(Self::default()),
            Some("stop") => return Err("Stop takes no time"),
            Some("pause" | "resume") if self.clip.is_none() => {
                return Err("Play Hit or Recharge first");
            }
            Some("pause") => self.playing = false,
            Some("resume") if at.is_none() => {
                if self.at >= self.duration() {
                    self.at = 0.0;
                }
                self.playing = true;
            }
            Some("resume") => return Err("Seek to a time before resuming"),
            None => (),
            _ => return Err("Choose hit, recharge, pause, resume or stop"),
        }
        if let Some(t) = at {
            if self.clip.is_none() {
                return Err("Play Hit or Recharge first");
            }
            if !(0.0..=self.duration()).contains(&t) {
                return Err("Choose a time within the clip in seconds");
            }
            self.at = t;
            self.playing = false;
        }
        Ok(self)
    }

    pub(super) fn advance(&mut self, seconds: f32) {
        if self.playing {
            let end = self.duration();
            self.at = (self.at + seconds.max(0.0)).min(end);
            self.playing = self.at < end;
        }
    }

    fn sample(self, base: &HudState) -> HudState {
        let mut frame = base.clone();
        let Some(clip) = self.clip else { return frame };
        // Input 2 drives the low-shield pulse. Temporarily release any
        // hand-set overrides for the inputs this particular clip drives.
        frame.inputs.insert(2, self.at);
        frame.inputs.remove(&0x16);
        frame.inputs.remove(&16);
        let ramp = |start: f32, end: f32| ((self.at - start) / (end - start)).clamp(0.0, 1.0);
        match clip {
            Clip::Hit => {
                // The two hits in the Menus damage example. The second breaks
                // the shield before the body takes the rest of the blow.
                frame.shield = 1.0 - 0.6 * ramp(0.2, 0.25) - 0.4 * ramp(1.0, 1.05);
                frame.shield = frame.shield.max(0.0);
                frame.inputs.remove(&17);
                frame.body = 1.0 - 0.4 * ramp(1.05, 1.1);
            }
            Clip::Recharge => frame.shield = ramp(0.3, 1.6),
        }
        frame
    }

    pub(super) fn controls(&mut self, ui: &Ui) {
        const KEY: Bound = Bound::Focused("Return");
        let mut action = None;
        bar::action_group(ui, |row| {
            if row.show(
                Button::new(
                    "hud-hit",
                    "Hit",
                    "See two hits break the shield and reduce health",
                )
                .key(KEY),
            ) {
                action = Some("hit");
            }
            if row.show(
                Button::new("hud-recharge", "Recharge", "Watch an empty shield fill").key(KEY),
            ) {
                action = Some("recharge");
            }
            if self.clip.is_some() {
                let (name, label, help) = if self.playing {
                    ("pause", "Pause", "Hold this instant")
                } else if self.at >= self.duration() {
                    ("resume", "Replay", "Play this example again")
                } else {
                    ("resume", "Resume", "Continue from this instant")
                };
                if row.show(Button::new("hud-toggle", label, help).key(KEY)) {
                    action = Some(name);
                }
                if row.show(Button::new("hud-stop", "Stop", "Return to the state you set").key(KEY))
                {
                    action = Some("stop");
                }
            }
        });
        if let Ok(next) = self.request(action, None) {
            *self = next;
        }
        let Some(clip) = self.clip else { return };
        let (title, marks): (&str, &[f32]) = match clip {
            Clip::Hit => ("Hit", &[0.2, 1.0]),
            Clip::Recharge => ("Recharge", &[0.3]),
        };
        let duration = self.duration();
        words::note(
            ui,
            &format!("{title}   {:.2} / {duration:.2} s", self.at),
            None,
        );
        let scrub = Scrub {
            length: duration,
            position: self.at,
            marks,
            ticks: Some(0.05),
            ..Default::default()
        };
        if let Some(t) = scrub_bar(ui, "hud-at", scrub, ui.content_region_avail()[0])
            && let Ok(next) = self.request(None, Some(t))
        {
            *self = next;
        }
    }
}

pub(crate) fn state(app: &App) -> HudState {
    let desk = &app.sandbox_design;
    if desk.follow_player && let Some(vitals) = app.hud_vitals() {
        let mut state = app.hud.state.clone();
        set_player_vitals(&mut state, vitals);
        return desk.playback.sample(&state);
    }
    desk.playback.sample(&app.hud.state)
}

pub(super) fn set_player_vitals(state: &mut HudState, [shield, body]: [f32; 2]) {
    state.shield = shield.clamp(0.0, 1.0);
    state.body = body.clamp(0.0, 1.0);
    state.inputs.remove(&16);
    state.inputs.remove(&17);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressing_hit_pause_and_recharge_updates_the_picture_and_controls() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([600.0, 340.0], 1.0).unwrap();
        let mut play = Playback::default();
        let draw = |h: &mut Headless, play: &mut Playback| {
            h.draw(|ui| {
                ui.window("HUD State")
                    .position([10.0, 10.0], Condition::Always)
                    .size([540.0, 260.0], Condition::Always)
                    .build(|| play.controls(ui));
            })
            .unwrap();
        };
        let press = |h: &mut Headless, play: &mut Playback, id: &str| {
            let ([x0, y0, x1, y1], _) = h.scene.find(id).unwrap();
            for down in [false, true, false] {
                h.mouse([(x0 + x1) / 2.0, (y0 + y1) / 2.0], down);
                draw(h, play);
            }
            draw(h, play);
        };
        draw(&mut h, &mut play);
        press(&mut h, &mut play, "Hit###hud-hit");
        play.advance(0.9);
        press(&mut h, &mut play, "Pause###hud-toggle");
        assert!(!play.playing);
        assert!(h.scene.find("Resume###hud-toggle").is_ok());
        assert!((play.sample(&HudState::default()).shield - 0.4).abs() < 0.001);
        press(&mut h, &mut play, "Recharge###hud-recharge");
        assert_eq!(play.sample(&HudState::default()).shield, 0.0);
        assert!(h.scene.find("Pause###hud-toggle").is_ok());
        press(&mut h, &mut play, "Stop###hud-stop");
        assert_eq!(play, Playback::default());
        assert!(h.scene.find("###hud-at").is_err());
    }

    #[test]
    fn hit_holds_the_last_frame_until_stop_and_preserves_every_override() {
        let mut base = HudState::playing();
        base.set_extra_shield(0.5);
        for id in [2, 16, 17, 0x16, 0x31] {
            base.inputs.insert(id, 0.8);
        }
        let mut play = Playback::default().request(Some("hit"), None).unwrap();
        play.advance(0.5);
        let first = play.sample(&base);
        assert!((first.input(16).0 - 0.4).abs() < 0.001);
        assert_eq!(first.input(17).0, 1.0);
        assert_eq!(first.input(0x31).0, 0.8);
        play.advance(3.0);
        let last = play.sample(&base);
        assert_eq!(last.shield, 0.0);
        assert_eq!(last.input(0x16).0, 2.0);
        assert!((last.body - 0.6).abs() < 0.001);
        assert!(!play.playing);
        assert_eq!(play.request(Some("resume"), None).unwrap().at, 0.0);
        assert_eq!(
            play.request(Some("stop"), None).unwrap().sample(&base),
            base
        );
    }

    #[test]
    fn a_scrubbed_recharge_stays_put_until_resumed_and_leaves_health_alone() {
        let mut base = HudState::default();
        base.body = 0.25;
        let mut play = Playback::default()
            .request(Some("recharge"), Some(0.95))
            .unwrap();
        play.advance(0.5);
        assert!((play.sample(&base).shield - 0.5).abs() < 0.001);
        assert_eq!(play.sample(&base).body, 0.25);
        play = play.request(Some("resume"), None).unwrap();
        play.advance(1.0);
        assert_eq!(play.sample(&base).shield, 1.0);
        assert!(!play.playing);
        for at in [-0.1, 1.61, f32::NAN] {
            assert!(play.request(None, Some(at)).is_err());
        }
    }
}
