//! `map.check` and `map.export`: what a level is on the original Xbox, and
//! its file for this game or for that one (docs/apps/studio/xbox-export.md).
//! The work is the window's (`App::begin_xbox`); the calls wait for it.
use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::xbox::{Made, PlayAs, State, asset, place_word};
use ::workspace::xbox::{Fate, Unit};

pub struct XboxMap;

impl Provider for XboxMap {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::MAP_CHECK,
                "What the open level is on the original Xbox (2004), as it is open, unsaved edits too: `fits` says whether a file can be written, `rows` what stops it, what is left out, what is turned into something else and what is kept with a doubt, each with its reason and where it is (`asset`, `field`), and `gauges` the room it takes (file, tag memory, placements). Makes the whole file to say so, and writes nothing. This game's own checks are check.run and problems.list. REFUSED with no level open or one of another Halo; FAILED when the level can't be read",
                r#"{"target?":"xbox (default)"}"#,
                r#"{"target":"xbox","map":"string","fits":"boolean","of_disc":"boolean (it holds geometry of the maker's own disc, so its file goes to their own Xbox and to nobody else)","rows":"[{fate:stops|left_out|turned_into|kept,what,why,asset:string|null,field:string|null}]","gauges":"[{what,used,most,unit:bytes|count,over}]"}"#,
                r#"{"target":"xbox"}"#,
            ),
            def(
                m::MAP_EXPORT,
                "Write the open level's map file to `path`, as File > Export does: `target` `this` for this build of the game, `xbox` for Halo 2 on the original Xbox (2004), with what is ours taken out or turned into what the original has. The project is not changed. An Xbox file has `<path>.txt` beside it with all map.check says, and answers the same here. REFUSED, with nothing written, when map.check has a row that stops it, or for this game when the map holds geometry of the maker's own disc",
                r#"{"target":"this|xbox","path":"string (the .map file)"}"#,
                r#"{"target":"this|xbox","file":"string","bytes":"integer","beside":"string|null","check":"object|null (map.check's answer)"}"#,
                r#"{"target":"this","path":"$OUT/level.map"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MAP_CHECK => Some(check(app, &p)),
            m::MAP_EXPORT => Some(export(app, &p)),
            _ => None,
        }
    }
}

/// The game `key` names.
pub(super) fn game(p: &P, key: &str) -> Result<Option<PlayAs>, RpcError> {
    let read = |text| PlayAs::parse(text).ok_or_else(|| err(code::INVALID_PARAMS, format!("{key} is this or xbox")));
    p.opt_str(key)?.map(read).transpose()
}

/// Makes the file of the open level, and reads what was made.
fn made(app: &mut App) -> Result<Value, RpcError> {
    if let Some(why) = app.xbox_export_off() {
        let of = if app.session.is_open() { code::REFUSED } else { code::NO_DOCUMENT };
        return Err(err(of, why));
    }
    app.begin_xbox().map_err(|why| err(code::FAILED, why))?;
    app.wait_xbox();
    let map = app.session.map_name().unwrap_or_default().to_owned();
    match app.xbox_state() {
        State::Done(made) => Ok(told(&map, made)),
        State::Failed(why) => Err(err(code::FAILED, why)),
        State::Working => Err(err(code::FAILED, "the check did not end")),
    }
}

fn told(map: &str, made: &Made) -> Value {
    let rows = made.check.rows.iter().map(|r| {
        json!({"fate": r.fate.word(), "what": r.what, "why": r.why, "asset": asset(&r.place), "field": place_word(&r.place)})
    });
    let gauges = made.check.gauges.iter().map(|g| {
        let unit = if g.unit == Unit::Bytes { "bytes" } else { "count" };
        json!({"what": g.what, "used": g.used, "most": g.most, "unit": unit, "over": g.over()})
    });
    json!({
        "target": PlayAs::Xbox.id(),
        "map": map,
        "fits": made.check.fits(),
        "of_disc": made.of_disc,
        "rows": rows.collect::<Vec<_>>(),
        "gauges": gauges.collect::<Vec<_>>(),
    })
}

/// The file is let go of, unless the export's window is up with it.
fn done(app: &mut App) {
    if !app.xbox.asks {
        app.leave_xbox_export();
    }
}

fn check(app: &mut App, p: &P) -> Reply {
    if game(p, "target")? == Some(PlayAs::This) {
        return Err(err(code::INVALID_PARAMS, "map.check is of the original Xbox: this game's checks are check.run and problems.list"));
    }
    let said = made(app)?;
    done(app);
    Ok(said)
}

fn export(app: &mut App, p: &P) -> Reply {
    let to = game(p, "target")?.ok_or_else(|| err(code::INVALID_PARAMS, "target is this or xbox"))?;
    let path = PathBuf::from(p.str("path")?);
    if to == PlayAs::This {
        if !app.session.is_open() {
            return Err(err(code::NO_DOCUMENT, "open a level first"));
        }
        let bytes = app.export_map_now(&path).map_err(|why| err(code::REFUSED, why))?;
        return Ok(json!({"target": to.id(), "file": path.display().to_string(), "bytes": bytes, "beside": null, "check": null}));
    }
    let said = made(app)?;
    let stops: Vec<_> = match app.xbox_state() {
        State::Done(made) => made.check.of(Fate::Stops).map(|r| r.line()).collect(),
        _ => Vec::new(),
    };
    let written = if stops.is_empty() {
        app.write_xbox(&path)
    } else {
        Err(format!("the original Xbox can't have it yet: {}", stops.join("; ")))
    };
    done(app);
    let written = written.map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({
        "target": to.id(),
        "file": written.file.display().to_string(),
        "bytes": written.bytes,
        "beside": written.beside.display().to_string(),
        "check": said,
    }))
}
