use super::*;
use crate::ui::kit::colour::{Colour, ColourField, Kept};
use crate::ui::kit::field::{Change, Combo, Number, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::rename::Draft;
use content::controls::bake;

pub(super) struct Inspector {
    name: Option<Draft<(usize, String)>>,
    open: [bool; 4],
    checked: Option<(usize, u64, Option<String>)>,
}

impl Default for Inspector {
    fn default() -> Self {
        Self { name: None, open: [true; 4], checked: None }
    }
}

fn number(
    ui: &Ui,
    id: &str,
    name: &str,
    does: &str,
    value: f32,
    range: [f32; 2],
    unit: &str,
    places: usize,
    usual: f32,
    meter: bool,
    off: Option<&str>,
) -> f32 {
    let tip = Tip::new(name, does).key(Bound::Focused("Return to type. Right-click to reset."));
    let change = if value == usual { Change::None } else { Change::Everywhere };
    let was = format!("{usual:.places$} {unit}");
    let words = value.to_string();
    let property = Property { id, tip, change, was: &was, value: &words, off, ..Property::default() };
    let mut to = value;
    let hit = property.show(ui, |w, _| {
        let field = Number::new(id, tip, w).step(0.1, places).ends(range).unit(unit).usual(usual).off(off);
        field.show_meter(ui, &mut to, meter.then_some(range));
        if off.is_none() && ui.is_item_clicked_with_button(MouseButton::Right) {
            to = usual;
        }
    });
    if hit.edit {
        crate::ui::kit::number::focus_number(ui, &format!("##{id}"));
    }
    if hit.reset {
        return usual;
    }
    if let Some(copy) = hit.copied.and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()) {
        to = copy;
    }
    to.clamp(range[0], range[1])
}

fn fixed<'a>(id: &'a str, tip: Tip<'a>, off: Option<&'a str>) -> Property<'a> {
    Property { id, tip, off, fixed: true, ..Property::default() }
}

fn colour(ui: &Ui, value: [u8; 3], base: [u8; 3]) -> [u8; 3] {
    let to_rgb = |bytes: [u8; 3]| bytes.map(|n| f32::from(n) / 255.0);
    let mut rgb = to_rgb(value);
    let change = if value == base { Change::None } else { Change::Everywhere };
    let words = Colour::plain(rgb).hex();
    let was = Colour::plain(to_rgb(base)).hex();
    let id = "controls-colour";
    let tip = Tip::new("Colour", "Choose the beam colour in the headset");
    let property = Property { id, tip, change, was: &was, value: &words, ..Property::default() };
    let hit = property.show(ui, |w, _| {
        ColourField::new(id, Tip::new("Laser colour", tip.does), w, Kept::Screen).show(ui, &mut rgb);
    });
    if hit.reset {
        return base;
    }
    if let Some(hex) = hit.copied.as_deref().map(|s| s.trim_start_matches('#')).filter(|s| s.len() == 6)
        && let Ok(value) = u32::from_str_radix(hex, 16)
    {
        let [_, r, g, b] = value.to_be_bytes();
        return [r, g, b];
    }
    Colour::plain(rgb).bytes()
}

