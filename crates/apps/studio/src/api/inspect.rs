//! `inspect.pick`, `inspect.face`, `inspect.time` and `check.run
//! geometry.seams` (docs/apps/studio/inspect.md, "Pick anything", "A face"
//! and "Time"): what a click of the Inspect tool does, the Face lens's
//! Draft read from the open level, and the strip's speed and step.
//!
//! The face is explained from the level, never from the game
//! (`app::inspect`); a pick and the speed go to the paired game once a
//! frame (`play::inspect`), the speed to Studio's own game only.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use agent_proto::RpcError;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::inspect::{Area, FaceAddr, finding_json};
use crate::play::inspect::{Ask, SPEEDS, STEPS};

const PICK: MethodDef = def(
    m::INSPECT_PICK,
    "What a click of the Inspect tool does (docs/apps/studio/inspect.md, \"Pick anything\"): `render.pick` at a point of the World's picture, sent to the paired game once a frame; its answer selects in World with Inspect active, otherwise hops the chain to the nearest hit's `game:` address (a structure hit `game:face/<bsp>/<c cluster or i placement>/<part>/<triangle>`, an object `game:object/<handle>`) and leaves the other hits as the rail's rows. `shift` samples dynamic lights and transparent surfaces and picks the pixel (`game:pixel/<view>/<x>,<y>@<frame>`) instead. `x` and `y` are fractions of the picture, 0 to 1. Answers what the last pick did (`landed`, `rail`, `note`); With source draft, trace the open level’s BSP cluster triangles from the editor camera immediately, without a paired game or colour readings. REFUSED with no game paired for source game",
    r#"{"x":"number","y":"number","shift?":"boolean","source?":"game|draft","size?":"[width,height]","bsp?":"integer"}"#,
    r#"{"asked":"boolean","on":"boolean","speed":"number","step":"integer","landed":"string|null","rail":"[string]","note":"string|null"}"#,
    r#"{"x":0.5,"y":0.5}"#,
);

const FACE: MethodDef = def(
    m::INSPECT_FACE,
    "The Face lens's Draft (docs/apps/studio/inspect.md, \"A face\"): one triangle of the open level explained from its `sbsp`, with no game. `address` is `game:face/<bsp>/<c cluster or i placement>/<part>/<triangle>`, or the same four as `bsp`, `cluster` or `instance`, `part`, `triangle`; `show` opens the face beside the World picture. `vertices` (the pick's three section vertex indices) finds the triangle whatever the index order. The answer is the triangle (positions, normals, uvs, lightmap_uvs, area), its face normal, material, lightmap rect, the three neighbours (`shared`: welded, coincident or none, with the normal angle and the uv and lightmap gaps) and the seam findings on it. `shader`, `lightmap.page` and `texels_per_unit` are null and named in `missing`: the Draft does not read them yet",
    r#"{"address?":"string","bsp?":"integer","cluster?":"integer","instance?":"integer","part?":"integer","triangle?":"integer","vertices?":"[integer,integer,integer]","show?":"boolean","edge?":"integer (0 to 2, requires show)"}"#,
    r#"{"address":"string","source":"draft","triangle":"object","face_normal":"[x,y,z]","material":"integer|null","shader":"null","lightmap":"{page,rect}","neighbours":"[{edge,triangle,shared,normal_angle,uv_gap,lightmap_gap}]","findings":"[{kind,severity,at,size,edge,why}]","missing":"[string]","edge?":"integer"}"#,
    r#"{"address":"game:face/0/c0/0/0"}"#,
);

const TIME: MethodDef = def(
    m::INSPECT_TIME,
    "The strip's time controls (docs/apps/studio/inspect.md, \"Time\"): `speed` is `game_speed` (`cheat.set`; 1, 0.5, 0.25 or 0.1), sent to ick's own game only, and `step` the strip's step size in ticks (1, 5 or 30) that the global bar's Step takes. Returns the last speed confirmed by the game. REFUSED when a speed is asked with no game paired",
    r#"{"speed?":"number","step?":"integer"}"#,
    r#"{"speed":"number","step":"integer","speeds":"[number]","steps":"[integer]","note":"string|null"}"#,
    r#"{"speed":0.5}"#,
);

pub struct InspectApi;

impl Provider for InspectApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![PICK, FACE, TIME]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::INSPECT_PICK => Some(pick(app, &p)),
            m::INSPECT_FACE => Some(face(app, &p)),
            m::INSPECT_TIME => Some(time(app, &p)),
            _ => None,
        }
    }
}

