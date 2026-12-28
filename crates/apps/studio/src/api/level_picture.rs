//! `level.picture.*` (docs/apps/studio/design/level-picture.md): the picture,
//! the name and the description the game lists the open level by, as the
//! World's Picture pane sets them (`app::map_picture`).

use std::path::{Path, PathBuf};

use boot::ui_kit::preview::level_preview::{Screen, Shape};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::map_picture::Facts;
use crate::viewport::framing::Crop;

const PICTURE: &str = r#"{"name":"string","description":"string","own":"boolean (set in a package or as an edit; false is the disc's own, or none)","disc":"boolean (the disc has one to go back to)","size":"[integer,integer]|null","package":"string (the one the changes go in)","at_once":"boolean (it is the level's own package, written at once)","older":"boolean (set {back:true} has one to put back)","fixed":"string|null (why the picture is not to be changed)","frame":"{up:boolean,at:[number,number],tall:number,wait:string|null (why set {view:true} is refused now)}"}"#;

const GET: MethodDef = def(
    m::LEVEL_PICTURE_GET,
    "The picture, name and description the game lists the open level by (docs/apps/studio/design/level-picture.md), where a change of them goes, and the frame over the World a view is taken in. REFUSED for a level that has none: no level open, a converted one with no package, one the disc's lists do not have",
    "{}",
    PICTURE,
    "{}",
);

const FRAME: MethodDef = def(
    m::LEVEL_PICTURE_FRAME,
    "Put the frame of the picture's shape over the World (`on`: false puts it away), and place it: `at` is its middle and `tall` its height, both as parts of the view from 0 to 1. It keeps its shape and stays in the view. The game's marks leave its picture while it is up: `frame.wait` is null once they have",
    r#"{"on?":"boolean (default true)","at?":"[number,number]","tall?":"number"}"#,
    PICTURE,
    r#"{"at":[0.5,0.45],"tall":0.7}"#,
);

const SET: MethodDef = def(
    m::LEVEL_PICTURE_SET,
    "Set the picture from what is in the frame (`view`, with the frame up), from the middle of a PNG or JPEG (`file`), put back the one the level had before the first change here (`back`), or take it off (`clear`: the disc's own again, or none in a package). One step of the map's Undo. A package keeps up to 880 by 828, as a file of at most 512 KB; a level of the disc gets the game's own slot, 220 by 207 with its border, as a patch of the main menu",
    r#"{"view?":"boolean","file?":"string","back?":"boolean","clear?":"boolean"}"#,
    PICTURE,
    r#"{"view":true}"#,
);

const WORDS: MethodDef = def(
    m::LEVEL_PICTURE_WORDS,
    "Set the level's name (at most 31 characters) and description (at most 127) in the game's lists; one left out stays. One step of the map's Undo. REFUSED for one that is too long, and for no name",
    r#"{"name?":"string","description?":"string"}"#,
    PICTURE,
    r#"{"name":"Quiet Harbour","description":"Fog, and a long pier."}"#,
);

const RENDER: MethodDef = def(
    m::LEVEL_PICTURE_RENDER,
    "Draw the game's screens with the open level on them, off the open Halo 2 disc: `select` (Select Map, or Select Level of a campaign level) and `lobby`, at 4:3 (`standard`) or 16:9 (`wide`). With the frame up they show what is in it. Each is a PNG in `out`, a folder outside any Git checkout. The loading screen shows no level's picture. REFUSED without a disc image open",
    r#"{"shape?":"standard|wide (default standard)","out?":"string (a folder)"}"#,
    r#"{"shape":"standard|wide","screens":"[{screen:select|lobby,out:string,width:integer,height:integer}]"}"#,
    r#"{"shape":"wide","out":"$OUT"}"#,
);

pub struct LevelPictureApi;

