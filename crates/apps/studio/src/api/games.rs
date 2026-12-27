//! `games.*`: the Games page's list as socket calls
//! (docs/apps/studio/design/games.md): the discs and folders of maps there
//! are, how each stands and what it needs, and what the page does with one.
//! What a conversion made and its log are `imports.*`. The window runs the
//! same `App` functions (`app::games`).

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::games::What;
use crate::app::imports;

pub struct GamesApi;

const LIST: &str = r#"{"games":"[{id,game,kind,name,path,bytes,state,says,next,needs_you,levels:[{map,title,group,state,left_out,why}]}]","picked":"string|null","adding":"string|null","waiting":"[string]","time_left":"string|null","taken_off":"[string]","said":"string|null"}"#;

impl Provider for GamesApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::GAMES_LIST,
                "The Games page's list: each disc and folder of maps, with its `state` (ready, in_game, new, part, converting, next, older, failed, stopped, unchecked, gone, kept, unread or missing), what it `says`, the one thing it needs `next` and its levels with why one failed. `waiting` are those that are converted after the one that runs, `time_left` is said once two levels of the one that runs are done, `adding` is being looked at, and `said` is what came of the last thing asked",
                "{}",
                LIST,
                "{}",
            ),
            def(
                m::GAMES_ADD,
                "Add the disc image, the folder or the .map file at `path` to the list, or with `put_back` list again what was taken off. It is looked at in the background: games.list has it in `adding` until then, and says so in `said` when there is no game in it. Nothing is copied. REFUSED for a path with nothing at it",
                r#"{"path?":"string","put_back?":"boolean"}"#,
                LIST,
                r#"{"put_back":true}"#,
            ),
            def(
                m::GAMES_TAKE_OFF,
                "Take the game `id` (from games.list) off the list. Its disc, the levels converted from it and every package stay. REFUSED while it is converted, and for one that is only open or only kept",
                r#"{"id":"string"}"#,
                LIST,
                r#"{"id":"halo3:/discs/halo3.iso"}"#,
            ),
            def(
                m::GAMES_CONVERT,
                "Convert the game `id`, or with `levels` only those, by map name, which also tries one again that failed. With `force` it is done from the start though it is done. While another is converted it waits its turn: one runs at a time, and it can't stop part way. The files of Halo 2 that every game stands on are made before it when they are missing. imports.list has how far it is. REFUSED for a game that needs no conversion",
                r#"{"id":"string","levels?":"[string]","force?":"boolean"}"#,
                LIST,
                r#"{"id":"halo3:/discs/halo3.iso"}"#,
            ),
            def(
                m::GAMES_LEAVE_ALONE,
                "Leave the level `map` of `game`, which failed, out of what needs somebody, or with `back` count it again",
                r#"{"game":"halo1|halo3|campaign-evolved","map":"string","back?":"boolean"}"#,
                LIST,
                r#"{"game":"halo1","map":"infinity"}"#,
            ),
            def(
                m::GAMES_COPY_IN,
                "Copy in beside the Custom Edition levels of the folder `id` the shared files they lack (`lacks` of a level in games.list: bitmaps.map, sounds.map), from `from`: the file, or a folder it is looked for in, three deep. Each is checked against every level that lacks it, never written over, and the levels are converted again when they are in. It is done beside the page: `copying` of games.list has the files while it runs, and `said` why one was not copied",
                r#"{"id":"string","from":"path"}"#,
                r#"{"games":[],"copying":"string?","said":"string?"}"#,
                r#"{"id":"ce:/discs/custom","from":"/Volumes/HALO"}"#,
            ),
            def(
                m::GAMES_START_LEVEL,
                "Make a level of one's own called `name` that begins as the level `map` of the game `id`: a whole copy in a map package under the data root, opened as doc.open opens it. The answer comes when it is written. `package` is its folder and what doc.open and project calls take. `name` is `<the level's> 2` when none is given. REFUSED for a level that does not open yet, with no Halo 2 disc, and while another level is made",
                r#"{"id":"string","map":"string","name?":"string"}"#,
                r#"{"name":"string","package":"string","map_id":"string","dir":"string"}"#,
                r#"{"id":"halo2:/discs/halo2.iso","map":"lockout","name":"Lockout at night"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        if method == m::GAMES_START_LEVEL {
            return Some(start_level(app, &p));
        }
        let done = match method {
            m::GAMES_LIST => Ok(()),
            m::GAMES_ADD => add(app, &p),
            m::GAMES_TAKE_OFF => p.str("id").and_then(|id| app.games_take_off(id).map_err(|why| err(code::REFUSED, why))),
            m::GAMES_CONVERT => convert(app, &p),
            m::GAMES_LEAVE_ALONE => leave_alone(app, &p),
            m::GAMES_COPY_IN => copy_in(app, &p),
            _ => return None,
        };
        Some(done.map(|()| {
            app.poll_content();
            app.games_json()
        }))
    }
}

