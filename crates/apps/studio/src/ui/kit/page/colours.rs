//! The page's colours: one in every way it is kept, and gradients along a
//! day, a distance and a function with places of its own.

use dear_imgui_rs::Ui;
use key_curves::{Curve, Ease, Key, Keyed};

use super::{State, states};
use crate::ui::kit::colour::{Along, ColourField, Gradient, Kept, Stop, Upright};
use crate::ui::kit::field::Change;
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;

pub(super) struct Colours {
    armour: [f32; 3],
    lamp: [f32; 3],
    smoke: [f32; 4],
    day: Keyed<[f32; 3]>,
    fog: Keyed<[f32; 4]>,
    glow: Keyed<[f64; 4]>,
    /// The colours of a sky from the top down with their heights, and which
    /// is picked.
    sky: Vec<(f32, [f32; 3])>,
    mark: usize,
}

fn along<V: key_curves::Value>(keys: impl IntoIterator<Item = Key<V>>) -> Option<Keyed<V>> {
    Curve::new(keys.into_iter().collect()).ok().map(Keyed::Curve)
}

impl Default for Colours {
    fn default() -> Self {
        let day = [(0.0, [0.01, 0.015, 0.04]), (6.5, [0.9, 0.32, 0.12]), (12.0, [0.25, 0.5, 1.0]), (18.5, [1.4, 0.35, 0.1])];
        let fog = [(0.0, [0.4, 0.5, 0.6, 0.0]), (120.0, [0.4, 0.5, 0.6, 0.6]), (400.0, [0.7, 0.75, 0.8, 1.0])];
        let glow = [(0.0, [1.0, 0.9, 0.5, 1.0]), (1.0 / 3.0, [1.0, 0.5, 0.1, 1.0]), (2.0 / 3.0, [0.5, 0.1, 0.05, 1.0]), (1.0, [0.1, 0.1, 0.1, 0.0])];
        let white = Keyed::Fixed([1.0; 3]);
        Self {
            armour: [0.0, 0.48, 0.8],
            lamp: [6.0, 3.4, 1.2],
            smoke: [0.5, 0.45, 0.4, 0.6],
            day: along(day.map(|(at, v)| Key::eased(at, v, Ease::Smooth))).unwrap_or(white),
            fog: along(fog.map(|(at, v)| Key::new(at, v))).unwrap_or(Keyed::Fixed([1.0; 4])),
            glow: along(glow.map(|(at, v)| Key::new(at, v))).unwrap_or(Keyed::Fixed([1.0; 4])),
            sky: vec![(90.0, [0.05, 0.12, 0.35]), (30.0, [0.2, 0.4, 0.75]), (0.0, [0.85, 0.6, 0.4])],
            mark: 0,
        }
    }
}

/// A sky's colours by their height: the middle ones are dragged, a double
/// click on the bar adds one and Delete takes one out.
fn sky(ui: &Ui, s: &mut Colours, wide: f32) {
    let last = s.sky.len() - 1;
    let stops: Vec<Stop<'_>> = s
        .sky
        .iter()
        .enumerate()
        .map(|(n, (up, colour))| {
            let name = if n == 0 { "Overhead" } else if n == last { "Horizon" } else { "On the way up" };
            Stop { name, does: "A colour of the sky", up: *up, colour: *colour, moves: n > 0 && n < last, keyed: n == last }
        })
        .collect();
    let hit = Upright { id: "kit-sky", stops: &stops, colours: &[], ends: [90.0, 0.0], high: 160.0, picked: s.mark }.show(ui, wide);
    if let Some(n) = hit.picked {
        s.mark = n;
    }
    if let Some((n, up)) = hit.moved {
        s.sky[n].0 = up.clamp(s.sky[n + 1].0, s.sky[n - 1].0);
    }
    if let Some(up) = hit.added {
        let n = s.sky.iter().position(|(at, _)| *at < up).unwrap_or(last).max(1);
        let [a, b] = [s.sky[n - 1].1, s.sky[n].1];
        s.sky.insert(n, (up, std::array::from_fn(|i| (a[i] + b[i]) * 0.5)));
        s.mark = n;
    } else if let Some(n) = hit.taken.filter(|n| *n > 0 && *n < last) {
        s.sky.remove(n);
        s.mark = 0;
    }
}

pub(super) fn draw(ui: &Ui, s: &mut Colours) {
    const W: f32 = super::COLUMN - space::EDGE;
    super::heading(ui, "Colour");
    states(ui, "##kit-colours", |row| {
        row("As it shows", &mut |state| {
            let mut other = [0.0, 0.48, 0.8];
            let value = if state == State::Live { &mut s.armour } else { &mut other };
            let tip = Tip::new("Armour colour", "The first colour of the armour");
            ColourField::new("armour", tip, W, Kept::Screen).change(state.change()).off(state.off()).show(ui, value);
        });
    });
    // The width a pane at the window's side gives them.
    scroll(ui, "##kit-colour-pane", [420.0, 560.0], || {
        let row = |id: &str, tip: Tip<'_>, field: &mut dyn FnMut(f32)| {
            Property { id, tip, ..Property::default() }.show(ui, |w, _| field(w));
            ui.dummy([1.0, space::ICON]);
        };
        let tip = Tip::new("Lamp", "A light, six times as strong as white");
        row("kit-lamp", tip, &mut |w| {
            ColourField::new("lamp", tip, w, Kept::Light).strong(100.0).show(ui, &mut s.lamp);
        });
        let tip = Tip::new("Smoke", "A colour that is seen through");
        row("kit-smoke", tip, &mut |w| {
            ColourField::new("smoke", tip, w, Kept::Screen).show(ui, &mut s.smoke);
        });
        let tip = Tip::new("Horizon", "The colour at the horizon over a day");
        row("kit-day", tip, &mut |w| {
            Gradient { along: Along::HOURS, kept: Kept::Light, most: 16.0, ..Gradient::new("kit-day-bar", tip, w) }.show(ui, &mut s.day);
        });
        let tip = Tip::new("Fog", "What hides what is far off, and how much");
        row("kit-fog", tip, &mut |w| {
            Gradient { along: Along::units("Distance", [0.0, 400.0]), kept: Kept::Light, ..Gradient::new("kit-fog-bar", tip, w) }.show(ui, &mut s.fog);
        });
        let tip = Tip::new("Glow", "A function of the game's, whose stops stay where they are");
        row("kit-glow", tip, &mut |w| {
            Gradient { fixed: true, change: Change::Everywhere, ..Gradient::new("kit-glow-bar", tip, w) }.show(ui, &mut s.glow);
        });
    });
    ui.same_line_with_spacing(0.0, space::EDGE);
    ui.group(|| {
        super::heading(ui, "Colours by their height");
        sky(ui, s, 300.0);
    });
}