impl Provider for LevelPictureApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![GET, FRAME, SET, WORDS, RENDER]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::LEVEL_PICTURE_GET => Some(get(app)),
            m::LEVEL_PICTURE_FRAME => Some(frame(app, &p)),
            m::LEVEL_PICTURE_SET => Some(set(app, &p)),
            m::LEVEL_PICTURE_WORDS => Some(words(app, &p)),
            m::LEVEL_PICTURE_RENDER => Some(render(app, &p)),
            _ => None,
        }
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn get(app: &mut App) -> Reply {
    let Facts { name, description, own, disc, size, package, at_once, older, fixed, was: _ } = app.picture_facts().map_err(refused)?;
    let Crop { at, tall } = app.map_picture.crop;
    Ok(json!({
        "name": name, "description": description, "own": own, "disc": disc, "size": size,
        "package": package, "at_once": at_once, "older": older, "fixed": fixed,
        "frame": {"up": app.map_picture.framing(), "at": at, "tall": tall, "wait": app.picture_wait()},
    }))
}

fn frame(app: &mut App, p: &P) -> Reply {
    let on = !p.has("on") || p.bool("on")?;
    let mut crop = app.map_picture.crop;
    if let Some(at) = p.get("at") {
        let two: Option<Vec<f32>> = at.as_array().map(|a| a.iter().filter_map(Value::as_f64).map(|n| n as f32).collect());
        crop.at = two.and_then(|a| <[f32; 2]>::try_from(a).ok()).ok_or_else(|| invalid("at: [x, y], each from 0 to 1"))?;
    }
    if let Some(tall) = p.opt_f32("tall")? {
        crop.tall = tall;
    }
    if !(crop.at.iter().all(|n| (0.0..=1.0).contains(n)) && crop.tall > 0.0 && crop.tall <= 1.0) {
        return Err(invalid("at and tall are parts of the view, from 0 to 1"));
    }
    app.show_picture(on).map_err(refused)?;
    app.map_picture.crop = crop;
    get(app)
}

fn set(app: &mut App, p: &P) -> Reply {
    let (view, file, back, clear) = (p.bool("view")?, p.opt_str("file")?, p.bool("back")?, p.bool("clear")?);
    match (view, file, back, clear) {
        (true, None, false, false) => app.picture_from_view(),
        (false, Some(file), false, false) => app.picture_from_file(Path::new(file)),
        (false, None, true, false) => app.picture_put_back(),
        (false, None, false, true) => app.picture_clear(),
        _ => return Err(invalid("pass one of view: true, file, back: true or clear: true")),
    }
    .map_err(refused)?;
    get(app)
}

fn words(app: &mut App, p: &P) -> Reply {
    let (name, description) = (p.opt_str("name")?, p.opt_str("description")?);
    if name.is_none() && description.is_none() {
        return Err(invalid("pass a name, a description or both"));
    }
    app.picture_words(name, description).map_err(refused)?;
    get(app)
}

fn render(app: &mut App, p: &P) -> Reply {
    let (shape, word) = match p.opt_str("shape")?.unwrap_or("standard") {
        "standard" => (Shape::Standard, "standard"),
        "wide" => (Shape::Wide, "wide"),
        other => return Err(invalid(format!("shape: standard or wide, not {other}"))),
    };
    let out = p.opt_str("out")?.map_or_else(|| studio_proto::output_dir().join("level-picture"), PathBuf::from);
    let level = app.loaded_map().unwrap_or("level").to_owned();
    let path = |screen: &str| out.join(format!("{level}-{screen}-{word}.png"));
    super::docs::outside_git(&path("select"))?;
    let mut screens = Vec::new();
    for (screen, picture) in app.picture_screens(shape).map_err(refused)? {
        let name = match screen {
            Screen::Select => "select",
            Screen::Lobby => "lobby",
        };
        let out = path(name);
        crate::headless::write_png(&out, &picture.rgba, picture.width, picture.height).map_err(|e| err(code::FAILED, format!("{e:#}")))?;
        screens.push(json!({"screen": name, "out": out, "width": picture.width, "height": picture.height}));
    }
    Ok(json!({"shape": word, "screens": screens}))
}
