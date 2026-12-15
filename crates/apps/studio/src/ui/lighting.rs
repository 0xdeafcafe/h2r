//! The Lighting tool (docs/apps/studio/lighting-editor.md): a Scenario home
//! tool beside Environment. Every light of the level as one list by kind,
//! the selected light's look as visual controls (drag, never a typed box),
//! its placement's buttons and the World's move gizmo, solo and mute,
//! Frame and a rebake of its BSP. The state and the writes are
//! `app::lighting`'s.
use std::time::Instant;

use dear_imgui_rs::{MouseButton, Ui};

use super::controls::{self, Dial};
use crate::app::App;
use crate::app::lighting::{self, Bake, Edit, LightKind, Row, Switch};
use crate::theme::{self, ValueBar};

/// The width of a value bar beside the panel's edge.
const BAR: f32 = 220.0;

/// Draws the tool.
pub fn draw(ui: &Ui, app: &mut App) {
    // A drag of a look control is one undo step, sealed when the mouse lets go.
    if app.lighting_tool.dragging.is_some() && !ui.is_mouse_down(MouseButton::Left) {
        lighting::seal(app);
    }
    // The game's lights are read while the tool is looked at.
    app.pairing.light_tools.inspect.wanted = true;
    let rows = lighting::rows(app);
    follow_pick(app, &rows);

    theme::group_header(ui, "Lights");
    head(ui, app);
    chips(ui, app, &rows);
    let shown = lighting::shown(app, rows.clone());
    list(ui, app, &shown);

    let selected = app.lighting_tool.selected.clone().and_then(|id| rows.iter().find(|r| r.id == id).cloned());
    match selected {
        Some(row) => selected_light(ui, app, &row),
        None => controls::note(ui, "Choose a light, or pick one in the World.", None),
    }
    if let Some(said) = app.lighting_tool.said.clone() {
        controls::note(ui, &said, None);
    }
}

/// A light picked in the World (the inspector's pick) selects its row.
fn follow_pick(app: &mut App, rows: &[Row]) {
    let inspect = &app.pairing.light_tools.inspect;
    if inspect.pending.is_empty()
        && app.lighting_tool.waiting.is_none()
        && let Some(l) = inspect.shown()
        && inspect.chosen.is_some()
    {
        let want = Some(l.index);
        let id = rows.iter().find(|r| r.live.first().copied() == want).map(|r| r.id.clone());
        if let Some(id) = id
            && app.lighting_tool.selected.as_deref() != Some(id.as_str())
            && app.lighting_tool.followed != want
        {
            app.lighting_tool.selected = Some(id);
        }
        app.lighting_tool.followed = want;
    }
}

fn head(ui: &Ui, app: &mut App) {
    let armed = app.pairing.light_tools.inspect.armed;
    let off = app.lighting_tool.solo.is_none() && app.lighting_tool.muted.is_empty();
    controls::action_group(ui, |actions| {
        let pick = if armed { "Cancel pick" } else { "Pick in World" };
        if actions.action_off(pick, "lighting-pick", None) {
            app.pairing.light_tools.inspect.armed = !armed;
            app.pairing.inspect.on |= !armed;
        }
        actions.ui().set_item_tooltip("Click in the World: the strongest light there is selected");
        if actions.action_off("All on", "lighting-all-on", off.then_some("Nothing is soloed or muted")) {
            app.lighting_tool.all_on();
        }
    });
}

fn chips(ui: &Ui, app: &mut App, rows: &[Row]) {
    for (i, k) in LightKind::ALL.into_iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        let n = rows.iter().filter(|r| r.kind() == k).count();
        let on = !app.lighting_tool.hidden.contains(&k);
        if controls::filter_chip(ui, None, &format!("{} {n}", k.label()), &format!("lighting-kind-{}", k.name()), on) {
            if on {
                app.lighting_tool.hidden.insert(k);
            } else {
                app.lighting_tool.hidden.remove(&k);
            }
        }
    }
    let in_view = app.lighting_tool.in_view;
    if controls::switch(ui, "In view", "lighting-in-view", in_view) {
        app.lighting_tool.in_view = !in_view;
    }
}

fn swatch_square(ui: &Ui, c: Option<[f32; 3]>) {
    let [x, y] = ui.cursor_screen_pos();
    let h = ui.text_line_height();
    let fill = c.map_or([0.3, 0.3, 0.3, 1.0], |c| [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0), 1.0]);
    ui.get_window_draw_list().add_rect([x, y + 2.0], [x + h, y + h + 2.0], fill).filled(true).build();
    ui.dummy([h, h]);
    ui.same_line();
}

