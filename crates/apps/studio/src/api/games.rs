//! `games.*`: the Games page's list as socket calls
//! (docs/apps/studio/design/games.md): the discs and folders of maps there
//! are, how each stands and what it needs, and what the page does with one.
//! What a conversion made and its log are `imports.*`. The window runs the
//! same `App` functions (`app::games`).

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err, leaving};
use crate::App;
use crate::app::games::{Row, What};
use crate::app::games_away::Room;
use crate::app::imports;

pub struct GamesApi;

const LIST: &str = r#"{"games":"[{id,game,kind,name,path,bytes,state,says,next,needs_you,levels:[{map,title,group,state,left_out,why,lacks,can_come_back}]}]","picked":"string|null","adding":"string|null","looking":"string|null","found":"{folder,held:[{path,name,says,listed,off}]}|null","making_room":"boolean","kept":{"path":"string","elsewhere":"boolean","there":"boolean","moving":"{to,runs,done,total,clearing,time_left,why}|null"},"waiting":"[string]","time_left":"string|null","taken_off":"[string]","said":"string|null"}"#;

impl Provider for GamesApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::GAMES_LIST,
                "The Games page's list: each disc and folder of maps, with its `state` (ready, in_game, new, part, converting, next, older, failed, stopped, unchecked, gone, kept, unread or missing), what it `says`, the one thing it needs `next` and its levels with why one failed. `waiting` are those that are converted after the one that runs, `time_left` is said once two levels of the one that runs are done, `adding` is being looked at, `looking` is a folder whose games are listed next in `found`, and `said` is what came of the last thing asked",
                "{}",
                LIST,
                "{}",
            ),
            def(
                m::GAMES_ADD,
                "Add the disc image, the folder or the .map file at `path` to the list, or with `put_back` list again what was taken off. It is looked at in the background: games.list has it in `adding` until then, and says so in `said` when there is no game in it. With `look_in` a folder is looked in first: games.list has what it holds in `found`, and `held` adds those of its paths, or none with `[]`. Nothing is copied. REFUSED for a path with nothing at it, and for one `found` has not got or can't add",
                r#"{"path?":"string","put_back?":"boolean","look_in?":"string","held?":"[string]"}"#,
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
                m::GAMES_KEEP,
                "Keep everything ick converted, of every game, in another folder: `in` moves it to a folder made in that one, `do` is `home` (back to the data root), `stop`, `go_on` (from where it stopped, also after ick was closed) or `leave` (what was copied goes, and all stays where it was). Each file is copied, read back and only then removed. `found` says where the folder is now when it was renamed or its disk has another name. It is done beside the page: `kept` of games.list has where they are and how far it is. Levels open meanwhile, and none is converted or deleted. REFUSED while a game is converted, and for a folder that will not do",
                r#"{"in?":"path","do?":"home|stop|go_on|leave","found?":"path"}"#,
                LIST,
                r#"{"in":"/Volumes/Big"}"#,
            ),
            def(
                m::GAMES_ROOM,
                "How much room comes free when the converted levels `maps` of the game `id` go, or all of them with none named: `bytes`, null while it is worked out (`working`) or when it can't be told. What a level that stays, a package or a level of the player's needs is not in it",
                r#"{"id":"string","maps?":"[string]"}"#,
                r#"{"bytes":"number|null","working":"boolean"}"#,
                r#"{"id":"halo3:/discs/halo3.iso","maps":["guardian"]}"#,
            ),
            def(
                m::GAMES_DELETE,
                "Delete the converted levels `maps` of the game `id` (Halo or Halo 3), or every one with `all`. They go off every list at once, and their files stay until a conversion needs the room or the disk is nearly full, or until games.free_room: until then games.undo_delete has them back. Weapons, vehicles and characters stay, as does all that something of the player's uses. With `for_good` the files go at once. REFUSED for a level that is open or not converted, and while levels of that game are converted",
                r#"{"id":"string","maps?":"[string]","all?":"boolean","for_good?":"boolean"}"#,
                LIST,
                r#"{"id":"halo3:/discs/halo3.iso","maps":["guardian"]}"#,
            ),
            def(
                m::GAMES_UNDO_DELETE,
                "Have back the levels of the game `id` that were deleted last, or with `maps` those, as they were. `can_come_back` of a level in games.list says which can. REFUSED once their files are gone",
                r#"{"id":"string","maps?":"[string]"}"#,
                LIST,
                r#"{"id":"halo3:/discs/halo3.iso"}"#,
            ),
            def(
                m::GAMES_FREE_ROOM,
                "Remove the files of the deleted levels of the game `id` for good. It is done beside the page: `making_room` of games.list says while it is. REFUSED while a game is converted, and when there is nothing to remove",
                r#"{"id":"string"}"#,
                LIST,
                r#"{"id":"halo3:/discs/halo3.iso"}"#,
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
        if method == m::GAMES_ROOM {
            return Some(room(app, &p));
        }
        let done = match method {
            m::GAMES_LIST => Ok(()),
            m::GAMES_ADD => add(app, &p),
            m::GAMES_TAKE_OFF => p.str("id").and_then(|id| app.games_take_off(id).map_err(|why| err(code::REFUSED, why))),
            m::GAMES_CONVERT => convert(app, &p),
            m::GAMES_LEAVE_ALONE => leave_alone(app, &p),
            m::GAMES_COPY_IN => copy_in(app, &p),
            m::GAMES_KEEP => keep(app, &p),
            m::GAMES_DELETE => delete(app, &p),
            m::GAMES_UNDO_DELETE => undo_delete(app, &p),
            m::GAMES_FREE_ROOM => p.str("id").and_then(|id| app.games_free_room(id).map_err(|why| err(code::REFUSED, why))),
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
    if let Some(folder) = p.opt_str("look_in")? {
        let folder = PathBuf::from(folder);
        if !folder.is_dir() {
            return Err(err(code::REFUSED, format!("there is no folder at {}", folder.display())));
        }
        app.games_look_in(&folder);
        return Ok(());
    }
    if let Some(held) = p.0["held"].as_array() {
        return add_found(app, &held.iter().filter_map(Value::as_str).map(PathBuf::from).collect::<Vec<_>>());
    }
    let path = PathBuf::from(p.str("path")?);
    if !path.exists() {
        return Err(err(code::REFUSED, format!("there is nothing at {}", path.display())));
    }
    app.games_add(&path);
    Ok(())
}

/// Tick `paths` of what the last look in a folder found, and add them.
fn add_found(app: &mut App, paths: &[PathBuf]) -> Result<(), RpcError> {
    app.poll_content();
    let refused = |why: String| err(code::REFUSED, why);
    let Some(found) = app.games_found() else { return Err(refused("no folder was looked in, or it is still being looked in".to_owned())) };
    if paths.is_empty() {
        app.games_look_stop();
        return Ok(());
    }
    for path in paths {
        let held = found.held.iter().find(|h| h.path == *path).ok_or_else(|| refused(format!("{} is not in what was found", path.display())))?;
        if let Some(why) = held.off() {
            return Err(refused(format!("{}: {why}", path.display())));
        }
    }
    for held in &mut found.held {
        held.on = paths.contains(&held.path);
    }
    app.games_add_found().map_err(refused)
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

fn keep(app: &mut App, p: &P<'_>) -> Result<(), RpcError> {
    let done = match (p.opt_str("in")?, p.opt_str("found")?, p.opt_str("do")?) {
        (Some(folder), None, None) => app.games_keep_in(Some(&PathBuf::from(folder))),
        (None, Some(folder), None) => app.games_keep_found(&PathBuf::from(folder)),
        (None, None, Some("home")) => app.games_keep_in(None),
        (None, None, Some("go_on")) => app.games_keep_on(),
        (None, None, Some("leave")) => app.games_keep_leave(),
        (None, None, Some("stop")) => {
            app.games_keep_stop();
            Ok(())
        }
        _ => return Err(err(code::INVALID_PARAMS, "one of in, found and do, which is home, stop, go_on or leave")),
    };
    done.map_err(|why| err(code::REFUSED, why))
}

/// The row `id`, and those of its levels that `maps` names.
fn row_and_maps(app: &mut App, p: &P<'_>) -> Result<(Row, Vec<String>), RpcError> {
    let id = p.str("id")?;
    let row = app.games_rows().iter().find(|r| r.id == id).cloned().ok_or_else(|| err(code::REFUSED, format!("games.list has no game {id}")))?;
    let maps = p.0["maps"].as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(Value::as_str);
    let stems: Result<Vec<String>, RpcError> =
        maps.map(|m| row.level(m).map(|l| l.stem.clone()).ok_or_else(|| err(code::REFUSED, format!("games.list has no level {m} in {id}")))).collect();
    Ok((row, stems?))
}

fn every(row: &Row) -> Vec<String> {
    row.levels.iter().filter(|l| l.state.opens()).map(|l| l.stem.clone()).collect()
}

fn room(app: &mut App, p: &P<'_>) -> Reply {
    let (row, maps) = row_and_maps(app, p)?;
    let game = row.store.filter(|_| row.deletes()).ok_or_else(|| err(code::REFUSED, "its levels are not files ick made one by one"))?;
    let maps = if maps.is_empty() { every(&row) } else { maps };
    let room = app.games_room(game, &maps);
    app.poll_content();
    let bytes = if let Room::Takes(bytes) = room { Some(bytes) } else { None };
    Ok(json!({"bytes": bytes, "working": room == Room::Working}))
}

fn delete(app: &mut App, p: &P<'_>) -> Result<(), RpcError> {
    let (row, maps) = row_and_maps(app, p)?;
    let maps = if p.bool("all")? { every(&row) } else { maps };
    app.games_delete(&row.id, &maps, p.bool("for_good")?).map_err(|why| err(code::REFUSED, why))
}

fn undo_delete(app: &mut App, p: &P<'_>) -> Result<(), RpcError> {
    let (row, maps) = row_and_maps(app, p)?;
    let done = match row.store.filter(|_| !maps.is_empty()) {
        Some(game) => app.games_undelete(game, &maps),
        None => app.games_undo_delete(&row.id),
    };
    done.map_err(|why| err(code::REFUSED, why))
}

fn start_level(app: &mut App, p: &P<'_>) -> Reply {
    let (id, stem) = (p.str("id")?, p.str("map")?);
    let level = app.games_rows().iter().find(|r| r.id == id).and_then(|r| r.level(stem)).map(|l| l.title.clone());
    let level = level.ok_or_else(|| err(code::REFUSED, format!("games.list has no level {stem} in {id}")))?;
    let name = p.opt_str("name")?.map_or_else(|| app.games_start_title(&level), str::to_owned);
    leaving::over_unsaved(app, leaving::A_NEW_LEVEL, leaving::OR_CLOSE)?;
    app.inline(|app| app.games_start(id, stem, &name)).map_err(|why| err(code::REFUSED, why))?;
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
        app.set_content_folder(t.0.join("disc"));
        let folder = crate::app::games::tests::custom_edition(&t.0.join("mine"), &["timberland"]);
        let mut call = |app: &mut App, method: &str, params: Value| api.call(app, method, params);
        call(&mut app, m::GAMES_ADD, json!({"path": folder})).unwrap();
        assert!(app.content_wait(std::time::Duration::from_secs(10)));
        let list = call(&mut app, m::GAMES_LIST, json!({})).unwrap();
        let row = list["games"].as_array().unwrap().iter().find(|g| g["state"] == "new").unwrap_or_else(|| panic!("{list}")).clone();
        assert_eq!(call(&mut app, m::GAMES_ADD, json!({"held": []})).unwrap_err().code, code::REFUSED, "no folder was looked in");
        assert_eq!(call(&mut app, m::GAMES_ADD, json!({"look_in": t.0.join("nowhere")})).unwrap_err().code, code::REFUSED);
        call(&mut app, m::GAMES_ADD, json!({"look_in": t.0})).unwrap();
        app.wait_games_look();
        let found = call(&mut app, m::GAMES_LIST, json!({})).unwrap()["found"].clone();
        assert_eq!((&found["held"][0]["path"], &found["held"][0]["says"]), (&json!(folder), &json!("Added already")), "{found}");
        assert_eq!(call(&mut app, m::GAMES_ADD, json!({"held": [folder]})).unwrap_err().code, code::REFUSED, "it is there already");
        assert!(call(&mut app, m::GAMES_ADD, json!({"held": []})).unwrap()["found"].is_null());
        assert_eq!((&list["picked"], &row["levels"][0]["map"]), (&row["id"], &json!("timberland")));
        let after = call(&mut app, m::GAMES_TAKE_OFF, json!({"id": row["id"]})).unwrap();
        assert_eq!(after["taken_off"], json!([folder]));
        let why = call(&mut app, m::GAMES_TAKE_OFF, json!({"id": "nothing"})).unwrap_err();
        assert_eq!(why.code, code::REFUSED);
        assert_eq!(call(&mut app, m::GAMES_KEEP, json!({"do": "nothing"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(call(&mut app, m::GAMES_KEEP, json!({"do": "go_on"})).unwrap_err().code, code::REFUSED);
        for method in [m::GAMES_ROOM, m::GAMES_DELETE, m::GAMES_UNDO_DELETE, m::GAMES_FREE_ROOM] {
            assert_eq!(call(&mut app, method, json!({"id": "nothing"})).unwrap_err().code, code::REFUSED, "{method}");
        }
        assert_eq!(call(&mut app, m::GAMES_ADD, json!({"path": t.0.join("no.iso")})).unwrap_err().code, code::REFUSED);
        assert_eq!(call(&mut app, m::GAMES_LEAVE_ALONE, json!({"game": "halo9", "map": "a"})).unwrap_err().code, code::INVALID_PARAMS);
    }
}
