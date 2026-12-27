//! A screen of ours opening or closing: which of the two, where on it, and
//! whether it goes by itself.

use dear_imgui_rs::Ui;

use crate::app::screen_kit::ui_kit::animation::{Phase, TICKS_PER_SECOND, Transition};

use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;

const SPEED_W: f32 = 58.0;
const SPEEDS: [(f32, &str); 4] = [(0.25, "0.25x"), (0.5, "0.5x"), (1.0, "1x"), (2.0, "2x")];
const WAYS: [(&str, &str); 2] = [("Opening", "How it comes in"), ("Closing", "How it goes away")];

/// Where it is. At rest it shows as it stands once it is open.
pub(super) struct Play {
    way: Transition,
    /// Where on it, in ticks.
    tick: f32,
    pub playing: bool,
    round: bool,
    /// Which of [`SPEEDS`].
    speed: usize,
    /// It shows a moment of it. Off, the screen is at rest.
    active: bool,
}

impl Default for Play {
    fn default() -> Self {
        Self { way: Transition::Open, tick: 0.0, playing: false, round: false, speed: 2, active: false }
    }
}

impl Play {
    /// The moment it shows.
    pub(super) fn phase(&self) -> Phase {
        if self.active { self.way.phase(self.tick as u32) } else { Phase::Rest }
    }

    /// Back to rest, as another screen is picked.
    pub(super) fn rest(&mut self) {
        (self.tick, self.playing, self.active) = (0.0, false, false);
    }

    fn end(&self) -> f32 {
        self.way.ticks() as f32
    }

    /// Goes on by `dt` seconds. Once it is over it is at rest, or starts
    /// again.
    pub(super) fn advance(&mut self, dt: f32) {
        if !self.playing {
            return;
        }
        self.tick += dt * TICKS_PER_SECOND as f32 * SPEEDS[self.speed].0;
        if self.tick <= self.end() {
            return;
        }
        if self.round {
            self.tick %= self.end().max(1.0);
        } else if self.way == Transition::Close {
            // What it ends on is the screen gone: that is held.
            (self.tick, self.playing) = (self.end(), false);
        } else {
            self.rest();
        }
    }

    fn toggle(&mut self) {
        if !self.playing && self.tick >= self.end() {
            self.tick = 0.0;
        }
        self.playing = !self.playing;
        self.active = true;
    }

    /// Its bar under the picture, and the moment under that.
    pub(super) fn draw(&mut self, ui: &Ui) {
        let room = ui.content_region_avail()[0];
        let right = size::TOOL + bar::NEXT + SPEED_W;
        bar::pane_tools(ui, room, right, |end| match end {
            bar::End::Left => {
                let (icon, name, does) =
                    if self.playing { (Icon::Pause, "Pause", "Holds it where it is") } else { (Icon::Play, "Play", "Shows it move as it does in the game") };
                if Tool::new("ui-play", icon, name, does).show(ui) {
                    self.toggle();
                }
                bar::gap(ui);
                let on = Transition::ALL.iter().position(|w| *w == self.way).unwrap_or(0);
                if let Some(n) = tabs::switch(ui, "ui-way", &WAYS, on) {
                    self.way = Transition::ALL[n];
                    self.tick = 0.0;
                    self.active = self.playing;
                }
            }
            bar::End::Right => {
                if Tool::new("ui-round", Icon::Loop, "Again and again", "Starts it over each time it ends").switch(self.round).show(ui) {
                    self.round = !self.round;
                }
                bar::next(ui);
                let tip = Tip::new("Speed", "How fast it goes by");
                if let Some(n) = Combo::new("ui-speed", tip, SPEEDS[self.speed].1, SPEED_W).bar().choose(ui, &SPEEDS.map(|(_, words)| words), self.speed) {
                    self.speed = n;
                }
            }
        });
        let tip = Tip::new("Moment", "Drag it to go through the movement by hand");
        let mut at = self.tick.floor();
        Property { id: "ui-moment", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            if Number::new("ui-moment", tip, w).step(1.0, 0).ends([0.0, self.end()]).unit("ticks").show(ui, &mut at) {
                (self.tick, self.playing, self.active) = (at.round(), false, true);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_ends_at_rest_or_starts_again() {
        let end = Transition::Open.ticks() as f32;
        let mut p = Play { round: true, ..Play::default() };
        assert_eq!(p.phase(), Phase::Rest, "nothing moves until it is played");
        p.toggle();
        p.speed = 3;
        p.advance(1.0);
        assert!(p.tick < end && p.playing, "round again to {}", p.tick);
        p.round = false;
        p.tick = end;
        p.advance(1.0);
        assert!(!p.playing);
        assert_eq!(p.phase(), Phase::Rest, "it stays open");
    }

    #[test]
    fn a_closed_screen_stays_away_until_it_is_played_again() {
        let mut p = Play { way: Transition::Close, ..Play::default() };
        p.toggle();
        p.advance(10.0);
        assert!(!p.playing);
        assert_eq!(p.phase(), Phase::Out(Transition::Close.ticks()));
        p.toggle();
        assert_eq!(p.phase(), Phase::Out(0));
        p.tick = 3.0;
        p.toggle();
        p.advance(1.0);
        assert_eq!(p.phase(), Phase::Out(3), "held");
    }
}