impl Inspector {
    pub(super) fn cursor(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let mut set = app.controls.cursor_set().clone();
        let pressed = app.controls.pressed;
        let off = app.controls.stock().then_some(COPY);
        let id = "controls-property-name";
        let tip = Tip::new("Name", "The name of this cursor set");
        let hit = fixed(id, tip, off).show(ui, |w, _| {
            let key = (app.controls.cursor, set.name.clone());
            if self.name.as_ref().is_none_or(|d| d.of != key) {
                self.name = Some(Draft::new(key, &set.name).unfocused());
            }
            let draft = self.name.as_mut().unwrap();
            let field = TextField::new(id, tip, "", w).off(off);
            if let Some(done) = draft.field_checked(ui, field, true, content::controls::check_name) {
                if let Some(name) = done {
                    set.name = name;
                }
                self.name = None;
            }
        });
        if hit.edit && let Some(draft) = &mut self.name {
            draft.focus();
        }
        let who = list::user(&set);
        let id = "controls-user";
        let tip = Tip::new("Used by", "Choose the characters that use this cursor in the game");
        fixed(id, tip, off).show(ui, |w, _| {
            if let Some(i) = Combo::new(id, tip, list::USERS[who], w).off(off).choose(ui, &list::USERS, who) {
                set.spartan = i & 1 != 0;
                set.elite = i & 2 != 0;
            }
        });
        set.size = number(ui, "controls-size", "Size", "Width of the picture on the menu", set.size as f32, [1.0, 32.0], "px", 0, 32.0, true, off)
            .round() as u32;
        form::band(ui, "controls-hot", "Hot spot", "", &mut self.open[0]);
        if self.open[0] {
            let mut hot = set.hot[usize::from(pressed && !set.same)];
            for (i, id, name, does) in [
                (0, "controls-across", "Across", "Distance from the left of the picture"),
                (1, "controls-down", "Down", "Distance from its top"),
            ] {
                hot[i] = number(ui, id, name, does, hot[i] as f32, [0.0, 127.0], "px", 0, 8.0, false, off).round() as u32;
            }
            let id = "controls-same";
            let tip = Tip::new("Same for both", "Use this click point for Rest and Pressed");
            fixed(id, Tip::new("", tip.does), off).show(ui, |_, _| {
                button::check(ui, id, &tip, &mut set.same, false, off);
            });
            place(&mut set, pressed, hot);
        }
        if &set != app.controls.cursor_set() {
            app.controls.error = app.controls_drag(set, ui.is_mouse_down(MouseButton::Left)).err();
        }
        let d = &app.controls;
        if self.checked.as_ref().is_none_or(|(i, r, _)| (*i, *r) != (d.cursor, d.revision)) {
            let why = [false, true].into_iter().find_map(|p| bake::check(d.cursor_set(), p).err());
            self.checked = Some((d.cursor, d.revision, why));
        }
        if let Some((_, _, Some(why))) = &self.checked {
            feedback::explain(ui, Level::Warning, why, ui.content_region_avail()[0]);
        }
    }

    pub(super) fn headset(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut v = cx.app.controls.headset();
        let base = cx.app.controls.headset_defaults();
        form::band(ui, "controls-vr-cursor", "Cursor", "", &mut self.open[1]);
        if self.open[1] {
            let id = "controls-vr-show";
            fixed(id, Tip::new("Show", "Choose the kind of cursor in the headset"), None).show(ui, |w, _| {
                if let Some(i) = tabs::choice(
                    ui,
                    "Cursor",
                    &["Picture", "Dot"],
                    &["Draw the set's pictures at the hit", "Draw a plain white dot"],
                    id,
                    usize::from(!v.picture),
                    w,
                ) {
                    v.picture = i == 0;
                }
            });
            v.cursor_deg = number(ui, "controls-degrees", "Size", "Angle the cursor fills in each eye", v.cursor_deg,
                [0.1, 10.0], "°", 2, base.cursor_deg, true, None);
        }
        form::band(ui, "controls-vr-laser", "Laser", "", &mut self.open[2]);
        if self.open[2] {
            let id = "controls-hand";
            fixed(id, Tip::new("Hand", "Choose which hand aims the laser"), None).show(ui, |w, _| {
                if let Some(i) = tabs::choice(
                    ui,
                    "Hand",
                    &["Left", "Right"],
                    &["Aim with the left hand", "Aim with the right hand"],
                    id,
                    usize::from(!v.dominant_left),
                    w,
                ) {
                    v.dominant_left = i == 0;
                }
            });
            v.colour = colour(ui, v.colour, base.colour);
            let mm = v.ray_width_m * 1000.0;
            let places = usize::from((mm - mm.round()).abs() >= 0.05);
            let to = number(ui, "controls-thickness", "Thickness", "Width of the laser beam", mm,
                [0.5, 30.0], "mm", places, base.ray_width_m * 1000.0, true, None);
            if to != mm {
                v.ray_width_m = to / 1000.0;
            }
        }
        form::band(ui, "controls-vr-panel", "Panel", "", &mut self.open[3]);
        if self.open[3] {
            v.distance_m = number(ui, "controls-distance", "Distance", "How far ahead of your eyes the menu is", v.distance_m,
                [0.5, 6.0], "m", 2, base.distance_m, true, None);
            v.width_m = number(ui, "controls-width", "Width", "How wide the menu is at that distance", v.width_m,
                [0.4, 6.0], "m", 2, base.width_m, true, None);
        }
        if v != cx.app.controls.headset() {
            cx.app.controls.error = cx.app.controls_tune(v, ui.is_mouse_down(MouseButton::Left)).err();
        }
    }
}