fn num(p: &P, k: &str) -> Result<f32, RpcError> {
    p.opt_f32(k)?.ok_or_else(|| err(code::INVALID_PARAMS, format!("{k} is required")))
}

fn pick(app: &mut App, p: &P) -> Reply {
    let (x, y) = (num(p, "x")?, num(p, "y")?);
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return Err(err(code::INVALID_PARAMS, "x and y are fractions of the picture, 0 to 1"));
    }
    let shift = p.bool("shift")?;
    match p.opt_str("source")? {
        Some("draft") => return draft_pick(app, p, [x, y], shift),
        None | Some("game") => {}
        _ => return Err(err(code::INVALID_PARAMS, "source must be game or draft")),
    }
    if !app.pairing.has_game() {
        return Err(err(code::REFUSED, "no game is paired (game.status says why)"));
    }
    app.pairing.inspect.asks.push(Ask::Pick { at: [x, y], shift });
    let mut v = app.pairing.inspect.json();
    v["asked"] = json!(true);
    Ok(v)
}

/// A draft pick has a geometric answer only. Use the same landing path as
/// render.pick so a pixel can lead back to the face and its neighbours.
fn draft_pick(app: &mut App, p: &P, at: [f32; 2], shift: bool) -> Reply {
    let size = super::view::size_param(p, [960, 540])?;
    let bsp = u16::try_from(p.opt_u64("bsp")?.unwrap_or(0)).map_err(|_| err(code::INVALID_PARAMS, "Invalid BSP index"))?;
    let ray = app.session.camera().ray(at[0], at[1], size[0] as f32 / size[1] as f32);
    let level = app.level_soup(bsp, None).map_err(|why| err(code::FAILED, why))?;
    let source = &level.source;
    let mut hits: Vec<_> = source.triangles.iter().enumerate().filter_map(|(i, tri)| {
        let [a, b, c] = tri.map(|v| source.positions.get(v as usize).copied());
        let distance = ray.triangle(&[a?, b?, c?])?;
        distance.is_finite().then_some((distance, i as u32))
    }).collect();
    hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let hits: Vec<_> = hits.into_iter().filter_map(|(distance, i)| {
        let face = level.address_of(bsp, i)?;
        let Area::Cluster(cluster) = face.area else { return None };
        Some(json!({"kind":"structure", "bsp":bsp, "cluster":cluster, "part":face.part,
            "triangle":face.triangle, "distance":distance}))
    }).collect();
    let sample = json!({
        "view":"draft", "frame":app.session.world_rev(), "window":size, "hits":hits,
        "notes":["The draft shows the level geometry. A live pick is needed for light samples."]
    });
    app.land_pick(&sample, at, shift);
    let mut result = app.pairing.inspect.json();
    result["asked"] = json!(false);
    result["source"] = json!("draft");
    Ok(result)
}

fn face(app: &mut App, p: &P) -> Reply {
    let rest = match p.opt_str("address")? {
        Some(a) => a.strip_prefix("game:").unwrap_or(a).to_owned(),
        None => {
            let area = match (p.opt_u64("cluster")?, p.opt_u64("instance")?) {
                (Some(c), None) => Area::Cluster(c as u16),
                (None, Some(i)) => Area::Instance(i as u16),
                _ => {
                    return Err(err(
                        code::INVALID_PARAMS,
                        "address, or bsp with one of cluster or instance, part and triangle",
                    ));
                }
            };
            FaceAddr {
                bsp: p.u64("bsp")? as u16,
                area,
                part: p.u64("part")? as u32,
                triangle: p.u64("triangle")? as u32,
            }
            .rest()
        }
    };
    let show = p.bool("show")?;
    let edge = p.opt_u64("edge")?;
    if edge.is_some_and(|edge| edge > 2 || !show) {
        return Err(err(code::INVALID_PARAMS, "edge is 0 to 2 and requires show"));
    }
    let result = if let Some(v) = p.get("vertices") {
        if !v.as_array().is_some_and(|a| a.len() == 3 && a.iter().all(Value::is_u64)) {
            return Err(err(code::INVALID_PARAMS, "vertices: three whole numbers"));
        }
        app.explain_face_with(&rest, Some(json!({"vertices": v})))
    } else {
        app.explain_face(&rest)
    }
    .map_err(|why| err(code::FAILED, why))?;
    if show {
        let address = FaceAddr::parse(&rest).map_err(|why| err(code::INVALID_PARAMS, why))?.address();
        app.open_world().map_err(|why| err(code::REFUSED, why))?;
        app.take_world_tool(crate::app::world_tool::WorldTool::Inspect).map_err(|why| err(code::REFUSED, why))?;
        // One that is in hand already is looked at from where the person is.
        if app.pairing.inspect.landed.as_ref() != Some(&address) {
            app.frame_inspected(&result);
        }
        let state = &mut app.pairing.inspect;
        state.lens = 0;
        state.focus_face = None;
        state.landed = Some(address);
        state.sample = None;
        state.point = None;
        state.rail.clear();
        state.hits.clear();
        app.inspect_cache.faces.clear();
        app.inspect_cache.faces.insert(result.address.clone(), Ok(result.clone()));
    }
    let mut reply = result.json();
    if let Some(edge) = edge {
        app.choose_inspect_edge(&result, edge as usize).map_err(|why| err(code::REFUSED, why))?;
        reply["edge"] = json!(edge);
    }
    Ok(reply)
}

