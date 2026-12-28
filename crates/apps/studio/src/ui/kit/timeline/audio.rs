//! Volume, side, mute, solo and display in a sound lane's name rail.

use dear_imgui_rs::Ui;

use super::super::button::{Button, Tone};
use super::super::field::Slider;
use super::super::layout::{Area, Dock, Len, Pad, Stick};
use super::super::tips::Tip;
use super::super::tokens::space;
use super::super::tabs;

pub(crate) const RAIL: f32 = 208.0;
pub(crate) const DETAIL: f32 = 176.0;
pub(crate) const COMPACT: f32 = 52.0;
pub(super) const SWITCHES: f32 = 56.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Display {
    #[default]
    Wave,
    Both,
    Pitches,
}

impl Display {
    pub(crate) fn pitches(self) -> bool {
        self != Self::Wave
    }

    pub(crate) fn wave(self) -> bool {
        self != Self::Pitches
    }

    pub(crate) fn wave_height(self, track_height: f32) -> f32 {
        if self == Self::Both { track_height * 0.5 } else { track_height }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Controls {
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub display: Display,
    pub detail: bool,
    pub pencil: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Hit {
    Mute(bool),
    Solo(bool),
    Volume(f32),
    Pan(f32),
    Display(Display),
}

impl Controls {
    /// Draw on a name rail that already has the track name at the top left.
    pub(crate) fn show(self, ui: &Ui, id: &str, room: Area) -> Option<Hit> {
        let mut hit = None;
        let area = room.pad(Pad::sides(space::EDGE, 3.0));
        let mut dock = Dock::new(ui, area);
        dock.top(22.0, |row| {
            let parts = row.columns(&[Len::REST, Len::Is(20.0), Len::Is(20.0)], space::FIELD);
            for (n, field, name, does, value) in [
                (1, "mute", "M", "Mute this track", self.mute),
                (2, "solo", "S", "Play this track alone", self.solo),
            ] {
                let key = format!("{id}-{field}");
                if parts[n].draw(ui, |area| Button::new(&key, name, does)
                    .tone(if value { Tone::Primary } else { Tone::Plain }).width(area.width()).show(ui)).unwrap_or_default()
                {
                    hit = Some(if n == 1 { Hit::Mute(!value) } else { Hit::Solo(!value) });
                }
            }
        });
        for (field, name, does, ends, unit, value) in [
            ("volume", "Volume", "Set this track's loudness", [-60.0, 24.0], " dB", self.gain_db),
            ("pan", "Left and right", "Set how far left or right this track plays", [-1.0, 1.0], "", self.pan),
        ].into_iter().take(if self.detail && room.height() >= 72.0 { 2 } else { 1 }) {
            dock.top(22.0, |row| {
                let key = format!("{id}-{field}");
                let mut to = value;
                let slider = Slider { id: &key, tip: Tip::new(name, does), width: row.width(), ends, decimals: 1, unit, usual: 0.0, off: None };
                if slider.show(ui, &mut to) {
                    hit = Some(if field == "volume" { Hit::Volume(to) } else { Hit::Pan(to) });
                }
            });
        }
        let show = self.detail && room.width() > 152.0 && room.height() >= 103.0;
        if show {
            dock.bottom(25.0, |row| {
                let name = format!("{id}-view");
                let choices = [
                    ("Wave", "Show the waveform"),
                    ("Both", "Show the waveform and spectrogram together"),
                    ("Pitches", "Show the spectrogram"),
                ];
                let labels = choices.map(|(label, _)| label);
                let tips = choices.map(|(_, tip)| tip);
                let wide = tabs::switch_width(ui, &choices);
                let _ = row.stick(Stick::Right, [wide, 22.0]).draw(ui, |_| {
                    let why = self.pencil.then_some("Switch off the pencil to look at pitches");
                    if let Some(n) = tabs::segmented_all(ui, &labels, &tips, &[None, why, why], &name, self.display as usize) {
                        hit = Some(Hit::Display([Display::Wave, Display::Both, Display::Pitches][n]));
                    }
                });
            });
        }
        hit
    }
}
