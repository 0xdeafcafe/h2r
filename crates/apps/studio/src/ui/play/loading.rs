//! The World's loading card: one card over the empty pane from the click
//! that opens a level to the game's first frame of it
//! (docs/apps/studio/loading.md, "The World while a level loads").
//!
//! It shows only what is measured: the scenario read's stage of its
//! stages (`App::loading`), the game's own load fraction
//! (`agent_proto::LoadState`), and a sweep where nothing reports a share.

use dear_imgui_rs::Ui;

use crate::theme;

/// The three legs of an open, in the order the card's steps name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leg {
    /// Studio reads the scenario on its worker.
    Scenario,
    /// The level's game starts, connects and loads the map.
    Game,
    /// The game is in the level; the World waits for its first frame.
    Frame,
}

impl Leg {
    const ALL: [Leg; 3] = [Leg::Scenario, Leg::Game, Leg::Frame];

    fn label(self) -> &'static str {
        match self {
            Leg::Scenario => "Scenario",
            Leg::Game => "Game",
            Leg::Frame => "First frame",
        }
    }
}

/// What one frame of the card shows.
pub(crate) struct Card<'a> {
    /// The level, as the document tab names it.
    pub level: &'a str,
    pub leg: Leg,
    /// The step under way, in words ("Reading the structure").
    pub step: String,
    /// The share done, only when something measures it.
    pub fraction: Option<f32>,
    /// Stage marks on the bar: the read's stage count.
    pub ticks: usize,
    /// Seconds since the leg began, when known.
    pub elapsed: Option<f32>,
    /// Draw **Cancel** (the scenario read can stop).
    pub cancel: bool,
}

const CARD_W: f32 = 420.0;
const PAD: f32 = 22.0;
const TRACK_H: f32 = 3.0;
const BRACKET: f32 = 10.0;

/// The card centred in `[x, y, w, h]`. Whether **Cancel** was pressed.
pub(crate) fn draw(ui: &Ui, [x, y, w, h]: [f32; 4], card: &Card<'_>) -> bool {
    let width = (w - 32.0).min(CARD_W);
    let line = ui.text_line_height();
    let hero_h = theme::HERO_SIZE + 4.0;
    let button_h = if card.cancel { theme::control_h() + 14.0 } else { 0.0 };
    // caption, hero, steps, track, status, button
    let height = PAD * 2.0 + line + 6.0 + hero_h + 18.0 + line + 18.0 + TRACK_H + 12.0 + line + button_h;
    let labels = Leg::ALL.iter().map(|leg| ui.calc_text_size(leg.label())[0]).sum::<f32>();
    // Three dots with label insets, plus two short connectors.
    if width - PAD * 2.0 < labels + 3.0 * 14.0 + 2.0 * 28.0 || height + 16.0 > h {
        return small(ui, [x, y, w, h], card);
    }
    let left = (x + (w - width) * 0.5).round();
    let top = (y + (h - height) * 0.45).round();
    let (right, bottom) = (left + width, top + height);
    // The draw list is let go before the button, which draws through its own.
    let cy = {
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect([x, y], [x + w, y + h], true);

        // The pane behind dims a touch, so the card reads as the one thing on it.
        list.add_rect([x, y], [x + w, y + h], theme::black(0.18)).filled(true).build();
        list.add_rect([left, top], [right, bottom], theme::PICTURE_CARD).filled(true).rounding(6.0).build();
        list.add_rect([left, top], [right, bottom], theme::white(0.06)).rounding(6.0).build();
        // Corner marks frame where the picture will be.
        let bracket = theme::faded(theme::ACCENT, 0.45);
        for (cx, cy, dx, dy) in [(left, top, 1.0, 1.0), (right, top, -1.0, 1.0), (left, bottom, 1.0, -1.0), (right, bottom, -1.0, -1.0)] {
            let (ix, iy) = (cx + dx * 5.0, cy + dy * 5.0);
            list.add_line([ix, iy], [ix + dx * BRACKET, iy], bracket).thickness(1.0).build();
            list.add_line([ix, iy], [ix, iy + dy * BRACKET], bracket).thickness(1.0).build();
        }

        let inner = width - 2.0 * PAD;
        let text_at = |s: &str, at: [f32; 2], colour: [f32; 4]| {
            list.add_text(at, colour, s);
            crate::ui::controls::record_overlay(s, at, ui.calc_text_size(s));
        };
        let mut cy = top + PAD;
        let caption = match card.leg {
            Leg::Scenario => "OPENING LEVEL",
            Leg::Game | Leg::Frame => "STARTING LIVE VIEW",
        };
        {
            let _f = ui.push_font_with_size(None, theme::CAPTION_SIZE);
            text_at(caption, [left + PAD, cy], theme::DIM);
        }
        cy += line + 6.0;
        {
            let _f = ui.push_font_with_size(None, theme::HERO_SIZE);
            let name = theme::fit(ui, card.level, inner);
            text_at(&name, [left + PAD, cy], theme::TEXT);
        }
        cy += hero_h + 18.0;
        steps(ui, &list, [left + PAD, cy, inner], card.leg);
        cy += line + 18.0;
        track(ui, &list, [left + PAD, cy, inner], card);
        cy += TRACK_H + 12.0;
        let elapsed = card.elapsed.map(|s| format!("{s:.1} s")).unwrap_or_default();
        let elapsed_w = ui.calc_text_size(&elapsed)[0];
        let step = theme::fit(ui, &card.step, (inner - elapsed_w - 12.0).max(1.0));
        text_at(&step, [left + PAD, cy], theme::DIM);
        if !elapsed.is_empty() {
            text_at(&elapsed, [right - PAD - elapsed_w, cy], theme::faded(theme::DIM, 0.7));
        }
        cy + line + 14.0
    };
    if !card.cancel {
        return false;
    }
    let bw = theme::action_width(ui, "Cancel", theme::ButtonKind::Ghost);
    ui.set_cursor_screen_pos([right - PAD - bw, cy]);
    super::super::controls::ghost(ui, "Cancel", "world-load-cancel")
}

