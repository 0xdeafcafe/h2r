//! A sound before and after: two waves on one scale, one under the other,
//! each with its own Play. A press on a wave plays from there.

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, mid, text, touch};

/// The room of a wave's name and its Play.
const NAMES: f32 = 104.0;
const RULER: f32 = 20.0;
/// The tallest a wave is, and between two of its bars.
const TALLEST: f32 = 190.0;
const EVERY: f32 = 3.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Lane<'a> {
    pub name: &'a str,
    /// The least and the most of each slice, -1 to 1. None where there is
    /// no sound.
    pub peaks: &'a [[f32; 2]],
    pub seconds: f32,
    /// What its room says where there is none.
    pub missing: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WaveHit {
    /// Play this one, from so far along it (0 to 1).
    Play(usize, f32),
    Stop,
}

/// Draw them over `room`. `playing` is the one that sounds, and how far it
/// is.
pub(crate) fn waves(ui: &Ui, id: &str, lanes: &[Lane<'_>; 2], playing: Option<(usize, f32)>, room: [f32; 2]) -> Option<WaveHit> {
    let [x, y] = ui.cursor_screen_pos();
    let tall = ((room[1] - RULER - space::EDGE) * 0.5).clamp(40.0, TALLEST).floor();
    let top = y + ((room[1] - 2.0 * tall - space::EDGE - RULER) * 0.5).max(0.0).floor();
    let longest = lanes.iter().map(|l| l.seconds).fold(0.0, f32::max).max(0.01);
    let wide = (room[0] - NAMES).max(1.0);
    let dl = theme::paint();
    let mut hit = None;
    for (n, lane) in lanes.iter().enumerate() {
        let at = top + n as f32 * (tall + space::EDGE);
        let middle = mid(at, tall, 2.0 * size::ROW + size::TOOL);
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            text(ui, &dl, x, middle, size::ROW, NAMES - space::WORD, t::TEXT, lane.name);
        }
        let sounds = !lane.peaks.is_empty();
        let long = if sounds { format!("{:.2} s", lane.seconds) } else { String::new() };
        text(ui, &dl, x, middle + size::ROW - 3.0, size::ROW, NAMES - space::WORD, t::DIM, &long);
        let from = x + NAMES;
        fill(&dl, [from, at], [from + wide, at + tall], t::WELL);
        if !sounds {
            let w = ui.calc_text_size(lane.missing)[0];
            text(ui, &dl, (from + (wide - w) * 0.5).round(), at, tall, w + 1.0, t::DIM, lane.missing);
            continue;
        }
        let now = playing.filter(|(on, _)| *on == n).map(|(_, along)| along);
        ui.set_cursor_screen_pos([x, middle + 2.0 * size::ROW - 3.0]);
        let play = format!("{id}-play-{n}");
        let tool = match now {
            Some(_) => Tool::new(&play, Icon::Stop, "Stop", "Stops the sound"),
            None => Tool::new(&play, Icon::Play, "Play", "Plays this one"),
        };
        if tool.show(ui) {
            hit = Some(if now.is_some() { WaveHit::Stop } else { WaveHit::Play(n, 0.0) });
        }
        let long = wide * lane.seconds / longest;
        ui.set_cursor_screen_pos([from, at]);
        let tip = Tip::new(lane.name, "A press plays it from there").key(Bound::Focused("Return"));
        let on = touch(ui, &format!("##{id}-wave-{n}"), [long.max(1.0), tall], &tip);
        let ink = if n == 0 { t::LABEL } else { t::LINK };
        wave(on.min, [long, tall], lane.peaks, now, ink);
        let along = (ui.io().mouse_pos()[0] - from) / long.max(1.0);
        if on.hovered {
            let px = ui.io().mouse_pos()[0].round();
            fill(&dl, [px, at], [px + 1.0, at + tall], t::MARK_PART);
        }
        if let Some(now) = now {
            let px = (from + long * now).round();
            fill(&dl, [px - 1.0, at], [px + 1.0, at + tall], t::GOLD);
            crate::perf::keep_drawing("sound");
        }
        if on.clicked {
            hit = Some(WaveHit::Play(n, if on.hovered && !on.focused { along.clamp(0.0, 1.0) } else { 0.0 }));
        }
        on.ring(ui, &dl, false);
    }
    ruler(ui, [x + NAMES, top + 2.0 * tall + space::EDGE], wide, longest);
    end_at(ui, [x, y + room[1]]);
    hit
}

