//! The scrub bar and the transport (docs/apps/studio/design-standards.md,
//! "Scrub bar"): a well 28 pt tall holding what is scrubbed through (a
//! sound's waveform, or an animation's frame ticks), a range of it in the
//! selection's hover fill, marks as 1 pt accent lines and the playhead a
//! 1 pt line with a 9 pt grab. The transport puts Play, the loop switch,
//! the time or frame readout and the speed before it, on one line.
//!
//! ```text
//! [▶] (Loop) 0:01.2 / 0:03.4 [1x▾] ┌▁▂▅▇▅▂▁│▁▃▆▇▆▃▁▁▂▅▇▅▂▁──┐
//!                                   └──────●──────────────────┘ ← playhead
//! ```

use dear_imgui_rs::{Key, Ui};

use crate::ui::kit::audit::{Kind, record};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::touch::touch;
use crate::theme::{self, icon};

/// The well's height.
pub const SCRUB_H: f32 = 28.0;
/// The playhead's grab.
const GRAB: f32 = 9.0;
/// The well's inset either side, so the grab stays inside it.
const INSET: f32 = 5.0;

/// What a scrub bar shows: `position` in `0..=length`, an optional
/// `range` lit, `marks` drawn as lines, and inside the well a `wave`
/// (peaks 0 to 1, spread along it) or, with `ticks`, a tick each so many
/// units.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scrub<'a> {
    pub length: f32,
    pub position: f32,
    pub range: Option<(f32, f32)>,
    pub marks: &'a [f32],
    pub wave: Option<&'a [f32]>,
    pub ticks: Option<f32>,
}

/// The scrub bar `width` wide at the cursor; the position dragged or
/// clicked to.
pub fn scrub_bar(ui: &Ui, id: &str, s: Scrub<'_>, width: f32) -> Option<f32> {
    let w = width.max(40.0);
    let label = format!("###{id}");
    let tip = Tip::new("Playhead", "Click or drag to move through playback. Left and Right step the position");
    let hit = touch(ui, &label, [w, SCRUB_H], &tip);
    let (hovered, held) = (hit.hovered, hit.held);
    record(Kind::Tool, &label);
    let [x0, y0] = ui.item_rect_min();
    let (x, tw) = (x0 + INSET, (w - 2.0 * INSET).max(1.0));
    let at = |v: f32| x + tw * if s.length > 0.0 { (v / s.length).clamp(0.0, 1.0) } else { 0.0 };
    let p = theme::paint();
    let r = theme::CONTROL_R;
    p.add_rect([x0, y0], [x0 + w, y0 + SCRUB_H], crate::theme::ink(theme::WELL)).filled(true).rounding(r).build();
    if let Some((a, b)) = s.range {
        p.add_rect([at(a), y0 + 1.0], [at(b), y0 + SCRUB_H - 1.0], theme::ink(if theme::is_light() { theme::FILTER_MARK } else { theme::SELECT_HOVER })).filled(true).build();
    }
    let mid = y0 + SCRUB_H * 0.5;
    if let Some(wave) = s.wave.filter(|w| !w.is_empty()) {
        let bars = (tw / 3.0).floor().max(1.0) as usize;
        for i in 0..bars {
            let k = (i * wave.len() / bars).min(wave.len() - 1);
            let peak = wave[k].clamp(0.0, 1.0) * (SCRUB_H * 0.5 - 4.0);
            let bx = x + i as f32 * 3.0 + 1.0;
            let played = bx <= at(s.position);
            let ink = if played { theme::DIM } else { theme::FAINT };
            p.add_line([bx, mid - peak.max(0.5)], [bx, mid + peak.max(0.5)], theme::ink(ink)).build();
        }
    } else if let Some(step) = s.ticks.filter(|t| *t > 0.0 && s.length > 0.0) {
        // A tick each `step`, fewer when they would crowd under 4 pt.
        let mut step = step;
        while tw * step / s.length < 4.0 {
            step *= 5.0;
        }
        let mut v = 0.0;
        let mut n = 0;
        while v <= s.length + 1e-3 {
            let tall = n % 5 == 0;
            let tx = at(v).round() + 0.5;
            let top = if tall { y0 + 6.0 } else { y0 + 10.0 };
            p.add_line([tx, top], [tx, y0 + SCRUB_H - 6.0], theme::ink(if tall { theme::TEXT } else { theme::DIM })).build();
            v += step;
            n += 1;
        }
    }
    for &m in s.marks {
        let mx = at(m).round() + 0.5;
        p.add_line([mx, y0 + 2.0], [mx, y0 + SCRUB_H - 2.0], crate::theme::ink(theme::ACCENT)).build();
    }
    let border = if hovered || held { theme::LINE_HOVER } else { theme::CONTROL_BORDER };
    p.add_rect([x0 + 0.5, y0 + 0.5], [x0 + w - 0.5, y0 + SCRUB_H - 0.5], theme::ink(border)).rounding(r).build();
    let hx = at(s.position).round() + 0.5;
    p.add_line([hx, y0 + 2.0], [hx, y0 + SCRUB_H - 2.0], crate::theme::ink(theme::TEXT)).build();
    p.add_circle([hx, y0 + 2.0 + GRAB * 0.5], GRAB * 0.5, crate::theme::ink(theme::TEXT)).filled(true).build();
    hit.ring(ui, &p, false);
    if s.length <= 0.0 || crate::ui::kit::touch::disabled::off_now().is_some() {
        return None;
    }
    if held {
        let f = ((ui.io().mouse_pos()[0] - x) / tw).clamp(0.0, 1.0);
        return Some(f * s.length);
    }
    let step = i32::from(hit.key(ui, Key::RightArrow)) - i32::from(hit.key(ui, Key::LeftArrow));
    (step != 0).then(|| (s.position + step as f32 * s.ticks.unwrap_or(s.length / 100.0)).clamp(0.0, s.length))
}

