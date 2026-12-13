//! The Environment tool's per-light inspector (docs/apps/studio/light-lens.md,
//! "Per-light inspector"): a light picked in the World (the Inspect tool's
//! next click, armed here) or chosen from the game's `sim.lights` list, with
//! its colour, radius, cone and source, and **Frame**. The state is
//! `app::light_inspect`'s; the calls are `play::light_tools`'s.
use dear_imgui_rs::Ui;

use super::controls;
use crate::app::App;
use crate::app::light_inspect::LightInfo;
use crate::theme;

/// Draws the inspector.
pub fn draw(ui: &Ui, app: &mut App) {
    theme::group_header(ui, "Lights");
    let t = &mut app.pairing.light_tools.inspect;
    t.wanted = true;
    let armed = t.armed;
    controls::action_group(ui, |actions| {
        let pick = if armed { "Cancel pick" } else { "Pick in World" };
        if actions.action_off(pick, "light-pick-arm", None) {
            app.pairing.light_tools.inspect.armed = !armed;
            // The click is the Inspect tool's.
            app.pairing.inspect.on |= !armed;
        }
        ui.set_item_tooltip("Click in the World to show the strongest light at that point");
        if actions.ghost("Pick at centre", "light-pick-centre") {
            app.pairing.light_tools.inspect.pick([0.5, 0.5], true);
        }
        ui.set_item_tooltip("The lights that lit the point under the crosshair");
    });

    let t = &app.pairing.light_tools.inspect;
    let lights = t.lights.as_deref().unwrap_or_default();
    let empty = t.lights.is_some() && lights.is_empty();
    let shown = t.shown();
    let note = t.note.clone();
    let head = shown.as_ref().map_or_else(
        || "Choose a light".to_owned(),
        |l| if l.index == usize::MAX { "Picked in World".to_owned() } else { format!("Light #{}", l.index) },
    );
    let mut chose = None;
    if !lights.is_empty()
        && let Some(_list) = controls::menu(ui, &head, "light-list", "Live lights, followed by glow lights")
    {
        for l in lights {
            let on = shown.as_ref().is_some_and(|s| s.index == l.index);
            if ui.selectable_config(format!("{}##light-{}", l.line(), l.index)).selected(on).build() {
                chose = Some(l.index);
            }
        }
    }
    if let Some(i) = chose {
        app.pairing.light_tools.inspect.choose(i, true);
    }
    if let Some(note) = &note {
        controls::note(ui, note, Some(theme::WARN));
    }
    let Some(l) = shown else {
        if empty && note.is_none() && !armed {
            controls::note(ui, "No lights in this frame.", None);
        }
        return;
    };
    details(ui, &l);
    if controls::action(ui, "Frame", "light-frame") {
        crate::play::light_tools::frame_light(app, &l);
    }
    ui.set_item_tooltip("Bring the World's camera round to the light");
}

fn colour_text(c: Option<[f64; 3]>) -> String {
    c.map_or("not given".to_owned(), |c| format!("{:.2}, {:.2}, {:.2}", c[0], c[1], c[2]))
}

/// The light's fields, one read-out each, a swatch beside its colour.
fn details(ui: &Ui, l: &LightInfo) {
    let line = |text: String| controls::note(ui, &text, None);
    line(format!("Source: {}", l.source));
    if let Some(h) = &l.handle {
        line(format!("Handle: {h}"));
    }
    if let Some(d) = &l.definition {
        line(format!("Definition: {d}"));
    }
    if let Some(c) = l.colour {
        let [x, y] = ui.cursor_screen_pos();
        let h = ui.text_line_height();
        let fill = [c[0].clamp(0.0, 1.0) as f32, c[1].clamp(0.0, 1.0) as f32, c[2].clamp(0.0, 1.0) as f32, 1.0];
        ui.get_window_draw_list().add_rect([x, y], [x + h, y + h], fill).filled(true).build();
        ui.dummy([h, h]);
        ui.same_line();
    }
    line(format!("Colour: {}", colour_text(l.colour)));
    if l.colour_b.is_some() {
        line(format!("Second colour: {}", colour_text(l.colour_b)));
    }
    line(format!("Radius: {}", l.radius.map_or("not given".to_owned(), |r| format!("{r:.2} wu"))));
    if let Some(i) = l.intensity {
        line(format!("Intensity: {i:.2}"));
    }
    let cone = match (l.cone, l.forward) {
        (Some(c), _) => format!("Cone: {c:.1} deg"),
        (None, Some(f)) => format!("Cone: not given; points {:.2}, {:.2}, {:.2}", f[0], f[1], f[2]),
        (None, None) => "Cone: not given".to_owned(),
    };
    line(cone);
    let p = l.position;
    line(format!("At: {:.2}, {:.2}, {:.2}", p[0], p[1], p[2]));
    if let Some(d) = l.drawn {
        line(format!("Drawn: {}", if d { "yes" } else { "ranked out" }));
    }
}
