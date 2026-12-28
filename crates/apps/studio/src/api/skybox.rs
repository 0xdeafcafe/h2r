//! `skybox.*` (docs/apps/studio/design/skybox.md): the pieces of the open
//! level's own sky, and the game's own skies to take them from, by the
//! functions the Skybox screen calls (`app::sky_scene`). The sky is the
//! document `level_sky.*` reads and changes, so its Undo is `level_sky.undo`.

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use sky_edit::{GameCut, Kind};
use skybox::{Camera, Entry, Sort};
use studio_proto::{code, method as m};

use super::level_sky::{level, refused, written};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::sky_scene::{Goes, LARGEST, NO_DISC, New};

const LIBRARY: MethodDef = def(
    m::SKYBOX_LIBRARY,
    "The pieces the game's own skies are made of. With no `map`, the maps of the open disc to ask for. With one, its sky tags and every piece of them the game draws: `cut` is what skybox.add takes, `name` the piece's shader, `sort` one of hills, clouds, bodies, ring, built, glows and domes (guessed from the name and the shape), `bits` how many separate bits it falls into, `size` and `at` in world units as its own sky has it, `adds` whether it is light on what is behind it, `moves` whether its picture moves. `find` keeps names with that in them. A piece is written down by name and never as its shape. REFUSED with no disc open or a map that does not read",
    r#"{"map?":"string","sort?":"string","find?":"string"}"#,
    r#"{"maps":"[string]","map":"string|null","skies":"[string]","pieces":"[{cut,name,sort,triangles,bits,size,at,adds,moves,picture}]"}"#,
    r#"{}"#,
);

const OPEN: MethodDef = def(
    m::SKYBOX_OPEN,
    "One of the game's skies as a sky of pieces, each where it is, with the level's light. The open level's own sky with nothing given, the first of `map` with no `sky`. Nothing changes: skybox.take puts it, or some of its layers, on the level. `notes` says what did not come across. REFUSED for a map or a sky that is not there",
    r#"{"map?":"string","sky?":"string (a sky tag's path)"}"#,
    r#"{"sky":"object","notes":"[string]"}"#,
    r#"{}"#,
);

const PIECES: MethodDef = def(
    m::SKYBOX_PIECES,
    "The pieces of the level's own sky, the furthest first. That is the order they are drawn in: the game draws a sky with no depth. `hour` is the hour they are told for, the one the sky stands at with none. `from` says what each is cut from, `azimuth`, `up` and `distance` where its middle is seen, `across` how many degrees of the view it takes, `strength` how much of it shows. A hidden one has none of these. `missing` says why one is not drawn. REFUSED on a level with no sky of its own",
    r#"{"hour?":"number"}"#,
    r#"{"pieces":"[{id,order,from,cut?,mesh?,hidden,azimuth?,up?,distance?,across?,triangles?,strength?,missing?}]"}"#,
    r#"{}"#,
);

const ADD: MethodDef = def(
    m::SKYBOX_ADD,
    "Put a piece in the level's own sky, as one step of Undo. Give one of a `cut` skybox.library lists, a `mesh` skybox.mesh put in the package, or `retail` for the first piece skybox.library lists for its map, sort and find. It stands as its own sky has it, or `azimuth` and `up` degrees from the eye, `distance` units off, with the same side to the eye. `order` is its place among the layers, the nearest with none. Every other number of it is level_sky.do's. REFUSED for a piece this disc does not have",
    r#"{"cut?":"{map,model,section,part,bit?,shader}","mesh?":"string","retail?":"{map:string,sort?:string,find?:string}","azimuth?":"number","up?":"number","distance?":"number","order?":"integer","id?":"string"}"#,
    r#"{"id":"string"}"#,
    r#"{"mesh":"spire","azimuth":40,"up":8,"distance":3000}"#,
);

const SPLIT: MethodDef = def(
    m::SKYBOX_SPLIT,
    "Make a piece for each bit of the piece `id` that touches no other, as one step of Undo. Each is where it was. REFUSED for one that is a single bit, falls into more than 64, is a mesh of the maker's own, or has keys on its turn or size",
    r#"{"id":"string"}"#,
    r#"{"ids":"[string]"}"#,
    r#"{"id":"spire"}"#,
);