fn bake_word(b: Option<Bake>) -> &'static str {
    b.map_or("", |b| match b {
        Bake::Baked => "baked",
        Bake::Dynamic => "live",
        Bake::Both => "live + baked",
    })
}

fn list(ui: &Ui, app: &mut App, rows: &[Row]) {
    let mut chose = None;
    for k in LightKind::ALL {
        let of: Vec<&Row> = rows.iter().filter(|r| r.kind() == k).collect();
        if of.is_empty() {
            continue;
        }
        theme::group_header(ui, k.label());
        for r in of {
            swatch_square(ui, r.colour);
            let strength = r.intensity.map_or(String::new(), |i| format!("  {i:.2}"));
            let label = format!("{}{strength}  {}###lighting-row-{}", r.name, bake_word(r.bake), r.id);
            let on = app.lighting_tool.selected.as_deref() == Some(r.id.as_str());
            if controls::list_row(ui, &label, on) {
                chose = Some(r.id.clone());
            }
            if ui.is_item_hovered() {
                ui.set_item_tooltip(&r.source);
            }
        }
    }
    if rows.is_empty() {
        controls::note(ui, "No lights to show: open a level, or turn a kind or In view off.", None);
    }
    if let Some(id) = chose {
        app.lighting_tool.selected = Some(id);
        app.lighting_tool.moving = false;
    }
}

/// One look edit of the selected light; a refusal is said under the tool.
fn apply(app: &mut App, id: &str, e: Edit, drag: bool) {
    match lighting::edit(app, id, &e, drag) {
        Ok(_) => {}
        Err(why) => app.lighting_tool.said = Some(why),
    }
}

fn selected_light(ui: &Ui, app: &mut App, r: &Row) {
    theme::group_header(ui, &r.name);
    controls::note(ui, &r.source, Some(theme::FAINT));
    if r.kind() == LightKind::Tag && r.placed > 0 {
        controls::note(ui, &format!("Placed {} times in this level, and lit by every object and effect that uses it", r.placed), None);
    }
    if r.kind() == LightKind::Placed && r.placed > 1 {
        controls::note(ui, &format!("Its look is its tag's: {} placements share it", r.placed), None);
    }
    let editable = r.read_only.is_none();
    if let Some(why) = &r.read_only {
        controls::note(ui, why, Some(theme::WARN));
    }

    // Baked or dynamic, and the rebake.
    if let Some(b) = r.bake {
        let names: Vec<&str> = Bake::ALL.iter().map(|b| b.label()).collect();
        let at = Bake::ALL.iter().position(|x| *x == b).unwrap_or(0);
        if editable && matches!(r.kind(), LightKind::Placed | LightKind::Tag) {
            if let Some(i) = controls::segmented(ui, &names, "lighting-bake", at) {
                apply(app, &r.id, Edit { bake: Some(Bake::ALL[i]), ..Edit::default() }, false);
            }
            ui.set_item_tooltip("Dynamic is drawn live; Baked is in the lightmaps only; Both is both");
        } else {
            controls::note(ui, &format!("{}: {}", b.label(), bake_word(Some(b))), None);
        }
    }

    if editable {
        look(ui, app, r);
    }

    controls::action_group(ui, |actions| {
        let place = r.position.is_none().then_some("It has no place in the level");
        if actions.action_off("Frame", "lighting-frame", place)
            && let Err(why) = lighting::frame(app, r)
        {
            app.lighting_tool.said = Some(why);
        }
        let game = app.pairing.published.is_none().then_some("Solo and mute switch a paired game's lights").or(place);
        if actions.action_off("Solo", "lighting-solo", game)
            && let Err(why) = lighting::switch(app, r, Switch::Solo, Instant::now())
        {
            app.lighting_tool.said = Some(why);
        }
        actions.ui().set_item_tooltip("Every other light of the game off");
        if actions.action_off("Mute", "lighting-mute", game)
            && let Err(why) = lighting::switch(app, r, Switch::Mute, Instant::now())
        {
            app.lighting_tool.said = Some(why);
        }
        let baked = (r.bake == Some(Bake::Dynamic)).then_some("A dynamic light is not in the lightmaps");
        if actions.ghost("Rebake this area", "lighting-rebake") {
            match baked.map(str::to_owned).map_or_else(|| lighting::rebake(app, r), Err) {
                Ok(said) | Err(said) => app.lighting_tool.said = Some(said),
            }
        }
        actions.ui().set_item_tooltip("Bake this light's BSP again through the bake queue (a custom map)");
    });

    if r.kind() == LightKind::Placed {
        placement(ui, app, r);
    } else if r.kind() == LightKind::Tag
        && let Some(tag) = r.tag.clone()
        && controls::action(ui, "Place in level", "lighting-add")
    {
        let at = app.session.camera().target;
        match lighting::add(app, &tag, at) {
            Ok(id) => app.lighting_tool.selected = Some(id),
            Err(why) => app.lighting_tool.said = Some(why),
        }
    }
}

