//! `films.*`, `film.*` and `screenshots.list`: Films & Screenshots
//! (docs/apps/studio/films.md) over the agent API. The lists read every
//! data root that exists (`app::films::data_roots`); `film.open` plays a
//! film in Studio's one game session through the theater player, and
//! `film.control` drives it with the player's `theater.*` methods.
//! `films.page` is the Captures page's own state.
//! `films.clips.*` lists, plays, makes, renames, trims and deletes Theater's saved
//! clips (`<data root>/films/theater-clips.json`).

use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use agent_proto::theater::CameraMode;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::films::{self, CameraRequest, Clip, FilmOp, Item, Kind, Only, Phase, Sort};

const FILMS_LIST: MethodDef = def(
    m::FILMS_LIST,
    "The owner's films (`<data root>/films/*.h2film`) from every data root that exists (the active one, and `data` and `data-vr` beside it), each read from its header: map, game type, variant, start time, length in ticks and seconds, players with team and score, and size. `search` keeps rows whose map, game type, variant, player or file name holds it; `sort` orders them (newest, oldest, largest, longest, map). `map` keeps one level's, `player` those a player was in. `root` reads that data root alone",
    r#"{"search?":"string","sort?":"newest|oldest|largest|longest|map","map?":"string (a map's file, lockout)","player?":"string","root?":"string (a data root)"}"#,
    r#"{"roots":"[string]","films":"[{kind:film,path,root,id,map,game_type,variant,started_ms,date,length_ticks,ticks_per_second,length_s,players:[{name,team,score}],bytes,problem}]"}"#,
    r#"{"sort":"longest"}"#,
);

const SCREENSHOTS_LIST: MethodDef = def(
    m::SCREENSHOTS_LIST,
    "The owner's screenshots (`<data root>/screenshots/*.png` and the film player's `<data root>/films/screenshots`) from every data root that exists: date, size, pixel size and, when the picture carries them (h2:map, h2:camera, h2:tick, h2:film text chunks), the map, camera pose, tick and film. `search`, `sort`, `map` and `root` as films.list",
    r#"{"search?":"string","sort?":"newest|oldest|largest|longest|map","map?":"string (a map's file, lockout)","root?":"string (a data root)"}"#,
    r#"{"roots":"[string]","screenshots":"[{kind:screenshot,path,root,bytes,taken_ms,date,width,height,map,camera:{position,yaw,pitch,fov}|null,tick,film}]"}"#,
    "{}",
);