const MESH: MethodDef = def(
    m::SKYBOX_MESH,
    "Put a `.glb` in the level's package for a piece of its sky to be. `name` is what skybox.add takes as `mesh`. It has one material, and is as large as the file says in metres. REFUSED for a file that is no such mesh, or geometry that came off a disc",
    r#"{"file":"path"}"#,
    r#"{"name":"string"}"#,
    r#"{"file":"$OUT/spire.glb"}"#,
);

const RENDER: MethodDef = def(
    m::SKYBOX_RENDER,
    "Draw the level's own sky to a PNG as the game draws one. Its paint is first, then its pieces over each other in their order. It looks from the level's own eye, or from `eye`, `azimuth` degrees round from north and `up` degrees over the horizon, `across` degrees wide (75). `marked` washes pieces over to show which they are. `notes` names what is left out. REFUSED on a level with no sky of its own",
    r#"{"azimuth?":"number","up?":"number","across?":"number","eye?":"[x,y,z]","size?":"[width,height] (up to 2048)","hour?":"number","marked?":"[string]","out?":"path"}"#,
    r#"{"png":"string","width":"integer","height":"integer","notes":"[string]"}"#,
    r#"{"azimuth":40,"up":10,"size":[96,54],"out":"$OUT/sky-view.png"}"#,
);

const PICK: MethodDef = def(
    m::SKYBOX_PICK,
    "The pieces a click at `at` in a picture of skybox.render would pick, the nearest first. Give it the way and the size the picture was drawn with. Each piece has how far off it is there. A place where a piece's picture is clear is not on it",
    r#"{"at":"[x,y] (pixels from the top left)","azimuth?":"number","up?":"number","across?":"number","eye?":"[x,y,z]","size?":"[width,height]","hour?":"number"}"#,
    r#"{"pieces":"[{id,distance}]"}"#,
    r#"{"at":[48,27],"azimuth":40,"up":10,"size":[96,54]}"#,
);

const CHECK: MethodDef = def(
    m::SKYBOX_CHECK,
    "Whether the level's own sky goes into a sky the game draws, short of building it. It answers `fits`, or `refused` with why not, how many pieces and triangles it has, and in `notes` what the built sky leaves out or does otherwise",
    r#"{}"#,
    r#"{"fits":"boolean","refused":"string|null","pieces":"integer","triangles":"integer","notes":"[string]"}"#,
    r#"{}"#,
);

pub struct SkyboxApi;

impl Provider for SkyboxApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIBRARY, OPEN, PIECES, ADD, SPLIT, MESH, RENDER, PICK, CHECK]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Reply = match method {
            // The disc is all it needs.
            m::SKYBOX_LIBRARY => return Some(listed(app, &p)),
            m::SKYBOX_OPEN => opened,
            m::SKYBOX_PIECES => pieces,
            m::SKYBOX_ADD => add,
            m::SKYBOX_SPLIT => split,
            m::SKYBOX_MESH => mesh,
            m::SKYBOX_RENDER => render,
            m::SKYBOX_PICK => pick,
            m::SKYBOX_CHECK => check,
            _ => return None,
        };
        Some(level(app).and_then(|()| run(app, &p)))
    }
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

/// `[a, b]` of finite numbers.
pub(super) fn two(p: &P, k: &str) -> Result<Option<[f32; 2]>, RpcError> {
    let Some(v) = p.get(k) else { return Ok(None) };
    let read: Option<[f32; 2]> = serde_json::from_value(v.clone()).ok();
    read.filter(|n| n.iter().all(|n| n.is_finite())).map(Some).ok_or_else(|| invalid(format!("{k}: two numbers")))
}

fn hour(p: &P) -> Result<Option<f32>, RpcError> {
    let hour = p.opt_f32("hour")?;
    if hour.is_some_and(|h| !(0.0..=24.0).contains(&h)) {
        return Err(invalid("hour: 0 to 24"));
    }
    Ok(hour)
}