/// The look: colour, intensity, reach, cone, gel and flicker.
fn look(ui: &Ui, app: &mut App, r: &Row) {
    let id = r.id.clone();
    if let Some(mut c) = r.colour {
        if controls::swatch(ui, "lighting-colour", &mut c, "Its colour: click to pick") {
            apply(app, &id, Edit { colour: Some(c), ..Edit::default() }, true);
        }
        ui.same_line();
        controls::note(ui, "Colour", None);
    }
    if let Some(mut v) = r.intensity {
        let bar = ValueBar { label: "Intensity", lo: 0.0, hi: if r.kind() == LightKind::Sun { 4.0 } else { 10.0 }, decimals: 2, unit: "" };
        if controls::value_bar(ui, "lighting-intensity", &mut v, BAR, bar) {
            apply(app, &id, Edit { intensity: Some(v), ..Edit::default() }, true);
        }
    }
    if r.kind() == LightKind::Sun {
        controls::note(ui, "The sun's direction and time of day are the Environment tool's.", Some(theme::FAINT));
        return;
    }
    if let Some(mut v) = r.radius {
        let bar = ValueBar { label: if r.cone.is_some() { "Reach" } else { "Radius" }, lo: 0.0, hi: 60.0, decimals: 1, unit: " wu" };
        if controls::value_bar(ui, "lighting-radius", &mut v, BAR, bar) {
            apply(app, &id, Edit { radius: Some(v), ..Edit::default() }, true);
        }
    }
    if let Some(mut v) = r.falloff {
        let bar = ValueBar { label: "Falloff", lo: 0.0, hi: 60.0, decimals: 1, unit: " wu" };
        if controls::value_bar(ui, "lighting-falloff", &mut v, BAR, bar) {
            apply(app, &id, Edit { falloff: Some(v), ..Edit::default() }, true);
        }
    }
    if let Some(mut v) = r.cone {
        let d = Dial { label: "Cone", lo: 1.0, hi: 179.0, unit: "\u{b0}", decimals: 0, compass: false };
        if controls::dial(ui, "lighting-cone", &mut v, d) {
            apply(app, &id, Edit { cone: Some(v), ..Edit::default() }, true);
        }
    }
    if let Some(gel) = &r.gel {
        controls::note(ui, &format!("Gel: {}", lighting::short_name(gel)), None);
        ui.same_line();
        if controls::ghost(ui, "Take off", "lighting-gel-off") {
            apply(app, &id, Edit { gel: Some(None), ..Edit::default() }, false);
        }
    }
    if r.flicker == Some(true) {
        controls::note(ui, "Flickers: its tag animates its brightness or colour", None);
        ui.same_line();
        if controls::ghost(ui, "Steady", "lighting-flicker-off") {
            apply(app, &id, Edit { flicker: Some(false), ..Edit::default() }, false);
        }
    }
}

/// A placement's buttons: move (the World's gizmo), duplicate, delete.
fn placement(ui: &Ui, app: &mut App, r: &Row) {
    let Some(i) = r.placement else { return };
    let moving = app.lighting_tool.moving;
    controls::action_group(ui, |actions| {
        if actions.action_off(if moving { "Done moving" } else { "Move" }, "lighting-move", r.position.is_none().then_some("It has no position")) {
            app.lighting_tool.moving = !moving;
        }
        actions.ui().set_item_tooltip("Drag the gizmo in the World; letting go writes the move as a level patch");
        if actions.ghost("Duplicate", "lighting-duplicate") {
            match lighting::duplicate(app, i) {
                Ok(id) => app.lighting_tool.selected = Some(id),
                Err(why) => app.lighting_tool.said = Some(why),
            }
        }
        if actions.ghost("Delete", "lighting-delete")
            && let Err(why) = lighting::delete(app, i)
        {
            app.lighting_tool.said = Some(why);
        }
    });
    controls::note(ui, "Placement edits are level patches: the game shows them when the level loads again.", Some(theme::FAINT));
}
