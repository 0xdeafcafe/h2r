//! `level_water.*` (docs/apps/studio/water-and-sky.md, "In the editor"): the
//! water the open level has of its own, by the functions the World screen's
//! Water pane calls (`app::environment::level_water`). A change is a
//! `water_edit::Op`. The Water tool's rectangles are `water.*`.

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use water_edit::{Halo, Look, Op};

use super::level_sky::{level, ops, refused, written};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

const STATE_RESULT: &str = r#"{"map":"string","water":"object","level":"number|null","bodies":"[{id,look,z,size,deepest,depth,area,notes}]","needs_ground":"[string]","looks":"[object]","shows":"[{part,shows,how,needs}]","drawing":"boolean","problem":"string|null","can_undo":"boolean","can_redo":"boolean"}"#;

const STATE: MethodDef = def(
    m::LEVEL_WATER_STATE,
    "The water the open level has of its own, laid on its ground: where it stands and how deep it is. `water` is the document (docs/apps/studio/water-and-sky.md, \"The water\"). `level` is the height all the ground below is under water, null for none; it is the ground's, set with terrain.do's water. `bodies` has the water level first, then each lake, river, rectangle and outline, with what its author should know in `notes` (dry, runs_off, low_bank, tight_bend). `needs_ground` names the lakes and rivers left out because the level has no height sheet (terrain.new). `looks` are the presets and the level's own. `shows` is how far the game draws each part. NO_DOCUMENT with no level open",
    r#"{}"#,
    STATE_RESULT,
    r#"{}"#,
);

const DO: MethodDef = def(
    m::LEVEL_WATER_DO,
    "Change the level's own water: lay, move or take away lakes, rivers and pools, and set looks. Each of `ops` is a change (docs/apps/studio/water-and-sky.md, \"The water\"): level, put, remove, put_look, remove_look. All of them go in or none does, as one step of Undo (level_sky.undo takes it back). It is written to the level's package, and a paired game loads its world again. INVALID_PARAMS for a change that does not read or that the water cannot take",
    r#"{"ops":"[{op,...}] (1 to 64)"}"#,
    STATE_RESULT,
    r#"{"ops":[{"op":"put","body":{"id":"pool","look":"sea","shape":{"rectangle":{"at":[0,0],"size":[12,8],"z":1.5}}}}]}"#,
);

const SELECT_METHOD: &str = "level_water.select";
const SELECT: MethodDef = def(
    SELECT_METHOD,
    "Pick a named level-water body for the Water inspector. Omit id to clear the selection. INVALID_PARAMS leaves the selection alone if the id is unknown",
    r#"{"id?":"body id"}"#,
    r#"{"selected":"string|null"}"#,
    r#"{}"#,
);

const OF_METHOD: &str = "level_water.of";
const OF: MethodDef = def(
    OF_METHOD,
    "Make all water in the level Halo 1's, Halo 2's or Halo 3's, and the water made next: the level's own (sheets, lakes, streams, low ground), placed rectangles, and what the level came with once the game has listed it. One step of Undo (level_sky.undo takes it back). With no `of` nothing changes. `all` is whose all of it is, null when it is not one's or there is none. REFUSED when the level cannot keep water yet",
    r#"{"of?":"halo1|halo2|halo3"}"#,
    r#"{"all":"string|null","next":"string","listed":"boolean (whether the water the level came with is known)","said":"string|null"}"#,
    r#"{"of":"halo3"}"#,
);

pub struct LevelWaterApi;

impl Provider for LevelWaterApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATE, DO, SELECT, OF]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::LEVEL_WATER_STATE => Some(level(app).and_then(|()| state(app))),
            m::LEVEL_WATER_DO => Some(level(app).and_then(|()| change(app, &p))),
            OF_METHOD => Some(level(app).and_then(|()| whose(app, &p))),
            SELECT_METHOD => Some(level(app).and_then(|()| select(app, &p))),
            _ => None,
        }
    }
}

fn state(app: &mut App) -> Reply {
    let laid = app.level_water_laid().map_err(refused)?;
    let waters = app.level_water().cloned().unwrap_or_default();
    let bodies: Vec<Value> = laid
        .pools
        .all
        .iter()
        .map(|l| {
            let e = l.extent(&laid.ground);
            json!({
                "id": l.id, "look": l.look, "z": l.z, "size": e.size, "deepest": e.deepest,
                "depth": e.depth, "area": e.area, "notes": l.notes,
            })
        })
        .collect();
    let mut looks = waters.looks.clone();
    looks.extend(Look::presets().into_iter().filter(|p| !waters.looks.iter().any(|l| l.name == p.name)));
    Ok(json!({
        "map": crate::app::light_sets::map_of(app),
        "level": laid.ground.water(),
        "bodies": bodies,
        "needs_ground": laid.left_out,
        "looks": looks,
        "shows": waters.shows(laid.ground.water().is_some()),
        "water": waters,
        "drawing": app.pairing.environment.own.drawing(),
        "problem": app.level_water_problem().or(app.pairing.environment.own.problem()),
        "can_undo": app.environment_can_undo(true),
        "can_redo": app.environment_can_undo(false),
    }))
}

fn change(app: &mut App, p: &P) -> Reply {
    let ops: Vec<Op> = ops(p)?;
    let mut tried = app.level_water().cloned().unwrap_or_default();
    for (i, op) in ops.iter().enumerate() {
        tried.apply(op).map_err(|e| err(code::INVALID_PARAMS, format!("ops[{i}]: {e}")))?;
    }
    app.level_water_edit_all(&ops).map_err(refused)?;
    written(app);
    state(app)
}

fn whose(app: &mut App, p: &P) -> Reply {
    let mut said = None;
    if let Some(id) = p.opt_str("of")? {
        let of = Halo::known(id).ok_or_else(|| err(code::INVALID_PARAMS, format!("of: no Halo {id:?}; halo1, halo2 or halo3")))?;
        let count = app.water_all_is(of).map_err(refused)?;
        written(app);
        said = Some(app.water_all_said(of, count));
    }
    Ok(json!({
        "all": app.water_all_of().map(Halo::id),
        "next": app.water_next_of().id(),
        "listed": app.water.listed,
        "said": said,
    }))
}

fn select(app: &mut App, p: &P) -> Reply {
    let id = p.opt_str("id")?;
    if let Some(id) = id
        && app.level_water().and_then(|water| water.body(id)).is_none()
    {
        return Err(err(code::INVALID_PARAMS, format!("no level-water body {id:?}")));
    }
    app.pool_pick(id.map(str::to_owned));
    Ok(json!({"selected": id}))
}