/// Where a picture is taken from, and how large it is.
fn camera(p: &P) -> Result<(Camera, [usize; 2]), RpcError> {
    let or = |k: &str, or: f32| p.opt_f32(k).map(|v| v.unwrap_or(or));
    let camera = Camera {
        eye: p.opt_vec3("eye")?.unwrap_or([0.0; 3]),
        azimuth: or("azimuth", 0.0)?,
        up: or("up", 10.0)?,
        across: or("across", 75.0)?,
    };
    if !(1.0..=170.0).contains(&camera.across) || !(-90.0..=90.0).contains(&camera.up) {
        return Err(invalid("across: 1 to 170 degrees; up: -90 to 90"));
    }
    let size = match p.get("size") {
        None => [960, 540],
        Some(v) => serde_json::from_value::<[usize; 2]>(v.clone())
            .ok()
            .filter(|s| s.iter().all(|s| (1..=LARGEST).contains(s)))
            .ok_or_else(|| invalid(format!("size: [width, height], each 1 to {LARGEST}")))?,
    };
    Ok((camera, size))
}

fn library_filter(p: &P) -> Result<impl Fn(&Entry) -> bool + use<>, RpcError> {
    let sort: Option<Sort> = match p.get("sort") {
        None => None,
        Some(v) => Some(serde_json::from_value(v.clone()).map_err(|_| {
            let all: Vec<Value> = Sort::ALL.iter().map(|s| json!(s)).collect();
            invalid(format!("sort: one of {}", json!(all)))
        })?),
    };
    let find = p.opt_str("find")?.unwrap_or_default().to_ascii_lowercase();
    Ok(move |e: &Entry| sort.is_none_or(|s| s == e.sort) && e.name.to_ascii_lowercase().contains(&find))
}

fn listed(app: &mut App, p: &P) -> Reply {
    let skies = app.skies().ok_or_else(|| refused(NO_DISC))?;
    let matches = library_filter(p)?;
    let maps = json!(app.maps());
    let Some(map) = p.opt_str("map")? else {
        return Ok(json!({"maps": maps, "map": null, "skies": [], "pieces": []}));
    };
    let all = skies.library(map).map_err(refused)?;
    let kept: Vec<_> = all.iter().filter(|e| matches(e)).collect();
    Ok(json!({"maps": maps, "map": map, "skies": skies.skies(map).map_err(refused)?, "pieces": kept}))
}

fn opened(app: &mut App, p: &P) -> Reply {
    let opened = app.sky_open(p.opt_str("map")?, p.opt_str("sky")?).map_err(refused)?;
    Ok(json!({"sky": opened.sky, "notes": opened.notes}))
}

fn pieces(app: &mut App, p: &P) -> Reply {
    let shown = app.sky_shown(hour(p)?).map_err(refused)?;
    let sky = app.level_sky().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for (order, layer) in sky.layers.iter().enumerate() {
        let Kind::Piece(piece) = &layer.kind else { continue };
        let mut row = json!({"id": layer.id, "order": order, "from": piece.from.to_string(), "hidden": layer.hidden});
        match &piece.from {
            sky_edit::Cut::Game(cut) => row["cut"] = json!(cut),
            sky_edit::Cut::Own { mesh } => row["mesh"] = json!(mesh),
        }
        if let Some(there) = shown.scene.pieces.iter().find(|s| s.id == layer.id) {
            let at = there.shape.middle();
            let [azimuth, up] = sky_edit::angles(at);
            row["azimuth"] = json!(azimuth);
            row["up"] = json!(up);
            row["distance"] = json!(at.iter().map(|v| v * v).sum::<f32>().sqrt());
            let seen = Camera::on(&there.shape, [1, 1]);
            // One that goes round the eye is looked at from outside.
            row["across"] = json!(if seen.eye == [0.0; 3] { seen.across } else { 360.0 });
            row["triangles"] = json!(there.shape.triangles.len());
            row["strength"] = json!(there.dye.strength);
        }
        if let Some((_, why)) = shown.scene.missing.iter().find(|(id, _)| *id == layer.id) {
            row["missing"] = json!(why);
        }
        out.push(row);
    }
    Ok(json!({"pieces": out}))
}

