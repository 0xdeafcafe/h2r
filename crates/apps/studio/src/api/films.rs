//! `films.*`, `film.*` and `screenshots.list`: Films & Screenshots
//! (docs/apps/studio/films.md) over the agent API. The lists read every
//! data root that exists (`app::films::data_roots`); `film.open` plays a
//! film in Studio's one game session through the theater player, and
//! `film.control` drives it with the player's `theater.*` methods.

use std::path::PathBuf;

use agent_proto::RpcError;
use agent_proto::theater::CameraMode;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::films::{self, CameraRequest, FilmOp, Item, Kind, Phase, Sort};

const FILMS_LIST: MethodDef = def(
    m::FILMS_LIST,
    "The owner's films (`<data root>/films/*.h2film`) from every data root that exists (the active one, and `data` and `data-vr` beside it), each read from its header: map, game type, variant, start time, length in ticks and seconds, players with team and score, and size. `search` keeps rows whose map, game type, variant, player or file name holds it; `sort` orders them (newest, oldest, largest, longest, map). `root` reads that data root alone",
    r#"{"search?":"string","sort?":"newest|oldest|largest|longest|map","root?":"string (a data root)"}"#,
    r#"{"roots":"[string]","films":"[{kind:film,path,root,id,map,game_type,variant,started_ms,date,length_ticks,ticks_per_second,length_s,players:[{name,team,score}],bytes,problem}]"}"#,
    r#"{"sort":"longest"}"#,
);

const SCREENSHOTS_LIST: MethodDef = def(
    m::SCREENSHOTS_LIST,
    "The owner's screenshots (`<data root>/screenshots/*.png` and the film player's `<data root>/films/screenshots`) from every data root that exists: date, size, pixel size and, when the picture carries them (h2:map, h2:camera, h2:tick, h2:film text chunks), the map, camera pose, tick and film. `search`, `sort` and `root` as films.list",
    r#"{"search?":"string","sort?":"newest|oldest|largest|longest|map","root?":"string (a data root)"}"#,
    r#"{"roots":"[string]","screenshots":"[{kind:screenshot,path,root,bytes,taken_ms,date,width,height,map,camera:{position,yaw,pitch,fov}|null,tick,film}]"}"#,
    "{}",
);

const FILM_OPEN: MethodDef = def(
    m::FILM_OPEN,
    "Open a film in the player and replay it in Studio's one game session: `h2 theater play <film> --editor`, the film's game on its map from its first tick, its picture in the Game view. Set replace to true to stop a game Studio started. Disconnect from an external game first. Answers at once; the player's phase goes starting, then playing once the game answers theater.state (read it with film.control op=state). Needs the editor window or h2-editor --serve",
    r#"{"path":"string (a .h2film)","replace?":"boolean, allow replacing the current Studio game"}"#,
    r#"{"film":"string","phase":"starting|playing|idle|{ended}","tick":"integer","length_ticks":"integer","paused":"boolean|null","speed":"number|null","camera":"string|null","camera_player":"string|null","seeking":"{target,progress,line}|null","note":"string|null","last_shot":"string|null"}"#,
    r#"{"path":"$DATA/films/auto-1765000000.h2film"}"#,
);

const FILM_CONTROL: MethodDef = def(
    m::FILM_CONTROL,
    "Drive the open film. `op`: play, pause, seek (`tick`, or `seconds` from the start), speed (`speed` 0.25 to 8), step (`ticks`, default 1, pausing first), camera (`mode` free|follow|first-person, `player` by name; free takes `look` [yaw,pitch] radians and `movement` [strafe,forward,rise] world units), screenshot (saved under <data root>/films/screenshots with the map, camera, tick and film written into it), state (no call: the player's last read) or close (ends the session). Seeking back restarts the film's game and runs forward to the tick: `seeking` says so with its progress. Answers with the player as film.open does",
    r#"{"op":"play|pause|seek|speed|step|camera|screenshot|state|close","tick?":"integer","seconds?":"number","speed?":"number","ticks?":"integer","mode?":"free|follow|first-person","player?":"string","look?":"[number,number]","movement?":"[number,number,number]"}"#,
    r#"{"film":"string","phase":"string|object","tick":"integer","length_ticks":"integer","paused":"boolean|null","speed":"number|null","camera":"string|null","seeking":"object|null","note":"string|null","last_shot":"string|null"}"#,
    r#"{"op":"seek","seconds":30}"#,
);

