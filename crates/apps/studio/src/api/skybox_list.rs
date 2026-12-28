//! `skybox.list`, `.select`, `.arrange`, `.turn`, `.copy` and `.paste`
//! (docs/apps/studio/design/skybox.md, "The list"): what is in the level's
//! sky as the Sky tool lists it, and what is done to what is picked there, by
//! the functions the pane and the picture call (`app::sky_list`). What is
//! picked is the window's.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::level_sky::{level, refused, written};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::sky_list::{Arrange, Item, Turns};

const ROWS: &str =
    r#"{"layers":"[{id,name,kind,hidden,picked,left_out}]","lead":"string|null","sun":"boolean","turns":"sun|sky|picked"}"#;

const LIST: MethodDef = def(
    m::SKYBOX_LIST,
    "What is in the level's sky, the nearest first, as the Sky tool lists it. Each layer of the sky document has its `id`, its `name` in words and its `kind`, whether it is `hidden` and `picked`, and in `left_out` why a build leaves it out. A level whose document has no clouds may have some in a `clds` tag: those are first, have no `id` and clouds.* changes them. `lead` is the layer whose numbers show, `sun` says whether the sun is picked, `turns` what a drag over the sky turns",
    r#"{}"#,
    ROWS,
    r#"{}"#,
);

const SELECT: MethodDef = def(
    m::SKYBOX_SELECT,
    "Pick layers of the level's sky, the first of `ids` the one whose numbers show. `depth` picks the clouds of the level's `clds` tag as well. `sun` picks the sun alone. None let go of all. `show` brings the Sky tool in hand with the list in view. REFUSED for a layer that is not there",
    r#"{"ids?":"[string]","depth?":"boolean","sun?":"boolean","show?":"boolean"}"#,
    ROWS,
    r#"{"ids":["spire"]}"#,
);

const ARRANGE: MethodDef = def(
    m::SKYBOX_ARRANGE,
    "Do something to the layers `ids`, or to what is picked with none, as one step of Undo. `do` is nearer, further, to (together under `row` rows from the top of the list), hide, show, only (all others hidden; again, all shown), show_all, duplicate, remove, rename (one, to `name`) or other_side (half way round the eye). What was made is picked. REFUSED when it cannot be done to one of them",
    r#"{"do":"string","ids?":"[string]","row?":"integer","name?":"string"}"#,
    ROWS,
    r#"{"do":"hide","ids":["spire"]}"#,
);

const TURN: MethodDef = def(
    m::SKYBOX_TURN,
    "Turn the sky as a drag over it does, by `round` and `up` degrees, as one step of Undo. `what` is sun (its hour, or its place when it stands still), sky (all but the sun, round only) or picked (`ids`, or what is picked). It is what a drag in the picture turns after. REFUSED for what does not turn: stars, hills and the clouds with depth, and a sky the level was made with",
    r#"{"what":"sun|sky|picked","round?":"number","up?":"number","ids?":"[string]"}"#,
    ROWS,
    r#"{"what":"picked","ids":["spire"],"round":12,"up":3}"#,
);

const COPY: MethodDef = def(
    m::SKYBOX_COPY,
    "The layers `ids`, or what is picked with none, as the text Copy puts on the clipboard. skybox.paste takes it, on this level or another",
    r#"{"ids?":"[string]"}"#,
    r#"{"text":"string"}"#,
    r#"{"ids":["spire"]}"#,
);

const PASTE: MethodDef = def(
    m::SKYBOX_PASTE,
    "Put the layers of skybox.copy's `text` in the level's sky, before what is picked. One step of Undo. They get names of their own and are picked. A picture or a mesh of another level's package is only named, and is left out until it is put in this one. REFUSED for a text with no layers in it",
    r#"{"text":"string"}"#,
    ROWS,
    r#"{"text":"{\"sky_layers\":[{\"id\":\"night\",\"kind\":{\"stars\":{}}}]}"}"#,
);

pub struct SkyboxListApi;

impl Provider for SkyboxListApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, SELECT, ARRANGE, TURN, COPY, PASTE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Reply = match method {
            m::SKYBOX_LIST => list,
            m::SKYBOX_SELECT => select,
            m::SKYBOX_ARRANGE => arrange,
            m::SKYBOX_TURN => turn,
            m::SKYBOX_COPY => copy,
            m::SKYBOX_PASTE => paste,
            _ => return None,
        };
        Some(level(app).and_then(|()| run(app, &p)))
    }
}

const NO_TAG: &str = "the level has no clouds in a tag: those of its own sky are layers, picked by `ids`";

