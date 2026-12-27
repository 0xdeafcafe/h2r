//! `skybox.layer`, `.put`, `.size`, `.face`, `.take` and `.mine`
//! (docs/apps/studio/design/skybox.md, "What is picked" and "Opening one of
//! the game's"): one layer by its numbers, and a sky of the game's taken
//! whole or in part, by the functions the Skybox screen calls
//! (`app::sky_place`).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::level_sky::{level, refused, written};
use super::skybox::two;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::sky_place::{Bring, TakeTo};

const ROW: &str = r#"{"id":"string","azimuth":"number|null","up":"number|null","away":"number|null","wide":"number|null","tall":"number|null","in_game":"[string]"}"#;

const LAYER: MethodDef = def(
    m::SKYBOX_LAYER,
    "Where one layer of the level's sky is seen, how large, and what a game does not do of it. `azimuth` and `up` are degrees at the hour that is shown, `away` units, 0 for what is painted; `wide` and `tall` are units for a piece and degrees for a moon, a planet and hills. Null for a layer that has none of it. `in_game` has a line for each thing the built sky does not do as the document says. REFUSED for a layer that is not there",
    r#"{"id":"string"}"#,
    ROW,
    r#"{"id":"spire"}"#,
);

const PUT: MethodDef = def(
    m::SKYBOX_PUT,
    "Put a layer of the level's sky at `azimuth` and `up`, `away` units off, as one step of Undo. What is left out stays as it is. A piece keeps its side to the eye, and one with a way over the day has all of it moved. REFUSED for a layer that is all round, as stars and clouds are",
    r#"{"id":"string","azimuth?":"number","up?":"number","away?":"number"}"#,
    ROW,
    r#"{"id":"spire","up":12}"#,
);

const SIZE: MethodDef = def(
    m::SKYBOX_SIZE,
    "Make a layer of the level's sky larger or smaller, as one step of Undo. It is to be as `wide` and as `tall` as said, in what skybox.layer gives them in, or so many `times` as wide and as tall as it is. With one of `wide` and `tall` it keeps its shape. INVALID_PARAMS with neither, REFUSED for a round thing that is to be wider than tall and for a layer with no such size",
    r#"{"id":"string","wide?":"number","tall?":"number","times?":"[wide,tall]"}"#,
    ROW,
    r#"{"id":"spire","times":[1.5,1.5]}"#,
);

const FACE: MethodDef = def(
    m::SKYBOX_FACE,
    "Have a piece turn to the eye wherever it is put, or no longer, as one step of Undo. A flat one is turned to look straight at the eye first; `on` false leaves it as it stands. REFUSED for a layer that is no piece",
    r#"{"id":"string","on":"boolean"}"#,
    ROW,
    r#"{"id":"spire","on":true}"#,
);

const TAKE: MethodDef = def(
    m::SKYBOX_TAKE,
    "Take one of the game's skies, or some of it. It is the sky tag `sky` of `map`, the open level's own with neither. `keep` is which of skybox.open's layers, by their places from 0, all with none; `light` and `fog` whether those come too (both do unless false). `to` is level (in place of the sky it has), over (on top of all that is in it), both one step of Undo, or mine (among your own skies, as `name`). `notes` says what did not come. REFUSED for a map, a sky or a place that is not there",
    r#"{"to":"level|over|mine","map?":"string","sky?":"string","keep?":"[integer]","light?":"boolean","fog?":"boolean","name?":"string"}"#,
    r#"{"notes":"[string]","layers":"integer"}"#,
    r#"{"to":"over","keep":[0],"light":false,"fog":false}"#,
);

const MINE: MethodDef = def(
    m::SKYBOX_MINE,
    "Your own skies, which any level can take. `do` is list (with none), keep (the level's sky, as `name`), wear (give it to the level, one step of Undo) or remove. `files` are the pictures and meshes a kept sky names, which another level's package has to be given. REFUSED for a name that is taken or is not there",
    r#"{"do?":"list|keep|wear|remove","name?":"string"}"#,
    r#"{"skies":"[{name,layers,files}]"}"#,
    r#"{}"#,
);

pub struct SkyboxPlaceApi;

impl Provider for SkyboxPlaceApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LAYER, PUT, SIZE, FACE, TAKE, MINE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Reply = match method {
            m::SKYBOX_LAYER => layer,
            m::SKYBOX_PUT => put,
            m::SKYBOX_SIZE => size,
            m::SKYBOX_FACE => face,
            m::SKYBOX_TAKE => take,
            m::SKYBOX_MINE => mine,
            _ => return None,
        };
        Some(level(app).and_then(|()| run(app, &p)))
    }
}