/// The provider.
pub struct Films;

impl Provider for Films {
    fn methods(&self) -> Vec<MethodDef> {
        vec![FILMS_LIST, SCREENSHOTS_LIST, FILM_OPEN, FILM_CONTROL]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::FILMS_LIST => list(app, &p, Kind::Films),
            m::SCREENSHOTS_LIST => list(app, &p, Kind::Shots),
            m::FILM_OPEN => open(app, &p),
            m::FILM_CONTROL => control(app, &p),
            _ => return None,
        })
    }
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}
fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}

fn list(app: &mut App, p: &P, kind: Kind) -> Reply {
    let sort = match p.opt_str("sort")? {
        Some(s) => Sort::parse(s).ok_or_else(|| invalid(format!("sort {s:?}: newest, oldest, largest, longest or map")))?,
        None => Sort::Newest,
    };
    let search = p.opt_str("search")?.unwrap_or("").to_owned();
    // A named root is read alone and left out of the browser.
    let mut doc = films::Films::default();
    let docs = match p.opt_str("root")? {
        Some(root) => {
            let root = PathBuf::from(root);
            if !root.is_dir() {
                return Err(invalid(format!("{} is not a folder", root.display())));
            }
            doc.take(films::scan(&[root]));
            &mut doc
        }
        None => {
            let root = app.data_root();
            app.films.rescan_now(&root);
            &mut app.films
        }
    };
    let (keep_search, keep_sort, keep_kind) = (std::mem::take(&mut docs.search), docs.sort, docs.kind);
    docs.search = search;
    docs.sort = sort;
    docs.kind = kind;
    let rows: Vec<Value> = docs
        .items()
        .into_iter()
        .map(|i| match i {
            Item::Film(f) => f.json(),
            Item::Shot(s) => s.json(),
        })
        .collect();
    let roots: Vec<String> = docs.roots.iter().map(|r| r.display().to_string()).collect();
    docs.search = keep_search;
    docs.sort = keep_sort;
    docs.kind = keep_kind;
    let key = if kind == Kind::Films { "films" } else { "screenshots" };
    Ok(json!({ "roots": roots, key: rows }))
}

fn open(app: &mut App, p: &P) -> Reply {
    let path = PathBuf::from(p.str("path")?);
    if !path.is_file() {
        return Err(invalid(format!("{} is not a file", path.display())));
    }
    if path.extension().and_then(|e| e.to_str()) != Some("h2film") {
        return Err(invalid(format!("{} is not a .h2film", path.display())));
    }
    let row = films::read_film(&path, path.parent().and_then(|d| d.parent()).unwrap_or(&path));
    if let Some(why) = row.problem {
        return Err(invalid(format!("{}: {why}", path.display())));
    }
    if let Some(why) = row.retired {
        return Err(refused(format!("{}: {why}", path.display())));
    }
    super::game_link::need_window(app)?;
    let replace = p.bool("replace")?;
    let session = app.film_replacement().map_err(refused)?;
    if session.is_some() && !replace {
        return Err(refused("Watching this film would stop Studio’s running game. Set replace to true to continue."));
    }
    app.request_film(&path, session);
    Ok(app.films.player.json())
}