fn rows(app: &mut App) -> Value {
    let rows = app.sky_rows();
    let picked = app.sky_picked();
    let layers: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.item.layer(),
                "name": row.name(),
                "kind": row.kind.as_ref().map_or("clouds of the tag", crate::app::sky_list::kind_name),
                "hidden": row.hidden,
                "picked": picked.has(&row.item),
                "left_out": row.trouble,
            })
        })
        .collect();
    let lead = picked.lead().and_then(Item::layer);
    let turns = match app.sky_list.turns {
        Turns::Sun => "sun",
        Turns::Sky => "sky",
        Turns::Picked => "picked",
    };
    json!({"layers": layers, "lead": lead, "sun": app.sky_sun_picked(), "turns": turns})
}

fn list(app: &mut App, _: &P) -> Reply {
    Ok(rows(app))
}

/// Picks `ids` when they are given; each has to be there.
fn pick(app: &mut App, p: &P) -> Result<(), agent_proto::RpcError> {
    let Some(ids) = p.get("ids") else { return Ok(()) };
    let ids: Vec<String> =
        serde_json::from_value(ids.clone()).map_err(|_| err(code::INVALID_PARAMS, "ids: a list of names"))?;
    let mut items: Vec<Item> = ids.into_iter().map(Item::Layer).collect();
    if p.bool("depth")? {
        items.push(Item::Volume);
    }
    let there = app.sky_items();
    if let Some(gone) = items.iter().find(|item| !there.contains(item)) {
        return Err(refused(match gone {
            Item::Layer(id) => format!("the sky has no layer called {id:?}"),
            Item::Volume => NO_TAG.to_owned(),
        }));
    }
    app.sky_pick(items);
    Ok(())
}

fn select(app: &mut App, p: &P) -> Reply {
    let show = p.bool("show")?;
    let sun = p.bool("sun")?;
    if sun {
        if p.has("ids") || p.bool("depth")? {
            return Err(err(code::INVALID_PARAMS, "Pick the sun on its own"));
        }
        if app.level_sky().is_none() {
            return Err(refused("Make the level's sky yours first"));
        }
        app.sky_pick_sun();
    } else if p.has("ids") {
        pick(app, p)?;
    } else if p.bool("depth")? {
        if !app.sky_items().contains(&Item::Volume) {
            return Err(refused(NO_TAG));
        }
        app.sky_pick(vec![Item::Volume]);
    } else {
        app.sky_pick(Vec::new());
    }
    if !sun && app.sky_sun_picked() {
        app.pairing.environment.picked = Some(crate::app::environment::SkyPick::Sky);
    }
    if show {
        app.open_skybox(None).map_err(refused)?;
    }
    Ok(rows(app))
}

fn arrange(app: &mut App, p: &P) -> Reply {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let what = match p.str("do")? {
        "nearer" => Arrange::Nearer,
        "further" => Arrange::Further,
        "to" => Arrange::To(p.usize("row")?),
        "hide" => Arrange::Hide(true),
        "show" => Arrange::Hide(false),
        "only" => Arrange::Only,
        "show_all" => Arrange::ShowAll,
        "duplicate" => Arrange::Duplicate,
        "remove" => Arrange::Remove,
        "rename" => Arrange::Rename(p.str("name")?.to_owned()),
        "other_side" => Arrange::OtherSide,
        other => {
            let all = "nearer, further, to, hide, show, only, show_all, duplicate, remove, rename or other_side";
            return Err(invalid(format!("do: {all}, not {other:?}")));
        }
    };
    pick(app, p)?;
    app.sky_arrange(&what).map_err(refused)?;
    written(app);
    Ok(rows(app))
}

fn turn(app: &mut App, p: &P) -> Reply {
    let what = match p.str("what")? {
        "sun" => Turns::Sun,
        "sky" => Turns::Sky,
        "picked" => Turns::Picked,
        other => return Err(err(code::INVALID_PARAMS, format!("what: sun, sky or picked, not {other:?}"))),
    };
    let by = [p.opt_f32("round")?.unwrap_or(0.0), p.opt_f32("up")?.unwrap_or(0.0)];
    if by[1].abs() > 90.0 {
        return Err(err(code::INVALID_PARAMS, "up: -90 to 90"));
    }
    pick(app, p)?;
    app.sky_turn_by(what, by).map_err(refused)?;
    app.sky_list.turns = what;
    written(app);
    Ok(rows(app))
}

fn copy(app: &mut App, p: &P) -> Reply {
    pick(app, p)?;
    Ok(json!({"text": app.sky_copy().map_err(refused)?}))
}

fn paste(app: &mut App, p: &P) -> Reply {
    app.sky_paste(p.str("text")?).map_err(refused)?;
    written(app);
    Ok(rows(app))
}
