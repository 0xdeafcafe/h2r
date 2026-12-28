//! Cursors and buttons. Every edit goes through the same document, history
//! and validation as the page. Pictures cross the socket by path only.
use agent_proto::RpcError;
use ::content::controls::bake;
use font::icons::BUTTON_UNITS;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::controls::{View, glyphs};
use crate::app::shell::LinkPage;

const SELECTION: &str =
    r#"{"view?":"screen|headset|buttons","set?":"name","pressed?":"boolean","unit?":"integer (0 to 17)"}"#;
const STATE: &str = r#"{"package":"string","edited":"boolean","revision":"integer","view":"screen|headset|buttons","set":"string","built_in":"boolean","cursor?":"{size,hot,same,spartan,elite,warnings}","pressed?":"boolean","headset?":"object","both?":"boolean","device?":"string","unit?":"integer","controls?":"[{unit,name,code,physical,source,fallback}]","compare?":"boolean","listening?":"boolean"}"#;

pub struct Controls;

impl Provider for Controls {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::CONTROLS_LIST,
                "The working package's cursor and controller sets, including the built-in sets. Use a name as set and a zero-based control number as unit or physical.",
                "{}",
                r#"{"package":"string","edited":"boolean","revision":"integer","cursors":"[name]","buttons":"[name]","controls":"[{unit,name,code}]"}"#,
                "{}",
            ),
            def(
                m::CONTROLS_OPEN,
                "Bring Cursors and buttons forward. Choose the set and the state or tile to show. Both eyes and Compare all affect the view only.",
                r#"{"view?":"screen|headset|buttons","set?":"name","pressed?":"boolean","both?":"boolean (headset)","unit?":"integer (0 to 17)","compare?":"boolean (buttons)"}"#,
                STATE,
                r#"{"view":"buttons","set":"PlayStation","unit":2}"#,
            ),
            def(
                m::CONTROLS_READ,
                "Inspect a set without opening the tab. Includes hot spot warnings for both states, headset settings or every controller binding and picture source.",
                SELECTION,
                STATE,
                r#"{"view":"screen","set":"Human"}"#,
            ),
            def(
                m::CONTROLS_NEW,
                "Copy the selected cursor or controller set and select the named copy. The original keeps its assignments.",
                r#"{"view?":"screen|headset|buttons","set?":"source name","name":"new name"}"#,
                STATE,
                r#"{"view":"screen","set":"Covenant","name":"Violet"}"#,
            ),
            def(
                m::CONTROLS_SET,
                "Edit the selection as one undo step. Screen takes name, size, hot [across,down], same, spartan and elite. Headset takes picture, colour [r,g,b], cursor_deg, dominant_left, ray_width_m, distance_m and width_m. Buttons takes name and device, physical (swaps bindings), copy (set name), clear (use Xbox) or listen (true starts, false stops). Replace a screen or button picture with png (file path) alone.",
                r#"{"view?":"screen|headset|buttons","set?":"name","pressed?":"boolean","unit?":"integer (0 to 17)","edit":"object"}"#,
                STATE,
                r#"{"view":"screen","set":"Violet","edit":{"elite":true,"hot":[9,9],"size":28,"same":true}}"#,
            ),
            def(
                m::CONTROLS_DELETE,
                "Remove a named package set. A built-in set cannot be removed.",
                r#"{"view?":"screen|headset|buttons","set":"name"}"#,
                STATE,
                r#"{"view":"screen","set":"Violet"}"#,
            ),
            def(
                m::CONTROLS_UNDO,
                "Undo the last Cursors and buttons edit, or redo it.",
                r#"{"redo?":"boolean"}"#,
                STATE,
                "{}",
            ),
            def(
                m::CONTROLS_DISCARD,
                "Restore the last saved cursor and controller sets and headset settings. The change can be undone.",
                "{}",
                STATE,
                "{}",
            ),
            def(
                m::CONTROLS_PREVIEW,
                "Write the selected picture to a PNG outside Git. Uses the desktop bake, headset art or rendered button. Open the game's fonts to preview an Xbox glyph.",
                r#"{"out":"PNG path","view?":"screen|headset|buttons","set?":"name","pressed?":"boolean","unit?":"integer (0 to 17)"}"#,
                r#"{"path":"string","width":"integer","height":"integer"}"#,
                r#"{"view":"buttons","set":"PlayStation","unit":2,"out":"$OUT/button.png"}"#,
            ),
            def(
                m::CONTROLS_SAVE,
                "Validate the sets and save them together in the working package.",
                "{}",
                STATE,
                "{}",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        method.starts_with("controls.").then(|| call(app, method, &P(params)))
    }
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    // A changed target refuses to load over unsaved work. Permit the
    // explicit discard before trying to open the next package.
    if method == m::CONTROLS_DISCARD {
        app.controls_discard();
    }
    select(app, p)?;
    match method {
        m::CONTROLS_LIST => return Ok(list(app)),
        m::CONTROLS_READ | m::CONTROLS_DISCARD => {}
        m::CONTROLS_OPEN => app.open_page(LinkPage::Controls.key()).map_err(refused)?,
        m::CONTROLS_NEW => {
            app.controls_new(p.str("name")?).map_err(refused)?;
            app.controls_cancel();
        }
        m::CONTROLS_SET => edit(app, p.get("edit").ok_or_else(|| invalid("Give the changes in edit."))?)?,
        m::CONTROLS_DELETE => {
            p.str("set")?;
            app.controls_delete().map_err(refused)?;
        }
        m::CONTROLS_UNDO => app.controls_undo(p.bool("redo")?).map_err(refused)?,
        m::CONTROLS_SAVE => app.controls_save().map_err(refused)?,
        m::CONTROLS_PREVIEW => return preview(app, p.str("out")?),
        _ => return Err(err(code::METHOD_NOT_FOUND, "Choose a method from session.methods.")),
    }
    Ok(state(app))
}

