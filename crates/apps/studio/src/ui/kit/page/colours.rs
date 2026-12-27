//! The page's colours: one in every way it is kept, and gradients along a
//! day, a distance and a function with places of its own.

use dear_imgui_rs::Ui;
use key_curves::{Curve, Ease, Key, Keyed};

use super::{State, states};
use crate::ui::kit::colour::{Along, ColourField, Gradient, Kept};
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
        }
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
}
