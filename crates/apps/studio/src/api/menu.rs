//! `menu.read` and `menu.set`: the main menu's screens (the retail `wgit`
//! screens of `mainmenu.map`) as a list of elements, edited by element
//! (docs/apps/studio/main-menu.md). Both stand on the UI Screens tool: a
//! read picks the screen there, and every edit is one of its
//! [`EditAction`]s, so the window and the agent make the same undo steps
//! and the picture redraws with each. `render` writes the picture as it
//! is after the call (`ui.render`).

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::ui_edit::{edit, need_pick};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::Pick;
use crate::app::ui_screens::edit::{EditAction, Sink};
use crate::app::ui_screens::menu::{Element, MAIN_MENU_TAG};

const READ: MethodDef = def(
    m::MENU_READ,
    "A main menu screen (a retail wgit screen of the disc's mainmenu.map; default the screen shown, else the main menu) as elements: each widget's id, kind, text, rect, position and size (UI units: 640 by 480, centre origin, Y up), pixels, font, and the bitmap tag and image a picture draws; and what the picture does not draw: the pane's model scenes (scenario objects rendered into a viewport, outlined only), preloaded and shader bitmaps, and the game shell background. Picks the screen in the UI Screens tool. render writes the picture (ui.render). REFUSED without a disc image open",
    r#"{"screen?":"string (a retail screen tag)","render?":"string (PNG path)"}"#,
    r#"{"screen":"string","screens":"[string]","elements":"[{id,kind,text,rect,position,size,pixels,font,bitmap:{tag,image}|null,hidden}]","extras":"{tag,panes,pane_drawn,model_scenes,preload_bitmaps,shader_bitmaps,background}|null","selected":"string|null","dirty":"boolean","render?":"{path,width,height,findings}"}"#,
    r#"{"screen":"ui\\screens\\game_shell\\main_menu_screen\\main_menu"}"#,
);

const SET: MethodDef = def(
    m::MENU_SET,
    "Edit one element of a main menu screen (default the screen shown), each change one undo step of the UI Screens tool, in this order: position [left, top] (keeps the size), move [dx, dy], rect, string (a string ID by name; shows is the stand-in text the picture draws for it), text (our screens only: a retail text takes a string), image (the bitmap image a picture draws), hidden true (parks the block off screen). The edits are tag writes of the open mainmenu map, saved with it (ui.save). Answers the element as it is now, the checks' findings and, with render, the picture",
    r#"{"screen?":"string","id":"string","position?":"[left,top]","move?":"[dx,dy]","rect?":"[top,left,bottom,right]","string?":"string","shows?":"string","text?":"string","image?":"integer","hidden?":"boolean","render?":"string (PNG path)"}"#,
    r#"{"element":"{id,kind,text,rect,position,size,pixels,font,bitmap,hidden}|null","applied":"[string]","findings":"[{text,ids}]","dirty":"boolean","render?":"{path,width,height,findings}"}"#,
    r#"{"id":"text.0","move":[4,-2]}"#,
);

/// The Main menu lens's provider.
pub struct Menu;

impl Provider for Menu {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, SET]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::MENU_READ => Some(read(app, &P(params))),
            m::MENU_SET => Some(set(app, &P(params))),
            _ => None,
        }
    }
}

/// The disc's retail screens, or why there are none.
fn retail(app: &mut App) -> Result<Vec<String>, RpcError> {
    app.sync_ui_disc();
    if !app.ui_screens.has_disc() {
        let why = app
            .ui_screens
            .disc_error()
            .map(|e| format!(": {e}"))
            .unwrap_or_default();
        return Err(err(
            code::REFUSED,
            format!(
                "the main menu's screens are the UI tags of the disc's mainmenu.map: open a disc image (doc.open){why}"
            ),
        ));
    }
    Ok(app.ui_screens.retail())
}

/// Shows `screen` (or keeps the retail screen shown, or shows the main
/// menu) in the UI Screens tool; its tag.
fn show(app: &mut App, p: &P) -> Result<(String, Vec<String>), RpcError> {
    let screens = retail(app)?;
    let shown = match app.ui_screens.pick.as_ref() {
        Some(Pick::Retail { tag, .. }) => Some(tag.clone()),
        _ => None,
    };
    let want = match (p.opt_str("screen")?, shown) {
        (Some(s), _) => s.to_owned(),
        (None, Some(shown)) => return Ok((shown, screens)),
        (None, None) => MAIN_MENU_TAG.to_owned(),
    };
    let Some(tag) = screens.iter().find(|s| s.eq_ignore_ascii_case(&want)).cloned() else {
        return Err(err(
            code::INVALID_PARAMS,
            format!("mainmenu.map has no screen {want:?} (menu.read lists them under screens)"),
        ));
    };
    let already = matches!(app.ui_screens.pick.as_ref(), Some(Pick::Retail { tag: t, .. }) if *t == tag);
    if !already {
        super::ui_screens::call(app, m::UI_PICK, &P(&json!({ "retail": tag })))?;
    }
    Ok((tag, screens))
}

fn findings(app: &mut App) -> Value {
    match app.ui_screens.shot() {
        Some(shot) => shot
            .findings
            .iter()
            .map(|f| json!({"text": f.text, "ids": f.ids}))
            .collect(),
        None => json!([]),
    }
}

fn dirty(app: &App) -> bool {
    match app.ui_screens.pick.as_ref().map(Sink::of) {
        Some(Sink::Ours) => app.ui_screens.edit.ours.dirty(),
        Some(Sink::Retail) => app.session.is_dirty(),
        None => false,
    }
}

