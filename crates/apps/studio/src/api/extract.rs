//! `extract.plan` and `extract.run`: the Extract tool as socket calls
//! (docs/apps/studio/extract.md), over the window's own functions
//! (`app::extract`).
use std::path::PathBuf;

use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::extract::{Item, Kind, Options};

pub struct ExtractApi;

macro_rules! pick {
    () => {
        r#""tags?":"[string|integer] (names as the Tags tool writes them, group:path, or ids)","query?":"string (words of the path: a folder is its words)","kinds?":"[sound|model|bitmap|structure|strings|scenario]","out?":"string (a folder; default <data>/extract/<map>)","options?":"{flac?,sound_json?,obj?,variants?:all|[name],variant_files?:nodes|separate,regions?:all|[name],permutations?:variant|each|[name],lods?:finest|all,materials?,skeleton?,markers?,animations?:false|all|[name],collision?,physics?,up?:y|z,units?:metres|world,cube?:faces|cross,dds?,strings?:json|csv}""#
    };
}

impl Provider for ExtractApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::EXTRACT_PLAN,
                "What Extract would write for tags of the map in front (the open level, or the map the Tags tool browses), writing nothing: per tag its kind and the files it would write under `out`, and notes on what it leaves out. Pick by `tags`, or by `query` and `kinds` over every tag Extract writes (snd!, mode/hlmt and the objects, bitm, sbsp, unic, scnr). Tags of other groups are listed in `skipped` with why. `options` as docs/apps/studio/extract.md lists them; an unknown key is INVALID_PARAMS naming the keys",
                concat!("{", pick!(), "}"),
                r#"{"out":"string","options":"object","items":"[{tag,kind,files:[string],notes:[string]}]","skipped":"[{tag,why}]","files":"integer"}"#,
                r#"{"kinds":["sound"],"query":"weapons rifle"}"#,
            ),
            def(
                m::EXTRACT_RUN,
                "Write the picked tags (as extract.plan picks them) under `out` and answer each tag's files, or its error; the files are written before the answer. With `wait: false` the window's run starts instead, one tag a frame (a structure on a thread) with its progress in the footer's activity, and the answer is the count queued (REFUSED while a run is under way)",
                concat!("{", pick!(), r#","wait?":"boolean (default true)","show?":"boolean (open Written with this selection)"}"#),
                r#"{"out":"string","written?":"[{tag,kind,files:[string],notes:[string],error:string|null}] (waited)","skipped?":"[{tag,why}] (waited)","files?":"integer (waited)","failed?":"integer (waited)","started?":"integer (wait: false, the count queued)"}"#,
                r#"{"tags":["snd!:objects\\test\\blaster"],"options":{"flac":true}}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::EXTRACT_PLAN => plan(app, &p),
            m::EXTRACT_RUN => run(app, &p),
            _ => return None,
        })
    }
}

/// The picked items, the skipped ones, the folder and the options.
type Pick = (Vec<Item>, Vec<(String, String)>, PathBuf, Options);

fn pick(app: &mut App, p: &P) -> Result<Pick, agent_proto::RpcError> {
    if app.browsing().is_none() {
        super::tag_fields::sync_open_tags(app)?;
    }
    let options = Options::from_json(p.get("options").unwrap_or(&Value::Null)).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let out = p.opt_str("out")?.map(PathBuf::from).unwrap_or_else(|| app.extract_default_out());
    let kinds = match p.get("kinds") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|k| {
                k.as_str().and_then(Kind::parse).ok_or_else(|| {
                    let ids: Vec<&str> = Kind::ALL.iter().map(|k| k.id()).collect();
                    err(code::INVALID_PARAMS, format!("kinds: each one of {}, not {k}", ids.join(", ")))
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("kinds: a list, not {v}"))),
    };
    let query = p.opt_str("query")?.unwrap_or("").to_owned();
    let (items, skipped) = match p.get("tags") {
        Some(Value::Array(a)) => {
            let mut ids: Vec<TagId> = Vec::new();
            for want in a {
                let id = crate::app::tag_api::lookup(app.shown_tags(), want).map_err(|e| err(code::INVALID_PARAMS, e))?;
                ids.push(id);
            }
            let (items, skipped) = app.extract_items(&ids);
            (filter(items, &query, &kinds), skipped)
        }
        Some(v) if !v.is_null() => return Err(err(code::INVALID_PARAMS, "tags: a list of names or ids")),
        _ if query.is_empty() && kinds.is_empty() => {
            return Err(err(code::INVALID_PARAMS, "pick tags: `tags`, or `query` and `kinds` over the map in front"));
        }
        _ => (filter(app.extract_candidates(), &query, &kinds), Vec::new()),
    };
    Ok((items, skipped, out, options))
}

use crate::app::extract::filter;

fn skipped_json(skipped: &[(String, String)]) -> Value {
    skipped.iter().map(|(t, why)| json!({"tag": t, "why": why})).collect()
}

fn plan(app: &mut App, p: &P) -> Reply {
    let (items, skipped, out, options) = pick(app, p)?;
    let planned: Vec<_> = items.iter().map(|i| app.extract_plan_item(i, &out, &options)).collect();
    let files: usize = planned.iter().map(|p| p.files.len()).sum();
    Ok(json!({
        "out": out.display().to_string(),
        "options": options.json(),
        "items": planned.iter().map(|p| json!({
            "tag": p.item.id,
            "kind": p.item.kind.id(),
            "files": p.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
            "notes": p.notes,
        })).collect::<Vec<_>>(),
        "skipped": skipped_json(&skipped),
        "files": files,
    }))
}

fn run(app: &mut App, p: &P) -> Reply {
    let (items, skipped, out, options) = pick(app, p)?;
    if items.is_empty() {
        return Err(err(code::REFUSED, "none of the picked tags is one Extract writes"));
    }
    let show = p.bool("show")?;
    let display = |app: &mut App| {
        if show {
            let names = |v: &Option<Vec<String>>| v.as_ref().map(|n| n.join(", ")).unwrap_or_default();
            let perms = if options.permutations.as_ref().is_some_and(Vec::is_empty) { "*".into() } else { names(&options.permutations) };
            app.extract.lists = [names(&options.variants), names(&options.regions), perms, names(&options.animations)];
            app.extract.options = options.clone();
            app.extract.out = out.display().to_string();
            app.extract.picked = items.iter().map(|i| i.tag).collect();
            app.extract.show_written = Some(app.extract.picked.clone());
            app.extract_show();
        }
    };
    if p.has("wait") && !p.bool("wait")? {
        let ids: Vec<TagId> = items.iter().map(|i| i.tag).collect();
        let n = app.extract_start(&ids, out.clone(), options.clone()).map_err(|e| err(code::REFUSED, e))?;
        display(app);
        return Ok(json!({"out": out.display().to_string(), "started": n}));
    }
    let written = app.extract_now(&items, &out, &options);
    let files: usize = written.iter().map(|w| w.files.len()).sum();
    let failed = written.iter().filter(|w| w.error.is_some()).count();
    display(app);
    Ok(json!({
        "out": out.display().to_string(),
        "written": written.iter().map(|w| w.json()).collect::<Vec<_>>(),
        "skipped": skipped_json(&skipped),
        "files": files,
        "failed": failed,
    }))
}