fn control(app: &mut App, p: &P) -> Reply {
    let op = p.str("op")?;
    let player = &app.films.player;
    if op == "state" {
        return Ok(player.json());
    }
    if player.film.is_none() {
        return Err(refused("no film is open: film.open one first"));
    }
    let tps = f64::from(player.tps().max(1));
    let (_, length) = player.position();
    let op = match op {
        "play" => FilmOp::Play,
        "pause" => FilmOp::Pause,
        "close" => FilmOp::Close,
        "screenshot" => FilmOp::Screenshot,
        "seek" => {
            let tick = match (p.opt_u64("tick")?, opt_f64(p, "seconds")?) {
                (Some(t), _) => t,
                (None, Some(s)) if s >= 0.0 => (s * tps).round() as u64,
                (None, Some(s)) => return Err(invalid(format!("seconds {s}: not before the start"))),
                (None, None) => return Err(invalid("seek takes tick or seconds")),
            };
            FilmOp::Seek(tick.min(length))
        }
        "speed" => {
            let speed = opt_f64(p, "speed")?.ok_or_else(|| invalid("speed takes speed"))?;
            if !agent_proto::theater::SPEED_RANGE.contains(&speed) {
                return Err(invalid(format!("speed {speed}: 0.25 to 8")));
            }
            FilmOp::Speed(speed)
        }
        "step" => FilmOp::Step(p.opt_u64("ticks")?.unwrap_or(1).max(1)),
        "camera" => FilmOp::Camera(camera(p)?),
        other => {
            return Err(invalid(format!(
                "op {other:?}: play, pause, seek, speed, step, camera, screenshot, state or close"
            )));
        }
    };
    if op != FilmOp::Close {
        if !matches!(app.films.player.phase, Phase::Starting | Phase::Playing) {
            return Err(refused("the film is not playing: film.open it again"));
        }
        super::game_link::need_window(app)?;
    }
    app.film_op(op);
    Ok(app.films.player.json())
}

fn opt_f64(p: &P, k: &str) -> Result<Option<f64>, RpcError> {
    match p.0.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|f| f.is_finite()).map(Some).ok_or_else(|| invalid(format!("{k}: a number"))),
    }
}

fn floats<const N: usize>(p: &P, k: &str) -> Result<[f32; N], RpcError> {
    let Some(v) = p.0.get(k).filter(|v| !v.is_null()) else { return Ok([0.0; N]) };
    let list: Vec<f32> = serde_json::from_value(v.clone()).map_err(|_| invalid(format!("{k}: {N} numbers")))?;
    list.try_into().map_err(|_| invalid(format!("{k}: {N} numbers")))
}