fn find(names: &[String], name: &str) -> Result<usize, RpcError> {
    names.iter().position(|s| s == name)
        .ok_or_else(|| invalid(format!("There is no set called {name}. Choose a name from controls.list.")))
}

fn control(n: u64) -> Result<usize, RpcError> {
    if n < BUTTON_UNITS.len() as u64 {
        Ok(n as usize)
    } else {
        Err(invalid("Choose a control from 0 to 17 in controls.list."))
    }
}

fn select(app: &mut App, p: &P) -> Result<(), RpcError> {
    let view = match p.opt_str("view")? {
        None => app.controls.view,
        Some("screen") => View::Screen,
        Some("headset") => View::Headset,
        Some("buttons") => View::Buttons,
        Some(_) => return Err(invalid("Choose screen, headset or buttons for view.")),
    };
    let unit = p.opt_u64("unit")?.map(control).transpose()?;
    let pressed = p.bool("pressed")?;
    let compare = p.bool("compare")?;
    let both = p.bool("both")?;
    if (p.has("unit") || p.has("compare")) && view != View::Buttons {
        return Err(invalid("Choose the buttons view to pick a control or compare sets."));
    }
    if p.has("pressed") && view == View::Buttons {
        return Err(invalid("Choose screen or headset to pick Rest or Pressed."));
    }
    if p.has("both") && view != View::Headset {
        return Err(invalid("Choose the headset view to show both eyes."));
    }
    let name = p.opt_str("set")?;
    // Load the target package before looking up names. Resolve everything
    // before moving the selection or redirecting a live button capture.
    app.controls_open(app.controls.view).map_err(refused)?;
    let index = name.map(|name| {
        let names = if view == View::Buttons { app.controls.button_names() } else { app.controls.cursor_names() };
        find(&names, name)
    }).transpose()?;
    if view != app.controls.view || unit.is_some_and(|i| i != app.controls.unit)
        || (view == View::Buttons && index.is_some_and(|i| i != app.controls.button)) {
        app.controls_cancel();
    }
    app.controls_open(view).map_err(refused)?;
    let desk = &mut app.controls;
    if let Some(index) = index {
        if view == View::Buttons {
            desk.button = index;
        } else {
            desk.cursor = index;
        }
    }
    if let Some(i) = unit { desk.unit = i; }
    if p.has("pressed") { desk.pressed = pressed; }
    if p.has("compare") { desk.compare = compare; }
    if p.has("both") { desk.both = both; }
    Ok(())
}