fn add(app: &mut App, p: &P) -> Reply {
    let new = match (p.get("cut"), p.opt_str("mesh")?, p.get("retail")) {
        (Some(cut), None, None) => {
            let cut: GameCut = serde_json::from_value(cut.clone()).map_err(|e| invalid(format!("cut: {e}")))?;
            New::Game(cut)
        }
        (None, Some(mesh), None) => New::Own(mesh.to_owned()),
        (None, None, Some(request)) => {
            let request = P(request);
            let map = request.str("map")?;
            let matches = library_filter(&request)?;
            let skies = app.skies().ok_or_else(|| refused(NO_DISC))?;
            let entries = skies.library(map).map_err(refused)?;
            let cut = entries
                .iter()
                .find(|entry| matches(entry))
                .ok_or_else(|| refused(format!("No sky piece in {map:?} matches the library filter")))?
                .cut
                .clone();
            New::Game(cut)
        }
        _ => return Err(invalid("give one of `cut`, `mesh` or `retail`")),
    };
    let to = match (p.opt_f32("azimuth")?, p.opt_f32("up")?) {
        (None, None) => None,
        (round, up) => Some([round.unwrap_or(0.0), up.unwrap_or(0.0)]),
    };
    let far = p.opt_f32("distance")?;
    if to.is_some_and(|[_, up]| !(-90.0..=90.0).contains(&up)) || far.is_some_and(|f| f <= 0.0) {
        return Err(invalid("up: -90 to 90; distance: more than 0"));
    }
    let goes = Goes { to, far, order: p.opt_usize("order")?, id: p.opt_str("id")?.map(str::to_owned) };
    let id = app.sky_add_piece(new, &goes).map_err(refused)?;
    written(app);
    Ok(json!({"id": id}))
}

fn split(app: &mut App, p: &P) -> Reply {
    let ids = app.sky_split_piece(p.str("id")?).map_err(refused)?;
    written(app);
    Ok(json!({"ids": ids}))
}

fn mesh(app: &mut App, p: &P) -> Reply {
    let name = app.sky_add_mesh(&PathBuf::from(p.str("file")?)).map_err(refused)?;
    written(app);
    Ok(json!({"name": name}))
}

fn render(app: &mut App, p: &P) -> Reply {
    let (camera, size) = camera(p)?;
    let marked: Vec<String> = match p.get("marked") {
        None => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| invalid("marked: a list of ids"))?,
    };
    let out = match p.opt_str("out")? {
        Some(out) => PathBuf::from(out),
        None => studio_proto::output_dir().join("skybox").join("sky.png"),
    };
    super::docs::outside_git(&out)?;
    let (canvas, notes) = app.sky_picture(&camera, size, hour(p)?, &marked).map_err(refused)?;
    let (width, height) = (size[0] as u32, size[1] as u32);
    crate::headless::write_png(&out, &canvas.rgba8(), width, height)
        .map_err(|e| err(code::FAILED, format!("{}: {e:#}", out.display())))?;
    Ok(json!({"png": out, "width": width, "height": height, "notes": notes}))
}

fn pick(app: &mut App, p: &P) -> Reply {
    let (camera, size) = camera(p)?;
    let at = two(p, "at")?.ok_or_else(|| invalid("at is required"))?;
    let hits = app.sky_hits(&camera, size, at, hour(p)?).map_err(refused)?;
    let rows: Vec<Value> = hits.into_iter().map(|(id, far)| json!({"id": id, "distance": far})).collect();
    Ok(json!({"pieces": rows}))
}

fn check(app: &mut App, _: &P) -> Reply {
    let c = app.sky_check().map_err(refused)?;
    Ok(json!({
        "fits": c.refused.is_none(),
        "refused": c.refused,
        "pieces": c.pieces,
        "triangles": c.triangles,
        "notes": c.notes,
    }))
}
