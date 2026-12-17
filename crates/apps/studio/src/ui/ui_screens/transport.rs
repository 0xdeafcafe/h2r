//! The UI Screens tool's animation transport (docs/extensions/game/ui-builder.md
//! "Editing in the editor"): one of the kit's transitions
//! ([`Transition`]) played, paused, looped or scrubbed by tick, at 0.25 to
//! 2 times the builder's rate, with an optional onion skin of the
//! widgets two ticks either side.

use dear_imgui_rs::Ui;

use boot::ui_kit::animation::{Phase, TICKS_PER_SECOND, Transition};
use boot::ui_kit::view::View;

use crate::app::UiScreens;
use crate::theme::{self, ValueBar};
use crate::ui::controls;

/// Ticks either side the onion skin shows.
const ONION: u32 = 2;
/// Widths include the label to the left of the bar.
const SPEED_W: f32 = 130.0;
const GAP: f32 = 4.0;

fn scrub_width(room: f32, fixed: f32) -> f32 {
    // Leave room for pixel rounding between controls.
    (room - fixed - 2.0).floor().clamp(104.0, 184.0)
}

/// The transport's state.
pub struct Transport {
    pub transition: Transition,
    /// Where on its timeline, in ticks.
    pub tick: f32,
    pub playing: bool,
    pub looping: bool,
    /// 0.25 to 2.
    pub speed: f32,
    pub onion: bool,
    /// Showing the transition; off, the screen is at rest.
    pub active: bool,
}

impl Default for Transport {
    fn default() -> Self {
        Transport {
            transition: Transition::Open,
            tick: 0.0,
            playing: false,
            looping: true,
            speed: 1.0,
            onion: false,
            active: false,
        }
    }
}

impl Transport {
    /// The pose shown.
    pub fn phase(&self) -> Phase {
        if self.active {
            self.transition.phase(self.tick as u32)
        } else {
            Phase::Rest
        }
    }

    /// Moves the timeline on by `dt` seconds of play.
    pub fn advance(&mut self, dt: f32) {
        if !self.playing {
            return;
        }
        let end = self.transition.ticks() as f32;
        self.tick += dt * TICKS_PER_SECOND as f32 * self.speed.clamp(0.25, 2.0);
        if self.tick > end {
            if self.looping {
                self.tick %= end.max(1.0);
            } else {
                self.tick = end;
                self.playing = false;
            }
        }
    }

    /// The onion skin's poses: two ticks before and after.
    fn onion_phases(&self) -> [Phase; 2] {
        let t = self.tick as u32;
        [
            self.transition.phase(t.saturating_sub(ONION)),
            self.transition.phase(t + ONION),
        ]
    }
}