fn element(app: &mut App, id: &str) -> Option<Element> {
    app.ui_screens.menu_elements().into_iter().find(|e| e.id == id)
}

fn render(app: &mut App, p: &P, reply: &mut Value) -> Result<(), RpcError> {
    if let Some(out) = p.opt_str("render")? {
        let r = super::ui_screens::call(app, m::UI_RENDER, &P(&json!({ "out": out })))?;
        reply["render"] = r;
    }
    Ok(())
}

fn read(app: &mut App, p: &P) -> Reply {
    let (tag, screens) = show(app, p)?;
    let elements: Vec<Value> = app.ui_screens.menu_elements().iter().map(Element::json).collect();
    if elements.is_empty() && app.ui_screens.shot().is_none() {
        let why = app.ui_screens.last.clone().unwrap_or_else(|| "the screen did not draw".into());
        return Err(err(code::FAILED, why));
    }
    let extras = app.ui_screens.menu_extras().map(|e| e.json()).unwrap_or(Value::Null);
    let mut reply = json!({
        "screen": tag,
        "screens": screens,
        "elements": elements,
        "extras": extras,
        "selected": app.ui_screens.edit.selected,
        "dirty": dirty(app),
    });
    render(app, p, &mut reply)?;
    Ok(reply)
}

/// Two whole UI units from `k`.
fn pair(p: &P, k: &str) -> Result<Option<[i16; 2]>, RpcError> {
    let Some(v) = p.get(k) else { return Ok(None) };
    let bad = || err(code::INVALID_PARAMS, format!("{k}: expected two whole UI units, not {v}"));
    let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(bad)?;
    let n = |x: &Value| x.as_i64().and_then(|n| i16::try_from(n).ok()).ok_or_else(bad);
    Ok(Some([n(&a[0])?, n(&a[1])?]))
}

/// `rect` moved so its top left is at `[left, top]`, its size kept.
pub(crate) fn placed(rect: [i16; 4], at: [i16; 2]) -> Option<[i16; 4]> {
    let [top, left, bottom, right] = rect.map(i32::from);
    let [x, y] = at.map(i32::from);
    let moved = [y, x, y - (top - bottom), x + (right - left)];
    let mut out = [0i16; 4];
    for (o, v) in out.iter_mut().zip(moved) {
        *o = i16::try_from(v).ok()?;
    }
    Some(out)
}

fn set(app: &mut App, p: &P) -> Reply {
    show(app, p)?;
    need_pick(app)?;
    let id = p.str("id")?.to_owned();
    let Some(before) = element(app, &id) else {
        return Err(err(
            code::INVALID_PARAMS,
            format!("the screen shown has no element {id:?} (menu.read lists them)"),
        ));
    };
    // Every param read before the first edit: a bad one changes nothing.
    let position = pair(p, "position")?;
    let moved = pair(p, "move")?;
    let rect = match p.get("rect") {
        Some(_) => Some(super::ui_edit::rect(p, "rect")?),
        None => None,
    };
    let string = p.opt_str("string")?.map(str::to_owned);
    let shows = p.opt_str("shows")?.map(str::to_owned);
    if shows.is_some() && string.is_none() {
        return Err(err(code::INVALID_PARAMS, "shows goes with string: the stand-in text the picture draws for that string ID"));
    }
    let text = p.opt_str("text")?.map(str::to_owned);
    let image = match p.opt_u64("image")? {
        Some(n) => Some(i16::try_from(n).map_err(|_| {
            err(code::INVALID_PARAMS, format!("image: {n} is not an image index"))
        })?),
        None => None,
    };
    let hidden = p.bool("hidden")?;
    let placed_at = match position {
        Some(at) => Some(placed(before.rect, at).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("position: {at:?} puts {id} outside 16-bit UI units"))
        })?),
        None => None,
    };
    let mut applied = Vec::new();
    if let Some(r) = placed_at {
        edit(app, EditAction::SetRect { id: id.clone(), rect: r, merge: false })?;
        applied.push("position");
    }
    if let Some([dx, dy]) = moved {
        edit(app, EditAction::Move { id: id.clone(), dx, dy, merge: false })?;
        applied.push("move");
    }
    if let Some(r) = rect {
        edit(app, EditAction::SetRect { id: id.clone(), rect: r, merge: false })?;
        applied.push("rect");
    }
    if let Some(string) = string {
        edit(app, EditAction::SetString { id: id.clone(), string, shows })?;
        applied.push("string");
    }
    if let Some(text) = text {
        edit(app, EditAction::SetText { id: id.clone(), text })?;
        applied.push("text");
    }
    if let Some(image) = image {
        edit(app, EditAction::SetImage { id: id.clone(), image })?;
        applied.push("image");
    }
    if hidden {
        edit(app, EditAction::Hide { id: id.clone() })?;
        applied.push("hidden");
    }
    if applied.is_empty() {
        return Err(err(
            code::INVALID_PARAMS,
            "nothing to set: give position, move, rect, string, text, image or hidden",
        ));
    }
    let now = element(app, &id).map(|e| e.json()).unwrap_or(Value::Null);
    let mut reply = json!({
        "element": now,
        "applied": applied,
        "findings": findings(app),
        "dirty": dirty(app),
    });
    render(app, p, &mut reply)?;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_moves_the_top_left_and_keeps_the_size() {
        assert_eq!(placed([100, -200, 60, 40], [-180, 90]), Some([90, -180, 50, 60]));
        assert_eq!(placed([100, -200, 60, 40], [32_760, 0]), None, "past 16 bits");
    }
}