const FILM_OPEN: MethodDef = def(
    m::FILM_OPEN,
    "Open a film in the player and replay it in ick's one game session: `h2 theater play <film> --editor`, the film's game on its map from its first tick, its picture in the Game view. Set replace to true to stop a game ick started. Disconnect from an external game first. Answers at once; the player's phase goes starting, then playing once the game answers theater.state (read it with film.control op=state). Needs the editor window or h2studio --serve",
    r#"{"path":"string (a .h2film)","replace?":"boolean, allow replacing the current ick game"}"#,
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

const CLIPS_LIST: MethodDef = def(
    m::FILMS_CLIPS_LIST,
    "Theater's saved clips (titled tick ranges of a film, `<data root>/films/theater-clips.json`, the list Theater's Clips tab shows) from every data root that exists, each with its film resolved. A clip whose film is gone, unreadable or retired, or whose range runs past the film's end, lists with `problem`. `search` keeps clips whose title, map or film id holds it; `path` keeps one film's clips; `root` reads that data root alone",
    r#"{"search?":"string","path?":"string (a .h2film)","root?":"string (a data root)"}"#,
    r#"{"roots":"[string]","clips":"[{kind:clip,root,film,film_path,title,saved_title,from_tick,to_tick,from_s,to_s,length_s,map,problem}]","problems":"[{file,why}]"}"#,
    "{}",
);

const CLIPS_OPEN: MethodDef = def(
    m::FILMS_CLIPS_OPEN,
    "Play a saved clip: its film opens in the player as film.open does (replace to stop an ick game), seeks to the clip's in once the film answers and pauses at its out. A clip of the film already playing seeks at once. Refuses a clip with a problem. The player's `clip` says the range and whether it ended",
    r#"{"path":"string (the film)","from_tick":"integer","to_tick":"integer","replace?":"boolean"}"#,
    r#"{"film":"string","phase":"string|object","tick":"integer","clip":"{root,film,title,from_tick,to_tick,ended}|null"}"#,
    r#"{"path":"$DATA/films/auto-1765000000.h2film","from_tick":300,"to_tick":900}"#,
);

const CLIPS_ADD: MethodDef = def(
    m::FILMS_CLIPS_ADD,
    "Save a clip of a film in its data root's Theater list: `from_tick` and `to_tick` (or `from_s` and `to_s`, seconds from the start), in before out and inside the film. An empty title takes Theater's \"Clip N\". A range already saved is refused",
    r#"{"path":"string (a .h2film)","from_tick?":"integer","to_tick?":"integer","from_s?":"number","to_s?":"number","title?":"string"}"#,
    r#"{"clip":"{kind:clip,root,film,film_path,title,from_tick,to_tick,...}"}"#,
    r#"{"path":"$DATA/films/auto-1765000000.h2film","from_s":10,"to_s":30,"title":"Triple kill"}"#,
);

const CLIPS_RENAME: MethodDef = def(
    m::FILMS_CLIPS_RENAME,
    "Rename a saved clip, found by its film and range. The title is not empty",
    CLIPS_RENAME_PARAMS,
    r#"{"clip":"{kind:clip,root,film,film_path,title,from_tick,to_tick,...}"}"#,
    r#"{"path":"$DATA/films/auto-1765000000.h2film","from_tick":300,"to_tick":900,"title":"Opening"}"#,
);
const CLIPS_RENAME_PARAMS: &str = r#"{"path?":"string (the film)","root?":"string","film?":"string","from_tick":"integer","to_tick":"integer","title":"string"}"#;

const CLIPS_TRIM: MethodDef = def(
    m::FILMS_CLIPS_TRIM,
    "Give a saved clip another range of its film: `to_from_tick` and `to_to_tick` are its new in and out, in before out and inside the film. Its title stays. A range already saved is refused. Edit > Undo on the Captures page takes it back, as it does every edit of a clip",
    CLIPS_TRIM_PARAMS,
    r#"{"clip":"{kind:clip,root,film,film_path,title,from_tick,to_tick,...}"}"#,
    r#"{"path":"$DATA/films/auto-1765000000.h2film","from_tick":300,"to_tick":900,"to_from_tick":330,"to_to_tick":870}"#,
);
const CLIPS_TRIM_PARAMS: &str = r#"{"path?":"string (the film)","root?":"string","film?":"string","from_tick":"integer","to_tick":"integer","to_from_tick":"integer","to_to_tick":"integer"}"#;

const PAGE: MethodDef = def(
    m::FILMS_PAGE,
    "What the Captures page shows and has picked, after setting what is given: its `kind`, `search`, `sort`, the `map`, `player` and `root` it is narrowed to (\"\" for any), and what is picked (`pick`, by the `key` of its items). The items come in the page's order, each a row as films.list, screenshots.list and films.clips.list give it with its `key`, and `facets` counts the levels, players and folders it can be narrowed to. It reads the folders once; films.list reads them again",
    r#"{"kind?":"all|films|screenshots|clips","search?":"string","sort?":"newest|oldest|largest|longest|map","map?":"string","player?":"string","root?":"string","pick?":"[string]"}"#,
    r#"{"kind":"string","search":"string","sort":"string","only":"{map,player,root}","counts":"{all,films,screenshots,clips}","items":"[{key,kind,...}]","picked":"[string]","facets":"{maps:[{map,count}],players:[{player,count}],roots:[{root,count}]}"}"#,
    r#"{"kind":"films","sort":"longest"}"#,
);

const CLIPS_DELETE: MethodDef = def(
    m::FILMS_CLIPS_DELETE,
    "Delete a saved clip, found by its film (`path`, or `root` and `film` when the film is gone) and range. The film stays",
    CLIPS_DELETE_PARAMS,
    r#"{"deleted":"true","clips":"integer (the film's clips left)"}"#,
    r#"{"path":"$DATA/films/auto-1765000000.h2film","from_tick":300,"to_tick":900}"#,
);
const CLIPS_DELETE_PARAMS: &str = r#"{"path?":"string (the film)","root?":"string","film?":"string","from_tick":"integer","to_tick":"integer"}"#;

/// The provider.
pub struct Films;

impl Provider for Films {
    fn methods(&self) -> Vec<MethodDef> {
        vec![FILMS_LIST, SCREENSHOTS_LIST, FILM_OPEN, FILM_CONTROL, CLIPS_LIST, CLIPS_OPEN, CLIPS_ADD, CLIPS_RENAME, CLIPS_TRIM, CLIPS_DELETE, PAGE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::FILMS_LIST => list(app, &p, Kind::Films),
            m::SCREENSHOTS_LIST => list(app, &p, Kind::Shots),
            m::FILM_OPEN => open(app, &p),
            m::FILM_CONTROL => control(app, &p),
            m::FILMS_CLIPS_LIST => clips_list(app, &p),
            m::FILMS_CLIPS_OPEN => clip_open(app, &p),
            m::FILMS_CLIPS_ADD => clip_add(app, &p),
            m::FILMS_CLIPS_RENAME => clip_rename(app, &p),
            m::FILMS_CLIPS_TRIM => clip_trim(app, &p),
            m::FILMS_CLIPS_DELETE => clip_delete(app, &p),
            m::FILMS_PAGE => page(app, &p),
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

fn sort_of(p: &P) -> Result<Option<Sort>, RpcError> {
    let parse = |s| Sort::parse(s).ok_or_else(|| invalid(format!("sort {s:?}: newest, oldest, largest, longest or map")));
    p.opt_str("sort")?.map(parse).transpose()
}

fn row(item: Item<'_>) -> Value {
    match item {
        Item::Film(f) => f.json(),
        Item::Shot(s) => s.json(),
        Item::Clip(c, _) => c.json(),
    }
}

/// What tells `item` from the others: its path, or a clip's id.
fn key(item: &Item<'_>) -> String {
    match item {
        Item::Clip(c, _) => c.id(),
        item => item.path().display().to_string(),
    }
}

fn matches_key(item: &Item<'_>, want: &str) -> bool {
    match item {
        Item::Clip(clip, _) => clip.matches_id(want),
        item => {
            let path = item.path();
            path == Path::new(want) || path.to_str().is_none() && path.to_string_lossy() == want
        }
    }
}

/// `name` as it is given: `None` when it is not, `Some(None)` for any.
fn narrowed(p: &P, name: &str) -> Result<Option<Option<String>>, RpcError> {
    Ok(p.opt_str(name)?.map(|s| (!s.is_empty()).then(|| s.to_owned())))
}

fn page(app: &mut App, p: &P) -> Reply {
    if !app.films.scanned {
        let root = app.data_root();
        app.films.rescan_now(&root);
    }
    let films = &mut app.films;
    if let Some(kind) = p.opt_str("kind")? {
        let named = Kind::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(kind));
        films.kind = named.ok_or_else(|| invalid(format!("kind {kind:?}: all, films, screenshots or clips")))?;
    }
    if let Some(sort) = sort_of(p)? {
        films.sort = sort;
    }
    if let Some(search) = p.opt_str("search")? {
        films.search = search.to_owned();
    }
    if let Some(map) = narrowed(p, "map")? {
        films.only.map = map;
    }
    if let Some(player) = narrowed(p, "player")? {
        films.only.player = player;
    }
    if let Some(root) = narrowed(p, "root")? {
        films.only.root = root.map(PathBuf::from);
    }
    if let Some(pick) = p.0.get("pick").filter(|v| !v.is_null()) {
        let asked = pick.as_array().ok_or_else(|| invalid("pick is a list of keys"))?;
        let there = films.items();
        let mut keys = Vec::new();
        for want in asked {
            let want = want.as_str().ok_or_else(|| invalid("pick is a list of keys"))?;
            let found = there.iter().find(|item| matches_key(item, want)).ok_or_else(|| invalid(format!("the page shows no {want}")))?;
            keys.push(found.key());
        }
        films.pick(None);
        for key in keys {
            if !films.is_picked(&key) {
                films.pick_also(key);
            }
        }
    }
    let films = &app.films;
    let mut items = Vec::new();
    let mut picked = Vec::new();
    for item in films.items() {
        let key = key(&item);
        if films.is_picked(&item.key()) {
            picked.push(key.clone());
        }
        let mut row = row(item);
        row["key"] = json!(key);
        items.push(row);
    }
    let facets = films.facets();
    let [all, only_films, shots] = films.counts();
    Ok(json!({
        "kind": films.kind.name().to_lowercase(),
        "search": films.search,
        "sort": films.sort.id(),
        "only": {"map": films.only.map, "player": films.only.player, "root": films.only.root.as_ref().map(|r| r.display().to_string())},
        "counts": {"all": all, "films": only_films, "screenshots": shots, "clips": films.count(Kind::Clips)},
        "items": items,
        "picked": picked,
        "facets": {
            "maps": facets.maps.iter().map(|(m, n)| json!({"map": m, "count": n})).collect::<Vec<_>>(),
            "players": facets.players.iter().map(|(p, n)| json!({"player": p, "count": n})).collect::<Vec<_>>(),
            "roots": facets.roots.iter().map(|(r, n)| json!({"root": r.display().to_string(), "count": n})).collect::<Vec<_>>(),
        },
    }))
}

fn list(app: &mut App, p: &P, kind: Kind) -> Reply {
    let sort = sort_of(p)?.unwrap_or_default();
    let only = Only { map: narrowed(p, "map")?.flatten(), player: narrowed(p, "player")?.flatten(), root: None };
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
    let keep_only = std::mem::replace(&mut docs.only, only);
    docs.search = search;
    docs.sort = sort;
    docs.kind = kind;
    let rows: Vec<Value> = docs.items().into_iter().map(row).collect();
    let roots: Vec<String> = docs.roots.iter().map(|r| r.display().to_string()).collect();
    docs.search = keep_search;
    docs.sort = keep_sort;
    docs.kind = keep_kind;
    docs.only = keep_only;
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
        return Err(refused("Watching this film would stop ick’s running game. Set replace to true to continue."));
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

/// The film file `path` names: a `.h2film` that is there, read.
fn film_at(app: &App, path: &str) -> Result<films::FilmRow, RpcError> {
    let path = PathBuf::from(path);
    if !path.is_file() {
        return Err(invalid(format!("{} is not a file", path.display())));
    }
    if path.extension().and_then(|e| e.to_str()) != Some("h2film") {
        return Err(invalid(format!("{} is not a .h2film", path.display())));
    }
    Ok(app.films.film(&path).cloned().unwrap_or_else(|| {
        films::read_film(&path, path.parent().and_then(|d| d.parent()).unwrap_or(&path))
    }))
}

/// A clip's identity: its data root and its film and range. `path` names
/// the film; `root` and `film` name a clip whose film is gone.
fn clip_key(app: &App, p: &P) -> Result<(PathBuf, Clip), RpcError> {
    let (from_tick, to_tick) = (p.u64("from_tick")?, p.u64("to_tick")?);
    let (root, film) = match p.opt_str("path")? {
        Some(path) => {
            let row = film_at(app, path)?;
            (row.root, row.id)
        }
        None => match (p.opt_str("root")?, p.opt_str("film")?) {
            (Some(root), Some(film)) => (PathBuf::from(root), film.to_owned()),
            _ => return Err(invalid("a clip is named by path, or by root and film, with from_tick and to_tick")),
        },
    };
    Ok((root, Clip { film, from_tick, to_tick, title: String::new() }))
}

/// A tick given as `<name>_tick`, or as `<name>_s` seconds at `tps`.
fn tick_of(p: &P, name: &str, tps: u16) -> Result<u64, RpcError> {
    if let Some(t) = p.opt_u64(&format!("{name}_tick"))? {
        return Ok(t);
    }
    match opt_f64(p, &format!("{name}_s"))? {
        Some(s) if s >= 0.0 => Ok((s * f64::from(tps.max(1))).round() as u64),
        Some(s) => Err(invalid(format!("{name}_s {s}: not before the start"))),
        None => Err(invalid(format!("{name}_tick or {name}_s is needed"))),
    }
}

fn clips_list(app: &mut App, p: &P) -> Reply {
    let search = p.opt_str("search")?.unwrap_or("").to_owned();
    let film = p.opt_str("path")?.map(PathBuf::from);
    let mut doc = films::Films::default();
    let docs = match p.opt_str("root")? {
        Some(root) => {
            let root = PathBuf::from(root);
            if !root.is_dir() {
                return Err(invalid(format!("{} is not a folder", root.display())));
            }
            doc.take(films::scan(&[root]));
            &doc
        }
        None => {
            let root = app.data_root();
            app.films.rescan_now(&root);
            &app.films
        }
    };
    let clips: Vec<Value> = docs
        .find_clips(&search)
        .into_iter()
        .filter(|c| film.as_ref().is_none_or(|f| c.film_path.as_ref() == Some(f)))
        .map(films::ClipRow::json)
        .collect();
    let roots: Vec<String> = docs.roots.iter().map(|r| r.display().to_string()).collect();
    let problems: Vec<Value> = docs
        .clip_problems
        .iter()
        .map(|(file, why)| json!({"file": file.display().to_string(), "why": why}))
        .collect();
    Ok(json!({"roots": roots, "clips": clips, "problems": problems}))
}

fn clip_open(app: &mut App, p: &P) -> Reply {
    let row = film_at(app, p.str("path")?)?;
    let key = Clip { film: row.id.clone(), from_tick: p.u64("from_tick")?, to_tick: p.u64("to_tick")?, title: String::new() };
    // The film's own root list, read now: the clip need not be under the
    // active data root.
    let saved = boot::theater_ui::adapter::load_clips(&films::clips_file(&row.root)).map_err(|e| err(code::FAILED, e))?;
    let clip = films::resolve_clips(&row.root, saved, std::slice::from_ref(&row))
        .into_iter()
        .find(|c| c.clip.same_range(&key))
        .ok_or_else(|| invalid(format!("{} has no clip from tick {} to {}", row.path.display(), key.from_tick, key.to_tick)))?;
    if let Some(why) = &clip.problem {
        return Err(refused(why.clone()));
    }
    super::game_link::need_window(app)?;
    let replace = p.bool("replace")?;
    let session = app.film_replacement().map_err(refused)?;
    if session.is_some() && !replace {
        return Err(refused("Watching this clip would stop ick’s running game. Set replace to true to continue."));
    }
    app.request_clip(&clip, session).map_err(refused)?;
    Ok(app.films.player.json())
}

fn clip_add(app: &mut App, p: &P) -> Reply {
    let row = film_at(app, p.str("path")?)?;
    let from = tick_of(p, "from", row.tps)?;
    let to = tick_of(p, "to", row.tps)?;
    let title = p.opt_str("title")?;
    let clip = app.films.add_clip(&row.path, from, to, title).map_err(refused)?;
    Ok(json!({"clip": clip.json()}))
}

fn clip_rename(app: &mut App, p: &P) -> Reply {
    let (root, key) = clip_key(app, p)?;
    let title = p.str("title")?;
    if title.trim().is_empty() {
        return Err(invalid("title: not empty"));
    }
    let clip = app.films.rename_clip(&root, &key, title).map_err(refused)?;
    Ok(json!({"clip": clip.json()}))
}

fn clip_trim(app: &mut App, p: &P) -> Reply {
    let (root, key) = clip_key(app, p)?;
    let (from, to) = (p.u64("to_from_tick")?, p.u64("to_to_tick")?);
    let length = match p.opt_str("path")? {
        Some(path) => film_at(app, path)?.length_ticks,
        None => 0,
    };
    if let Some(why) = films::range_problem(from, to, length) {
        return Err(refused(why));
    }
    app.films.reload_clips(&root);
    let clip = app.films.trim_clip(&root, &key, from, to).map_err(refused)?;
    Ok(json!({"clip": clip.json()}))
}

fn clip_delete(app: &mut App, p: &P) -> Reply {
    let (root, key) = clip_key(app, p)?;
    app.films.delete_clip(&root, &key).map_err(refused)?;
    let left = app.films.clips.iter().filter(|c| c.root == root && c.clip.film == key.film).count();
    Ok(json!({"deleted": true, "clips": left}))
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
    fn clips_are_made_listed_renamed_and_deleted_in_theaters_list() {
        let dir = root();
        let film = dir.path().join("films/a.h2film");
        crate::app::films::tests::write_film(&film, "lockout", 3_000);
        let mut app = App::default();
        let mut api = Api::new();
        let root = dir.path().display().to_string();
        let made = api.call(&mut app, m::FILMS_CLIPS_ADD, json!({"path": film, "from_s": 10, "to_s": 30})).unwrap();
        assert_eq!(made["clip"]["title"], "Clip 1");
        assert_eq!(made["clip"]["from_tick"], 300);
        assert_eq!(made["clip"]["to_tick"], 900);
        let again = api.call(&mut app, m::FILMS_CLIPS_ADD, json!({"path": film, "from_tick": 300, "to_tick": 900})).unwrap_err();
        assert_eq!(again.code, code::REFUSED, "{}", again.message);
        let past = api.call(&mut app, m::FILMS_CLIPS_ADD, json!({"path": film, "from_tick": 10, "to_tick": 3_001})).unwrap_err();
        assert_eq!(past.code, code::REFUSED, "{}", past.message);
        let none = api.call(&mut app, m::FILMS_CLIPS_ADD, json!({"path": film, "from_tick": 10})).unwrap_err();
        assert_eq!(none.code, code::INVALID_PARAMS);
        api.call(&mut app, m::FILMS_CLIPS_ADD, json!({"path": film, "from_tick": 1_200, "to_tick": 1_500, "title": "Flag run"})).unwrap();
        let list = api.call(&mut app, m::FILMS_CLIPS_LIST, json!({"root": root})).unwrap();
        assert_eq!(list["clips"].as_array().unwrap().len(), 2);
        assert_eq!(Path::new(list["clips"][0]["film_path"].as_str().unwrap()), film);
        let found = api.call(&mut app, m::FILMS_CLIPS_LIST, json!({"root": root, "search": "flag"})).unwrap();
        assert_eq!(found["clips"].as_array().unwrap().len(), 1);
        let renamed = api
            .call(&mut app, m::FILMS_CLIPS_RENAME, json!({"path": film, "from_tick": 300, "to_tick": 900, "title": "Opening"}))
            .unwrap();
        assert_eq!(renamed["clip"]["title"], "Opening");
        let missing = api
            .call(&mut app, m::FILMS_CLIPS_RENAME, json!({"path": film, "from_tick": 1, "to_tick": 2, "title": "x"}))
            .unwrap_err();
        assert_eq!(missing.code, code::REFUSED);
        let trim = |to: [u64; 2]| json!({"path": film, "from_tick": 1_200, "to_tick": 1_500, "to_from_tick": to[0], "to_to_tick": to[1]});
        for bad in [[300, 900], [900, 900], [2_000, 3_001]] {
            assert_eq!(api.call(&mut app, m::FILMS_CLIPS_TRIM, trim(bad)).unwrap_err().code, code::REFUSED, "{bad:?}");
        }
        let trimmed = api.call(&mut app, m::FILMS_CLIPS_TRIM, trim([1_230, 1_470])).unwrap();
        assert_eq!((&trimmed["clip"]["from_tick"], &trimmed["clip"]["to_tick"]), (&json!(1_230), &json!(1_470)));
        assert_eq!(trimmed["clip"]["title"], "Flag run");
        // Opening needs the window; a range that is not a clip is refused first.
        let not_clip = api.call(&mut app, m::FILMS_CLIPS_OPEN, json!({"path": film, "from_tick": 1, "to_tick": 2})).unwrap_err();
        assert_eq!(not_clip.code, code::INVALID_PARAMS);
        let headless = api.call(&mut app, m::FILMS_CLIPS_OPEN, json!({"path": film, "from_tick": 300, "to_tick": 900})).unwrap_err();
        assert_eq!(headless.code, code::REFUSED, "{}", headless.message);
        assert!(app.pairing.requests.is_empty());
        // A clip is deleted by its film's id when the film file is gone.
        std::fs::remove_file(&film).unwrap();
        let gone = api.call(&mut app, m::FILMS_CLIPS_LIST, json!({"root": root})).unwrap();
        assert!(gone["clips"][0]["problem"].as_str().unwrap().contains("not in"));
        let deleted = api
            .call(&mut app, m::FILMS_CLIPS_DELETE, json!({"root": root, "film": "a", "from_tick": 300, "to_tick": 900}))
            .unwrap();
        assert_eq!(deleted["deleted"], true);
        let left = api.call(&mut app, m::FILMS_CLIPS_LIST, json!({"root": root})).unwrap();
        assert_eq!(left["clips"].as_array().unwrap().len(), 1);
        assert_eq!(left["clips"][0]["title"], "Flag run");
    }

    /// The page's own state, set and read as a person's clicks do.
    #[test]
    fn the_page_is_narrowed_and_picked_from_by_calls() {
        let dir = root();
        for (name, map) in [("a", "lockout"), ("b", "midship"), ("c", "midship")] {
            crate::app::films::tests::write_film(&dir.path().join(format!("films/{name}.h2film")), map, 3_000);
        }
        let film = dir.path().join("films/b.h2film");
        let mut app = App::default();
        app.films.rescan_now(dir.path());
        app.films.add_clip(&film, 300, 900, Some("Flag run")).unwrap();
        let mut api = Api::new();
        let all = api.call(&mut app, m::FILMS_PAGE, json!({})).unwrap();
        assert_eq!(all["counts"], json!({"all": 3, "films": 3, "screenshots": 0, "clips": 1}));
        assert_eq!(all["facets"]["maps"], json!([{"map": "lockout", "count": 1}, {"map": "midship", "count": 2}]));
        let some = api.call(&mut app, m::FILMS_PAGE, json!({"map": "midship", "pick": [film]})).unwrap();
        assert_eq!(some["items"].as_array().unwrap().len(), 2);
        let film_key = some["picked"][0].as_str().unwrap();
        assert_eq!(Path::new(film_key), film);
        assert_eq!(some["picked"], json!([film_key]));
        assert!(some["items"].as_array().unwrap().iter().any(|row| row["key"] == film_key));
        assert_eq!(some["facets"], all["facets"], "it says what else there is");
        let clip = format!("clip:300-900:{}", film.display());
        let clips = api.call(&mut app, m::FILMS_PAGE, json!({"kind": "clips", "pick": [clip]})).unwrap();
        let clip_key = format!("clip:300-900:{film_key}");
        assert_eq!(clips["items"][0]["key"], clip_key);
        assert_eq!(clips["picked"], json!([clip_key]));
        let any = api.call(&mut app, m::FILMS_PAGE, json!({"kind": "all", "map": "", "player": "Nobody"})).unwrap();
        assert!(any["items"].as_array().unwrap().is_empty());
        for bad in [json!({"kind": "songs"}), json!({"pick": ["none"]}), json!({"sort": "colour"})] {
            assert_eq!(api.call(&mut app, m::FILMS_PAGE, bad).unwrap_err().code, code::INVALID_PARAMS);
        }
        let player = json!({"root": dir.path(), "map": "midship", "player": "Chief"});
        assert_eq!(api.call(&mut app, m::FILMS_LIST, player).unwrap()["films"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_clip_opens_its_film_with_the_range_in_a_window() {
        let dir = root();
        let film = dir.path().join("films/a.h2film");
        crate::app::films::tests::write_film(&film, "lockout", 3_000);
        let mut app = App::default();
        app.pairing.published = Some(json!({"state":"connected"}));
        app.pairing.link = Some(std::sync::Arc::new(crate::play::Play::new().link_view(&app)));
        let mut api = Api::new();
        api.call(&mut app, m::FILMS_CLIPS_ADD, json!({"path": film, "from_tick": 300, "to_tick": 900})).unwrap();
        let state = api.call(&mut app, m::FILMS_CLIPS_OPEN, json!({"path": film, "from_tick": 300, "to_tick": 900})).unwrap();
        assert_eq!(state["phase"], "starting");
        assert_eq!(state["clip"]["from_tick"], 300);
        assert_eq!(state["clip"]["to_tick"], 900);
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
