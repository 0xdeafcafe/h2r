//! Visual adjustments, shown live beside their reference states.

use dear_imgui_rs::Ui;

use super::{COLUMN, State, states};
use crate::theme;
use crate::ui::kit::adjust::{self, Dial};
use crate::ui::kit::colour::swatches;
use crate::ui::kit::feedback::{EmptyAction, empty_card};
use crate::ui::kit::tile::{self, Thumb};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::tools::{self, Mark};
use crate::ui::kit::touch::fill;

pub(super) struct Visual {
    dial: f32,
    yaw: f32,
    pitch: f32,
    low: f32,
    high: f32,
    amount: u32,
    mode: usize,
    tile: Option<usize>,
    cluster: bool,
    chip: bool,
    preview: bool,
}

impl Default for Visual {
    fn default() -> Self {
        Self {
            dial: 90.0,
            yaw: 40.0,
            pitch: 45.0,
            low: 0.2,
            high: 0.8,
            amount: 4,
            mode: 0,
            tile: None,
            cluster: false,
            chip: false,
            preview: false,
        }
    }
}

pub(super) fn draw(ui: &Ui, sample: &mut Visual) {
    let width = COLUMN - space::edge();
    states(ui, "##visual-adjustments", |row| {
        row("Dial", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let mut angle = if state == State::Changed { 180.0 } else { 90.0 };
            let angle = if state == State::Live { &mut sample.dial } else { &mut angle };
            let dial = Dial { label: "Heading", lo: 0.0, hi: 360.0, unit: "°", decimals: 0, compass: true };
            adjust::dial(ui, "heading", angle, dial);
        });
        row("Direction", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let (mut yaw, mut pitch) = (40.0, if state == State::Changed { -25.0 } else { 45.0 });
            let (yaw, pitch) = if state == State::Live { (&mut sample.yaw, &mut sample.pitch) } else { (&mut yaw, &mut pitch) };
            adjust::direction_ball(ui, "direction", yaw, pitch, size::DIAL + space::edge(), -90.0);
        });
        row("Range", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let (mut lo, mut hi) = (0.2, if state == State::Changed { 0.5 } else { 0.8 });
            let (lo, hi) = if state == State::Live { (&mut sample.low, &mut sample.high) } else { (&mut lo, &mut hi) };
            adjust::range_bar(ui, "range", lo, hi, [0.0, 1.0], width);
        });
        row("Value bar", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let mut amount = if state == State::Changed { 6 } else { 4 };
            let amount = if state == State::Live { &mut sample.amount } else { &mut amount };
            adjust::count_bar(ui, "count", "Count", amount, 1, 8, width);
        });
        row("Icon choices", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let mode = if state == State::Live { sample.mode } else { usize::from(state.on()) };
            let options = [(Mark::Font(theme::icon::EYE), "Show the layer"), (Mark::Font(theme::icon::COPY), "Show the copy")];
            if let Some(picked) = tools::icon_segmented(ui, "icon-mode", &options, mode) && state == State::Live {
                sample.mode = picked;
            }
        });
        row("Colour preset", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let on = if state == State::Live { sample.chip } else { state.on() };
            if swatches::colour_chip(ui, "preset", [0.15, 0.5, 0.8], on, "Lake blue") && state == State::Live {
                sample.chip = !sample.chip;
            }
        });
        row("Picture choices", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let selected = if state == State::Live { sample.tile } else { state.on().then_some(0) };
            let tiles = [Thumb::new("setting", "Dusk", "See the light at dusk")];
            let hit = tile::thumbnail_grid(ui, &tiles, selected, [56.0, 28.0], |dl, _, min, max| fill(dl, min, max, t::VALUE));
            if let Some(picked) = hit && state == State::Live {
                sample.tile = Some(picked);
            }
        });
        row("Cluster size", &mut |state| {
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            let selected = if state == State::Live { sample.cluster } else { state.on() };
            if tile::size_cell(ui, "cluster", "3", 0.5, selected, false).clicked && state == State::Live {
                sample.cluster = !sample.cluster;
            }
        });
        row("Empty preview", &mut |state| {
            let open = state == State::Live && sample.preview;
            let (title, label, does) = if open {
                ("Preview open", "Close", "Closes the preview")
            } else {
                ("Empty preview", "Open", "Opens the preview")
            };
            let action = EmptyAction { id: "open-preview", label, does, off: state.off() };
            if empty_card(ui, [width, 116.0], theme::icon::MAP, title, "", Some(action)) && state == State::Live {
                sample.preview = !sample.preview;
            }
        });
    });
}