/// A transport's controls before its scrub bar.
#[derive(Clone, Copy, Debug)]
pub struct Transport<'a> {
    pub playing: bool,
    pub looping: bool,
    /// The time or frame, `0:01.2 / 0:03.4`.
    pub readout: &'a str,
    pub speed: f32,
    /// The speeds offered; none, no speed menu.
    pub speeds: &'a [f32],
}

/// What a transport was asked to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransportHit {
    /// Play, or stop.
    Play,
    /// The loop switched.
    Loop,
    Speed(f32),
    /// The playhead dragged to.
    Scrub(f32),
}

/// Play, the loop switch, the readout and the speed, then the scrub bar
/// across the width left, on one line at the cursor.
pub fn transport(ui: &Ui, id: &str, t: Transport<'_>, scrub: Scrub<'_>) -> Option<TransportHit> {
    let mut hit = None;
    let top = ui.cursor_screen_pos()[1];
    let lift = ((SCRUB_H - crate::ui::kit::tokens::density::control_h()) * 0.5).round();
    ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], top + lift]);
    let (glyph, tip) = if t.playing { (icon::STOP, "Stop (Space)") } else { (icon::PLAY, "Play (Space)") };
    if crate::ui::kit::button::icon_button_sized(ui, glyph, &format!("{id}-play"), tip, t.playing, crate::ui::kit::tokens::density::control_h()) {
        hit = Some(TransportHit::Play);
    }
    ui.same_line();
    if crate::ui::kit::button::switch(ui, "Loop", &format!("{id}-loop"), t.looping) {
        hit = Some(TransportHit::Loop);
    }
    ui.same_line();
    crate::ui::kit::words::readout(ui, t.readout, Some(theme::TEXT));
    if !t.speeds.is_empty() {
        ui.same_line();
        if let Some(_list) = crate::ui::kit::menu::rich::menu(ui, &format!("{}x", t.speed), &format!("{id}-speed"), "Play speed") {
            for &s in t.speeds {
                if crate::ui::kit::row::option_row(ui, format!("{s}x"), s == t.speed) {
                    hit = Some(TransportHit::Speed(s));
                }
            }
        }
    }
    ui.same_line();
    ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], top]);
    if let Some(v) = scrub_bar(ui, &format!("{id}-scrub"), scrub, ui.content_region_avail()[0]) {
        hit = Some(TransportHit::Scrub(v));
    }
    hit
}