/// The steps row: a dot per leg, done in OK, the current one ringed in
/// the accent, the rest dim, joined by a hairline.
fn steps(ui: &Ui, list: &dear_imgui_rs::DrawListMut<'_>, [x, y, w]: [f32; 3], at: Leg) {
    let line = ui.text_line_height();
    let now = Leg::ALL.iter().position(|l| *l == at).unwrap_or(0);
    let r = 3.5;
    let mid = y + line * 0.5;
    let mut cx = x;
    let labels = Leg::ALL.iter().map(|leg| ui.calc_text_size(leg.label())[0]).sum::<f32>();
    let gap = (w - labels - 3.0 * (2.0 * r + 7.0)) / 2.0;
    for (i, leg) in Leg::ALL.iter().enumerate() {
        let label = leg.label();
        let colour = match i.cmp(&now) {
            std::cmp::Ordering::Less => theme::OK,
            std::cmp::Ordering::Equal => theme::ACCENT,
            std::cmp::Ordering::Greater => theme::faded(theme::DIM, 0.45),
        };
        let centre = [cx + r, mid];
        if i == now {
            // The current leg breathes, once a second and a half.
            let pulse = 0.5 + 0.5 * (ui.time() as f32 * 4.2).sin();
            list.add_circle(centre, r + 2.5 + pulse, theme::faded(theme::ACCENT, 0.35 * (1.0 - pulse) + 0.15))
                .thickness(1.0)
                .build();
        }
        list.add_circle(centre, r, colour).filled(i <= now).thickness(1.0).build();
        let text_x = cx + 2.0 * r + 7.0;
        let text_colour = if i == now { theme::TEXT } else { colour };
        list.add_text([text_x, y], text_colour, label);
        crate::ui::controls::record_overlay(label, [text_x, y], ui.calc_text_size(label));
        cx = text_x + ui.calc_text_size(label)[0];
        if i + 1 < Leg::ALL.len() {
            list.add_line([cx + 10.0, mid], [cx + gap - 10.0, mid], theme::faded(theme::DIM, 0.3)).build();
            cx += gap;
        }
    }
}

/// The bar: filled to the measured share, with a mark per stage, or a
/// short sweep when nothing measures one.
fn track(ui: &Ui, list: &dear_imgui_rs::DrawListMut<'_>, [x, y, w]: [f32; 3], card: &Card<'_>) {
    let bottom = y + TRACK_H;
    list.add_rect([x, y], [x + w, bottom], theme::white(0.07)).filled(true).rounding(1.5).build();
    match card.fraction {
        Some(f) => {
            let end = x + w * f.clamp(0.0, 1.0);
            if end > x + 0.5 {
                list.add_rect([x, y], [end, bottom], theme::ACCENT).filled(true).rounding(1.5).build();
                // A soft glow at the leading edge.
                list.add_rect([(end - 18.0).max(x), y - 1.0], [end, bottom + 1.0], theme::faded(theme::ACCENT, 0.25))
                    .filled(true)
                    .rounding(2.0)
                    .build();
            }
        }
        None => {
            let seg = (w * 0.22).max(24.0);
            let t = (ui.time() as f32 * 0.6).fract();
            let ease = 0.5 - 0.5 * (t * std::f32::consts::TAU).cos();
            let start = x - seg + (w + seg) * ease;
            let (a, b) = (start.max(x), (start + seg).min(x + w));
            if b > a {
                list.add_rect([a, y], [b, bottom], theme::faded(theme::ACCENT, 0.8)).filled(true).rounding(1.5).build();
            }
        }
    }
    if card.ticks > 1 {
        for i in 1..card.ticks {
            let tx = (x + w * i as f32 / card.ticks as f32).round();
            list.add_line([tx, y], [tx, bottom], theme::PICTURE_CARD).thickness(1.0).build();
        }
    }
}