fn row(app: &mut App, id: &str) -> Reply {
    app.sky_has(id).map_err(refused)?;
    let seen = app.sky_seen_at(id, app.sky_hour());
    let size = app.sky_size(id);
    Ok(json!({
        "id": id,
        "azimuth": seen.map(|s| s[0]),
        "up": seen.map(|s| s[1]),
        "away": seen.map(|s| s[2]),
        "wide": size.map(|s| s[0]),
        "tall": size.map(|s| s[1]),
        "in_game": app.sky_in_game(id),
    }))
}

fn layer(app: &mut App, p: &P) -> Reply {
    row(app, p.str("id")?)
}

fn put(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?;
    app.sky_has(id).map_err(refused)?;
    let all_round = || refused(format!("{id} is all round: it stands nowhere"));
    let is = app.sky_seen_at(id, app.sky_hour()).ok_or_else(all_round)?;
    let to = [
        p.opt_f32("azimuth")?.unwrap_or(is[0]),
        p.opt_f32("up")?.unwrap_or(is[1]),
        p.opt_f32("away")?.unwrap_or(is[2]),
    ];
    let drag = app.sky_new_drag();
    app.sky_put_at(id, to, drag).map_err(refused)?;
    written(app);
    row(app, id)
}

fn size(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?;
    app.sky_has(id).map_err(refused)?;
    let times = if let Some(times) = two(p, "times")? {
        times
    } else {
        let (wide, tall) = (p.opt_f32("wide")?, p.opt_f32("tall")?);
        if wide.is_none() && tall.is_none() {
            return Err(err(code::INVALID_PARAMS, "wide, tall or times: say how large it is to be"));
        }
        let is = app.sky_size(id).ok_or_else(|| refused(format!("{id} has no width and height to set")))?;
        let by = |to: Option<f32>, is: f32| to.map(|to| to / is.max(1e-6));
        let (wide, tall) = (by(wide, is[0]), by(tall, is[1]));
        [wide.or(tall).unwrap_or(1.0), tall.or(wide).unwrap_or(1.0)]
    };
    let drag = app.sky_new_drag();
    app.sky_size_to(id, times, drag).map_err(refused)?;
    written(app);
    row(app, id)
}

fn face(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?;
    if !p.has("on") {
        return Err(err(code::INVALID_PARAMS, "on: true or false"));
    }
    app.sky_face(id, p.bool("on")?).map_err(refused)?;
    written(app);
    row(app, id)
}

fn take(app: &mut App, p: &P) -> Reply {
    let to = match p.str("to")? {
        "level" => TakeTo::InPlace,
        "over" => TakeTo::OnTop,
        "mine" => TakeTo::MySkies(p.str("name")?.to_owned()),
        other => return Err(err(code::INVALID_PARAMS, format!("to: level, over or mine, not {other:?}"))),
    };
    let places = |keep: &Value| {
        serde_json::from_value(keep.clone()).map_err(|_| err(code::INVALID_PARAMS, "keep: a list of places, from 0"))
    };
    let keep = p.get("keep").map(places).transpose()?;
    let yes = |key: &str| if p.has(key) { p.bool(key) } else { Ok(true) };
    let bring = Bring { keep, light: yes("light")?, fog: yes("fog")? };
    let changes = !matches!(to, TakeTo::MySkies(_));
    let notes = app.sky_take_part(p.opt_str("map")?, p.opt_str("sky")?, &bring, to).map_err(refused)?;
    if changes {
        written(app);
    }
    Ok(json!({"notes": notes, "layers": app.level_sky().map_or(0, |sky| sky.layers.len())}))
}

fn mine(app: &mut App, p: &P) -> Reply {
    match p.opt_str("do")?.unwrap_or("list") {
        "list" => app.sky_mine_again(),
        "keep" => app.sky_keep_mine(p.str("name")?).map(drop).map_err(refused)?,
        "wear" => {
            app.sky_wear_mine(p.str("name")?).map_err(refused)?;
            written(app);
        }
        "remove" => app.sky_drop_mine(p.str("name")?).map_err(refused)?,
        other => {
            return Err(err(code::INVALID_PARAMS, format!("do: list, keep, wear or remove, not {other:?}")));
        }
    }
    let skies: Vec<Value> = app
        .sky_mine()
        .iter()
        .map(
            |(name, sky)| json!({"name": name, "layers": sky.layers.len(), "files": crate::app::sky_place::files(sky)}),
        )
        .collect();
    Ok(json!({"skies": skies}))
}