/// The transport owns one row. Reserve the wider play state and both
/// transition names before sizing the timeline. On a smaller pane the
/// last three controls move down together.
pub fn bar(ui: &Ui, s: &mut UiScreens, t: &mut Transport) {
    let name = |tr: Transition| match tr {
        Transition::Open => "Open",
        Transition::Close => "Close",
    };
    let play = if t.playing { "Pause##ui-play" } else { "Play##ui-play" };
    let end = t.transition.ticks() as f32;
    let time = format!("{:.2}s", Transition::seconds(t.tick as u32));
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([GAP, theme::space().item_spacing[1]]));
    let button = theme::ButtonKind::Secondary;
    let transition = theme::menu_button_width(ui, "Open", false).max(theme::menu_button_width(ui, "Close", false));
    let play_w = theme::action_width(ui, "Pause", button).max(theme::action_width(ui, "Play", button));
    let loop_w = theme::checkbox_width(ui, "Loop");
    let onion_w = theme::checkbox_width(ui, "Onion");
    let rest_w = theme::action_width(ui, "Rest", button);
    let tail = SPEED_W + onion_w + rest_w + 2.0 * GAP;
    let scrub = scrub_width(ui.content_region_avail()[0], transition + play_w + loop_w + tail + 4.0 * GAP);
    controls::action_group(ui, |row| {
        let picked = row.item(transition, |ui| {
            let _menu = controls::menu(ui, name(t.transition), "ui-transition", "Choose the transition to preview")?;
            let mut picked = None;
            for tr in Transition::ALL {
                if controls::option_row(ui, name(tr), t.transition == tr) {
                    picked = Some(tr);
                }
            }
            picked
        });
        if let Some(tr) = picked {
            t.transition = tr;
            t.tick = 0.0;
            t.active = true;
        }
        if row.item(play_w, |ui| button.draw_sized(ui, play, play_w)) {
            if !t.playing && t.tick >= end {
                t.tick = 0.0;
            }
            t.playing = !t.playing;
            t.active = true;
        }
        row.item(loop_w, |ui| theme::checkbox(ui, "Loop##ui-loop", &mut t.looping));
        let tick = ValueBar { label: "Tick", lo: 0.0, hi: end, decimals: 0, unit: "" };
        if row.labelled_bar("ui-scrub", &mut t.tick, scrub, tick, Some(&time)) {
            t.playing = false;
            t.active = true;
        }
        let speed = ValueBar { label: "Speed", lo: 0.25, hi: 2.0, decimals: 2, unit: "\u{d7}" };
        row.item(tail, |ui| controls::action_group(ui, |row| {
            row.labelled_bar("ui-speed", &mut t.speed, SPEED_W, speed, None);
            row.item(onion_w, |ui| {
                let _off = theme::off_if(ui, !t.active, "Play or scrub a transition to show its other poses");
                theme::checkbox(ui, "Onion##ui-onion", &mut t.onion)
            });
            if row.button("Rest##ui-rest", button) {
                t.playing = false;
                t.active = false;
                t.tick = 0.0;
            }
        }));
    });
    t.advance(ui.io().delta_time());
    s.set_animation(t.phase());
}

/// The onion skin's outlines over the picture (`at` maps UI pixels to
/// points): the widgets two ticks before and after the pose shown.
pub fn onion(ui: &Ui, s: &mut UiScreens, t: &Transport, at: &dyn Fn([f32; 2]) -> [f32; 2]) {
    if !(t.onion && t.active) {
        return;
    }
    let poses: Vec<View> = s.poses(&t.onion_phases());
    let dl = ui.get_window_draw_list();
    for (pose, colour) in poses.iter().zip([theme::OTHER_HUD, theme::SAFE_FRAME]) {
        for w in pose.widgets.iter().filter(|w| w.alpha != 0) {
            let [x, y, wd, h] = w.pixels().map(|v| v as f32);
            let mut c = colour;
            c[3] = 0.25 + 0.5 * f32::from(w.alpha) / 255.0;
            dl.add_rect(at([x, y]), at([x + wd, y + h]), c)
                .thickness(1.0)
                .build();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timeline_yields_room_to_the_playback_controls() {
        for room in [528.0, 574.0] {
            let fixed = 418.0;
            let scrub = scrub_width(room, fixed);
            assert!(scrub >= 104.0 && fixed + scrub <= room);
        }
        assert_eq!(scrub_width(360.0, 418.0), 104.0);
        assert_eq!(scrub_width(800.0, 418.0), 184.0);
    }

    #[test]
    fn play_loops_or_stops_at_the_end() {
        let mut t = Transport {
            playing: true,
            active: true,
            ..Default::default()
        };
        let end = Transition::Open.ticks() as f32;
        // Half a second at 30 ticks a second, double speed: past the end.
        t.speed = 2.0;
        t.advance(0.5);
        assert!(t.tick < end && t.playing, "looped to {}", t.tick);
        t.looping = false;
        t.tick = end - 1.0;
        t.advance(1.0);
        assert_eq!(t.tick, end);
        assert!(!t.playing);
        assert_eq!(t.phase(), Phase::In(Transition::Open.ticks()));
        t.active = false;
        assert_eq!(t.phase(), Phase::Rest);
        // Paused, nothing moves.
        t.tick = 3.0;
        t.advance(1.0);
        assert_eq!(t.tick, 3.0);
        t.active = true;
        assert_eq!(t.onion_phases(), [Phase::In(1), Phase::In(5)]);
    }
}