fn add(app: &mut App, p: &P<'_>) -> Result<(), RpcError> {
    if p.bool("put_back")? {
        app.games_put_back();
        return Ok(());
    }
    let path = PathBuf::from(p.str("path")?);
    if !path.exists() {
        return Err(err(code::REFUSED, format!("there is nothing at {}", path.display())));
    }
    app.games_add(&path);
    Ok(())
}

fn convert(app: &mut App, p: &P<'_>) -> Result<(), RpcError> {
    let id = p.str("id")?;
    let levels = p.0["levels"].as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(Value::as_str).map(str::to_lowercase);
    let what = What { levels: levels.collect(), again: p.bool("force")? };
    app.games_convert(id, what).map_err(|why| err(code::REFUSED, why))
}

fn copy_in(app: &mut App, p: &P<'_>) -> Result<(), RpcError> {
    app.games_copy_in(p.str("id")?, &PathBuf::from(p.str("from")?)).map_err(|why| err(code::REFUSED, why))
}

fn start_level(app: &mut App, p: &P<'_>) -> Reply {
    let (id, stem) = (p.str("id")?, p.str("map")?);
    let level = app.games_rows().iter().find(|r| r.id == id).and_then(|r| r.level(stem)).map(|l| l.title.clone());
    let level = level.ok_or_else(|| err(code::REFUSED, format!("games.list has no level {stem} in {id}")))?;
    let name = p.opt_str("name")?.map_or_else(|| app.games_start_title(&level), str::to_owned);
    app.games_start(id, stem, &name).map_err(|why| err(code::REFUSED, why))?;
    app.wait_new_map();
    let written = app.new_map_written().filter(|_| app.new_map_error().is_none());
    let w = written.ok_or_else(|| err(code::FAILED, app.new_map_error().unwrap_or("nothing was written")))?;
    Ok(json!({"name": name.trim(), "package": w.name, "map_id": w.map_id, "dir": w.dir.display().to_string()}))
}

fn leave_alone(app: &mut App, p: &P<'_>) -> Result<(), RpcError> {
    let id = p.str("game")?;
    let game = imports::game_named(id).ok_or_else(|| err(code::INVALID_PARAMS, format!("game {id:?}: halo1, halo3 or evolved")))?;
    app.games_leave_alone(game, p.str("map")?, p.bool("back")?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::app::map_cards_tests::Temp;

    #[test]
    fn a_folder_is_added_listed_and_taken_off() {
        let t = Temp::new("games-api");
        let (mut app, mut api) = (App::new(), Api::new());
        app.set_data_root(t.0.join("data"));
        let folder = crate::app::games::tests::custom_edition(&t.0.join("mine"), &["timberland"]);
        let mut call = |app: &mut App, method: &str, params: Value| api.call(app, method, params);
        call(&mut app, m::GAMES_ADD, json!({"path": folder})).unwrap();
        assert!(app.content_wait(std::time::Duration::from_secs(10)));
        let list = call(&mut app, m::GAMES_LIST, json!({})).unwrap();
        let row = list["games"].as_array().unwrap().iter().find(|g| g["state"] == "new").unwrap_or_else(|| panic!("{list}")).clone();
        assert_eq!((&list["picked"], &row["levels"][0]["map"]), (&row["id"], &json!("timberland")));
        let after = call(&mut app, m::GAMES_TAKE_OFF, json!({"id": row["id"]})).unwrap();
        assert_eq!(after["taken_off"], json!([folder]));
        let why = call(&mut app, m::GAMES_TAKE_OFF, json!({"id": "nothing"})).unwrap_err();
        assert_eq!(why.code, code::REFUSED);
        assert_eq!(call(&mut app, m::GAMES_ADD, json!({"path": t.0.join("no.iso")})).unwrap_err().code, code::REFUSED);
        assert_eq!(call(&mut app, m::GAMES_LEAVE_ALONE, json!({"game": "halo9", "map": "a"})).unwrap_err().code, code::INVALID_PARAMS);
    }
}