fn units() -> Vec<Value> {
    BUTTON_UNITS.iter().enumerate().map(|(i, (code, _))| {
        json!({"unit":i, "name":glyphs::name(i), "code":format!("U+{code:04X}")})
    }).collect()
}

fn info(app: &App) -> Value {
    json!({"package":app.patch_package(None), "edited":app.controls.dirty(), "revision":app.controls.revision})
}

fn list(app: &App) -> Value {
    let mut value = info(app);
    value["cursors"] = json!(app.controls.cursor_names());
    value["buttons"] = json!(app.controls.button_names());
    value["controls"] = json!(units());
    value
}

fn state(app: &App) -> Value {
    let desk = &app.controls;
    let mut value = info(app);
    value["built_in"] = json!(desk.stock());
    match desk.view {
        View::Screen | View::Headset => {
            let set = desk.cursor_set();
            let warnings: Vec<_> = [false, true].into_iter().filter_map(|pressed| bake::check(set, pressed).err()).collect();
            value["view"] = json!(if desk.view == View::Screen { "screen" } else { "headset" });
            value["set"] = json!(set.name);
            value["pressed"] = json!(desk.pressed);
            value["cursor"] = json!({
                "size":set.size, "hot":set.hot, "same":set.same,
                "spartan":set.spartan, "elite":set.elite, "warnings":warnings
            });
            if desk.view == View::Headset {
                value["headset"] = json!(desk.headset());
                value["both"] = json!(desk.both);
            }
        }
        View::Buttons => {
            let set = desk.button_set();
            value["view"] = json!("buttons");
            value["set"] = json!(set.name);
            value["unit"] = json!(desk.unit);
            value["device"] = json!(set.device);
            value["compare"] = json!(desk.compare);
            value["listening"] = json!(desk.listening);
            let mut rows = units();
            for (i, row) in rows.iter_mut().enumerate() {
                let source = if set.pictures[i].is_some() { "png" } else { set.copied[i].as_deref().unwrap_or("xbox") };
                row["physical"] = json!(set.mapping[i]);
                row["source"] = json!(source);
                row["fallback"] = json!(glyphs::missing(&desk.sets, desk.button, i));
            }
            value["controls"] = json!(rows);
        }
    }
    value
}

/// Reject a mixed request before accepting any of its changes. An import,
/// a binding swap and a copy each have their own undo record in the editor.
fn only(edit: &Value, fields: &[&str]) -> Result<(), RpcError> {
    let changes = edit.as_object().filter(|o| !o.is_empty())
        .ok_or_else(|| invalid("Give at least one change in the edit object."))?;
    for (name, value) in changes {
        if !fields.contains(&name.as_str()) {
            return Err(invalid(format!("Cannot change {name} here. Choose from {}.", fields.join(", "))));
        }
        if value.is_null() {
            return Err(invalid(format!("Give a value for {name}.")));
        }
    }
    Ok(())
}

