//! The Colour pane: the two colours, the ones used last, and the colours of
//! the picked layer as they are changed.

use bitmap_edit::{Adjustment, Document, Error, NodeId};
use dear_imgui_rs::Ui;

use super::hand::Hand;
use super::layers::stays;
use super::sheet::{doc, ink, pick_layer, picked};
use crate::app::App;
use crate::theme;
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{self, Change, Slider};
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill_value as fill, line, touch};
use crate::ui::screens::parts::{Run, opens, words_in};
use crate::ui::shell::Cx;

/// The change a slider makes, and what it says: hue in degrees, the others
/// in per cent.
struct Way {
    id: &'static str,
    name: &'static str,
    does: &'static str,
    most: f32,
    unit: &'static str,
}

const WAYS: [Way; 4] = [
    Way { id: "colour-hue", name: "Hue", does: "Turns every colour of the layer along the rainbow", most: 180.0, unit: "\u{b0}" },
    Way { id: "colour-saturation", name: "Saturation", does: "Greyer to the left, stronger to the right", most: 100.0, unit: "%" },
    Way { id: "colour-light", name: "Light", does: "Darker to the left, lighter to the right", most: 100.0, unit: "%" },
    Way { id: "colour-contrast", name: "Contrast", does: "Brings its darks and its lights together, or apart", most: 100.0, unit: "%" },
];

/// A layer whose colours are being changed.
struct Under {
    /// The layer it began on, the one it is on, and the document's steps
    /// after it: when either is another it is over.
    from: NodeId,
    on: NodeId,
    steps: u64,
    run: Option<u64>,
}

#[derive(Default)]
pub(super) struct Colour {
    values: [f32; 4],
    under: Option<Under>,
    folded: bool,
}

fn change(d: &mut Document, id: NodeId, [hue, saturation, light, contrast]: [f32; 4]) -> Result<(), Error> {
    if [hue, saturation, light] != [0.0; 3] {
        d.adjust(id, &Adjustment::HueSaturation { hue, saturation: saturation / 100.0, lightness: light / 100.0, colourise: false })?;
    }
    if contrast != 0.0 {
        d.adjust(id, &Adjustment::BrightnessContrast { brightness: 0.0, contrast: contrast / 100.0 })?;
    }
    Ok(())
}

impl Colour {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, hand: &mut Hand, run: &mut Run, disc: bool, off: Option<&str>) {
        let ui = cx.ui;
        for (n, (id, name, does)) in [("colour-paints", "Paints", "The colour a tool puts down"), ("colour-behind", "Behind", "X puts it in the other's place")].into_iter().enumerate() {
            let tip = Tip::new(name, does);
            Property { id, tip, off, ..Property::default() }.show(ui, |w, _| {
                let mut c = hand.colours[n].map(|v| f32::from(v) / 255.0);
                if field::colour(ui, id, tip, &mut c, w, Change::None, off) {
                    hand.colours[n] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            });
        }
        recent(ui, cx.app, hand);
        let mut open = !self.folded;
        if opens(ui, "colour-layer", "The layer's colours", "", &mut open) {
            self.layer(ui, cx.app, run, disc, off);
        }
        self.folded = !open;
    }

    /// Whether what the sliders say is still what was done last.
    fn follow(&mut self, app: &App) {
        let now = (picked(app), doc(app).map(Document::steps_made));
        if self.under.as_ref().is_some_and(|u| now != (Some(u.on), Some(u.steps))) {
            *self = Self { folded: self.folded, ..Self::default() };
        }
    }

    fn layer(&mut self, ui: &Ui, app: &mut App, run: &mut Run, disc: bool, off: Option<&str>) {
        self.follow(app);
        let before = self.values;
        for (way, value) in WAYS.iter().zip(&mut self.values) {
            let tip = Tip::new(way.name, way.does);
            Property { id: way.id, tip, off, ..Property::default() }.show(ui, |w, _| {
                Slider { id: &format!("{}-is", way.id), tip, width: w, ends: [-way.most, way.most], decimals: 0, unit: way.unit, usual: 0.0, off }.show(ui, value);
            });
        }
        if self.values != before
            && let Err(why) = self.make(app, run, disc)
        {
            app.info(why);
        }
        layout::column(ui, |column| {
            column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
                inner.put(|_| {
                    if Button::new("colour-invert", "Turn over", "Light is dark and each colour is the one across from it").off(off).show(ui)
                        && let Err(why) = invert(app, disc)
                    {
                        app.info(why);
                    }
                });
            });
        });
        if disc && app.pixels.active == 0 {
            words_in(ui, &format!("{}. A change goes on a copy of it, over it.", stays(app)));
        }
    }

    /// Does what the sliders say to the layer as it was before them.
    fn make(&mut self, app: &mut App, run: &mut Run, disc: bool) -> Result<(), String> {
        let from = match &self.under {
            Some(u) => u.from,
            None => picked(app).ok_or("No layer is picked")?,
        };
        let number = self.under.as_ref().map_or_else(|| run.dragged(true), |u| u.run);
        let (values, first) = (self.values.map(f32::round), lowest(app));
        let on = app.picture_edit(number, |d| {
            if values == [0.0; 4] {
                return Ok(from);
            }
            d.as_one(|d| {
                let id = if disc && first == Some(from) { d.layer_via_copy(from, "New colours")? } else { from };
                change(d, id, values)?;
                Ok(id)
            })
        })?;
        pick_layer(app, on);
        let steps = doc(app).map_or(0, Document::steps_made);
        self.under = Some(Under { from, on, steps, run: number });
        Ok(())
    }
}

fn lowest(app: &App) -> Option<NodeId> {
    Some(doc(app)?.nodes().first()?.id)
}

fn invert(app: &mut App, disc: bool) -> Result<(), String> {
    let id = picked(app).ok_or("No layer is picked")?;
    let copy = disc && lowest(app) == Some(id);
    let on = app.picture_edit(None, |d| {
        d.as_one(|d| {
            let id = if copy { d.layer_via_copy(id, "New colours")? } else { id };
            d.adjust(id, &Adjustment::Invert)?;
            Ok(id)
        })
    })?;
    pick_layer(app, on);
    Ok(())
}

/// The colours used last, to take one again.
fn recent(ui: &Ui, app: &App, hand: &mut Hand) {
    let tip = Tip::new("Used last", "Press one to paint with it");
    Property { id: "colour-recent", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        let step = size::FIELD + space::ICON;
        let fits = ((w + space::ICON) / step).floor() as usize;
        let cells = vec![Len::Is(size::FIELD); fits.min(app.textures.recent.len())];
        layout::across(ui, [w, size::FIELD], &cells, space::ICON, |n, cell| {
            let c = &app.textures.recent[n];
            let hex = format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
            let on = touch(ui, &format!("##colour-recent-{n}"), cell.size(), &Tip::new(&hex, "Paints with it"));
            let dl = theme::paint();
            fill(&dl, on.min, on.max, ink([c[0], c[1], c[2], 255]));
            line(&dl, on.min, on.max, on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT));
            on.ring(ui, &dl, false);
            if on.clicked {
                hand.colours[0] = [c[0], c[1], c[2]];
            }
        });
    });
}
