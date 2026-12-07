//! `light.sets`, `light.view` and `light.inspect` (docs/apps/studio/light-lens.md,
//! "A/B", "Term views" and "Per-light inspector"): the Environment tool's power
//! tools as socket calls, the same functions its rows call
//! (`app::light_sets`, `app::light_inspect`). A set or a view is
//! `render.param` sets the Engine pump sends at the next frame; a pick or a
//! list read goes to the game once a frame (`play::light_tools`), so the
//! answer says what was asked and a later read shows what came back.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::light_sets::{self, Snapshot, SetStore, Term};
use crate::play::engine::Lighting;

const SETS: MethodDef = def(
    m::LIGHT_SETS,
    "The Environment tool's named dial sets and its A|B flip (docs/apps/studio/light-lens.md, \"A/B\"). Sets are kept per map (the paired game's, else the level Here) through one store (`place` says where). `action` is `list` (the default), `save {name}` (every dial set now, the lighting chosen and the Sun strip's pose, replacing a set of that name), `apply {name | lighting}` (a set's dials on the game, every other set dial back to its default, and its lighting and sun; or a lighting alone), `delete {name}`, `slot {slot, name | lighting}` (what A or B flips to) and `flip` (the other slot on, applied). Dials are matched by name: a dial of the set the game no longer lists is named in `applied.missing`. The sets go out as `render.param` at the next frame. REFUSED with no game paired for save, a set's apply and a flip onto a set; INVALID_PARAMS for an unknown set, action, slot or lighting",
    r#"{"action?":"list|save|apply|delete|slot|flip","name?":"string","lighting?":"retail|evolved|dynamic","slot?":"a|b"}"#,
    r#"{"map":"string|null","place":"string|null","sets":"[{name,lighting,values,sun}]","ab":"{a,b,on}","applied?":"{params:[{name,value}],missing,lighting,sun}","saved?":"{name,lighting,values,sun}"}"#,
    r#"{"action":"list"}"#,
);

const VIEW: MethodDef = def(
    m::LIGHT_VIEW,
    "The Environment tool's term views (docs/apps/studio/light-lens.md, \"Term views\"): `dynamic` (every term: `lightmap.view` and `gi.view` back to the game's default), `ambient` (`lightmap.view` 5), `sky` (`gi.view` 1) or `bounce` (`gi.view` 2), each the other view dial back to its default and Lighting Dynamic chosen. With no `term` it reads the term the view dials show (null when they show another) and each term's `off` reason. REFUSED with no game paired or when the game lists no view dial for the term; INVALID_PARAMS for an unknown term",
    r#"{"term?":"dynamic|ambient|sky|bounce"}"#,
    r#"{"paired":"boolean","term":"string|null","lighting":"string|null","sets?":"[{name,value}]","terms":"[{name,label,off}]"}"#,
    r#"{"term":"ambient"}"#,
);

const INSPECT: MethodDef = def(
    m::LIGHT_INSPECT,
    "The Environment tool's per-light inspector (docs/apps/studio/light-lens.md, \"Per-light inspector\"): the game's live lights (`sim.lights`' lights, then its glow lights) as `lights`, each `{index, handle, source, definition, position, radius, intensity, colour, colour_b, forward, cone, drawn}` (`cone` null until the game gives one), and the light shown (`light`). `pick` `[x, y]` (fractions of the World's picture) asks `render.pick {lights: true}` there and shows its strongest light, matched to the list by position; `index` shows the list's row; `frame` brings the World's camera round to it (at once, or when the pick or list answers). The calls go out at the next frame: `pending` is true until they answer, and a read asks the list again about every two seconds. REFUSED with no game paired for a pick or an index, and for `frame` with no light shown",
    r#"{"pick?":"[number,number]","index?":"integer","frame?":"boolean"}"#,
    r#"{"paired":"boolean","count":"integer|null","lights":"[object]|null","picked":"{at,lights}|null","chosen":"{index}|{pick}|null","light":"object|null","pending":"boolean","note":"string|null"}"#,
    r#"{"index":0,"frame":true}"#,
);

pub struct LightToolsApi;

impl Provider for LightToolsApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![SETS, VIEW, INSPECT]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::LIGHT_SETS => Some(sets(app, &p)),
            m::LIGHT_VIEW => Some(view(app, &p)),
            m::LIGHT_INSPECT => Some(inspect(app, &p)),
            _ => None,
        }
    }
}

fn paired(app: &App) -> bool {
    app.pairing.published.is_some()
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn no_game() -> agent_proto::RpcError {
    refused("no game is paired (game.status says why)")
}

/// `lighting` or a set `name`, as a slot or an apply takes them.
fn snapshot(p: &P) -> Result<Option<Snapshot>, agent_proto::RpcError> {
    if let Some(text) = p.opt_str("lighting")? {
        let l = Lighting::parse(text)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("lighting is retail, evolved or dynamic, not {text:?}")))?;
        return Ok(Some(Snapshot::Lighting(l)));
    }
    Ok(p.opt_str("name")?.map(|n| Snapshot::Set(n.to_owned())))
}

/// The map's sets, and that the named one is among them.
fn known(app: &mut App, s: &Snapshot) -> Result<(), agent_proto::RpcError> {
    if let Snapshot::Set(name) = s {
        let (map, sets) = light_sets::sets(app).map_err(refused)?;
        if !sets.iter().any(|x| x.name == *name) {
            return Err(err(code::INVALID_PARAMS, format!("{map} has no set {name:?} (light.sets lists them)")));
        }
    }
    Ok(())
}