/// A pane too small for the card: one line at its foot with the leg and
/// step, and **Cancel** beside it.
fn small(ui: &Ui, [x, y, w, h]: [f32; 4], card: &Card<'_>) -> bool {
    let line = ui.text_line_height();
    let pad = 6.0;
    let cancel_w = if card.cancel { theme::action_width(ui, "Cancel", theme::ButtonKind::Ghost) + 8.0 } else { 0.0 };
    let room = w - 16.0 - 2.0 * pad - cancel_w;
    if room < 40.0 || h < line + 2.0 * pad + 16.0 {
        return false;
    }
    let text = theme::fit(ui, &format!("{} · {}", card.level, card.step), room);
    let [tw, _] = ui.calc_text_size(&text);
    let (left, bottom) = (x + 8.0, y + h - 8.0);
    let top = bottom - line - 2.0 * pad - TRACK_H;
    let list = ui.get_window_draw_list();
    list.add_rect([left, top], [left + tw + 2.0 * pad, bottom], theme::BAR_BG).filled(true).rounding(3.0).build();
    list.add_text([left + pad, top + pad], theme::TEXT, &text);
    crate::ui::controls::record_overlay(&text, [left + pad, top + pad], [tw, line]);
    track(ui, &list, [left + pad, bottom - pad - TRACK_H + 2.0, tw], card);
    drop(list);
    if !card.cancel {
        return false;
    }
    ui.set_cursor_screen_pos([left + tw + 2.0 * pad + 8.0, top]);
    super::super::controls::ghost(ui, "Cancel", "world-load-cancel")
}

/// The scenario read's card from `App::loading`.
pub(crate) fn scenario(p: &crate::app::loading::Progress) -> Card<'_> {
    let action = match p.stage {
        "starting" => "Opening the map".to_owned(),
        "building the level from the store" => "Building the level".to_owned(),
        "finishing" => "Finishing the scenario".to_owned(),
        stage => format!("Reading {stage}"),
    };
    Card {
        level: &p.label,
        leg: Leg::Scenario,
        step: format!("{action} · stage {} of {}", (p.step + 1).min(p.of.max(1)), p.of.max(1)),
        fraction: Some(p.step as f32 / p.of.max(1) as f32),
        ticks: p.of,
        elapsed: Some(p.elapsed.as_secs_f32()),
        cancel: true,
    }
}

/// The game's map load (its own `LoadState`): the stage in words and the
/// fraction it reports.
pub(crate) fn game_load<'a>(level: &'a str, load: &agent_proto::LoadState) -> Card<'a> {
    let step = match load.stage.as_str() {
        "copy" => "Copying the map",
        "activate" => "Opening the level",
        "sets" => "Preparing graphics",
        _ => "Loading the level",
    };
    Card {
        level,
        leg: Leg::Game,
        step: step.to_owned(),
        fraction: Some(load.fraction.clamp(0.0, 1.0)),
        ticks: 0,
        elapsed: Some(load.elapsed_ms as f32 / 1000.0),
        cancel: false,
    }
}

/// A leg with nothing measured: the game starting or connecting, or the
/// wait for the first frame.
pub(crate) fn waiting(level: &str, leg: Leg, step: String) -> Card<'_> {
    Card { level, leg, step, fraction: None, ticks: 0, elapsed: None, cancel: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_counts_completed_stages_and_only_offers_cancel_during_the_read() {
        let progress = crate::app::loading::Progress {
            label: "Example".to_owned(),
            stage: "the structure",
            step: 2,
            of: 7,
            elapsed: std::time::Duration::from_millis(250),
        };
        let read = scenario(&progress);
        assert_eq!(read.fraction, Some(2.0 / 7.0));
        assert!(read.step.contains("3 of 7"));
        assert!(read.cancel);
        let load = game_load("Example", &agent_proto::LoadState {
            stage: "sets".into(), fraction: 0.75, elapsed_ms: 2_500,
        });
        assert_eq!(load.step, "Preparing graphics");
        assert_eq!(load.fraction, Some(0.75));
        assert_eq!(load.elapsed, Some(2.5));
        assert!(!load.cancel);
        let frame = waiting("Example", Leg::Frame, "Drawing the level".into());
        assert_eq!(frame.fraction, None);
        assert!(!frame.cancel);
    }
}
