//! `imports.*`: the Imports view as socket calls (docs/apps/studio/imports.md):
//! which Halo 1 and Halo 3 maps are converted, converting, failed or stale,
//! their gaps and the conversion's log, and the actions the view has
//! (convert, convert again, open). The window runs the same `App` functions
//! (`app::imports`).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::imports::{self, LOG_LINES};

pub struct ImportsApi;

const STATES: [&str; 6] = ["converted", "converting", "failed", "stale", "not_converted", "problem"];

impl Provider for ImportsApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::IMPORTS_LIST,
                "The Imports tab (docs/apps/studio/imports.md): per game (`halo1`, `halo3`) the maps of the disc folder's sources and of the tag store, each with its `title` (the game's name), `group` (campaign, multiplayer or other), `state` (`converted`, `converting`: its source's install runs, `failed`: errors and no level entry, `stale`: converted but its source is out of date, `not_converted`), the source that holds it, its `gaps` (named errors, losses and refused closures; `errors` and `losses` list the first 8, or all with `all`) and `gap_groups` (`{kind, severity: error|left_out, count}` by tag kind), then the game's `converter` version, when the last import ended (`last_import_ms`, Unix ms), its log file, `counts` (states, `with_gaps` and `gaps: {errors, refused, left_out}` summed over the maps) and one source per kind with its true `state` (`converted`, `partial`, `stale`, `converting`, `not_converted`: from what the store holds of its `maps`, `converted` of them), the installer's own `install` state and the running install's job and progress. Read from the store's files (`errors.txt`, `losses.txt`, `levels/`, `converter`, `import.log`), so a conversion `h2 import` ran shows too. `game` one game; `state` one of converted, converting, failed, stale, not_converted or `problem` (anything not converted, or with errors or refused tags: not a map that only left things out); `query` words in the map's stem; `refresh` reads the files again at once",
                r#"{"game?":"halo1|halo3","state?":"string","query?":"string","all?":"boolean","refresh?":"boolean"}"#,
                r#"{"open":"boolean","folder":"string|null","scanning":"boolean","converting":"{source,job,done,total,line}|null","last_install":"{source,ok,error}|null","games":"[{game,label,converter,last_import_ms,log,counts,sources:[{id,kind,label,state,install,maps,converted,job,progress}],maps:[{game,map,title,group,state,source,kind,gaps,errors,error_count,losses,loss_count,refused,error,gap_groups}]}]"}"#,
                r#"{"state":"problem"}"#,
            ),
            def(
                m::IMPORTS_LOG,
                "A game's last import log (`<data>/tags/<game>/import.log`): the last `lines` (default 200) of it, or with `map` the lines under that map's `== <stem> ==`. Answers `exists` false and no lines when no conversion has run under the data root",
                r#"{"game":"halo1|halo3","map?":"string","lines?":"integer"}"#,
                r#"{"game":"string","path":"string","exists":"boolean","map":"string|null","lines":"[string]","total":"integer"}"#,
                r#"{"game":"halo3","lines":50}"#,
            ),
            def(
                m::IMPORTS_CONVERT,
                "Convert (or with `force` convert again) the source that holds `map` of `game`, or the source named `source` (a content.sources id or kind), or with neither the game's first source that is not up to date: the background job install-content, answered at once with its id (job.log has its lines, imports.list its progress). One conversion converts every map of its source that is new or stale; `force` converts them all again. REFUSED while another install runs, for a source up to date without `force`, or when the disc folder holds no source of the game",
                r#"{"game":"halo1|halo3","map?":"string","source?":"string","force?":"boolean"}"#,
                r#"{"job":"integer","source":"string","game":"string","force":"boolean"}"#,
                r#"{"game":"halo3","force":true}"#,
            ),
            def(
                m::IMPORTS_OPEN,
                "Open a converted map of `game` from the imported tag store over the Halo 2 shared maps. REFUSED for a map that is not converted, failed or unknown",
                r#"{"game":"halo1|halo3","map":"string"}"#,
                r#"{"opened":"string","game":"string"}"#,
                r#"{"game":"halo1","map":"a10"}"#,
            ),
            def(
                m::IMPORTS_VIEW,
                "The Imports tab of the bottom drawer (Content > Imports): `open` brings it to the front or puts the drawer away, `game` picks its tab, `problems` limits its list to maps that need a look (not converted, or with errors), `query` fills its search, `map` picks the map whose gaps and log it shows, and `log` opens the selected conversion log in the detail pane. Answers the tab's state",
                r#"{"open?":"boolean","game?":"halo1|halo3|evolved","problems?":"boolean","query?":"string","map?":"string|null","log?":"boolean"}"#,
                r#"{"open":"boolean","game":"string","problems":"boolean","query":"string","map":"string|null"}"#,
                r#"{"open":true,"game":"halo3"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::IMPORTS_LIST => list(app, &p),
            m::IMPORTS_LOG => log(app, &p),
            m::IMPORTS_CONVERT => convert(app, &p),
            m::IMPORTS_OPEN => open(app, &p),
            m::IMPORTS_VIEW => view(app, &p),
            _ => return None,
        })
    }
}