fn sets(app: &mut App, p: &P) -> Reply {
    let action = p.opt_str("action")?.unwrap_or("list");
    let mut extra = serde_json::Map::new();
    match action {
        "list" => {}
        "save" => {
            if !paired(app) {
                return Err(no_game());
            }
            let name = p.str("name")?.to_owned();
            let saved = light_sets::save(app, &name).map_err(refused)?;
            extra.insert("saved".into(), saved.json());
        }
        "apply" => {
            let s = snapshot(p)?.ok_or_else(|| err(code::INVALID_PARAMS, "apply takes a set's name or a lighting"))?;
            known(app, &s)?;
            if matches!(s, Snapshot::Set(_)) && !paired(app) {
                return Err(no_game());
            }
            let a = light_sets::apply(app, &s).map_err(refused)?;
            extra.insert("applied".into(), a.json());
        }
        "delete" => {
            let name = p.str("name")?.to_owned();
            known(app, &Snapshot::Set(name.clone()))?;
            light_sets::delete(app, &name).map_err(refused)?;
        }
        "slot" => {
            let b = match p.str("slot")? {
                "a" | "A" => false,
                "b" | "B" => true,
                other => return Err(err(code::INVALID_PARAMS, format!("slot is a or b, not {other:?}"))),
            };
            let s = snapshot(p)?.ok_or_else(|| err(code::INVALID_PARAMS, "slot takes a set's name or a lighting"))?;
            known(app, &s)?;
            app.pairing.light_tools.set_slot(b, s);
        }
        "flip" => {
            let next = !app.pairing.light_tools.on_b;
            if matches!(app.pairing.light_tools.slot(next), Snapshot::Set(_)) && !paired(app) {
                return Err(no_game());
            }
            let a = light_sets::flip(app).map_err(refused)?;
            extra.insert("applied".into(), a.json());
        }
        other => {
            return Err(err(
                code::INVALID_PARAMS,
                format!("action is list, save, apply, delete, slot or flip, not {other:?}"),
            ));
        }
    }
    let (map, list) = match light_sets::sets(app) {
        Ok((m, s)) => (Some(m), s),
        Err(_) => (None, Vec::new()),
    };
    let place = map.as_deref().map(|m| light_sets::store(app).place(m));
    let mut v = json!({
        "map": map,
        "place": place,
        "sets": list.iter().map(light_sets::DialSet::json).collect::<Vec<_>>(),
        "ab": app.pairing.light_tools.ab_json(),
    });
    v.as_object_mut().expect("an object").extend(extra);
    Ok(v)
}

fn view(app: &mut App, p: &P) -> Reply {
    let mut sets = None;
    if let Some(text) = p.opt_str("term")? {
        let term = Term::parse(text)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("term is dynamic, ambient, sky or bounce, not {text:?}")))?;
        if !paired(app) {
            return Err(no_game());
        }
        let done = light_sets::view(app, term).map_err(refused)?;
        sets = Some(done.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>());
    }
    let params = app.pairing.engine.params.as_deref().unwrap_or_default();
    let terms: Vec<Value> = Term::ALL
        .iter()
        .map(|t| json!({"name": t.name(), "label": t.label(), "off": light_sets::plan_term(*t, params).err()}))
        .collect();
    let term = app.pairing.engine.params.as_deref().and_then(light_sets::term_now);
    let mut v = json!({
        "paired": paired(app),
        "term": term.map(Term::name),
        "lighting": app.pairing.engine.lighting.map(Lighting::name),
        "terms": terms,
    });
    if let Some(s) = sets {
        v["sets"] = json!(s);
    }
    Ok(v)
}

fn inspect(app: &mut App, p: &P) -> Reply {
    let frame = p.bool("frame")?;
    let pick = match p.get("pick") {
        None => None,
        Some(v) => {
            let at = v
                .as_array()
                .filter(|a| a.len() == 2)
                .and_then(|a| Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32]))
                .filter(|a| a.iter().all(|x| (0.0..=1.0).contains(x)))
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("pick is [x, y], each 0 to 1, not {v}")))?;
            Some(at)
        }
    };
    let index = p.opt_u64("index")?;
    if (pick.is_some() || index.is_some()) && !paired(app) {
        return Err(no_game());
    }
    let t = &mut app.pairing.light_tools.inspect;
    t.wanted = true;
    if let Some(at) = pick {
        t.pick(at, frame);
    } else if let Some(i) = index {
        let i = usize::try_from(i).map_err(|_| err(code::INVALID_PARAMS, "index is too large"))?;
        if let Some(n) = t.lights.as_ref().map(Vec::len)
            && i >= n
        {
            return Err(err(code::INVALID_PARAMS, format!("the list has {n} lights: index is 0 to {}", n.saturating_sub(1))));
        }
        t.choose(i, frame);
        if frame && let Some(l) = t.shown() {
            t.frame_when_known = false;
            crate::play::light_tools::frame_light(app, &l);
        }
    } else if frame {
        let l = t.shown().ok_or_else(|| refused("no light is shown: pick one or give an index"))?;
        crate::play::light_tools::frame_light(app, &l);
    }
    let mut v = app.pairing.light_tools.inspect.json();
    v["paired"] = json!(paired(app));
    Ok(v)
}