fn camera(p: &P) -> Result<CameraRequest, RpcError> {
    let mode = match p.str("mode")? {
        "free" => CameraMode::Free,
        "follow" => CameraMode::Follow,
        "first-person" | "first_person" => CameraMode::FirstPerson,
        other => return Err(invalid(format!("mode {other:?}: free, follow or first-person"))),
    };
    let player = p.opt_str("player")?.map(str::to_owned);
    if mode != CameraMode::Free && player.is_none() {
        return Err(invalid("follow and first-person name a player"));
    }
    Ok(CameraRequest { mode, player, look: floats(p, "look")?, movement: floats(p, "movement")? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;

    fn root() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("films")).unwrap();
        std::fs::create_dir_all(dir.path().join("screenshots")).unwrap();
        dir
    }

    #[test]
    fn the_lists_read_a_named_root_and_take_their_sort() {
        let dir = root();
        crate::app::films::tests::write_film(&dir.path().join("films/a.h2film"), "lockout", 3_000);
        crate::app::films::tests::write_png(&dir.path().join("screenshots/h2-1765000000000000000.png"), 4, 2, &[]);
        let mut app = App::default();
        let mut api = Api::new();
        let root = dir.path().display().to_string();
        let films = api.call(&mut app, m::FILMS_LIST, json!({"root": root, "sort": "longest"})).unwrap();
        assert_eq!(films["films"].as_array().unwrap().len(), 1);
        assert_eq!(films["films"][0]["map"], "lockout");
        assert_eq!(films["films"][0]["length_ticks"], 3_000);
        let shots = api.call(&mut app, m::SCREENSHOTS_LIST, json!({"root": root})).unwrap();
        assert_eq!(shots["screenshots"].as_array().unwrap().len(), 1);
        assert_eq!(shots["screenshots"][0]["width"], 4);
        let bad = api.call(&mut app, m::FILMS_LIST, json!({"root": root, "sort": "colour"})).unwrap_err();
        assert_eq!(bad.code, code::INVALID_PARAMS);
    }

    #[test]
    fn film_open_checks_the_file_then_needs_the_window() {
        let dir = root();
        let film = dir.path().join("films/a.h2film");
        crate::app::films::tests::write_film(&film, "lockout", 300);
        let mut app = App::default();
        let mut api = Api::new();
        let gone = api.call(&mut app, m::FILM_OPEN, json!({"path": dir.path().join("films/none.h2film")})).unwrap_err();
        assert_eq!(gone.code, code::INVALID_PARAMS);
        let headless = api.call(&mut app, m::FILM_OPEN, json!({"path": film})).unwrap_err();
        assert_eq!(headless.code, code::REFUSED, "{}", headless.message);
        assert!(app.films.player.film.is_none());
    }

    #[test]
    fn film_open_needs_explicit_replacement_of_a_studio_game() {
        let dir = root();
        let path = dir.path().join("films/a.h2film");
        crate::app::films::tests::write_film(&path, "lockout", 300);
        let mut app = App::default();
        app.pairing.published = Some(json!({"state":"connected"}));
        app.pairing.link = Some(std::sync::Arc::new(crate::play::Play::new().link_view(&app)));
        app.pairing.resolver.begin(
            crate::play::session::Origin::Launched,
            agent_proto::Endpoint::Unix(dir.path().join("game.sock")),
            Some(42),
        ).unwrap();
        let mut api = Api::new();
        let err = api.call(&mut app, m::FILM_OPEN, json!({"path":path})).unwrap_err();
        assert_eq!(err.code, code::REFUSED);
        assert!(err.message.contains("replace"));
        assert!(app.pairing.requests.is_empty());
        assert!(app.films.confirm_watch.is_none());
        let state = api.call(&mut app, m::FILM_OPEN, json!({"path":path,"replace":true})).unwrap();
        assert_eq!(state["phase"], "starting");
        assert_eq!(app.pairing.requests.len(), 1);
    }

    #[test]
    fn film_control_reads_its_ops_and_refuses_without_a_film() {
        let mut app = App::default();
        let mut api = Api::new();
        let state = api.call(&mut app, m::FILM_CONTROL, json!({"op": "state"})).unwrap();
        assert_eq!(state["phase"], "idle");
        let none = api.call(&mut app, m::FILM_CONTROL, json!({"op": "play"})).unwrap_err();
        assert_eq!(none.code, code::REFUSED);
        // A film open but not playing: ops are read, then refused.
        let dir = root();
        let film = dir.path().join("films/a.h2film");
        crate::app::films::tests::write_film(&film, "lockout", 300);
        app.films.player.film = Some(films::read_film(&film, dir.path()));
        for (params, code_wanted) in [
            (json!({"op": "speed", "speed": 9}), code::INVALID_PARAMS),
            (json!({"op": "seek"}), code::INVALID_PARAMS),
            (json!({"op": "camera", "mode": "follow"}), code::INVALID_PARAMS),
            (json!({"op": "camera", "mode": "orbit"}), code::INVALID_PARAMS),
            (json!({"op": "jump"}), code::INVALID_PARAMS),
            (json!({"op": "seek", "seconds": 5}), code::REFUSED),
        ] {
            let e = api.call(&mut app, m::FILM_CONTROL, params.clone()).unwrap_err();
            assert_eq!(e.code, code_wanted, "{params}: {}", e.message);
        }
        assert!(app.pairing.requests.is_empty());
        // Close needs no game: it ends whatever is left.
        api.call(&mut app, m::FILM_CONTROL, json!({"op": "close"})).unwrap();
        assert_eq!(app.pairing.requests.len(), 1);
    }

    #[test]
    fn a_free_camera_takes_its_look_and_movement() {
        let v = json!({"mode": "free", "look": [0.1, -0.2], "movement": [1, 2, 3]});
        let c = camera(&P(&v)).unwrap();
        assert_eq!(c.mode, CameraMode::Free);
        assert_eq!(c.look, [0.1, -0.2]);
        assert_eq!(c.movement, [1.0, 2.0, 3.0]);
        let bad = json!({"mode": "free", "look": [1]});
        assert!(camera(&P(&bad)).is_err());
        let follow = json!({"mode": "first-person", "player": "Chief"});
        assert_eq!(camera(&P(&follow)).unwrap().player.as_deref(), Some("Chief"));
    }
}