fn game(p: &P) -> Result<h1_store::key::Game, agent_proto::RpcError> {
    let id = p.str("game")?;
    imports::game_named(id).ok_or_else(|| err(code::INVALID_PARAMS, format!("game: halo1 or halo3, not {id:?}")))
}

fn opt_game(p: &P) -> Result<Option<h1_store::key::Game>, agent_proto::RpcError> {
    match p.opt_str("game")? {
        None => Ok(None),
        Some(id) => imports::game_named(id)
            .map(Some)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("game: halo1 or halo3, not {id:?}"))),
    }
}

fn list(app: &mut App, p: &P) -> Reply {
    let only = opt_game(p)?;
    let state = p.opt_str("state")?;
    if let Some(s) = state
        && !STATES.contains(&s)
    {
        return Err(err(code::INVALID_PARAMS, format!("state: one of {}, not {s:?}", STATES.join(", "))));
    }
    app.poll_content();
    let query = p.opt_str("query")?.unwrap_or("");
    Ok(app.imports_json(only, state, query, p.bool("all")?, p.bool("refresh")?))
}

fn log(app: &mut App, p: &P) -> Reply {
    let game = game(p)?;
    let max = p.opt_usize("lines")?.unwrap_or(LOG_LINES).clamp(1, 5000);
    let map = p.opt_str("map")?;
    let Ok((path, text)) = app.imports_log_text(game) else {
        let path = ::content::store::tags_root(&app.data_root()).join(game.dir()).join("import.log");
        return Ok(json!({"game": imports::game_id(game), "path": path, "exists": false, "map": map, "lines": [], "total": 0}));
    };
    let lines = imports::log_lines(&text, map, max);
    Ok(json!({
        "game": imports::game_id(game), "path": path, "exists": true, "map": map,
        "total": text.lines().count(), "lines": lines,
    }))
}

fn convert(app: &mut App, p: &P) -> Reply {
    let game = game(p)?;
    let force = p.bool("force")?;
    let (job, source) = app
        .imports_convert(game, p.opt_str("source")?, p.opt_str("map")?, force)
        .map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({"job": job, "source": source, "game": imports::game_id(game), "force": force}))
}

fn open(app: &mut App, p: &P) -> Reply {
    let game = game(p)?;
    let map = p.str("map")?;
    app.imports_open(game, map).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({"opened": map.to_lowercase(), "game": imports::game_id(game)}))
}

fn view(app: &mut App, p: &P) -> Reply {
    let selected_tab = match p.opt_str("game")? {
        Some("evolved") => Some(h1_store::key::Game::ALL.len()),
        Some(id) => {
            let g = imports::game_named(id).ok_or_else(|| err(code::INVALID_PARAMS, format!("game: halo1, halo3 or evolved, not {id:?}")))?;
            Some(h1_store::key::Game::ALL.iter().position(|x| *x == g).unwrap_or(0))
        }
        None => None,
    };
    if p.opt_str("map")?.is_some() && selected_tab.unwrap_or(app.imports.tab) >= h1_store::key::Game::ALL.len() {
        return Err(err(code::REFUSED, "Campaign Evolved assets are selected in the folder inventory"));
    }
    if p.bool("log")? && selected_tab.unwrap_or(app.imports.tab) >= h1_store::key::Game::ALL.len() {
        return Err(err(code::REFUSED, "Campaign Evolved has no conversion log"));
    }
    if let Some(tab) = selected_tab {
        if tab != app.imports.tab {
            app.imports.tab = tab;
            app.imports.picked = None;
            app.imports.log = None;
        }
    }
    if p.has("open") {
        let open = p.bool("open")?;
        app.imports_show(open, None);
    }
    if p.has("problems") {
        app.imports.only_problems = p.bool("problems")?;
    }
    if let Some(q) = p.opt_str("query")? {
        app.imports.query = q.to_owned();
    }
    if let Some(v) = p.0.get("map") {
        app.imports.picked = v.as_str().map(str::to_owned);
        app.imports.log = None;
    }
    if p.bool("log")? {
        app.imports_show(true, None);
        app.show_import_log(h1_store::key::Game::ALL[app.imports.tab]);
    } else if p.has("log") {
        app.imports.log = None;
    }
    let game = h1_store::key::Game::ALL.get(app.imports.tab).map_or("evolved", |g| g.dir());
    Ok(json!({
        "open": app.imports_visible(), "game": game, "problems": app.imports.only_problems,
        "query": app.imports.query, "map": app.imports.picked,
    }))
}