fn edit(app: &mut App, changes: &Value) -> Result<(), RpcError> {
    let p = P(changes);
    if app.controls.view != View::Headset && p.has("png") {
        only(changes, &["png"])?;
        let bytes = hostfs::read(p.str("png")?).map_err(|_| refused("Choose a PNG file that ick can open."))?;
        app.controls_cancel();
        return app.controls_import(&bytes).map_err(refused);
    }
    match app.controls.view {
        View::Screen => {
            only(changes, &["name", "size", "hot", "same", "spartan", "elite"])?;
            let mut cursor = app.controls.cursor_set().clone();
            if let Some(name) = p.opt_str("name")? { cursor.name = name.to_owned(); }
            if let Some(size) = p.opt_u64("size")? {
                if !(1..=32).contains(&size) { return Err(invalid("Set Size between 1 and 32 px.")); }
                cursor.size = size as u32;
            }
            if p.has("spartan") { cursor.spartan = p.bool("spartan")?; }
            if p.has("elite") { cursor.elite = p.bool("elite")?; }
            if p.has("same") { cursor.same = p.bool("same")?; }
            let state = usize::from(app.controls.pressed);
            if let Some(hot) = p.get("hot") {
                cursor.hot[state] = serde_json::from_value::<[u32; 2]>(hot.clone()).ok()
                    .filter(|pair| pair.iter().all(|n| *n < 128))
                    .ok_or_else(|| invalid("Give hot as [across, down] in whole pixels from 0 to 127."))?;
            }
            if cursor.same { cursor.hot = [cursor.hot[state]; 2]; }
            app.controls_edit_cursor(cursor).map_err(refused)
        }
        View::Headset => {
            only(changes, &["picture", "colour", "cursor_deg", "dominant_left", "ray_width_m", "distance_m", "width_m"])?;
            let mut settings = app.controls.headset();
            if p.has("picture") { settings.picture = p.bool("picture")?; }
            if p.has("dominant_left") { settings.dominant_left = p.bool("dominant_left")?; }
            if let Some(colour) = p.get("colour") {
                settings.colour = serde_json::from_value(colour.clone())
                    .map_err(|_| invalid("Give colour as [red, green, blue] with whole values from 0 to 255."))?;
            }
            if let Some(n) = p.opt_f32("cursor_deg")? { settings.cursor_deg = n; }
            if let Some(n) = p.opt_f32("ray_width_m")? { settings.ray_width_m = n; }
            if let Some(n) = p.opt_f32("distance_m")? { settings.distance_m = n; }
            if let Some(n) = p.opt_f32("width_m")? { settings.width_m = n; }
            settings.validate().map_err(invalid)?;
            app.controls_edit_headset(settings).map_err(refused)
        }
        View::Buttons => buttons(app, &p),
    }
}

fn buttons(app: &mut App, p: &P) -> Result<(), RpcError> {
    if p.has("copy") {
        only(p.0, &["copy"])?;
        let source = find(&app.controls.button_names(), p.str("copy")?)?;
        app.controls_copy(source);
    } else if p.has("clear") {
        only(p.0, &["clear"])?;
        if !p.bool("clear")? { return Err(invalid("Use clear: true to restore the Xbox picture.")); }
        app.controls_clear();
    } else if p.has("listen") {
        only(p.0, &["listen"])?;
        if p.bool("listen")? {
            app.open_page(LinkPage::Controls.key()).map_err(refused)?;
            if !app.controls.listening { app.controls_listen(); }
        } else {
            app.controls_cancel();
            return Ok(());
        }
    } else if p.has("physical") {
        only(p.0, &["physical", "device"])?;
        let physical = control(p.u64("physical")?)?;
        let device = p.opt_str("device")?.map(str::to_owned).unwrap_or_else(|| app.controls.button_set().device);
        return app.controls_assign(device, physical as u8).map_err(refused);
    } else {
        only(p.0, &["name", "device"])?;
        let mut set = app.controls.button_set();
        if let Some(device) = p.opt_str("device")? { set.device = device.to_owned(); }
        if let Some(name) = p.opt_str("name")? { set.name = name.to_owned(); }
        return app.controls_edit_button(set).map_err(refused);
    }
    match &app.controls.error {
        Some(why) => Err(refused(why.clone())),
        None => Ok(()),
    }
}

fn preview(app: &App, out: &str) -> Reply {
    let desk = &app.controls;
    let png = match desk.view {
        View::Screen => bake::bake(desk.cursor_set(), desk.pressed),
        View::Headset => desk.headset_preview(),
        View::Buttons => glyphs::preview(app, desk.button, desk.unit),
    }.map_err(refused)?;
    let (width, height, _) = ::content::map_list::decode_image(&png)
        .map_err(|_| refused("Could not read the preview picture."))?;
    super::pixels::write_png(out, &png)?;
    Ok(json!({"path":out,"width":width,"height":height}))
}