/// The bars of a wave. What was played is bright.
fn wave(at: [f32; 2], [w, h]: [f32; 2], peaks: &[[f32; 2]], now: Option<f32>, ink: [f32; 4]) {
    let dl = theme::paint();
    let middle = at[1] + h * 0.5;
    let half = h * 0.5 - 4.0;
    let count = (w / EVERY) as usize;
    for n in 0..count {
        let along = |n: usize| n * peaks.len() / count.max(1);
        let slice = &peaks[along(n)..along(n + 1).max(along(n) + 1).min(peaks.len())];
        let (lo, hi) = slice.iter().fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[0]), hi.max(p[1])));
        let x = at[0] + n as f32 * EVERY;
        let dim = now.is_some_and(|now| n as f32 / count as f32 > now);
        let ink = theme::faded(ink, if dim { 0.45 } else { 1.0 });
        fill(&dl, [x, middle - hi.min(1.0) * half - 0.5], [x + EVERY - 1.0, middle - lo.max(-1.0) * half + 0.5], ink);
    }
}

/// The seconds under both.
fn ruler(ui: &Ui, [x, y]: [f32; 2], wide: f32, seconds: f32) {
    let dl = theme::paint();
    let _small = crate::ui::kit::words::push_caption(ui);
    let step = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0].into_iter().find(|s| wide * s / seconds >= 56.0).unwrap_or(120.0);
    for n in 0..=(seconds / step + 0.001) as usize {
        let at = n as f32 * step;
        let px = (x + wide * at / seconds).round();
        fill(&dl, [px, y + 2.0], [px + 1.0, y + 6.0], t::BUTTON_LINE);
        let words = format!("{at:.2}");
        let words = format!("{} s", words.trim_end_matches('0').trim_end_matches('.'));
        let w = ui.calc_text_size(&words)[0];
        if px + w + space::ICON <= x + wide {
            text(ui, &dl, px + space::ICON, y + 2.0, RULER - 2.0, w + 1.0, t::DIM, &words);
        }
    }
}

/// Two versions on the same time and amplitude axes. The divider cuts
/// through the waveform and the spectrum together.
pub(crate) struct SoundWipe<'a> {
    pub peaks: [&'a [[f32; 2]]; 2],
    pub spectra: [Option<crate::ui::kit::card::Shown>; 2],
    /// The playing position on the common time axis.
    pub head: Option<f32>,
}

impl SoundWipe<'_> {
    pub(crate) fn show(&self, ui: &Ui, id: &str, room: [f32; 2], divide: &mut f32) {
        use super::super::{card, layout::Area, marks::Over, split, tokens::ink};

        const WAVE_HEIGHT: f32 = 64.0;
        let [wide, high] = room;
        if wide < 1.0 || high < 1.0 {
            return;
        }
        let [x, y] = ui.cursor_screen_pos();
        let bottom = y + high;
        let across = x + wide;
        let cut = x + wide * *divide;
        let wave_height = WAVE_HEIGHT.min(high);
        let dl = theme::paint();
        let area = Area::here(ui, room);
        area.paint(t::WELL);
        for (n, [from, to]) in [[x, cut], [cut, across]].into_iter().enumerate() {
            if to <= from {
                continue;
            }
            let _clip = dl.clip([from, y], [to, bottom]);
            let peaks = self.peaks[n];
            if !peaks.is_empty() {
                wave([x, y], [wide, wave_height], peaks, None, if n == 0 { t::LABEL } else { ink::SOUND });
            }
            if let Some(texture) = self.spectra[n] {
                card::cover(ui, texture, [x, y + wave_height], [across, bottom], [0.5; 2]);
            } else if high - wave_height >= size::ROW {
                text(ui, &dl, from + space::EDGE, y + wave_height, size::ROW, (to - from - space::EDGE).max(0.0),
                    t::DIM, "Reading the spectrum");
            }
        }
        let overlays = Over::new([x, y], room);
        overlays.chip(ui, [x + space::EDGE, y + space::ICON], "Before", t::TEXT);
        overlays.chip(ui, [across - space::EDGE - ui.calc_text_size("After")[0] - 12.0, y + space::ICON], "After", t::TEXT);
        if let Some(head) = self.head.filter(|head| head.is_finite() && (0.0..=1.0).contains(head)) {
            let at = (x + wide * head).floor();
            fill(&dl, [at, y], [at + 1.0, bottom], t::GOLD);
        }
        split::split(ui, id, &Tip::new("Before and after", "Drag the white line across. Left and Right move it a little")
            .key(Bound::Focused("Left, Right")), [x, y], room, divide);
        end_at(ui, [x, bottom]);
    }
}