pub(super) fn time(app: &mut App, p: &P) -> Reply {
    if let Some(speed) = p.opt_f32("speed")? {
        let Some(i) = SPEEDS.iter().position(|(_, s)| (*s as f32 - speed).abs() < 1e-6) else {
            return Err(err(code::INVALID_PARAMS, "speed is 1, 0.5, 0.25 or 0.1"));
        };
        if !app.pairing.has_game() {
            return Err(err(code::REFUSED, "no game is paired (game.status says why)"));
        }
        app.pairing.inspect.asks.push(Ask::Speed(i));
    }
    if let Some(step) = p.opt_u64("step")? {
        let Some(i) = STEPS.iter().position(|s| *s == step) else {
            return Err(err(code::INVALID_PARAMS, "step is 1, 5 or 30"));
        };
        app.pairing.inspect.step = i;
    }
    let s = &app.pairing.inspect;
    Ok(json!({
        "speed": SPEEDS[s.speed.min(SPEEDS.len() - 1)].1,
        "step": s.step_ticks(),
        "speeds": SPEEDS.iter().map(|s| s.1).collect::<Vec<_>>(),
        "steps": STEPS,
        "note": s.note,
    }))
}

/// `check.run {what: "geometry.seams", target?}`: the seam findings of the
/// open level. `target` is empty (every BSP), `bsp:<n>` or `bsp:<n>/c<cluster>`.
pub fn seams_run(app: &mut App, target: Option<&str>) -> Reply {
    let bad = || err(code::INVALID_PARAMS, "target: none, bsp:<n> or bsp:<n>/c<cluster>");
    let (bsp, area) = match target {
        None => (None, None),
        Some(t) => {
            let rest = t.strip_prefix("bsp:").ok_or_else(bad)?;
            let (n, area) = match rest.split_once('/') {
                Some((n, a)) => (n, Some(a)),
                None => (rest, None),
            };
            let area = area
                .map(|a| FaceAddr::parse(&format!("face/0/{a}/0/0")).map(|f| f.area).map_err(|_| bad()))
                .transpose()?;
            (Some(n.parse::<u16>().map_err(|_| bad())?), area)
        }
    };
    let rows = app.level_seams(bsp, area).map_err(|why| err(code::NO_DOCUMENT, why))?;
    let findings: Vec<Value> = rows
        .iter()
        .map(|(f, at)| {
            let mut v = finding_json(f, at.clone());
            v["area"] = json!("geometry");
            v["code"] = json!(format!("geometry.seams.{}", f.kind.name()));
            v["message"] = json!(f.why);
            v["target"] = json!(at);
            v
        })
        .collect();
    let n = |s: &str| findings.iter().filter(|f| f["severity"] == s).count();
    let mut by_kind = serde_json::Map::new();
    for (f, _) in &rows {
        let e = by_kind.entry(f.kind.name().to_owned()).or_insert(json!(0));
        *e = json!(e.as_u64().unwrap_or(0) + 1);
    }
    Ok(json!({
        "findings": findings,
        "counts": {"error": 0, "warning": n("warning"), "note": n("note"), "total": findings.len(),
                   "by_area": {"geometry": findings.len()}, "by_kind": by_kind},
        "ran": [{"area": "geometry", "check": "geometry.seams", "findings": findings.len()}],
        "skipped": [{"area": "geometry", "check": "geometry.seams.instance_gap",
                     "why": "the placements' transforms are not read for the level check yet: instance_gap runs in mesh-edit only"}],
    }))
}
